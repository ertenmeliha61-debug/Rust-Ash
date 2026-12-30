//! Migrations. Every test has a schema and a directory of its own.

mod changes;
mod definitions;
mod generated;
mod running;
mod tasks;

use crate::support;
use ash::domain::DomainDsl;
use ash::prelude::*;
use ash_postgres::migrations::{Codegen, Migrator, Rollback};
use postgres::Client;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

domain! { pub Shapes; resources { allow_unregistered? true } }

/// A database that is only a schema, with the name of the repo that the resources have.
pub struct Place {
    pub repo: &'static str,
    pub schema: String,
    pub directory: PathBuf,
}
impl Place {
    /// `None` when there is no database.
    pub fn new(repo: &'static str) -> Option<Place> {
        if !support::start() {
            return None;
        }
        static CLEANED: Once = Once::new();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        CLEANED.call_once(|| remove_old_schemas(now));
        let schema = format!("ash_migrations_{now}_{}_{repo}", std::process::id());
        support::client().batch_execute(&format!("CREATE SCHEMA {schema}")).unwrap();
        let settings = format!("-c search_path={schema},public");
        support::start_repo(repo, &settings, 8, Duration::from_secs(30));
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrations").join(repo);
        _ = std::fs::remove_dir_all(&directory);
        Some(Place { repo, schema, directory })
    }
    pub fn codegen(&self) -> Codegen {
        Codegen::new(&self.directory)
    }
    pub fn migrator(&self) -> Migrator {
        Migrator::new(&self.directory).repo(self.repo).production(false)
    }
    pub fn client(&self) -> Client {
        let mut client = support::client();
        client.batch_execute(&format!("SET search_path = {}, public", self.schema)).unwrap();
        client
    }
    pub fn execute(&self, sql: &str) {
        self.client().batch_execute(sql).unwrap();
    }
    /// The first column of all rows.
    pub fn texts(&self, query: &str) -> Vec<String> {
        self.client().query(query, &[]).unwrap().iter().map(|row| row.get(0)).collect()
    }
    /// Writes the migration to these resources, runs it, and makes sure that nothing is left to do.
    /// Returns the statements of both directions.
    #[track_caller]
    pub fn migrate(&self, codegen: Codegen, resources: &[Resource]) -> [String; 2] {
        let domain = [domain(resources)];
        let changes = codegen.generate(&domain).unwrap();
        if changes.is_empty() {
            return Default::default();
        }
        let texts: Vec<String> = changes.files().take(2).map(|(_, text)| text.to_owned()).collect();
        changes.write().unwrap();
        let ran = self.migrator().run().unwrap_or_else(|error| panic!("{error}\n{}", texts[0]));
        assert_eq!(ran.len(), 1);
        let again = self.codegen().generate(&domain).unwrap();
        assert!(again.is_empty(), "{:?}", again.files().collect::<Vec<_>>());
        texts.try_into().unwrap()
    }
    /// [`Place::migrate`] for a change that needs no decisions.
    #[track_caller]
    pub fn change_to(&self, resources: &[Resource]) -> [String; 2] {
        self.migrate(self.codegen().name("change"), resources)
    }
    /// Undoes the last migration and runs it again, and checks that both lead to what was there.
    #[track_caller]
    pub fn check_way_back(&self, before: &[String]) {
        let after = self.catalog();
        self.migrator().rollback(Rollback::Steps(1)).unwrap_or_else(|error| panic!("{error}"));
        assert_same(&self.catalog(), before, "after the way back");
        self.migrator().run().unwrap_or_else(|error| panic!("{error}"));
        assert_same(&self.catalog(), &after, "after the second way there");
    }
    pub fn catalog(&self) -> Vec<String> {
        self.catalog_of(&[&self.schema])
    }
    /// What the schemas contain, apart from the order of columns, without their names.
    pub fn catalog_of(&self, schemas: &[&str]) -> Vec<String> {
        let mut client = support::client();
        let mut lines = vec![];
        for query in [COLUMNS, INDEXES, CONSTRAINTS] {
            for row in client.query(query, &[&schemas]).unwrap() {
                let line: String = row.get(0);
                lines.push(line.replace(&self.schema, "{schema}"));
            }
        }
        lines.retain(|line| !line.contains("ash_schema_migrations"));
        lines.sort();
        lines
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let drop = format!("DROP SCHEMA {} CASCADE", self.schema);
            support::client().batch_execute(&drop).unwrap();
        }
    }
}
fn remove_old_schemas(now: u64) {
    let mut client = support::client();
    let query = "SELECT nspname::text FROM pg_namespace WHERE nspname LIKE 'ash\\_migrations\\_%'";
    for row in client.query(query, &[]).unwrap() {
        let name: String = row.get(0);
        let created = name.split('_').nth(2).and_then(|created| created.parse::<u64>().ok());
        if created.is_some_and(|created| created + 3600 < now) {
            _ = client.batch_execute(&format!("DROP SCHEMA IF EXISTS {name} CASCADE"));
        }
    }
}

const COLUMNS: &str = "
    SELECT format('column %s.%I.%I: %s, collation %s, not null: %s, identity: %L, default: %s',
        n.nspname, c.relname, a.attname, format_type(a.atttypid, a.atttypmod), o.collname,
        a.attnotnull, a.attidentity, pg_get_expr(d.adbin, d.adrelid))
    FROM pg_attribute a
    JOIN pg_class c ON c.oid = a.attrelid
    JOIN pg_namespace n ON n.oid = c.relnamespace
    LEFT JOIN pg_collation o ON o.oid = a.attcollation
    LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
    WHERE c.relkind = 'r' AND a.attnum > 0 AND NOT a.attisdropped AND n.nspname = ANY($1)";
const INDEXES: &str = "
    SELECT format('index %s, primary: %s, valid: %s',
        pg_get_indexdef(i.indexrelid), i.indisprimary, i.indisvalid)
    FROM pg_index i
    JOIN pg_class c ON c.oid = i.indrelid
    JOIN pg_namespace n ON n.oid = c.relnamespace
    WHERE n.nspname = ANY($1)";
/// PostgreSQL 18 also has the ones of `NOT NULL` here, whose names stay when something is renamed.
const CONSTRAINTS: &str = "
    SELECT format('constraint %s.%I.%I: %s, valid: %s', n.nspname, c.relname, k.conname,
        pg_get_constraintdef(k.oid), k.convalidated)
    FROM pg_constraint k
    JOIN pg_class c ON c.oid = k.conrelid
    JOIN pg_namespace n ON n.oid = c.relnamespace
    WHERE k.contype <> 'n' AND n.nspname = ANY($1)";

#[track_caller]
pub fn assert_same(one: &[String], other: &[String], when: &str) {
    let without = |lines: &[String], others: &[String]| -> Vec<String> {
        lines.iter().filter(|line| !others.contains(line)).cloned().collect()
    };
    let (only_one, only_other) = (without(one, other), without(other, one));
    assert!(
        only_one.is_empty() && only_other.is_empty(),
        "{when}:\n{only_one:#?}\n{only_other:#?}"
    );
}

/// A domain with exactly these resources.
pub fn domain(resources: &[Resource]) -> Domain {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("migrations::Domain{}", COUNT.fetch_add(1, Ordering::Relaxed));
    resources.iter().fold(DomainDsl::new(name.as_str()), |dsl, r| dsl.add(*r)).build().unwrap()
}
#[track_caller]
pub fn assert_contains(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "expected {part:?} in:\n{text}");
    }
}
