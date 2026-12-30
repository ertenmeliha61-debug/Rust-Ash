//! Creating, updating and destroying: the scenarios of `tools/differential/writes`.

mod decode;
mod domain;
mod encode;
mod run;
mod support;

use ash::data_layer::mnesia::Mnesia;
use ash::domain::DomainModule;
use serde_json::Value as Json;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Prepares the stores. The scenarios share them and their log, so only one can run at a time.
fn start() -> MutexGuard<'static, ()> {
    static RUNNING: Mutex<()> = Mutex::new(());
    let guard = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    super::configure();
    Mnesia::start(Some(domain::mnesia::Domain::domain()), &[]).expect("the store starts");
    guard
}
fn lines(path: &str) -> impl Iterator<Item = Json> {
    let file = std::fs::File::open(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    BufReader::new(file)
        .lines()
        .map(|line| serde_json::from_str(&line.expect("the file can be read")).expect("valid JSON"))
}

/// Runs the scenarios of a file that also has the results of the original.
fn replay(name: &str) {
    let _running = start();
    let path =
        format!("{}/tests/differential/writes/data/{name}.jsonl", env!("CARGO_MANIFEST_DIR"));
    for scenario in lines(&path) {
        let results = run::scenario(&scenario)["results"].take();
        let expected = scenario["results"].as_array().expect("results");
        for (index, expected) in expected.iter().enumerate() {
            assert_eq!(&results[index], expected, "{}: {}", scenario["id"], scenario["ops"][index]);
        }
    }
}
macro_rules! replays {
    ($($name:ident),*) => {
        $(#[test]
        fn $name() {
            replay(stringify!($name));
        })*
    };
}
replays!(
    single,
    bulk_creates,
    bulk_updates,
    bulk_destroys,
    many_updates,
    managed,
    generic,
    streams,
    cascades,
    transactions,
    flows,
    tenants
);

/// Runs the scenarios in the file `$SCENARIOS`, and writes the results to `$RESULTS`.
#[test]
#[ignore = "needs a file with scenarios"]
fn run_scenarios() {
    let _running = start();
    std::panic::set_hook(Box::new(|_| {}));
    let path = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("${name} is not set"));
    let file = std::fs::File::create(path("RESULTS")).expect("the file can be written");
    let mut results = BufWriter::new(file);
    for scenario in lines(&path("SCENARIOS")) {
        writeln!(results, "{}", run::scenario(&scenario)).expect("the file can be written");
    }
}
