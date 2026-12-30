//! Helpers shared by tests.

use ash::data_layer::{self, TransactionReason};
use ash::prelude::*;
use ash_postgres::{CreateTable, Manager, Repo};
use postgres::{Client, Config, NoTls};
use std::io::Write;
use std::sync::{Once, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The connection that tests use on their own.
static CONFIG: OnceLock<Option<Config>> = OnceLock::new();

/// Starts the database of the tests. Every run has a schema of its own, which tables without a
/// `schema` end up in. Returns `false` when there is no database, in which case tests do nothing.
pub fn start() -> bool {
    let config = CONFIG.get_or_init(|| {
        let url = std::env::var("ASH_POSTGRES_URL").ok()?;
        let mut config: Config = url.parse().expect("ASH_POSTGRES_URL is a valid URL");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let schema = format!("ash_test_{now}_{}", std::process::id());
        let mut client = config.connect(NoTls).expect("the database accepts connections");
        // Two runs must not create the extension at the same time.
        client.batch_execute("SELECT pg_advisory_lock(42)").unwrap();
        client.batch_execute("CREATE EXTENSION IF NOT EXISTS citext SCHEMA public").unwrap();
        client.batch_execute("SELECT pg_advisory_unlock(42)").unwrap();
        remove_old_schemas(&mut client, now);
        client.batch_execute(&format!("CREATE SCHEMA {schema}")).unwrap();
        // Tests do not have to survive a crash of the server, and write a lot.
        let settings = format!("-c search_path={schema},public -c synchronous_commit=off");
        config.options(&settings);
        let pool = r2d2::Pool::builder()
            .max_size(16)
            .min_idle(Some(0))
            .build(Manager::new(config.clone(), NoTls))
            .unwrap();
        Repo::new(pool).start();
        Some(config)
    });
    if config.is_none() {
        static SKIPPED: Once = Once::new();
        // The macros for printing are silent in tests that pass.
        SKIPPED.call_once(|| {
            let _ = writeln!(std::io::stderr(), "skipped, because ASH_POSTGRES_URL is not set");
        });
    }
    config.is_some()
}
/// Tests can not remove their schema at the end, so later runs do.
fn remove_old_schemas(client: &mut Client, now: u64) {
    let query = "SELECT nspname FROM pg_namespace WHERE nspname LIKE 'ash\\_test\\_%'";
    for row in client.query(query, &[]).unwrap() {
        let name: String = row.get(0);
        let created = name.split('_').nth(2).and_then(|created| created.parse::<u64>().ok());
        if created.is_some_and(|created| created + 3600 < now) {
            let _ = client.batch_execute(&format!("DROP SCHEMA IF EXISTS {name} CASCADE"));
        }
    }
}
/// Ends a test when there is no database.
#[macro_export]
macro_rules! needs_database {
    () => {
        if !$crate::support::start() {
            return;
        }
    };
}

/// How to reach the database of the tests.
pub fn client_config() -> Config {
    CONFIG.get().and_then(Option::as_ref).expect("the database was started").clone()
}
/// A connection next to the pool, which nobody else uses.
pub fn client() -> Client {
    client_config().connect(NoTls).unwrap()
}
/// Starts another pool for the resources that have this `repo`. It has settings of its own for the
/// server, such as `-c statement_timeout=300`, and for the pool.
pub fn start_repo(name: &str, settings: &str, size: u32, timeout: Duration) {
    another_repo(settings, size, timeout).start_as(name);
}
pub fn another_repo(settings: &str, size: u32, timeout: Duration) -> Repo {
    let mut config = client_config();
    let options = config.get_options().unwrap_or_default().to_owned();
    config.options(&format!("{options} {settings}"));
    let pool = r2d2::Pool::builder()
        .max_size(size)
        .min_idle(Some(0))
        .connection_timeout(timeout)
        .build(Manager::new(config, NoTls));
    Repo::new(pool.unwrap())
}
/// Creates the table of a resource. Texts are ordered by their code points, like in Ash, and
/// `lower` knows Unicode, which the collation `C` does not. The other one needs PostgreSQL 17.
pub fn create_table(resource: impl Into<Resource>) {
    let collation = if server_version() < 17 { "C" } else { "pg_c_utf8" };
    CreateTable::new(resource).collation(collation).run().unwrap();
}
/// Such as 18.
pub fn server_version() -> i32 {
    static VERSION: OnceLock<i32> = OnceLock::new();
    *VERSION.get_or_init(|| {
        let query = "SELECT current_setting('server_version_num')::int / 10000";
        client().query_one(query, &[]).unwrap().get(0)
    })
}
pub fn transact<T>(resource: impl Into<Resource>, f: impl FnMut() -> Result<T>) -> Result<T> {
    data_layer::transaction(&[resource.into()], None, &TransactionReason::custom(), f)
}
/// The values of a field of all records, sorted.
pub fn values(resource: impl Into<Resource>, field: &str) -> Vec<Value> {
    let query = Query::new(resource.into());
    let records = ash::read(query, opts! { authorize: false }).unwrap().into_records();
    let mut values: Vec<Value> = records.iter().map(|record| record.value(field)).collect();
    values.sort();
    values
}
/// Fails unless the action failed with an error that contains the text.
#[track_caller]
pub fn assert_error<T: std::fmt::Debug>(result: Result<T>, text: &str) -> AshError {
    let error = result.expect_err("the action must fail");
    let message = error.to_string();
    assert!(message.contains(text), "expected {text:?} in: {message}");
    error
}

/// The statements that ran on the connections of a pool, with their plans and how many rows each step
/// has read, as `EXPLAIN (ANALYZE)` shows them.
#[derive(Clone, Default)]
pub struct Watched(std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>);
impl Watched {
    /// Starts a pool with this name whose statements are recorded.
    pub fn start(name: &str) -> Self {
        let watched = Watched::default();
        let mut config = client_config();
        let options = config.get_options().unwrap_or_default().to_owned();
        config.options(&format!(
            "{options} -c session_preload_libraries=auto_explain -c auto_explain.log_level=notice \
             -c auto_explain.log_min_duration=0 -c auto_explain.log_analyze=on \
             -c auto_explain.log_format=json"
        ));
        let statements = watched.0.clone();
        config.notice_callback(move |notice| {
            let plan = notice.message().split_once("plan:").map(|(_, plan)| plan);
            let plan = plan.and_then(|plan| serde_json::from_str(plan).ok());
            statements.lock().unwrap().extend(plan);
        });
        let pool = r2d2::Pool::builder().max_size(4).min_idle(Some(0));
        Repo::new(pool.build(Manager::new(config, NoTls)).unwrap()).start_as(name);
        watched
    }
    /// The statements since the last time.
    pub fn take(&self) -> Vec<serde_json::Value> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}
/// How many rows a statement has read from a table, including the ones that did not match.
pub fn rows_read(statement: &serde_json::Value, table: &str) -> u64 {
    fn read(node: &serde_json::Value, table: &str) -> f64 {
        let number = |name: &str| node[name].as_f64().unwrap_or_default();
        let own = match node["Relation Name"] == table {
            true => {
                let read = number("Actual Rows") + number("Rows Removed by Filter");
                read * number("Actual Loops")
            }
            false => 0.0,
        };
        let children = node["Plans"].as_array().into_iter().flatten();
        own + children.map(|child| read(child, table)).sum::<f64>()
    }
    read(&statement["Plan"], table).round() as u64
}
