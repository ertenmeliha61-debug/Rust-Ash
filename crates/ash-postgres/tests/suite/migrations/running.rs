//! Running migrations, and what can go wrong.

use super::definitions::table;
use super::*;
use ash_postgres::Postgres;
use ash_postgres::migrations::MigrationState;
use parking_lot::Mutex;
use std::sync::{Arc, Barrier};

impl Place {
    /// Writes files into the directory of the migrations.
    fn write(&self, files: &[(&str, &str)]) {
        let directory = self.directory.join(self.repo);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, text) in files {
            std::fs::write(directory.join(name), text).unwrap();
        }
    }
    fn remove(&self, name: &str) {
        std::fs::remove_file(self.directory.join(self.repo).join(name)).unwrap();
    }
    fn versions(&self) -> Vec<String> {
        self.texts("SELECT version || '_' || name FROM ash_schema_migrations ORDER BY version")
    }
    fn tables(&self) -> Vec<String> {
        let query = "SELECT tablename::text FROM pg_tables WHERE schemaname = current_schema() \
                     AND tablename <> 'ash_schema_migrations' ORDER BY 1";
        self.texts(query)
    }
    #[track_caller]
    fn fails(&self, texts: &[&str]) -> AshError {
        let error = self.migrator().run().unwrap_err();
        assert_contains(&error.to_string(), texts);
        error
    }
}
/// Collects what a migrator says, apart from waiting for other tests.
fn listening(migrator: Migrator) -> (Migrator, Arc<Mutex<Vec<String>>>) {
    let said = Arc::new(Mutex::new(vec![]));
    let listener = said.clone();
    let listen = move |text: &str| {
        if !text.contains("Waiting for it") {
            listener.lock().push(text.to_owned());
        }
    };
    (migrator.on_progress(listen), said)
}

#[test]
fn a_migration_runs_once() {
    let Some(place) = Place::new("run_once") else { return };
    let error = place.migrator().run().unwrap_err().to_string();
    assert_contains(
        &error,
        &["there is no directory", "migrations/run_once", "cargo ash codegen NAME"],
    );
    place.write(&[
        ("1_a.up.sql", "CREATE TABLE a (id int); -- the end"),
        ("1_a.down.sql", "DROP TABLE a"),
        ("10_b.up.sql", "\u{feff}CREATE TABLE b (id int);\r\nINSERT INTO b VALUES (1);\r\n"),
        ("10_b.down.sql", "DROP TABLE b"),
        ("9_nothing.up.sql", "-- Only a comment"),
        ("9_nothing.down.sql", ""),
        ("README.md", "is not a migration"),
    ]);
    // Looking does not change anything.
    let status = place.migrator().status().unwrap();
    assert!(status.iter().all(|status| status.state == MigrationState::Pending));
    assert!(
        place.texts("SELECT 'x' WHERE to_regclass('ash_schema_migrations') IS NOT NULL").is_empty()
    );

    let (migrator, said) = listening(place.migrator());
    assert_eq!(migrator.run().unwrap(), ["1_a", "9_nothing", "10_b"]);
    assert_eq!(*said.lock(), ["Running 1_a", "Running 9_nothing", "Running 10_b"]);
    assert_eq!(migrator.run().unwrap(), Vec::<String>::new());
    let status: Vec<String> = migrator.status().unwrap().iter().map(|s| s.to_string()).collect();
    assert_eq!(status, ["1_a: has run", "9_nothing: has run", "10_b: has run"]);
    // Git can change the ends of lines.
    place.write(&[("10_b.up.sql", "CREATE TABLE b (id int);\nINSERT INTO b VALUES (1);\n")]);
    assert_eq!(migrator.run().unwrap().len(), 0);
}

#[test]
fn migrations_are_undone_from_the_newest_on() {
    let Some(place) = Place::new("run_rollback") else { return };
    let migrator = place.migrator();
    let files = |version: i64| {
        let name = format!("{version}_t{version}");
        let down = format!("DROP TABLE t{version}");
        place.write(&[
            (&format!("{name}.up.sql"), &format!("CREATE TABLE t{version} ()")),
            (&format!("{name}.down.sql"), &down),
        ]);
    };
    (1..=5).for_each(files);
    migrator.run().unwrap();
    assert_eq!(migrator.rollback(Rollback::Steps(0)).unwrap().len(), 0);
    assert_eq!(migrator.rollback(Rollback::Steps(1)).unwrap(), ["5_t5"]);
    // The version itself as well.
    assert_eq!(migrator.rollback(Rollback::To(3)).unwrap(), ["4_t4", "3_t3"]);
    assert_eq!(place.tables(), ["t1", "t2"]);
    let error = migrator.rollback(Rollback::To(3)).unwrap_err().to_string();
    assert_contains(&error, &["no migration with the version 3 has run"]);
    // Nothing is undone when something in between can not be.
    migrator.run().unwrap();
    place.remove("3_t3.down.sql");
    let error = migrator.rollback(Rollback::Steps(4)).unwrap_err().to_string();
    assert_contains(&error, &["nothing was undone, because there is no file 3_t3.down.sql"]);
    assert_eq!(place.tables().len(), 5);
    assert_eq!(migrator.rollback(Rollback::Steps(2)).unwrap().len(), 2);
    files(3);
    assert_eq!(migrator.rollback(Rollback::Steps(100)).unwrap().len(), 3);
    assert_eq!(migrator.rollback(Rollback::Steps(1)).unwrap().len(), 0);
}

#[test]
fn a_failure_keeps_what_worked_before_it() {
    let Some(place) = Place::new("run_failure") else { return };
    place.write(&[
        ("1_good.up.sql", "CREATE TABLE good (secret text)"),
        ("2_bad.up.sql", "CREATE TABLE half ();\n\nINSERT INTO good VALUES ('é');\nSELECT nope;\n"),
        ("3_later.up.sql", "CREATE TABLE later ()"),
    ]);
    let error = place.fails(&[
        "2_bad.up.sql failed in line 4: column \"nope\" does not exist",
        "Nothing of it was kept.",
        "These have worked before it, and stay: 1_good.",
    ]);
    assert!(error.find_source::<postgres::Error>().is_some());
    assert_eq!((place.tables(), place.versions()), (vec!["good".into()], vec!["1_good".into()]));
    assert_eq!(place.texts("SELECT secret FROM good"), Vec::<String>::new());

    // Constraints that are only checked at the end.
    let deferred = "CREATE TABLE a (id int PRIMARY KEY);\n\
                    CREATE TABLE b (id int REFERENCES a DEFERRABLE INITIALLY DEFERRED);\n\
                    INSERT INTO b VALUES (1);";
    place.write(&[("2_bad.up.sql", deferred)]);
    place.fails(&["2_bad.up.sql failed: insert or update on table \"b\" violates foreign key"]);
    assert_eq!(place.versions(), ["1_good"]);

    // What the database quotes from the data can be sensitive.
    place.write(&[("2_bad.up.sql", "SELECT 'geheim'::int")]);
    let error = place.fails(&["a value is not valid for its type (SQLSTATE 22P02)"]).to_string();
    assert!(!error.contains("geheim"), "{error}");
    place.write(&[("2_bad.up.sql", "CREATE TABLE fixed ()")]);
    assert_eq!(place.migrator().run().unwrap(), ["2_bad", "3_later"]);
}

#[test]
fn files_that_have_run_must_not_change() {
    let Some(place) = Place::new("run_changed") else { return };
    place.write(&[("1_a.up.sql", "CREATE TABLE a ()"), ("1_a.down.sql", "DROP TABLE a")]);
    place.migrator().run().unwrap();
    place.write(&[("1_a.up.sql", "CREATE TABLE a (id int)"), ("2_b.up.sql", "CREATE TABLE b ()")]);
    place.fails(&["were changed after they have run", "  * 1_a.up.sql"]);
    assert_eq!(place.tables(), ["a"]);
    let state = |place: &Place| place.migrator().status().unwrap()[0].state;
    assert_eq!(state(&place), MigrationState::Changed);
    // The ways out.
    place.execute("UPDATE ash_schema_migrations SET checksum = NULL");
    assert_eq!(place.migrator().run().unwrap(), ["2_b"]);
    assert_eq!(state(&place), MigrationState::HasRun);
    place.remove("2_b.up.sql");
    let (migrator, said) = listening(place.migrator());
    assert_eq!(migrator.run().unwrap().len(), 0);
    assert_eq!(*said.lock(), ["Note: 2_b has run, but has no file"]);
    assert_eq!(place.migrator().status().unwrap()[1].state, MigrationState::Missing);
    let error = migrator.rollback(Rollback::Steps(1)).unwrap_err().to_string();
    assert_contains(&error, &["there is no file 2_b.down.sql"]);

    place.write(&[("nonsense.sql", "SELECT 1")]);
    place.fails(&["the file nonsense.sql does not have the name of a migration"]);
}

#[test]
fn older_migrations_run_as_well() {
    let Some(place) = Place::new("run_older") else { return };
    place.write(&[("1_a.up.sql", ""), ("5_e.up.sql", "")]);
    place.migrator().run().unwrap();
    // From another branch.
    place.write(&[("3_c.up.sql", "CREATE TABLE c ()"), ("7_g.up.sql", "")]);
    let (migrator, said) = listening(place.migrator());
    assert_eq!(migrator.run().unwrap(), ["3_c", "7_g"]);
    let older = "Running 3_c, which is older than others that have run";
    assert_eq!(*said.lock(), [older, "Running 7_g"]);
}

/// Threads with connections of their own are the same to the database as processes.
#[test]
fn several_processes_can_start_at_the_same_time() {
    let Some(place) = Place::new("run_together") else { return };
    place.write(&[("0_table.up.sql", "CREATE TABLE counted (n int)")]);
    for n in 1..=10 {
        let insert = format!("INSERT INTO counted VALUES ({n}); SELECT pg_sleep(0.02)");
        place.write(&[(&format!("{n}_n.up.sql"), &insert)]);
    }
    // Would wait forever for a session that waits for the lock inside of the database.
    let index = "-- ash: no transaction\nCREATE INDEX CONCURRENTLY counted_n ON counted (n)";
    place.write(&[("11_index.up.sql", index)]);
    let barrier = Barrier::new(6);
    let ran: Vec<Vec<String>> = std::thread::scope(|scope| {
        let start = |_| {
            scope.spawn(|| {
                barrier.wait();
                place.migrator().run().unwrap_or_else(|error| panic!("{error}"))
            })
        };
        let threads: Vec<_> = (0..6).map(start).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    let mut counts: Vec<usize> = ran.iter().map(Vec::len).collect();
    counts.sort();
    assert_eq!(counts, [0, 0, 0, 0, 0, 12]);
    let counted = "SELECT count(*) || ' ' || count(DISTINCT n) FROM counted";
    assert_eq!(place.texts(counted), ["10 10"]);
}

#[test]
fn waiting_for_another_process_can_have_a_limit() {
    let Some(place) = Place::new("run_waiting") else { return };
    place.write(&[("1_a.up.sql", "CREATE TABLE a ()")]);
    // Another process, which has a problem. The lock is for the whole database, so that other tests can
    // have it. Waiting inside of the database would be a deadlock with their `CREATE INDEX CONCURRENTLY`.
    let mut other = place.client();
    let try_lock = "SELECT pg_try_advisory_lock(5665319161062611142)";
    while !other.query_one(try_lock, &[]).unwrap().get::<_, bool>(0) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let said = Arc::new(Mutex::new(String::new()));
    let listener = said.clone();
    let migrator = place.migrator().on_progress(move |text| listener.lock().push_str(text));
    let limited = migrator.clone().lock_timeout(Duration::from_millis(200));
    let error = limited.run().unwrap_err().to_string();
    assert_contains(&error, &["another process is still migrating the database"]);
    assert_contains(&said.lock(), &["Waiting for it"]);
    // Looking does not have to wait.
    assert_eq!(migrator.status().unwrap().len(), 1);
    let ran = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| migrator.run());
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waiting.is_finished());
        // The lock ends with the connection.
        drop(other);
        waiting.join().unwrap()
    });
    assert_eq!(ran.unwrap(), ["1_a"]);
}

#[test]
fn statements_without_a_transaction() {
    let Some(place) = Place::new("run_alone") else { return };
    let index = "CREATE UNIQUE INDEX CONCURRENTLY a_n ON a (n)";
    let marked = format!("-- ash: no transaction\n{index};\n");
    place.write(&[("1_a.up.sql", "CREATE TABLE a (n int)"), ("2_i.up.sql", index)]);
    place.fails(&[
        "cannot run inside a transaction block",
        "`-- ash: no transaction` as the first line",
    ]);
    place.write(&[("2_i.up.sql", &format!("{marked}SELECT 1;"))]);
    place.fails(&["2_i.up.sql failed", "a file can only have a single statement"]);
    place.write(&[("2_i.up.sql", "-- ash: no transactoin\nSELECT 1")]);
    place.fails(&["the first line of 2_i.up.sql says \"no transactoin\""]);

    place.execute("INSERT INTO a VALUES (1), (1)");
    place.write(&[("2_i.up.sql", &marked)]);
    place.fails(&[
        "could not create unique index",
        "look at what it left behind, such as an invalid index",
    ]);
    assert_eq!(place.versions(), ["1_a"]);
    place.execute("DROP INDEX a_n; DELETE FROM a");
    let down = "-- ash: no transaction\nDROP INDEX CONCURRENTLY a_n";
    place.write(&[("2_i.down.sql", down)]);
    assert_eq!(place.migrator().run().unwrap(), ["2_i"]);
    assert_eq!(place.migrator().rollback(Rollback::Steps(1)).unwrap(), ["2_i"]);
    assert_eq!(place.versions(), ["1_a"]);
}

#[test]
fn files_can_not_end_the_transaction() {
    let Some(place) = Place::new("run_commit") else { return };
    for (sql, kept) in [
        ("BEGIN; CREATE TABLE a (); COMMIT;", true),
        ("CREATE TABLE a (); ROLLBACK;", false),
        ("CREATE TABLE a (); COMMIT; BEGIN; SELECT 1", true),
    ] {
        place.write(&[("1_a.up.sql", sql)]);
        place.fails(&["1_a.up.sql contains a COMMIT or ROLLBACK"]);
        assert_eq!(place.versions(), Vec::<String>::new());
        assert_eq!(!place.tables().is_empty(), kept, "{sql}");
        place.execute("DROP TABLE IF EXISTS a");
    }
    // These are something else.
    let function = "CREATE FUNCTION f() RETURNS int LANGUAGE plpgsql AS $$ BEGIN RETURN 1; END $$;
                    COMMENT ON FUNCTION f() IS 'COMMIT;'";
    place.write(&[("1_a.up.sql", function)]);
    assert_eq!(place.migrator().run().unwrap(), ["1_a"]);
}

#[test]
fn settings_of_a_migration_do_not_matter_to_the_others() {
    let Some(place) = Place::new("run_settings") else { return };
    // How a dump of `pg_dump` begins. The timeout is shorter than what the next one takes, but enough for
    // the rest of this one on a busy machine.
    let dump = "SET statement_timeout = 250; SET TIME ZONE 'Asia/Taipei';
                SELECT pg_catalog.set_config('search_path', '', false);";
    place.write(&[
        ("1_dump.up.sql", dump),
        (
            "2_b.up.sql",
            "CREATE TABLE b AS SELECT current_setting('TimeZone') AS zone; SELECT pg_sleep(0.3)",
        ),
    ]);
    place.migrator().run().unwrap();
    assert_eq!(place.texts("SELECT zone FROM b"), ["UTC"]);
    // Nor to the connections of the pool.
    table!(Post, run_settings, "posts", {}, { uuid_primary_key :id });
    ash_postgres::CreateTable::new(Post).run().unwrap();
    assert_eq!(ash::count(Post, ()).unwrap(), 0);
}

#[test]
fn a_production_database_can_not_be_torn_down_by_accident() {
    let Some(place) = Place::new("run_production") else { return };
    let database = place.database();
    let production = || place.migrator().production(true);
    let refuses = |migrator: Migrator, name: &str, texts: &[&str]| {
        let error = migrator.tear_down(name).unwrap_err().to_string();
        assert_contains(&error, &[&["nothing was removed"], texts].concat());
        assert_eq!(place.tables(), ["a"]);
    };
    place.write(&[("1_a.up.sql", "CREATE TABLE a ()"), ("1_a.down.sql", "DROP TABLE a")]);
    place.migrator().run().unwrap();
    refuses(
        place.migrator(),
        "",
        &[&format!("all data of the database {database:?}"), "without a name"],
    );
    refuses(place.migrator(), "other", &["and not for \"other\""]);
    refuses(production(), &database, &["release build"]);
    place.migrator().rollback(Rollback::Steps(1)).unwrap();

    production().run().unwrap();
    // Also from the computer of a developer.
    refuses(place.migrator(), &database, &["was migrated by a release build", "dropdb"]);
    place.execute("UPDATE ash_schema_migrations SET production = false");
    place.remove("1_a.down.sql");
    let error = place.migrator().tear_down(&database).unwrap_err().to_string();
    assert_contains(&error, &["nothing was undone, because there is no file 1_a.down.sql"]);
    place.write(&[("1_a.down.sql", "DROP TABLE a")]);
    assert_eq!(place.migrator().tear_down(&database).unwrap(), ["1_a"]);
    assert_eq!(
        place
            .texts("SELECT tablename::text FROM pg_tables WHERE schemaname = current_schema()")
            .len(),
        0
    );
}

#[test]
fn repos_can_use_the_same_database() {
    let Some(place) = Place::new("run_first") else { return };
    let settings = format!("-c search_path={},public", place.schema);
    support::start_repo("run_second", &settings, 2, Duration::from_secs(30));
    let files = |table: &str| {
        [
            ("1_same.up.sql".to_owned(), format!("CREATE TABLE {table} ()")),
            ("1_same.down.sql".to_owned(), format!("DROP TABLE {table}")),
        ]
    };
    let first = Migrator::embedded(files("a")).repo("run_first").production(false);
    let second = Migrator::embedded(files("b")).repo("run_second").production(false);
    first.run().unwrap();
    second.run().unwrap();
    assert_eq!(place.tables(), ["a", "b"]);
    first.tear_down(&place.database()).unwrap();
    assert_eq!((place.tables(), second.run().unwrap().len()), (vec!["b".into()], 0));
    second.tear_down(&place.database()).unwrap();
}

#[test]
fn errors_do_not_contain_the_password() {
    let Some(place) = Place::new("run_password") else { return };
    place.write(&[("1_a.up.sql", "SELECT 1")]);
    let mut config = support::client_config();
    config.password("geheim-1234");
    let pool = r2d2::Pool::builder()
        .max_size(1)
        .min_idle(Some(0))
        .connection_timeout(Duration::from_millis(500))
        .build(ash_postgres::Manager::new(config, postgres::NoTls));
    ash_postgres::Repo::new(pool.unwrap()).start_as("run_password");
    for error in [place.migrator().run().unwrap_err(), place.migrator().status().unwrap_err()] {
        let text = format!("{error} {error:?} {:?}", error.find_source::<postgres::Error>());
        assert_contains(&text, &["could not get a connection"]);
        assert!(!text.contains("geheim"), "{text}");
    }
    let unknown = place.migrator().repo("nobody");
    place.write(&[]);
    std::fs::create_dir_all(place.directory.join("nobody")).unwrap();
    assert_contains(&unknown.run().unwrap_err().to_string(), &["`nobody` was not started"]);
}

#[test]
fn violations_of_migrated_tables_are_errors_of_their_attributes() {
    let Some(place) = Place::new("run_errors") else { return };
    table!(Author, run_errors, "authors_with_a_very_long_name_that_is_nearly_too_long_for_it", {}, {
        uuid_primary_key :id, writable?: true
    });
    table!(Post, run_errors, "posts_with_a_very_long_name_that_is_nearly_too_long_for_postgr", {}, {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships { belongs_to :the_author_with_a_long_name, Author, attribute_public?: true }
    identities { identity :title, [:title] });
    place.change_to(&[Author.into(), Post.into()]);
    let create = |input: Map| ash::create_input(Post, input, ()).unwrap_err().to_string();
    ash::create_input(Post, map! { title: "a" }, ()).unwrap();
    assert_contains(&create(map! { title: "a" }), &["title: has already been taken"]);
    let nobody = "6b2f5a0e-93c3-4a6f-8a52-000000000001";
    let missing = create(map! { the_author_with_a_long_name_id: nobody });
    assert_contains(&missing, &["the_author_with_a_long_name_id: does not exist"]);
    ash::create_input(Author, map! { id: nobody }, ()).unwrap();
    let again = ash::create_input(Author, map! { id: nobody }, ()).unwrap_err().to_string();
    assert_contains(&again, &["id: has already been taken"]);
    Postgres::drop_table(Post).unwrap();
}

/// As `docs/migrations.md` describes it.
#[test]
fn a_database_that_exists_already() {
    let Some(place) = Place::new("run_existing") else { return };
    table!(Post, run_existing, "posts", {}, { uuid_primary_key :id });
    let domain = [domain(&[Post.into()])];
    place.execute(
        "CREATE TABLE posts (id uuid PRIMARY KEY); INSERT INTO posts VALUES (gen_random_uuid())",
    );
    place.codegen().name("start").generate_empty(&domain).unwrap().write().unwrap();
    place.migrator().run().unwrap();
    let changes = place.codegen().name("existing_tables").generate(&domain).unwrap();
    changes.write().unwrap();
    place.fails(&["relation \"posts\" already exists"]);
    let version = place.migrator().status().unwrap()[1].version;
    place.execute(&format!(
        "INSERT INTO ash_schema_migrations (repo, version, name) \
         VALUES ('run_existing', {version}, 'existing_tables')"
    ));
    assert_eq!(place.migrator().run().unwrap().len(), 0);
    let states = place.migrator().status().unwrap();
    assert!(states.iter().all(|status| status.state == MigrationState::HasRun));
    assert_eq!(ash::count(Post, ()).unwrap(), 1);
}
