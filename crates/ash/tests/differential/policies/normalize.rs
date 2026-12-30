//! What can not be the same on both sides, or is different on purpose: see "Authorization" in
//! `docs/porting.md`. Everything else in a result is compared as it is.

use regex::{Captures, Regex};
use serde_json::{Map, Value as Json, json};
use std::sync::LazyLock;

pub fn normalize(result: &Json) -> Json {
    match result {
        Json::Array(items) => items.iter().map(normalize).collect(),
        Json::Object(object) if object.contains_key("k") => leaf(object),
        Json::Object(object) => {
            let mut object: Map<String, Json> =
                object.iter().map(|(key, value)| (key.clone(), normalize(value))).collect();
            // Exceptions are errors like any other in Rust.
            if let Some(mut raised) = object.remove("raise") {
                forget_places(&mut raised);
                object.insert("error".into(), raised);
            }
            if let Some(text) = object.get("ok").and_then(Json::as_str) {
                object.insert("ok".into(), explanation(text).into());
            }
            // Of a bulk action.
            if object.contains_key("records") {
                for name in ["records", "errors"] {
                    if object[name].as_array().is_some_and(Vec::is_empty) {
                        object.insert(name.into(), Json::Null);
                    }
                }
                if object["status"] != "success" {
                    object.remove("count");
                }
            }
            for log in object.get_mut("logs").and_then(Json::as_array_mut).into_iter().flatten() {
                if let Some(text) = log[1].as_str() {
                    log[1] = explanation(text).into();
                }
            }
            // Upstream asks for the states of all authorizers first, and several times.
            if let Some(events) = object.get_mut("events").and_then(Json::as_array_mut) {
                events.retain(|event| event[1][0] != "initial_state");
                events.sort_by_key(Json::to_string);
                events.dedup();
            }
            if object.contains_key("class") {
                class(&mut object);
            }
            object.into()
        }
        other => other.clone(),
    }
}
/// The paths of exceptions are not known.
pub fn forget_places(error: &mut Json) {
    let leaves = error.get_mut("errors").and_then(Json::as_array_mut);
    for leaf in leaves.into_iter().flatten().filter_map(Json::as_object_mut) {
        leaf.remove("path");
    }
}
fn class(error: &mut Map<String, Json>) {
    let mut leaves = error["errors"].as_array().cloned().unwrap_or_default();
    leaves.sort_by_key(Json::to_string);
    if error["class"] == "unknown" && leaves.iter().any(|leaf| leaf["k"] == FRAMEWORK_ERROR) {
        error.insert("class".into(), "framework".into());
    }
    error.insert("errors".into(), leaves.into());
}
const FRAMEWORK_ERROR: &str = "Ash.Error.Framework.InvalidUsage";

fn leaf(leaf: &Map<String, Json>) -> Json {
    let mut kind = leaf["k"].as_str().unwrap_or_default();
    let message = leaf["msg"].as_str().unwrap_or_default();
    // Which actions an error went through depends on how they call each other.
    let message = match message.strip_prefix("Bread Crumbs:") {
        Some(rest) => replace(r"\A(\s*> [^\n]*)+\s*", rest, ""),
        None => message.to_owned(),
    };
    let message = replace(r"~U\[(202[5-9]|20[3-9]\d)[^\]]*\]", &message, "now")
        .replace(":00.000000Z", ":00Z");
    let raised = replace(r"\A\*\* \((RuntimeError|ArgumentError)\) ", &message, "");
    if raised != message {
        kind = FRAMEWORK_ERROR;
    }
    let mut normalized = json!({ "k": kind, "msg": explanation(&raised) });
    for name in ["field", "path"] {
        if let Some(value) = leaf.get(name).filter(|value| !is_position(value)) {
            normalized[name] = value.clone();
        }
    }
    if let Some(report) = leaf.get("report").and_then(Json::as_str) {
        normalized["report"] = explanation(report).into();
    }
    normalized
}
/// Whether a path is only the position in a bulk action, which a single action does not have.
fn is_position(path: &Json) -> bool {
    path.as_str().is_some_and(|path| pattern(r"\A\[\d+\]\z").is_match(path))
}

/// A text with expressions, which are written in the syntax of `expr!` here.
fn explanation(text: &str) -> String {
    let mut text = replace(r"\{:_(actor|context|arg|atomic_ref), ([^{}]*?)\}", text, "^$1($2)");
    for (from, to) in [
        // The primary key of the actor.
        (r"\[id: ([^\]]*)\]", "id == $1"),
        // Upstream leaves out the field.
        (r"filtering on *[a-z_.]*", "filtering on"),
        (r"Elixir\.", ""),
        (r":_tenant|\^tenant\(\)", "^tenant"),
        (r"\s*\n\nErrors:(?s:.*)\z", ""),
    ] {
        text = replace(from, &text, to);
    }
    let lower = |found: &Captures<'_>| format!(":{}", found[1].to_lowercase());
    text = pattern(r"Ash\.Type\.(Integer|String|Atom|Boolean)\b").replace_all(&text, lower).into();
    // Where the solver statement is wrapped depends on the length of the expressions.
    if let Some((before, statement)) = text.split_once("SAT Solver statement:") {
        let words: Vec<&str> = statement.split_whitespace().collect();
        text = format!("{before}SAT Solver statement: {}", words.join(" "));
    }
    let text = undecided_policies(&text);
    let text = replace(r"[()\[\]]", &text, "");
    replace(" +", &text, " ").trim().to_owned()
}
/// Policies that end without a decision are marked as forbidden here.
fn undecided_policies(text: &str) -> String {
    let title = pattern(r"\A {1,2}[^ ].* \| \S+:\z");
    let check = pattern(r"\A +(authorize|forbid) (if|unless): ");
    let decided = pattern(r"\| [✓✘] \| [^|]*\z");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut marked = vec![];
    for (index, line) in lines.iter().enumerate() {
        let checks: Vec<&&str> = lines[index + 1..]
            .iter()
            .take_while(|line| !title.is_match(line) && !line.starts_with("SAT"))
            .filter(|line| check.is_match(line))
            .collect();
        let undecided = title.is_match(line)
            && line.ends_with("🔎:")
            && !checks.is_empty()
            && checks.iter().all(|line| decided.is_match(line));
        marked.push(if undecided { line.replace('🔎', "⛔") } else { (*line).to_owned() });
    }
    marked.join("\n")
}

fn replace(regex: &str, text: &str, with: &str) -> String {
    pattern(regex).replace_all(text, with).into_owned()
}
fn pattern(regex: &str) -> Regex {
    static PATTERNS: LazyLock<parking_lot::Mutex<std::collections::HashMap<String, Regex>>> =
        LazyLock::new(Default::default);
    let mut patterns = PATTERNS.lock();
    let compile = || Regex::new(regex).expect("a valid pattern");
    patterns.entry(regex.to_owned()).or_insert_with(compile).clone()
}
