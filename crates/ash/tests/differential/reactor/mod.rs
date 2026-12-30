//! Reactors, signals, notifications, code interfaces and tracing.

mod async_steps;
mod encode;
mod engine;
mod interfaces;
mod pub_sub;
mod signals;
mod steps;
mod tracing;
mod transactions;

use ash::{AshError, Atom, Map, Value};
use std::sync::Once;

use serde_json::Value as Json;

/// The path of a recorded file. `ASH_DIFFERENTIAL_REACTOR` names a directory with other ones.
fn read(name: &str) -> Json {
    let default = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/differential/reactor");
    let directory = std::env::var("ASH_DIFFERENTIAL_REACTOR").unwrap_or_else(|_| default.into());
    let path = format!("{directory}/{name}.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).expect("the file has valid JSON")
}

/// Collects differences, and describes the first ones.
#[derive(Default)]
struct Differences {
    count: usize,
    text: String,
}
impl Differences {
    fn add(&mut self, title: impl std::fmt::Display, original: &Json, port: &Json) {
        self.count += 1;
        if self.count <= std::env::var("DIFFERENCES").map_or(5, |n| n.parse().unwrap()) {
            self.text.push_str(&format!("\n== {title}\n{}", first_difference(original, port)));
        }
    }
    fn finish(self, cases: usize) {
        assert_eq!(self.count, 0, "{} of {cases} cases differ:{}", self.count, self.text);
    }
}
/// Where two values differ first, with some of what is before it in lists.
fn first_difference(original: &Json, port: &Json) -> String {
    match (original, port) {
        (Json::Array(a), Json::Array(b)) => {
            let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
            let context: String =
                a[same.saturating_sub(6)..same].iter().map(|item| format!("   {item}\n")).collect();
            match (a.get(same), b.get(same)) {
                (Some(a), Some(b)) => format!("{context}{}", first_difference(a, b)),
                (a, b) => {
                    let show = |side: Option<&Json>| side.map_or("(end)".into(), Json::to_string);
                    format!("{context}original: {}\nport:     {}\n", show(a), show(b))
                }
            }
        }
        (Json::Object(a), Json::Object(b)) if a.keys().eq(b.keys()) => {
            // What happened explains the results.
            let log = a.get_key_value("log").into_iter();
            let differing = log.chain(a).find(|(key, value)| b[*key] != **value);
            let (key, value) = differing.expect("the objects differ");
            format!("in {key}:\n{}", first_difference(value, &b[key]))
        }
        _ => format!("original: {original}\nport:     {port}\n"),
    }
}

/// Objects are maps with atoms as keys.
fn value_of(json: &Json) -> Value {
    match json {
        Json::Null => Value::Nil,
        Json::Bool(value) => (*value).into(),
        Json::Number(number) => number.as_i64().unwrap().into(),
        Json::String(text) => text.as_str().into(),
        Json::Array(items) => items.iter().map(value_of).collect::<Vec<_>>().into(),
        Json::Object(fields) => {
            let field = |(key, item): (&String, &Json)| (Atom::new(key), value_of(item));
            fields.iter().map(field).collect::<Map>().into()
        }
    }
}
/// Texts as the scripts that recorded the original change them.
fn clean(text: &str) -> String {
    let text = text.replace("panicked: ", "").replace(concat!(module_path!(), "::steps::"), "");
    let text = text.replace("Policy | 🔎:", "Policy | ⛔:");
    let mut lines: Vec<&str> = vec![];
    for line in text.trim().lines() {
        if !(line.trim().is_empty() && lines.last().is_some_and(|line| line.is_empty())) {
            lines.push(line.trim_end());
        }
    }
    if let Some(start) = lines.iter().position(|line| *line == "Valid Inputs:") {
        lines[start + 1..].sort();
    }
    lines.join("\n")
}
/// An error like `Support.error/1` describes it.
fn error_json(error: &AshError) -> Json {
    let causes = &error.data().errors;
    let name = error.name();
    if name == "Ash.Error.Unknown.UnknownError" && causes.is_empty() {
        return serde_json::json!({ "text": clean(&error.message_text()) });
    }
    let mut report = serde_json::json!({
        "error": name,
        "errors": causes.iter().map(error_json).collect::<Vec<_>>(),
    });
    if let Some(failure) = error.source_as::<ash::reactor::Failure>()
        && let Some(step) = failure.step()
    {
        report["step"] = step.inspect().into();
    }
    if let Some(field) = error.get("field").filter(|field| !field.is_nil()) {
        report["field"] = field.to_string().into();
    }
    if !error.is_class() && !error.path().is_empty() {
        report["path"] = error.path().iter().map(|key| Json::from(key.to_string())).collect();
    }
    if causes.is_empty() {
        report["text"] = clean(&error.message_text()).into();
    }
    report
}

/// Panics are part of the cases.
fn silence_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info.payload();
            let formatted = payload.downcast_ref::<String>().map(String::as_str);
            let message = payload.downcast_ref::<&str>().copied().or(formatted).unwrap_or_default();
            let expected = ["oh no", "it broke", "too bad", "not that title", "count"];
            let hooks =
                ["before_transaction", "before_action", "after_action", "after_transaction"];
            if !expected.contains(&message) && !hooks.contains(&message) {
                default(info);
            }
        }));
    });
}
