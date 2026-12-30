//! Authorization, compared with the results of the original. See `tools/differential/README.md`.

mod authorizers;
mod build;
mod formulas;
mod normalize;
mod results;
mod run;
mod select;

use ash::config::LogLevel;
use build::{World, items};
use normalize::normalize;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    static LOGS: RefCell<Vec<Json>> = const { RefCell::new(vec![]) };
}
/// What was logged since the last call, in this thread.
fn take_logs() -> Json {
    LOGS.take().into()
}

/// The results of the requests of a case.
fn run(case: &Json) -> Vec<Json> {
    let world = World::new(case);
    if let Err(error) = world.build() {
        return vec![json!({ "invalid": error.to_string() })];
    }
    world.reset();
    let initial = world.dump();
    let run = |request: &Json| {
        let result = catch_unwind(AssertUnwindSafe(|| world.request(request, &initial)));
        result.unwrap_or_else(|panic| {
            let message = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()));
            json!({ "panic": message })
        })
    };
    items(&case["requests"]).iter().map(run).collect()
}

/// Whether the port does the same as the original.
fn is_same(theirs: &Json, own: &Json) -> bool {
    let (theirs_is_raised, mut own) = (theirs.get("raise").is_some(), normalize(own));
    let mut theirs = normalize(theirs);
    if theirs_is_raised {
        for error in [theirs.get_mut("error"), own.get_mut("error")].into_iter().flatten() {
            normalize::forget_places(error);
        }
    }
    theirs == own
}

/// The settings that cases change. They are global, so they are not the ones of the other tests
/// that run at the same time.
fn configure(settings: &Json) {
    super::configure();
    ash::config::update(|config| {
        config.show_policy_breakdowns = settings["show_policy_breakdowns?"] == true;
        config.no_filter_static_forbidden_reads =
            settings["no_filter_static_forbidden_reads?"] != false;
        let is_secure = std::env::var("ASH_DIFF_MANUAL").is_ok();
        config.ignore_undecided_manual_checks = !is_secure;
        config.trust_unsigned_keysets = !is_secure;
        config.show_hidden_dependencies = !is_secure;
        config.keyset_signing_secret = settings["secret"].as_str().map(|text| text.into());
        let level = |name: &str| match settings[name].as_str()? {
            "debug" => Some(LogLevel::Debug),
            "info" => Some(LogLevel::Info),
            "warning" => Some(LogLevel::Warn),
            _ => Some(LogLevel::Error),
        };
        config.log_policy_breakdowns = level("log_policy_breakdowns");
        config.log_successful_policy_breakdowns = level("log_successful_policy_breakdowns");
        let logs = settings["logs"] == true;
        config.log_level = if logs { LogLevel::Debug } else { LogLevel::Error };
        config.logger = std::sync::Arc::new(move |level, message| {
            let level = match level {
                LogLevel::Warn => "warning".to_owned(),
                level => format!("{level:?}").to_lowercase(),
            };
            let is_breakdown = message.contains("Policy Breakdown")
                || message.contains("No policy conditions applied");
            if logs && is_breakdown {
                LOGS.with_borrow_mut(|logs| logs.push(json!([level, message])));
            }
        });
    });
}
/// Calls `f` with every case and its index, for the ones with the same settings at the same time.
fn for_each_case(cases: &[Json], settings: &Json, f: impl Fn(usize, &Json) + Sync) {
    configure(settings);
    let next = AtomicUsize::new(0);
    let work = || loop {
        let index = next.fetch_add(1, Ordering::Relaxed);
        let Some(case) = cases.get(index) else { return };
        if case["config"] == *settings {
            f(index, case);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, usize::from) {
            // Unoptimized builds need more than the default for nested reads.
            let thread = std::thread::Builder::new().stack_size(64 << 20);
            thread.spawn_scoped(scope, work).unwrap();
        }
    });
}
fn all_settings(cases: &[Json]) -> Vec<Json> {
    let mut all: Vec<Json> = vec![];
    for case in cases {
        if !all.contains(&case["config"]) {
            all.push(case["config"].clone());
        }
    }
    all
}
fn lines(text: &str) -> Vec<Json> {
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

/// The cases with each combination of settings run in a process of their own.
const SETTINGS: &str = "ASH_DIFF_SETTINGS";

/// Runs the recorded cases, in a process of its own for each combination of settings.
fn replay(test: &str, recorded: &[&str], environment: &[(&str, &str)]) {
    let cases: Vec<Json> = recorded.iter().flat_map(|text| lines(text)).collect();
    let all = all_settings(&cases);
    let Ok(chosen) = std::env::var(SETTINGS) else {
        for (index, settings) in all.iter().enumerate() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &format!("policies::{test}"), "--nocapture"])
                .env(SETTINGS, index.to_string())
                .envs(environment.iter().copied())
                .stdout(std::process::Stdio::null())
                .status();
            assert!(status.unwrap().success(), "different with {settings}");
        }
        return;
    };
    let different = AtomicUsize::new(0);
    for_each_case(&cases, &all[chosen.parse::<usize>().unwrap()], |_, case| {
        let expected = items(&case["results"]);
        for ((request, expected), own) in
            items(&case["requests"]).iter().zip(expected).zip(run(case))
        {
            if !is_same(expected, &own) && different.fetch_add(1, Ordering::Relaxed) < 10 {
                let (expected, own) = (normalize(expected), normalize(&own));
                eprintln!(
                    "{}: {request}\n  original: {expected}\n  port:     {own}\n",
                    case["name"]
                );
            }
        }
    });
    assert_eq!(different.into_inner(), 0, "requests are different");
}

#[test]
fn matches_the_original() {
    let recorded = [include_str!("cases.jsonl"), include_str!("features.jsonl")];
    replay("matches_the_original", &recorded, &[]);
}
/// Policies with checks that look at records, with the results of the original for filters that say
/// the same. For most requests, it has the same results for the checks themselves.
#[test]
fn manual_checks_mean_what_filters_do() {
    let recorded = [include_str!("manual.jsonl")];
    replay("manual_checks_mean_what_filters_do", &recorded, &[("ASH_DIFF_MANUAL", "1")]);
}
