//! Many workers at the same time, without any order. What must be left of their work is what
//! `tools/differential/concurrency/free.exs` shows for the original, or more: without transactions, the
//! original loses updates.

use super::encode;
use super::resources::{Account, Plain, Vault};
use super::schedules::{clear, silence_panics};
use super::worker::alone;
use ash::bulk::BulkStatus;
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::{BulkStrategy, UpsertFields};
use ash::value::RecordState;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Barrier;
use std::thread;

const RECORDS: i64 = 4;
const MODES: [&str; 8] =
    ["bump", "slow_bump", "versioned", "upsert", "bulk_atomic", "bulk_stream", "transfer", "crash"];

/// Numbers that look random.
struct Random(u64);
impl Random {
    fn below(&mut self, limit: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as i64
    }
}

fn record(resource: Resource, id: i64) -> Record {
    let mut record = Record::new(resource).with("id", id).with("name", format!("r{id}"));
    record.state = RecordState::Loaded;
    record.with("n", 0).with("version", 1).with("ref", Value::Nil)
}
fn number(record: &Record, field: &str) -> i64 {
    record.value(field).as_int().unwrap_or(0) as i64
}

fn bump(resource: Resource, id: i64, by: i64, action: &str) -> ash::Result<Record> {
    ash::update_input(&record(resource, id), map! { by: by }, opts! { action: action })
}
fn transfer(resource: Resource, random: &mut Random, crashes: bool) -> ash::Result<()> {
    let from = random.below(RECORDS) + 1;
    let to = (from + random.below(RECORDS - 1)) % RECORDS + 1;
    let crash = crashes && random.below(3) == 0;
    let run = || {
        ash::transact(&[resource], || {
            bump(resource, from, -1, "slow_bump")?;
            if crash {
                panic!("boom");
            }
            bump(resource, to, 1, "slow_bump").map(|_| ())
        })
    };
    catch_unwind(AssertUnwindSafe(run)).unwrap_or(Ok(()))
}
fn bulk(resource: Resource, strategy: &[BulkStrategy]) -> ash::Result<()> {
    let opts = Opts::new().strategy(strategy).transaction(BulkTransaction::All);
    let result = ash::bulk_update(
        Query::new(resource),
        "slow_bump",
        map! { by: 1 },
        opts.return_errors(true),
    );
    match result.errors.into_iter().flatten().next() {
        Some(error) => Err(error),
        None => {
            assert_eq!(result.status, BulkStatus::Success);
            Ok(())
        }
    }
}

/// Does something once, and what a program does about a deadlock.
fn operation(mode: &str, resource: Resource, random: &mut Random, unique: i64) -> Vec<String> {
    let mut seen = vec![];
    loop {
        let result = match mode {
            "bump" | "slow_bump" => bump(resource, 1, 1, mode).map(|_| ()),
            // Reads and tries again until nobody else was faster
            "versioned" => ash::get(resource, 1, ()).and_then(|record| {
                let input = map! { n: number(&record, "n") + 1 };
                ash::update_input(&record, input, opts! { action: "slow_versioned" }).map(|_| ())
            }),
            "upsert" => {
                let opts = Opts::new().upsert(true).upsert_identity("by_name");
                let opts = opts.upsert_fields(UpsertFields::Fields(vec!["n".into()]));
                let input = map! { id: unique, name: "one", n: 1 };
                ash::create_input(resource, input, opts).map(|_| ())
            }
            "bulk_atomic" => bulk(resource, &[BulkStrategy::Atomic, BulkStrategy::Stream]),
            "bulk_stream" => bulk(resource, &[BulkStrategy::Stream]),
            "transfer" => transfer(resource, random, false),
            _ => transfer(resource, random, true),
        };
        let text = result.map_or_else(|error| encode::error(&error), |()| "ok".into());
        let again = if text.starts_with("unknown | deadlock") {
            "deadlock"
        } else if text == "unknown | :nomore" {
            "nomore"
        } else if text.starts_with("invalid | StaleRecord") {
            "stale"
        } else {
            seen.push(text);
            return seen;
        };
        seen.push(again.into());
    }
}

struct Outcome {
    records: Vec<Record>,
    sum: i64,
    /// How often there were which results.
    results: BTreeMap<String, usize>,
}
fn run(mode: &str, resource: Resource, workers: i64, times: i64) -> Outcome {
    clear();
    for id in 1..=RECORDS {
        let fields = map! { id: id, name: format!("r{id}"), n: 0, version: 1 };
        ash::seed::seed(resource, fields, ()).unwrap();
    }
    let barrier = Barrier::new(workers as usize);
    let work = |worker: i64| {
        let mut random = Random(0x9E37_79B9 * (worker as u64 + 1));
        barrier.wait();
        let unique = |n| worker * 1_000_000 + n + 100;
        (0..times)
            .flat_map(|n| operation(mode, resource, &mut random, unique(n)))
            .collect::<Vec<_>>()
    };
    let work = &work;
    let results: Vec<Vec<String>> = thread::scope(|scope| {
        let threads: Vec<_> =
            (0..workers).map(|worker| scope.spawn(move || work(worker))).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    let mut counted = BTreeMap::new();
    for result in results.into_iter().flatten() {
        *counted.entry(result).or_insert(0) += 1;
    }
    let records = ash::read(Query::new(resource).sort("id"), ()).unwrap().into_records();
    Outcome {
        sum: records.iter().map(|record| number(record, "n")).sum(),
        records,
        results: counted,
    }
}

fn check(workers: i64, times: i64) {
    let total = workers * times;
    for (resource, mode) in [Account::resource(), Plain::resource(), Vault::resource()]
        .into_iter()
        .flat_map(|r| MODES.map(|m| (r, m)))
    {
        let name = encode::name(resource);
        let Outcome { records, sum, results } = run(mode, resource, workers, times);
        let what = format!("{mode} {name}: {} records, sum {sum} {results:?}", records.len());
        println!("{what}");
        let transactional = name != "Plain";
        if mode == "bump" && !transactional {
            // It has to be atomic, which this data layer only is in a transaction group
            assert!(
                results.keys().all(|text| text.contains("must be performed atomically")),
                "{what}"
            );
            continue;
        }
        let allowed = ["ok", "deadlock", "nomore", "stale"];
        if mode != "upsert" || transactional {
            assert!(results.keys().all(|text| allowed.contains(&text.as_str())), "{what}");
            assert_eq!(results["ok"] as i64, total, "{what}");
        }
        assert!(mode == "versioned" || !results.contains_key("stale"), "{what}");
        match mode {
            "bump" | "slow_bump" | "versioned" => assert_eq!(sum, total, "{what}"),
            "upsert" if transactional => {
                assert_eq!((records.len(), sum), (RECORDS as usize + 1, 1), "{what}")
            }
            "bulk_atomic" | "bulk_stream" => {
                assert!(records.iter().all(|record| number(record, "n") == total), "{what}")
            }
            "transfer" => assert_eq!(sum, 0, "{what}"),
            "crash" if transactional => assert_eq!(sum, 0, "{what}"),
            _ => {}
        }
    }
}

#[test]
fn nothing_is_lost_between_many_workers() {
    crate::configure();
    silence_panics();
    let _alone = alone();
    check(8, 25);
}
/// For minutes: `STRESS=<rounds> cargo test ... -- --ignored under_load`
#[test]
#[ignore = "takes long"]
fn nothing_is_lost_under_load() {
    crate::configure();
    silence_panics();
    let _alone = alone();
    let rounds: usize = std::env::var("STRESS").map_or(10, |rounds| rounds.parse().unwrap());
    for round in 0..rounds {
        let (workers, times) = [(2, 800), (8, 200), (32, 60), (100, 20)][round % 4];
        println!("-- {workers} workers, {times} times");
        check(workers, times);
    }
}
