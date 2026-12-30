//! Writing migrations.

use super::definition::{self, Definition};
use super::files::{self, DEV, Migration};
use super::plan::{as_migrated, comment, plan};
use super::renames::{Decisions, Resolver};
use super::snapshot;
use ash::error::Result;
use ash::{AshError, Atom, Domain};
use indexmap::IndexMap;
use jiff::Timestamp;
use std::path::{Path, PathBuf};

const HEADER: &str = "Written by `cargo ash codegen`. Read it before it runs, and change what does \
                      not fit.";
const DEV_HEADER: &str = "Temporary. `cargo ash codegen NAME` replaces it by the final migration.";
const EMPTY_UP: &str = "\
-- Write the statements here. They run in one transaction.
--
-- What can not run in a transaction, such as CREATE INDEX CONCURRENTLY, needs a migration of its own
-- with nothing but this statement, and with `-- ash: no transaction` as its first line.
";
const EMPTY_DOWN: &str = "\
-- Undo the migration here. Delete this file when that is not possible.
";

/// Compares the resources with the snapshots of the last time, and writes the difference as
/// migrations.
///
/// ```no_run
/// # use ash::prelude::*;
/// # fn example(blog: Domain) -> ash::Result<()> {
/// use ash_postgres::migrations::Codegen;
///
/// let changes = Codegen::new("migrations").name("add_title").generate(&[blog])?;
/// for warning in changes.warnings() {
///     println!("{warning}");
/// }
/// changes.write()
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Codegen {
    directory: PathBuf,
    name: Option<String>,
    is_dev: bool,
    decisions: Decisions,
    repo: Option<Atom>,
}
impl Codegen {
    /// The directory has a directory with migrations for each repo, and one with the snapshots.
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        let decisions = Decisions::default();
        Codegen { directory: directory.into(), name: None, is_dev: false, decisions, repo: None }
    }
    /// What the migration does, such as `add_title`. Necessary, unless it is a temporary one.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Writes a temporary migration, which the next one replaces. The snapshots stay as they are.
    pub fn dev(mut self) -> Self {
        self.is_dev = true;
        self
    }
    /// Says that a column was renamed: `posts.title:headline`.
    pub fn rename(mut self, column: impl Into<String>) -> Self {
        self.decisions.columns.push(column.into());
        self
    }
    /// Says that a table was renamed: `posts:articles`.
    pub fn rename_table(mut self, table: impl Into<String>) -> Self {
        self.decisions.tables.push(table.into());
        self
    }
    /// Says that nothing else was renamed, so that what is gone is deleted.
    pub fn no_renames(mut self) -> Self {
        self.decisions.no_others = true;
        self
    }
    /// Only writes migrations for one database.
    pub fn repo(mut self, repo: impl Into<Atom>) -> Self {
        self.repo = Some(repo.into());
        self
    }

    /// Finds out what has to be written.
    pub fn generate(&self, domains: &[Domain]) -> Result<Changes> {
        let mut changes = Changes::default();
        let mut resolver = Resolver::new(&self.decisions);
        let definitions = definition::read(domains)?;
        self.note_unused(&definitions, &mut changes)?;
        for (repo, definition) in &definitions {
            if self.repo.is_none_or(|only| only == *repo) {
                self.compare(*repo, definition, &mut resolver, &mut changes)?;
            }
        }
        resolver.finish()?;
        if changes.needs_name && self.name.is_none() && !self.is_dev {
            return Err(AshError::framework(
                "the migration needs a name that says what it does, as in \
                 `cargo ash codegen add_title`",
            ));
        }
        Ok(changes)
    }
    /// Writes a migration without statements, for the ones that are written by hand.
    pub fn generate_empty(&self, domains: &[Domain]) -> Result<Changes> {
        let mut repos = definition::resources(domains).into_iter().map(crate::Postgres::repo);
        let first = repos.next().unwrap_or_else(|| Atom::new(crate::repo::DEFAULT));
        let repo = match self.repo {
            Some(repo) => repo,
            None if repos.all(|repo| repo == first) => first,
            None => return Err(AshError::framework(SEVERAL_REPOS)),
        };
        let Some(name) = &self.name else {
            return Err(AshError::framework("an empty migration needs a name"));
        };
        let directory = files::directory(&self.directory, repo);
        let known = files::read_migrations(&directory)?.unwrap_or_default();
        let mut changes = Changes::default();
        let title = files::title(next_version(&known), &files::migration_name(name)?);
        changes.add_migration(&directory, &title, EMPTY_UP.to_owned(), EMPTY_DOWN.to_owned());
        Ok(changes)
    }

    fn compare(
        &self,
        repo: Atom,
        definition: &Definition,
        resolver: &mut Resolver<'_>,
        changes: &mut Changes,
    ) -> Result<()> {
        let snapshots = snapshot::directory(&self.directory, repo);
        let mut old = snapshot::read_all(&snapshots)?;
        let before = old.clone();
        let new = &definition.tables;
        for name in definition.left_out.iter().filter(|name| !new.contains_key(name)) {
            if old.remove(name).is_some() {
                changes.notes.push(format!(
                    "The table {name} has `migrate? false` now. It stays as it is, and future \
                     migrations leave it alone."
                ));
            }
        }
        let renames = resolver.resolve(&old, new);
        let mut up = plan(&old, new, &renames);
        for (name, column) in &definition.generated_elsewhere {
            let existed = old.get(name).is_some_and(|table| table.column(column).is_some());
            if !up.is_empty() && !existed {
                let what = format!("the column {name}.{column}, which has `generated? true`");
                up.remark(format!("Nothing generates {what}. Add a default or a trigger."));
                changes.notes.push(format!("Nothing in the migration generates {what}."));
            }
        }
        let down = plan(new, &old, &renames.inverse());

        let directory = files::directory(&self.directory, repo);
        let known = files::read_migrations(&directory)?.unwrap_or_default();
        let temporary: Vec<&Migration> = known.iter().filter(|known| known.is_dev()).collect();
        let to_file = |plan: &super::plan::Plan| {
            let mut text = String::new();
            comment(&mut text, if self.is_dev { DEV_HEADER } else { HEADER });
            format!("{text}\n{}", plan.to_sql())
        };
        let (up_file, down_file) = (to_file(&up), to_file(&down));
        if self.is_dev
            && let [temporary] = temporary[..]
            && files::checksum(&temporary.up) == files::checksum(&up_file)
            && temporary.down.as_deref().map(files::checksum) == Some(files::checksum(&down_file))
        {
            return Ok(());
        }
        for temporary in temporary {
            for direction in ["up", "down"] {
                let file = directory.join(format!("{}.{direction}.sql", temporary.title()));
                changes.removed.push(file);
            }
        }
        if !up.is_empty() {
            let name = match (&self.name, self.is_dev) {
                (_, true) => DEV.to_owned(),
                (Some(name), false) => files::migration_name(name)?,
                (None, false) => {
                    changes.needs_name = true;
                    String::new()
                }
            };
            let title = files::title(next_version(&known), &name);
            changes.add_migration(&directory, &title, up_file, down_file);
            changes.warnings.extend(up.warnings);
        }
        if self.is_dev {
            return Ok(());
        }
        let after = as_migrated(&old, new, &renames);
        for (name, table) in &after {
            if before.get(name) != Some(table) {
                let json = snapshot::to_json(name, table)?;
                changes.files.insert(snapshot::path(&snapshots, name), json);
            }
        }
        for name in before.keys().filter(|name| !after.contains_key(name)) {
            changes.removed.push(snapshot::path(&snapshots, name));
        }
        Ok(())
    }
    /// Otherwise, nobody would notice that its tables are still there.
    fn note_unused(
        &self,
        definitions: &IndexMap<Atom, Definition>,
        changes: &mut Changes,
    ) -> Result<()> {
        let known: Vec<PathBuf> =
            definitions.keys().map(|repo| snapshot::directory(&self.directory, *repo)).collect();
        for directory in files::directories(&self.directory.join("snapshots"))? {
            if !known.contains(&directory) && !snapshot::read_all(&directory)?.is_empty() {
                changes.notes.push(format!(
                    "No resource belongs to the snapshots in {} any more. Their tables are left \
                     alone.",
                    directory.display()
                ));
            }
        }
        Ok(())
    }
}
pub(crate) const SEVERAL_REPOS: &str =
    "there are several databases. Choose one with the option `--repo`";

/// The current time, but always after the other migrations.
fn next_version(known: &[Migration]) -> i64 {
    let now = Timestamp::now().strftime("%Y%m%d%H%M%S").to_string().parse().unwrap_or(0);
    known.last().map_or(now, |last| now.max(last.version + 1))
}

/// What [`Codegen`] has found out. Nothing is written before [`Changes::write`].
#[derive(Clone, Debug, Default)]
pub struct Changes {
    files: IndexMap<PathBuf, String>,
    removed: Vec<PathBuf>,
    warnings: Vec<String>,
    notes: Vec<String>,
    needs_name: bool,
}
impl Changes {
    fn add_migration(&mut self, directory: &Path, title: &str, up: String, down: String) {
        self.files.insert(directory.join(format!("{title}.up.sql")), up);
        self.files.insert(directory.join(format!("{title}.down.sql")), down);
    }
    /// Whether everything is up to date.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.removed.is_empty()
    }
    /// The files to write, with their contents: first the migrations of a database, then its
    /// snapshots.
    pub fn files(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.files.iter().map(|(path, text)| (path.as_path(), text.as_str()))
    }
    /// The files that are not needed any more: temporary migrations, and the snapshots of tables that
    /// are gone.
    pub fn removed(&self) -> &[PathBuf] {
        &self.removed
    }
    /// What loses data, or converts it.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
    /// What else there is to know.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }
    pub fn write(&self) -> Result<()> {
        files::write_all(&self.files)?;
        self.removed.iter().try_for_each(|path| files::remove(path))
    }
}
