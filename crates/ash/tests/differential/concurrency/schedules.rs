//! Replays scenarios whose workers take their steps in a given order, and compares what happens after
//! each step, and which workers are blocked then.
//!
//! Whether a worker is blocked can only be seen by waiting for it. The replay goes on as soon as
//! everything looks like in the original, so only a difference takes time.

use super::encode;
use super::resources::{ETS, MNESIA, resource, resources};
use super::worker::{Json, Shared, State, alone, start};
use ash::data_layer::mnesia::Mnesia;
use ash::prelude::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

/// How long something that should happen may take, in milliseconds.
fn patience() -> Duration {
    let millis = std::env::var("PATIENCE").map_or(10_000, |millis| millis.parse().unwrap());
    Duration::from_millis(millis)
}

pub fn clear() {
    for resource in ETS {
        let stopped = Ets::stop_tenant(resource(), None, Some(2_000));
        stopped.expect("nobody holds locks after a scenario");
    }
    for resource in MNESIA {
        Mnesia::delete_table(resource()).expect("nobody uses the table");
        Mnesia::create_table(resource()).expect("the table can be created");
    }
}
pub fn seed(scenario: &Json) -> Vec<Record> {
    let seeded = |fields: &Json| {
        let names = ["id", "name", "n", "version", "ref"];
        let values = fields.as_array().unwrap()[1..].iter().map(|value| match value {
            Json::Null => Value::Nil,
            Json::String(text) => text.as_str().into(),
            number => number.as_i64().unwrap().into(),
        });
        let input: Map = names.iter().map(|name| Value::atom(*name)).zip(values).collect();
        ash::seed::seed(resource(fields[0].as_str().unwrap()), input, ()).expect("the seed works")
    };
    scenario["seed"].as_array().into_iter().flatten().map(seeded).collect()
}
pub fn tables() -> Json {
    let mut tables = BTreeMap::new();
    for resource in resources() {
        let records = ash::read(Query::new(resource).sort("id"), ()).expect("the read works");
        let records = records.into_records();
        if !records.is_empty() {
            tables.insert(encode::name(resource), encode::records(&records));
        }
    }
    json!(tables)
}

fn letter(state: &State) -> char {
    match state {
        State::Ready => 'r',
        State::Running => 'b',
        State::Done => 'd',
        State::Dead => 'x',
    }
}
/// The states and the log as the original has them. Workers do not depend on each other within a step.
/// Notifications are sent grouped by resource, but the original has no particular order for those.
fn progress(shared: &Shared) -> (String, Vec<Json>) {
    let progress = shared.state.lock();
    let states = progress.workers.iter().map(letter).collect();
    let mut log = progress.log.clone();
    // Without an order, helpers are not in step with what they help.
    let is_helper = |entry: &Json| entry[1].as_str().is_some_and(|what| what.ends_with('\''));
    log.sort_by_key(|entry| (entry[0].as_u64(), shared.free && is_helper(entry)));
    for sent in log.chunk_by_mut(|a, b| (&a[0], &a[1]) == (&b[0], &b[1])) {
        if sent[0][1].as_str().is_some_and(|what| what.starts_with("notified")) {
            sent.sort_by_key(|entry| entry[2][0].as_str().map(str::to_owned));
        }
    }
    (states, log)
}

/// Waits until the workers are where one of the outcomes says. Returns the ones that are possible.
fn settle<'a>(
    shared: &Shared,
    outcomes: &[&'a Json],
    step: usize,
    grace: Duration,
) -> std::result::Result<Vec<&'a Json>, String> {
    let matching = || -> Vec<&'a Json> {
        let (states, log) = progress(shared);
        let is_same = |outcome: &&&Json| {
            let step = &outcome["steps"][step];
            step[1] == states && step[2].as_array().is_some_and(|expected| *expected == log)
        };
        outcomes.iter().filter(is_same).copied().collect()
    };
    let started = Instant::now();
    loop {
        let found = matching();
        if !found.is_empty() {
            let has_blocked =
                found.iter().any(|o| o["steps"][step][1].as_str().unwrap().contains('b'));
            // Whoever should be blocked could go on
            if has_blocked {
                std::thread::sleep(grace);
            }
            if !has_blocked || !matching().is_empty() {
                shared.state.lock().log.clear();
                return Ok(found);
            }
        }
        let (states, log) = progress(shared);
        let patience = if shared.free { patience() * 30 } else { patience() };
        if started.elapsed() > patience || !states.contains('b') && matching().is_empty() {
            let mut text = String::new();
            for outcome in outcomes {
                text.push_str(&format!("original: {}\n", outcome["steps"][step]));
            }
            text.push_str(&format!(
                "port:     {}\n",
                json!([outcomes[0]["steps"][step][0], states, log])
            ));
            return Err(text);
        }
        let mut progress = shared.state.lock();
        shared.changed.wait_for(&mut progress, Duration::from_millis(1));
    }
}

/// Runs a scenario. Describes the first difference.
///
/// When a worker should be blocked but did not get that far yet, the next step can come too early. Then
/// there is no difference when the replay is slower.
pub fn run(scenario: &Json, outcomes: &[Json]) -> std::result::Result<(), String> {
    let replay = |micros| replay_once(scenario, outcomes, Duration::from_micros(micros));
    replay(500).or_else(|_| replay(20_000)).or_else(|_| replay(200_000))
}
fn replay_once(
    scenario: &Json,
    outcomes: &[Json],
    grace: Duration,
) -> std::result::Result<(), String> {
    clear();
    let seeded = seed(scenario);
    let (shared, threads) = start(scenario, &seeded);
    let result = replay(&shared, outcomes.iter().collect(), grace);
    let mut progress = shared.state.lock();
    progress.given_up = true;
    shared.changed.notify_all();
    drop(progress);
    let possible = match result {
        Ok(possible) => possible,
        Err(difference) => {
            let started = Instant::now();
            while threads.iter().any(|thread| !thread.is_finished()) {
                assert!(
                    started.elapsed() < patience() * 2,
                    "a worker is blocked for ever:\n{difference}"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            return Err(difference);
        }
    };
    threads.into_iter().for_each(|thread| thread.join().unwrap());
    let tables = tables();
    if possible.iter().any(|outcome| outcome["tables"] == tables) {
        return Ok(());
    }
    Err(format!("original: {}\nport:     {tables}\n", possible[0]["tables"]))
}
fn replay<'a>(
    shared: &Arc<Shared>,
    outcomes: Vec<&'a Json>,
    grace: Duration,
) -> std::result::Result<Vec<&'a Json>, String> {
    let mut possible = settle(shared, &outcomes, 0, grace)?;
    for step in 1.. {
        let Some(index) = possible[0]["steps"][step][0].as_u64() else { break };
        shared.state.lock().workers[index as usize] = State::Running;
        shared.changed.notify_all();
        possible.retain(|outcome| outcome["steps"][step][0] == index);
        possible = settle(shared, &possible, step, grace)
            .map_err(|difference| format!("step {step} of worker {index}\n{difference}"))?;
    }
    Ok(possible)
}

/// Panics are part of the scenarios.
pub fn silence_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let text = info.payload().downcast_ref::<&str>().copied();
            let is_expected =
                text == Some("boom") || text.is_none() && !info.payload().is::<String>();
            if !is_expected {
                default(info);
            }
        }));
    });
}
pub fn lines(path: &str) -> impl Iterator<Item = Json> {
    let file = std::fs::File::open(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    BufReader::new(file).lines().map(|line| serde_json::from_str(&line.unwrap()).unwrap())
}

/// The scenarios that `select.py` chose, each with what the original does.
#[test]
fn schedules_do_the_same() {
    crate::configure();
    silence_panics();
    let _alone = alone();
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/differential/concurrency");
    let (mut count, mut differences) = (0, vec![]);
    for case in lines(&format!("{directory}/schedules.jsonl")) {
        count += 1;
        if let Err(difference) = run(&case["scenario"], case["outcomes"].as_array().unwrap()) {
            differences.push(format!("== {}\n{difference}", case["scenario"]["id"]));
        }
    }
    let shown = differences.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
    assert!(differences.is_empty(), "{} of {count} scenarios differ:\n{shown}", differences.len());
}

/// Runs scenarios without their order, so that everything happens at the same time. All workers have to
/// come to an end, and nobody may hold a lock then.
#[test]
#[ignore = "needs files with other scenarios"]
fn no_worker_waits_for_ever() {
    crate::configure();
    silence_panics();
    let _alone = alone();
    let path = std::env::var("SCENARIOS").expect("set SCENARIOS");
    let rounds: usize = std::env::var("STRESS").map_or(1, |rounds| rounds.parse().unwrap());
    for _ in 0..rounds {
        for mut scenario in lines(&path) {
            scenario["free"] = true.into();
            clear();
            let seeded = seed(&scenario);
            let (_, threads) = start(&scenario, &seeded);
            let started = Instant::now();
            while threads.iter().any(|thread| !thread.is_finished()) {
                assert!(started.elapsed() < patience() * 3, "{} does not end", scenario["id"]);
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }
    clear();
}

/// Compares files that are not part of the repository: `SCENARIOS` with their `RESULTS`.
#[test]
#[ignore = "needs files with other scenarios"]
fn compare_schedules() {
    crate::configure();
    silence_panics();
    let _alone = alone();
    let path = |name| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let show: usize = std::env::var("DIFFERENCES").map_or(5, |n| n.parse().unwrap());
    let (mut count, mut differences, mut races) = (0, 0, 0);
    for (scenario, result) in lines(&path("SCENARIOS")).zip(lines(&path("RESULTS"))) {
        assert_eq!(scenario["id"], result["id"]);
        count += 1;
        if result["skip"] == true {
            continue;
        }
        if let Err(difference) = run(&scenario, result["outcomes"].as_array().unwrap()) {
            // Not all possible outcomes were seen
            if result["races"] == true {
                races += 1;
                continue;
            }
            differences += 1;
            if differences <= show {
                println!("== {}\n{difference}", scenario["id"]);
            }
        }
    }
    println!("{races} of {count} scenarios had another outcome of a race");
    assert_eq!(differences, 0, "{differences} of {count} scenarios differ");
}
