//! Running migrations.
//!
//! All of it happens on one connection, which holds an advisory lock from the first look at the
//! versions that have run until the end. The lock is asked for again and again instead of waiting
//! for it in the database: a session that waits there has a snapshot, which
//! `CREATE INDEX CONCURRENTLY` in the session with the lock would wait for.

use super::files::{self, Migration, checksum};
use crate::error::describe;
use crate::repo::{DEFAULT, Pooled, Repo};
use crate::transaction::Limit;
use crate::types::quote;
use ash::error::Result;
use ash::{AshError, Atom};
use postgres::Client;
use postgres::error::{ErrorPosition, SqlState};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The table with the versions that have run.
const VERSIONS: &str = "ash_schema_migrations";
/// The start of the SHA-256 of `ash_postgres.migrations`. Every process that migrates a database has to
/// use the same number, and nothing else should.
const LOCK: i64 = 0x4e9f_41c2_c659_d8c6;
const FIRST_PAUSE: Duration = Duration::from_millis(20);
const LONGEST_PAUSE: Duration = Duration::from_millis(200);

/// What the first line of a file can say.
const DIRECTIVE: &str = "-- ash:";
const NO_TRANSACTION: &str = "no transaction";

/// Runs the migrations of one database, for example when the application starts:
///
/// ```no_run
/// use ash_postgres::{Repo, migrations::Migrator};
///
/// Repo::connect("postgres://localhost/blog")?.start();
/// Migrator::new("migrations").run()?;
/// # Ok::<(), ash::AshError>(())
/// ```
///
/// Several processes can do this at the same time. One of them runs the migrations, and the others
/// wait for it.
///
/// It uses a connection of the [`Repo`], but none of its open transactions, and closes the connection
/// at the end, since a migration can change its settings.
#[derive(Clone)]
pub struct Migrator {
    source: Source,
    repo: Atom,
    lock_timeout: Option<Duration>,
    is_production: bool,
    progress: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}
#[derive(Clone)]
enum Source {
    Directory(PathBuf),
    Files(Vec<(String, String)>),
}

/// What to undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rollback {
    /// The last ones, by their versions.
    Steps(usize),
    /// All down to this version, and this one as well.
    To(i64),
}

/// A migration as [`Migrator::status`] knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationStatus {
    pub version: i64,
    pub name: String,
    pub state: MigrationState,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationState {
    HasRun,
    Pending,
    /// It has run, but its file was changed since.
    Changed,
    /// It has run, but there is no file.
    Missing,
}
impl fmt::Display for MigrationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match self.state {
            MigrationState::HasRun => "has run",
            MigrationState::Pending => "pending",
            MigrationState::Changed => "changed since it has run",
            MigrationState::Missing => "has run, but has no file",
        };
        write!(f, "{}: {state}", files::title(self.version, &self.name))
    }
}

impl Migrator {
    /// The directory is the one that `cargo ash codegen` writes to, with a directory for each repo.
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Migrator::with(Source::Directory(directory.into()))
    }
    /// Migrations that are part of the program, as names of files with their contents:
    /// `[("20260101120000_init.up.sql", include_str!("../migrations/default/20260101120000_init.up.sql"))]`.
    pub fn embedded<N: Into<String>, T: Into<String>>(
        files: impl IntoIterator<Item = (N, T)>,
    ) -> Self {
        let files = files.into_iter().map(|(name, text)| (name.into(), text.into()));
        Migrator::with(Source::Files(files.collect()))
    }
    fn with(source: Source) -> Self {
        Migrator {
            source,
            repo: Atom::new(DEFAULT),
            lock_timeout: None,
            is_production: !cfg!(debug_assertions),
            progress: None,
        }
    }
    /// The name that the database was started with. Defaults to `:default`.
    pub fn repo(mut self, name: impl Into<Atom>) -> Self {
        self.repo = name.into();
        self
    }
    /// How long to wait for another process that is migrating. Without this, there is no limit.
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = Some(timeout);
        self
    }
    /// Whether the database belongs to a production system. Temporary migrations do not run there,
    /// and [`Migrator::tear_down`] refuses to work from then on. Defaults to true in release builds.
    pub fn production(mut self, is_production: bool) -> Self {
        self.is_production = is_production;
        self
    }
    /// Is called with a line of text whenever something happens.
    pub fn on_progress(mut self, f: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.progress = Some(Arc::new(f));
        self
    }

    /// Runs everything that has not run yet, and returns the names of what it ran. When one fails,
    /// it is undone, and the ones before it stay.
    pub fn run(&self) -> Result<Vec<String>> {
        let migrations = self.migrations()?;
        self.with_session(|session| session.run(&migrations))
    }
    /// Undoes migrations, the newest first, and returns the names of what it has undone.
    pub fn rollback(&self, rollback: Rollback) -> Result<Vec<String>> {
        let migrations = self.migrations()?;
        self.with_session(|session| {
            let applied = session.applied()?;
            let count = match rollback {
                Rollback::Steps(count) => count,
                Rollback::To(version) => {
                    if applied.iter().all(|applied| applied.version != version) {
                        return Err(AshError::framework(format!(
                            "no migration with the version {version} has run"
                        )));
                    }
                    applied.iter().filter(|applied| applied.version >= version).count()
                }
            };
            session.undo(applied.iter().rev().take(count), &migrations)
        })
    }
    /// What has run, and what has not. Changes nothing.
    pub fn status(&self) -> Result<Vec<MigrationStatus>> {
        let migrations = self.migrations()?;
        let mut session = Session::open(self)?;
        session.versions = session.find_versions()?;
        let applied = session.applied()?;
        let pending = migrations.iter().filter(|m| applied.iter().all(|a| a.version != m.version));
        let pending = pending.map(|migration| MigrationStatus {
            version: migration.version,
            name: migration.name.clone(),
            state: MigrationState::Pending,
        });
        let mut all: Vec<MigrationStatus> = pending.collect();
        all.extend(applied.iter().map(|applied| MigrationStatus {
            version: applied.version,
            name: applied.name.clone(),
            state: match applied.migration(&migrations) {
                None => MigrationState::Missing,
                Some(migration) if applied.differs(migration) => MigrationState::Changed,
                Some(_) => MigrationState::HasRun,
            },
        }));
        all.sort_by_key(|status| status.version);
        // Nothing has changed its settings, so the pool can keep it.
        session.connection.in_transaction = false;
        Ok(all)
    }
    /// Undoes all migrations, for databases of development and tests. Nothing happens unless the
    /// name of the database is given, and never when a [production](Migrator::production) system has
    /// migrated it.
    pub fn tear_down(&self, database: &str) -> Result<Vec<String>> {
        let migrations = self.migrations()?;
        let refused = |reason: String| {
            Err(AshError::framework(format!(
                "nothing was removed: {reason}. To delete a database for good, use `dropdb`"
            )))
        };
        if self.is_production {
            return refused("this is a release build, or for a production system".into());
        }
        self.with_session(|session| {
            let current = session.current_database()?;
            if current != database {
                let given = match database {
                    "" => "without a name".to_owned(),
                    other => format!("not for {other:?}"),
                };
                return refused(format!(
                    "this would delete all data of the database {current:?}, which only works with \
                     its name (`--database`), and {given}"
                ));
            }
            let applied = session.applied()?;
            if applied.iter().any(|applied| applied.is_production) {
                return refused(format!(
                    "the database {current:?} was migrated by a release build, so it can belong to a \
                     production system"
                ));
            }
            let undone = session.undo(applied.iter().rev(), &migrations)?;
            session.drop_versions()?;
            Ok(undone)
        })
    }

    fn say(&self, text: &str) {
        if let Some(progress) = &self.progress {
            progress(text);
        }
    }
    fn migrations(&self) -> Result<Vec<Migration>> {
        match &self.source {
            Source::Files(all) => files::migrations(all.iter().cloned().map(Ok)),
            Source::Directory(directory) => {
                let directory = files::directory(directory, self.repo);
                files::read_migrations(&directory)?.ok_or_else(|| {
                    // Otherwise, a deployment without its files would seem to be up to date.
                    let shown = std::path::absolute(&directory).unwrap_or(directory);
                    AshError::framework(format!(
                        "there is no directory {} with migrations. `cargo ash codegen NAME` creates it",
                        shown.display()
                    ))
                })
            }
        }
    }
    /// Does something while no other process migrates the same database.
    fn with_session<T>(&self, f: impl FnOnce(&mut Session<'_>) -> Result<T>) -> Result<T> {
        let mut session = Session::open(self)?;
        session.lock()?;
        session.versions = session.find_versions()?;
        let result = f(&mut session);
        // The end of the connection would do this as well, but a bit later.
        _ = session.client().batch_execute("SELECT pg_advisory_unlock_all()");
        result
    }
}

/// A migration that has run.
struct Applied {
    version: i64,
    name: String,
    /// `None` when somebody has removed it, to accept a changed file.
    checksum: Option<String>,
    /// How to undo it without its file, for temporary ones.
    undo: Option<String>,
    is_production: bool,
}
impl Applied {
    fn title(&self) -> String {
        files::title(self.version, &self.name)
    }
    fn migration<'a>(&self, all: &'a [Migration]) -> Option<&'a Migration> {
        all.iter().find(|migration| migration.version == self.version)
    }
    fn differs(&self, migration: &Migration) -> bool {
        self.checksum.as_ref().is_some_and(|known| *known != checksum(&migration.up))
    }
}

struct Session<'a> {
    migrator: &'a Migrator,
    connection: Pooled,
    /// The table with the versions, with its schema, since a migration can change the `search_path`.
    /// `None` when there is none yet.
    versions: Option<String>,
}
impl<'a> Session<'a> {
    fn open(migrator: &'a Migrator) -> Result<Self> {
        let mut connection = Repo::find(migrator.repo)?.get(&Limit::none())?;
        // So that the pool closes it.
        connection.in_transaction = true;
        Ok(Session { migrator, connection, versions: None })
    }
    fn client(&mut self) -> &mut Client {
        self.connection.client()
    }
    fn lock(&mut self) -> Result<()> {
        let started = Instant::now();
        let mut pause = FIRST_PAUSE;
        loop {
            let row = self.client().query_one("SELECT pg_try_advisory_lock($1)", &[&LOCK]);
            if row.map_err(failed)?.get(0) {
                return Ok(());
            }
            if pause == FIRST_PAUSE {
                self.migrator.say("Another process is migrating the database. Waiting for it ...");
            }
            let remaining = self
                .migrator
                .lock_timeout
                .map_or(LONGEST_PAUSE, |timeout| timeout.saturating_sub(started.elapsed()));
            if remaining.is_zero() {
                return Err(AshError::framework(
                    "another process is still migrating the database, so nothing was done",
                ));
            }
            std::thread::sleep(pause.min(remaining));
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }
    fn current_database(&mut self) -> Result<String> {
        let row = self.client().query_one("SELECT current_database()::text", &[]);
        Ok(row.map_err(failed)?.get(0))
    }

    fn find_versions(&mut self) -> Result<Option<String>> {
        let query = "SELECT nspname::text FROM pg_class JOIN pg_namespace n ON n.oid = relnamespace \
                     WHERE pg_class.oid = to_regclass($1::text)";
        let row = self.client().query_opt(query, &[&VERSIONS]).map_err(failed)?;
        Ok(row.map(|row| format!("{}.{}", quote(row.get(0)), quote(VERSIONS))))
    }
    /// The table with the versions, which is created for the first migration.
    fn versions(&mut self) -> Result<String> {
        if self.versions.is_none() {
            // Several repos can use the same database.
            let create = format!(
                "CREATE TABLE {} (repo text NOT NULL, version bigint NOT NULL, name text NOT NULL, \
                 checksum text, undo text, production boolean NOT NULL DEFAULT false, \
                 run_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY (repo, version))",
                quote(VERSIONS)
            );
            self.client().batch_execute(&create).map_err(failed)?;
            self.versions = self.find_versions()?;
        }
        self.versions.clone().ok_or_else(|| AshError::unknown("the table was not created"))
    }
    fn drop_versions(&mut self) -> Result<()> {
        let Some(versions) = self.versions.clone() else { return Ok(()) };
        let query = format!("SELECT EXISTS (SELECT FROM {versions})");
        if !self.client().query_one(&query, &[]).map_err(failed)?.get::<_, bool>(0) {
            self.client().batch_execute(&format!("DROP TABLE {versions}")).map_err(failed)?;
        }
        Ok(())
    }
    /// What has run, sorted by the versions.
    fn applied(&mut self) -> Result<Vec<Applied>> {
        let Some(versions) = self.versions.clone() else { return Ok(vec![]) };
        let query = format!(
            "SELECT version, name, checksum, undo, production FROM {versions} WHERE repo = $1 \
             ORDER BY version"
        );
        let repo = self.migrator.repo;
        let rows = self.client().query(&query, &[&repo.as_str()]).map_err(failed)?;
        let read = |row: &postgres::Row| Applied {
            version: row.get(0),
            name: row.get(1),
            checksum: row.get(2),
            undo: row.get(3),
            is_production: row.get(4),
        };
        Ok(rows.iter().map(read).collect())
    }

    fn run(&mut self, migrations: &[Migration]) -> Result<Vec<String>> {
        let mut applied = self.applied()?;
        let changed: Vec<String> = applied
            .iter()
            .filter(|applied| applied.migration(migrations).is_some_and(|m| applied.differs(m)))
            .map(|applied| format!("  * {}.up.sql", applied.title()))
            .collect();
        if !changed.is_empty() {
            return Err(AshError::framework(format!(
                "these files were changed after they have run, so the database is not what they \
                 say:\n\n{}\n\nUndo the change, and write another migration instead. If it has only \
                 run on your own database, roll it back, and run it again.",
                changed.join("\n")
            )));
        }
        if self.migrator.is_production
            && let Some(temporary) = migrations.iter().find(|migration| migration.is_dev())
        {
            return Err(AshError::framework(format!(
                "{} is a temporary migration. `cargo ash codegen NAME` replaces it by the final one",
                temporary.title()
            )));
        }
        // `codegen` has replaced these.
        let is_replaced =
            |applied: &&Applied| applied.undo.is_some() && applied.migration(migrations).is_none();
        let replaced: Vec<&Applied> = applied.iter().rev().filter(is_replaced).collect();
        if let Some(temporary) = replaced.first().filter(|_| self.migrator.is_production) {
            return Err(AshError::framework(format!(
                "the temporary migration {} has run on this database, and its file was replaced. To undo \
                 it deletes what it has added, so a release build does not do that. If nobody needs \
                 this data, run `cargo ash migrate` without `--release`",
                temporary.title()
            )));
        }
        if !replaced.is_empty() {
            self.undo(replaced.into_iter(), migrations)?;
            applied = self.applied()?;
        }
        for applied in applied.iter().filter(|applied| applied.migration(migrations).is_none()) {
            self.migrator.say(&format!("Note: {} has run, but has no file", applied.title()));
        }

        let newest = applied.last().map(|applied| applied.version);
        let is_pending =
            |m: &&Migration| applied.iter().all(|applied| applied.version != m.version);
        let mut done = vec![];
        for migration in migrations.iter().filter(is_pending) {
            let title = migration.title();
            let note = match newest.is_some_and(|newest| migration.version < newest) {
                true => ", which is older than others that have run",
                false => "",
            };
            self.migrator.say(&format!("Running {title}{note}"));
            self.apply(migration).map_err(|error| error.explain(&done))?;
            done.push(title);
        }
        Ok(done)
    }
    fn apply(&mut self, migration: &Migration) -> Result<(), Failure> {
        let file = format!("{}.up.sql", migration.title());
        let versions = self.versions()?;
        let insert = format!(
            "INSERT INTO {versions} (repo, version, name, checksum, undo, production) \
             VALUES ($1, $2, $3, $4, $5, $6)"
        );
        let (repo, is_production) = (self.migrator.repo, self.migrator.is_production);
        let undo = migration.down.as_ref().filter(|_| migration.is_dev());
        self.execute(&file, &migration.up, |client| {
            let checksum = checksum(&migration.up);
            let (version, name) = (&migration.version, &migration.name);
            let values: [&(dyn postgres::types::ToSql + Sync); 6] =
                [&repo.as_str(), version, name, &checksum, &undo, &is_production];
            client.execute(&insert, &values).map(|_| ())
        })
    }
    /// Undoes migrations in the given order, or none of them when one can not be undone.
    fn undo<'b>(
        &mut self,
        applied: impl Iterator<Item = &'b Applied>,
        migrations: &[Migration],
    ) -> Result<Vec<String>> {
        let mut ways_back = vec![];
        let mut missing = vec![];
        for applied in applied {
            let down = match applied.migration(migrations) {
                Some(migration) => migration.down.as_ref(),
                None => applied.undo.as_ref(),
            };
            match down {
                Some(down) => ways_back.push((applied, down)),
                None => missing.push(format!("{}.down.sql", applied.title())),
            }
        }
        if !missing.is_empty() {
            return Err(AshError::framework(format!(
                "nothing was undone, because there is no file {}",
                missing.join(" and no ")
            )));
        }
        let mut done = vec![];
        for (applied, down) in ways_back {
            let title = applied.title();
            self.migrator.say(&format!("Undoing {title}"));
            let versions = self.versions()?;
            let delete = format!("DELETE FROM {versions} WHERE repo = $1 AND version = $2");
            let repo = self.migrator.repo;
            self.execute(&format!("{title}.down.sql"), down, |client| {
                client.execute(&delete, &[&repo.as_str(), &applied.version]).map(|_| ())
            })
            .map_err(|error| error.explain(&done))?;
            done.push(title);
        }
        Ok(done)
    }

    /// Runs a file, and remembers that together with it, in one transaction if possible.
    fn execute(
        &mut self,
        file: &str,
        sql: &str,
        remember: impl FnOnce(&mut Client) -> Result<(), postgres::Error>,
    ) -> Result<(), Failure> {
        let is_atomic = runs_in_transaction(file, sql)?;
        let client = self.client();
        let fails = |error| Failure::new(file, sql, is_atomic, error);
        if !is_atomic {
            client.batch_execute(sql).map_err(fails)?;
            remember(client).map_err(|error| Failure::not_remembered(file, error))?;
        } else {
            let run = |client: &mut Client| {
                client.batch_execute("BEGIN")?;
                // The file must not end the transaction itself.
                let started = transaction_id(client)?;
                client.batch_execute(sql)?;
                if transaction_id(client)? != started {
                    return Ok(false);
                }
                remember(client)?;
                client.batch_execute("COMMIT").map(|()| true)
            };
            let result = run(client);
            if !matches!(result, Ok(true)) {
                _ = client.batch_execute("ROLLBACK");
            }
            if !result.map_err(fails)? {
                return Err(Failure::ends_transaction(file));
            }
        }
        // A dump of a database begins with changing the `search_path`, for example.
        client.batch_execute("RESET ALL; SET TIME ZONE 'UTC'").map_err(|error| failed(error).into())
    }
}
fn transaction_id(client: &mut Client) -> Result<i64, postgres::Error> {
    Ok(client.query_one("SELECT txid_current()", &[])?.get(0))
}
/// What the first line of a file says.
fn runs_in_transaction(file: &str, sql: &str) -> Result<bool> {
    let first = sql.lines().next().unwrap_or_default().trim();
    match first.strip_prefix(DIRECTIVE).map(str::trim) {
        None => Ok(true),
        Some(NO_TRANSACTION) => Ok(false),
        Some(other) => Err(AshError::framework(format!(
            "the first line of {file} says {other:?}, but only `{DIRECTIVE} {NO_TRANSACTION}` is known"
        ))),
    }
}

fn failed(error: postgres::Error) -> AshError {
    AshError::unknown(format!("the database can not be migrated: {}", describe(&error)))
        .source(error)
}
/// Why a migration did not work.
struct Failure {
    message: String,
    error: Option<postgres::Error>,
    /// An error that has nothing to do with the statements.
    other: Option<AshError>,
}
impl From<AshError> for Failure {
    fn from(error: AshError) -> Self {
        Failure { message: String::new(), error: None, other: Some(error) }
    }
}
impl Failure {
    fn new(file: &str, sql: &str, is_atomic: bool, error: postgres::Error) -> Self {
        let database = error.as_db_error();
        let position = database.and_then(|error| match error.position() {
            Some(ErrorPosition::Original(position)) => Some(*position as usize),
            _ => None,
        });
        let line = position.map(|position| {
            1 + sql.chars().take(position.saturating_sub(1)).filter(|char| *char == '\n').count()
        });
        let line = line.map_or(String::new(), |line| format!(" in line {line}"));
        let mut message = format!("{file} failed{line}: {}.", describe(&error));
        if let Some(hint) = database.and_then(|error| error.hint()) {
            message.push_str(&format!(" {hint}"));
        }
        let is_about_transactions = error.code() == Some(&SqlState::ACTIVE_SQL_TRANSACTION);
        message.push_str(match is_atomic {
            true if is_about_transactions => {
                " Give the statement a migration of its own, with `-- ash: no transaction` as the \
                 first line."
            }
            true => " Nothing of it was kept.",
            false if is_about_transactions => {
                " Without a transaction, a file can only have a single statement."
            }
            false => {
                " It does not run in a transaction, so look at what it left behind, such as an \
                 invalid index."
            }
        });
        Failure { message, error: Some(error), other: None }
    }
    fn not_remembered(file: &str, error: postgres::Error) -> Self {
        let reason = describe(&error);
        let message = format!(
            "{file} has run, but that could not be remembered, so it will run again: {reason}."
        );
        Failure { message, error: Some(error), other: None }
    }
    fn ends_transaction(file: &str) -> Self {
        let message = format!(
            "{file} contains a COMMIT or ROLLBACK. Its statements already run in a transaction, \
             together with the note that it has run. What it has committed itself was kept, but it \
             counts as not run."
        );
        Failure { message, error: None, other: None }
    }
    /// With the ones that worked before it.
    fn explain(self, done: &[String]) -> AshError {
        if let Some(error) = self.other {
            return error;
        }
        let before = match done {
            [] => String::new(),
            done => format!(" These have worked before it, and stay: {}.", done.join(", ")),
        };
        let error = AshError::unknown(format!("{}{before}", self.message));
        match self.error {
            Some(source) => error.source(source),
            None => error,
        }
    }
}
