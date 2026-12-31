//! Generators for the sections of extensions: `gen schedule`, `cache`, `limit`, `lock` and `states`.

use crate::{assert_file, project, run, try_run};
use cargo_ash::Project;

const FILE: &str = "src/support/ticket.rs";

fn with_ticket() -> Project {
    let mut project = project();
    run(&mut project, "gen resource support::Ticket --default-actions read,update");
    project.files.apply().unwrap();
    project
}
/// The arguments are separated by `;`, because some contain spaces.
fn run_words(project: &mut Project, args: &str) -> cargo_ash::Result<()> {
    cargo_ash::cli::run_in(project, args.split(';'))
}
/// What the file is after some generators, without what was there before.
#[track_caller]
fn assert_ticket(project: &Project, import: &str, extension: &str, added: &str) {
    let expected = format!(
        "use crate::support::Support;\nuse ash::prelude::*;\n{import}\n\n\
         resource! {{\n    pub Ticket, domain: Support, extensions: [{extension}];\n\n    \
         resource {{\n        labels [en: \"Ticket\"]\n    }}\n\n    \
         actions {{\n        defaults [:read, update: []]\n{added}}}\n"
    );
    assert_file(project, FILE, &expected);
}
/// Running it again changes nothing.
#[track_caller]
fn assert_unchanged_by(project: &mut Project, args: &str) {
    project.files.apply().unwrap();
    run_words(project, args).unwrap();
    let changes = project.files.changes().unwrap();
    assert!(changes.is_empty(), "{changes:?}");
}
#[track_caller]
fn assert_fails(project: &mut Project, args: &str, expected: &str) {
    let before = project.read(FILE).unwrap();
    let error = run_words(project, args).unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
    assert_eq!(project.read(FILE).unwrap(), before);
}

#[test]
fn schedules() {
    let mut project = with_ticket();
    let schedule = "gen;schedule;support::Ticket;close_old;--cron;0 3 * * *;--timezone;Asia/Seoul";
    run_words(&mut project, schedule).unwrap();
    assert_ticket(
        &project,
        "use ash_jobs::Jobs;",
        "Jobs",
        "        action :close_old {\n            labels [en: \"Close old\"]\n            \
         run |_input, _context| {\n                // What happens at these times\n                \
         Ok(())\n            }\n        }\n    }\n\n    \
         jobs {\n        schedule :close_old, cron: \"0 3 * * *\", timezone: \"Asia/Seoul\"\n    }\n",
    );
    assert!(project.read("Cargo.toml").unwrap().contains("\nash-jobs = { path = \""));
    assert_unchanged_by(&mut project, schedule);

    let start = "gen;schedule;support::Ticket;";
    run_words(&mut project, &format!("{start}close_old;--cron;@weekly;--name;weekly")).unwrap();
    let text = project.read(FILE).unwrap();
    assert!(text.contains("\n        schedule :close_old, cron: \"@weekly\", name: :weekly\n"));
    assert_eq!(text.matches("action :close_old").count(), 1, "{text}");
    run_words(&mut project, &format!("{start}report;--cron;@daily;--labels;ko=보고,en=Report"))
        .unwrap();
    assert!(project.read(FILE).unwrap().contains("labels [ko: \"보고\", en: \"Report\"]"));

    for (args, expected) in [
        ("close_old;--cron;@hourly", "`close_old` has another `schedule` already."),
        ("close_old;--cron;@hourly;--labels;en=x", "`close_old` exists already"),
        ("update;--cron;@daily", "Use a trigger"),
        ("other;--cron;3am", "`3am` is no time."),
    ] {
        assert_fails(&mut project, &format!("{start}{args}"), expected);
    }
}

#[test]
fn caches() {
    let mut project = with_ticket();
    let cache = "gen;cache;support::Ticket;read;--ttl;60";
    run_words(&mut project, cache).unwrap();
    let added = "    }\n\n    cache {\n        action :read, ttl: 60\n    }\n";
    assert_ticket(&project, "use ash_cache::Cached;", "Cached", added);
    assert_unchanged_by(&mut project, cache);
    assert_fails(&mut project, "gen;cache;support::Ticket;read;--ttl;600", "another `action`");
    assert_fails(&mut project, "gen;cache;support::Ticket;update;--ttl;60", "Only reads can");
}

#[test]
fn limits_and_locks() {
    let mut project = with_ticket();
    let limit = "gen;limit;support::Ticket;update;--to;10;--per;60;--by;actor";
    run_words(&mut project, limit).unwrap();
    let lock = "gen;lock;support::Ticket;update;--by;id,tenant;--for;600;--wait;5";
    run_words(&mut project, lock).unwrap();
    let added = "    }\n\n    limits {\n        limit :update, to: 10, per: 60, by: :actor\n        \
                 lock :update, by: [:id, :tenant], for: 600, wait: 5\n    }\n";
    assert_ticket(&project, "use ash_limits::Limited;", "Limited", added);
    assert_unchanged_by(&mut project, limit);
    assert_unchanged_by(&mut project, lock);
    // An extension may add it
    project.notices.clear();
    run(&mut project, "gen limit support::Ticket sign_in --to 5 --per 300");
    assert!(project.notices[0].contains("has no action `sign_in`"), "{:?}", project.notices);
    assert_fails(&mut project, "gen;lock;support::Ticket;update", "another `lock` already");
}

#[test]
fn states() {
    let mut project = with_ticket();
    let transitions = "close:open->closed,update:open|closed->open";
    let states = format!("gen;states;support::Ticket;--field;status;--transition;{transitions}");
    run_words(&mut project, &states).unwrap();
    assert_ticket(
        &project,
        "use ash_data::States;",
        "States",
        "        update :close {\n            labels [en: \"Close\"]\n            accept []\n        \
         }\n    }\n\n    states {\n        field :status\n        initial :open\n        \
         transition :close, from: :open, to: :closed\n        \
         transition :update, from: [:open, :closed], to: :open\n    }\n",
    );
    assert_unchanged_by(&mut project, &states);
    run(&mut project, "gen states support::Ticket --transition drop:*->dropped --labels ko=취소");
    let text = project.read(FILE).unwrap();
    assert!(text.contains("\n        transition :drop, from: :*, to: :dropped\n"), "{text}");
    assert!(text.contains("labels [ko: \"취소\"]"), "{text}");
    for (args, expected) in [
        ("--transition;close", "Invalid transition format: close."),
        ("--transition;read:a->b", "Only an update or destroy"),
        ("--transition;a:x->y,b:y->x;--labels;en=A", "are for one new action"),
    ] {
        assert_fails(&mut project, &format!("gen;states;support::Ticket;{args}"), expected);
    }
}

#[test]
fn the_resource_has_to_exist() {
    let error = try_run(&mut project(), "gen cache support::Ticket read --ttl 60").unwrap_err();
    assert!(error.to_string().contains("There is no resource `support::Ticket`."), "{error}");
}
