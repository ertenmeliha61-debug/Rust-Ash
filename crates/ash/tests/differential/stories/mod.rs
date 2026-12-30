//! Stories about sets of resources: random operations, what they return, and what they change in the
//! tables. See `tools/differential/README.md`.

mod run;
mod support;
mod worlds;

use crate::reading::codec::{items, text};
use regex::Regex;
use serde_json::{Value as Json, json};
use std::collections::HashSet;
use std::sync::LazyLock;

/// Texts without what can not be equal, or is written in the syntax of the language.
fn normalize(text: &str) -> String {
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        let rule = |regex, text| (Regex::new(regex).unwrap(), text);
        vec![
            // The current time
            rule(r"~U\[20(2[6-9]|[3-7]\d)-[^\]]*\]", "~U[now]"),
            // Times do not know their precision
            rule(r"(\d\d:\d\d:\d\d)\.0+Z", "${1}Z"),
            rule(r"(?s)(declare it:).*", "$1"),
            // The original does not know the resource there
            rule(r"stale record of (nil|\w+)$", "stale record"),
            // Whether a policy without a decision is forbidden
            rule(r"Policy( .*)? \| (🔎|⛔):", "Policy$1:"),
        ]
    });
    RULES.iter().fold(text.to_owned(), |text, (rule, with)| rule.replace_all(&text, *with).into())
}
/// How two results are compared.
#[derive(Clone)]
struct Comparison {
    /// The names of everything that the request sorts by. The original loads them, and leaves them on
    /// the records whose order depended on them. Here they are on all records or on none.
    sorted_by: Vec<String>,
    /// Errors that the original raises are returned here, so they do not know what they went through.
    raised: bool,
}
impl Comparison {
    fn of(op: &Json, expected: &Json) -> Self {
        let mut sorted_by = vec![];
        names_sorted_by(op, &mut sorted_by);
        Comparison { sorted_by, raised: expected["raised"] == true }
    }
    /// Where a result differs from the one of the original.
    fn difference(&self, expected: &Json, actual: &Json, path: &str) -> Option<String> {
        match (expected, actual) {
            (Json::Object(left), Json::Object(right))
                if left.contains_key("error") == right.contains_key("error") =>
            {
                let keys = left.keys().chain(right.keys().filter(|key| !left.contains_key(*key)));
                let mut keys = keys.filter(|key| {
                    let left_over = path.ends_with(".f") && self.sorted_by.contains(key);
                    *key != "raised"
                        && !(self.raised && matches!(key.as_str(), "crumbs" | "path"))
                        && !(left_over && left.contains_key(*key) != right.contains_key(*key))
                });
                keys.find_map(|key| {
                    self.difference(&expected[key], &actual[key], &format!("{path}.{key}"))
                })
            }
            (Json::Array(left), Json::Array(right)) if left.len() == right.len() => {
                let mut pairs = left.iter().zip(right).enumerate();
                pairs.find_map(|(index, (l, r))| self.difference(l, r, &format!("{path}[{index}]")))
            }
            (Json::String(left), Json::String(right)) if normalize(left) == normalize(right) => {
                None
            }
            _ if expected == actual => None,
            // The day of the recording, and the one of the test
            (Json::String(recorded), Json::String(today))
                if path.ends_with(".today.date")
                    && recorded.as_str() > "2025"
                    && today > recorded =>
            {
                None
            }
            // Bulk creates and upserts of the original use the current time for them
            (Json::String(now), _)
                if now == "now"
                    && [".inserted_at.dt", ".updated_at.dt"].iter().any(|n| path.ends_with(n)) =>
            {
                None
            }
            _ => {
                let show = |json: &Json| match json {
                    Json::Null => "nothing".to_owned(),
                    json => json.to_string(),
                };
                let (expected, actual) = (show(expected), show(actual));
                Some(format!("{path}\n    original: {expected}\n    here:     {actual}"))
            }
        }
    }
}
fn names_sorted_by(json: &Json, names: &mut Vec<String>) {
    let is_sort = |json: &Json| {
        matches!(json.as_str(), Some("sort" | "sort_input" | "distinct" | "distinct_sort"))
    };
    let mut add = |sort: &Json| {
        let sort = sort.to_string();
        let words = sort.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.');
        names.extend(words.map(Into::into));
    };
    match json {
        Json::Array(items) => {
            if items.len() == 2 && is_sort(&items[0]) {
                add(&items[1]);
            }
            items.iter().for_each(|item| names_sorted_by(item, names));
        }
        Json::Object(object) => {
            object.get("sort").into_iter().for_each(add);
            object.values().for_each(|item| names_sorted_by(item, names));
        }
        _ => {}
    }
}
/// What differs because the original raises an error, where another one is found first here, or because
/// it can not write what it documents. See `docs/porting.md`.
fn is_known(op: &Json, expected: &Json, actual: &Json) -> bool {
    let error = match &expected["errors"][0]["errors"][0] {
        Json::Null => &expected["error"]["errors"][0],
        error => error,
    };
    let message = error["message"].as_str().unwrap_or_default();
    let failed = actual["error"].is_object() || actual["status"] == "error";
    match error["kind"].as_str() {
        // Here it is only an error when there is something to change
        Some("Ash.Error.Framework.NotTemporalSafe") => {
            expected["raised"] == true && (failed || actual["records"].is_null())
        }
        // Identities are checked at the start of the range
        Some("Ash.Error.Query.AsOfNotAnInstant") => {
            expected["raised"] == true && message.starts_with("Cannot read nil as of")
        }
        // The version that is given does not have to be in the range
        _ if [&op["opts"]["as_of"], &op["as_of"]].iter().any(|at| at["range"].is_array())
            && op["op"] == "update"
            && actual["error"]["errors"][0]["kind"] == "Ash.Error.Changes.StaleRecord" =>
        {
            true
        }
        // Several related records may need a tenant. Atomic updates know the one of the action here.
        Some("Ash.Error.Invalid.TenantRequired") => {
            op["a"] == "count_items" || actual["error"]["errors"][0]["kind"] == error["kind"]
        }
        // Which version was written first is up to the order of the table, and what the original wrote
        // before the error stays
        Some("Ash.Error.Changes.PeriodOutOfBounds") => true,
        _ => {
            let period = &expected["ok"]["f"]["period"]["range"];
            let period =
                if period.is_null() { &expected["ok"]["f"]["valid_at"]["range"] } else { period };
            period[1]["dt"].is_string() && period[0]["dt"].as_str() > period[1]["dt"].as_str()
        }
    }
}
/// Errors of managed relationships that end a transaction know which input they are about here.
fn forget_managed(expected: &Json, actual: &mut Json) {
    match (expected, actual) {
        (Json::Object(expected), actual @ Json::Object(_)) => {
            if let (Some(left), Some(right)) = (expected.get("crumbs"), actual["crumbs"].as_array())
                && let left = items(left)
                && let rest = right.get(left.len()..).unwrap_or_default()
                && right.starts_with(left)
                && rest.iter().any(|crumb| crumb.to_string().contains("Managed relationship"))
            {
                actual["crumbs"] = expected["crumbs"].clone();
                actual["path"] = expected["path"].clone();
                return;
            }
            expected.iter().for_each(|(key, value)| forget_managed(value, &mut actual[key]));
        }
        (Json::Array(expected), Json::Array(actual)) => {
            expected.iter().zip(actual).for_each(|(left, right)| forget_managed(left, right));
        }
        _ => {}
    }
}
/// Mnesia has no order.
fn sort_lists(json: &mut Json) {
    match json {
        Json::Array(items) => {
            items.iter_mut().for_each(sort_lists);
            if !items.iter().all(Json::is_array) {
                items.sort_by_cached_key(|item| match &item["f"]["id"] {
                    Json::Null => item["f"].to_string(),
                    id => id.to_string(),
                } + &item.to_string());
            }
        }
        Json::Object(object) => object.values_mut().for_each(sort_lists),
        _ => {}
    }
}
/// Brings the results of an operation into the same shape.
fn align(world: &str, op: &Json, expected: &mut Json, actual: &mut Json) {
    let is_sorted =
        || op["q"]["ops"].as_array().is_some_and(|ops| ops.iter().any(|op| op[0] == "sort"));
    if world.starts_with("Layers") && op["op"] == "read" && is_sorted() {
        for result in [&mut *expected, &mut *actual] {
            match result["ok"].as_array_mut() {
                Some(records) => records.iter_mut().for_each(sort_lists),
                None => sort_lists(result),
            }
        }
    } else if world.ends_with("Mnesia") || world.starts_with("Layers") {
        sort_lists(expected);
        sort_lists(actual);
    }
    forget_managed(expected, actual);
    // The result of a bulk action says what the original raises.
    if expected["raised"] == true
        && let Some(error) = actual["errors"].as_array().and_then(|errors| errors.first())
    {
        *actual = json!({ "error": error });
    }
    for result in [&mut *expected, &mut *actual] {
        let Some(object) = result.as_object_mut() else { continue };
        if object.get("records").is_some_and(|records| *records == json!([])) {
            object.insert("records".into(), Json::Null);
        }
        // The results of bulk updates are in the order of the records here.
        if op["op"] != "bulk_create"
            && let Some(Json::Array(records)) = object.get_mut("records")
        {
            records.sort_by_key(|record| record["f"].to_string());
        }
    }
    // The errors of a changeset are in the order in which they were found here, and only there once.
    if op["op"] == "build"
        && op["subject"] != "read"
        && let Some(errors) = expected["errors"].as_array_mut()
    {
        errors.reverse();
        errors.dedup();
    }
}
/// Whether the original failed because of a mistake in its code, instead of telling about a mistake in
/// the story.
fn crashed(result: &Json) -> bool {
    let is_crash = |error: &Json| {
        let text = error["message"].as_str().unwrap_or_default();
        !error["exception"].is_null()
            || error["kind"] == "Ash.Error.Unknown.UnknownError"
                && ["** (", "{:throw", "Type attribute has no exported function"]
                    .iter()
                    .any(|start| text.starts_with(start))
    };
    match result {
        Json::Object(object) => is_crash(result) || object.values().any(crashed),
        Json::Array(items) => items.iter().any(crashed),
        _ => false,
    }
}
/// What became of a story.
enum Outcome {
    Same,
    /// The first operation that differs, and how.
    Differs(usize, String),
    /// It differs on purpose.
    Known,
    /// The original crashed.
    Crashed(usize),
}
/// Runs a story, and compares its results with the ones of the original. What comes after a difference
/// or a crash of the original is not compared.
fn compare(story: &Json, results: &Json) -> Outcome {
    let mut actual = run::run(story);
    for (index, expected) in items(results).iter().enumerate() {
        let op = &story["ops"][index];
        let mut expected = expected.clone();
        align(text(&story["world"]), op, &mut expected, &mut actual[index]);
        if crashed(&expected) {
            return Outcome::Crashed(index);
        }
        if is_known(op, &expected, &actual[index]) {
            return Outcome::Known;
        }
        let comparison = Comparison::of(op, &expected);
        if let Some(difference) = comparison.difference(&expected, &actual[index], "") {
            return Outcome::Differs(index, difference);
        }
    }
    Outcome::Same
}

/// Replays the stories of a file, each a line with a story and the results of the original.
fn replay(stories: &str) {
    crate::configure();
    for line in stories.lines() {
        let recorded: Json = serde_json::from_str(line).expect("valid JSON");
        let story = &recorded["story"];
        match compare(story, &recorded["results"]) {
            Outcome::Same => {}
            Outcome::Differs(index, difference) => {
                panic!("{}.{index}: {}\n  at {difference}", story["id"], story["ops"][index])
            }
            Outcome::Known | Outcome::Crashed(_) => panic!("{} can not be compared", story["id"]),
        }
    }
}
/// The stories of a kind share their tables.
#[test]
fn temporal() {
    replay(include_str!("temporal.jsonl"));
}
#[test]
fn tenants() {
    replay(include_str!("tenants.jsonl"));
}
#[test]
fn loads() {
    replay(include_str!("loads.jsonl"));
}
#[test]
fn layers() {
    replay(include_str!("layers.jsonl"));
}

fn file(variable: &str) -> String {
    let path = std::env::var(variable).unwrap_or_else(|_| panic!("{variable} is not set"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}
/// Runs the stories of the file `STORIES`, and writes their results to the file `ACTUAL`.
#[test]
#[ignore = "needs files made by `tools/differential/stories`"]
fn write_results() {
    crate::configure();
    let results = file("STORIES")
        .lines()
        .map(|line| {
            let story: Json = serde_json::from_str(line).expect("valid JSON");
            json!({ "id": story["id"], "results": run::run(&story) }).to_string() + "\n"
        })
        .collect::<String>();
    std::fs::write(std::env::var("ACTUAL").expect("ACTUAL"), results)
        .expect("the file can be written");
}

/// Compares other stories than the ones in the repository. `STORIES` and `RESULTS` are files. With
/// `SELECTED`, the stories that show something new are written there, until there are `SIZE` bytes.
#[test]
#[ignore = "needs files made by `tools/differential/stories`"]
fn compare_files() {
    crate::configure();
    let (stories, results) = (file("STORIES"), file("RESULTS"));
    let shown = std::env::var("SHOW").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
    let show_crashes = std::env::var("CRASHES").is_ok();
    let (mut operations, mut differences, mut known, mut crashes) = (0, 0, 0, 0);
    let mut selection = Selection::new();
    for (story, results) in stories.lines().zip(results.lines()) {
        let story: Json = serde_json::from_str(story).expect("valid JSON");
        let results = serde_json::from_str::<Json>(results).expect("valid JSON")["results"].take();
        operations += items(&results).len();
        match compare(&story, &results) {
            Outcome::Same => selection.add(&story, &results),
            Outcome::Known => known += 1,
            Outcome::Crashed(index) => {
                crashes += 1;
                if show_crashes {
                    println!(
                        "CRASH {}.{index}: {}\n{}\n",
                        story["id"], story["ops"][index], results[index]
                    );
                }
            }
            Outcome::Differs(index, difference) => {
                differences += 1;
                if differences <= shown {
                    println!(
                        "{}.{index}: {}\n  at {difference}\n",
                        story["id"], story["ops"][index]
                    );
                }
            }
        }
    }
    selection.write();
    println!(
        "{} stories, {operations} operations: {differences} differ, {known} on purpose, {crashes} crashes",
        stories.lines().count()
    );
    assert_eq!(differences, 0);
}

/// Stories that are worth being recorded.
struct Selection {
    seen: HashSet<String>,
    lines: String,
}
impl Selection {
    fn new() -> Self {
        Selection { seen: HashSet::new(), lines: String::new() }
    }
    fn add(&mut self, story: &Json, results: &Json) {
        let size = std::env::var("SIZE").ok().and_then(|n| n.parse().ok()).unwrap_or(400_000);
        let mut last = None;
        for (index, (op, result)) in items(&story["ops"]).iter().zip(items(results)).enumerate() {
            let kind = |result: &Json| {
                let error = &result["errors"][0]["errors"][0]["kind"];
                let error =
                    if error.is_null() { &result["error"]["errors"][0]["kind"] } else { error };
                let known =
                    if result["ok"].is_null() || result["ok"] == json!([]) { "" } else { "ok" };
                format!("{error} {known} {}", result["state"].is_null())
            };
            let q = &op["q"];
            let options: Vec<&String> =
                op["opts"].as_object().into_iter().flat_map(|o| o.keys()).collect();
            let seen = format!(
                "{} {} {} {} {} {options:?} {} {}",
                story["world"],
                op["op"],
                op["r"],
                op["a"],
                q["r"],
                q["a"],
                kind(result)
            );
            if self.seen.insert(seen) {
                last = Some(index);
            }
        }
        let Some(last) = last else { return };
        // What follows shows nothing new.
        let cut = |list: &Json| Json::from(items(list)[..=last].to_vec());
        let mut story = story.clone();
        story["ops"] = cut(&story["ops"]);
        let line = json!({ "story": story, "results": cut(results) }).to_string();
        if self.lines.len() + line.len() < size {
            self.lines += &(line + "\n");
        }
    }
    fn write(&self) {
        if let Ok(path) = std::env::var("SELECTED") {
            std::fs::write(path, &self.lines).expect("the file can be written");
        }
    }
}
