//! What building and verifying definitions reports, with introspection and manifests of those that
//! can be built.

use super::support::{self, Definition, dump, report};
use super::{assert_none, broken, invalid, lines, random, upstream};
use serde_json::{Map, Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Definitions that are reported differently on purpose: why, and what the port reports. More
/// differences are allowed by [`is_same_report`].
fn intended() -> BTreeMap<String, (String, Json)> {
    let lines = lines("intended.jsonl").into_iter();
    lines.map(|line| serde_json::from_value(line).unwrap()).collect()
}

/// Like the files, without nil, false and empty lists.
fn compact(json: Json) -> Json {
    match json {
        Json::Object(object) => {
            let fields = object.into_iter().map(|(name, value)| (name, compact(value)));
            let is_empty = |value: &Json| {
                *value == Json::Null || *value == json!(false) || *value == json!([])
            };
            Json::Object(fields.filter(|(_, value)| !is_empty(value)).collect::<Map<_, _>>())
        }
        Json::Array(items) => items.into_iter().map(compact).collect(),
        other => other,
    }
}
/// Functions of the tests have no names here, and datetimes no precision.
fn without_functions(json: Json) -> Json {
    let is_function = json["tuple"].as_array().is_some_and(|parts| {
        parts.len() == 3
            && parts[0].as_str().is_some_and(|module| module.starts_with("Ash.T"))
            && parts[2] == json!([])
    });
    match json {
        _ if is_function => json!("function/0"),
        Json::Object(object) => {
            object.into_iter().map(|(name, value)| (name, without_functions(value))).collect()
        }
        Json::Array(items) => items.into_iter().map(without_functions).collect(),
        Json::String(text) if text.starts_with("&Ash.T") => json!("function/0"),
        Json::String(text) if text.ends_with(".000000Z") => json!(text.replace(".000000Z", "Z")),
        other => other,
    }
}
fn info(definition: &Definition) -> Json {
    compact(match definition {
        Definition::Resource(_, build) => dump::resource(build().unwrap()),
        Definition::Domain(_, build) => dump::domain(build().unwrap()),
    })
}
fn hash(text: &str) -> String {
    Sha256::digest(text).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}
/// The start of the hash of each manifest, whose text can be `sorted` by the names of fields.
fn manifests(definition: &Definition, sorted: bool) -> Json {
    let Definition::Resource(_, build) = definition else { return Json::Null };
    let mut manifests = dump::manifests(build().unwrap());
    for (name, manifest) in manifests.as_object_mut().unwrap() {
        // To see what differs
        if let Ok(folder) = std::env::var("MANIFESTS") {
            let file = format!("{folder}/{}.{name}.json", definition.name());
            std::fs::write(file, manifest.as_str().unwrap()).unwrap();
        }
        let text = manifest.as_str().unwrap();
        let hash = match sorted {
            true => hash(&sorted_text(&serde_json::from_str(text).unwrap())),
            false => hash(text),
        };
        *manifest = hash.into();
    }
    manifests
}

fn sorted_text(json: &Json) -> String {
    match json {
        Json::Object(object) => {
            let mut fields: Vec<_> = object.iter().collect();
            fields.sort_by_key(|(name, _)| *name);
            let field = |(name, value)| format!("{}:{}", json!(name), sorted_text(value));
            format!("{{{}}}", fields.into_iter().map(field).collect::<Vec<_>>().join(","))
        }
        Json::Array(items) => {
            format!("[{}]", items.iter().map(sorted_text).collect::<Vec<_>>().join(","))
        }
        other => other.to_string(),
    }
}

/// The first place where two documents differ.
fn first_difference(path: &str, original: &Json, port: &Json) -> String {
    let nested = match (original, port) {
        (Json::Object(a), Json::Object(b)) => {
            let names = a.keys().chain(b.keys());
            names.map(|name| (name.clone(), &original[name], &port[name])).find(|(_, a, b)| a != b)
        }
        (Json::Array(a), Json::Array(b)) if a.len() == b.len() => {
            let mut pairs = a.iter().zip(b).enumerate();
            pairs.find(|(_, (a, b))| a != b).map(|(index, (a, b))| (index.to_string(), a, b))
        }
        _ => None,
    };
    match nested {
        Some((name, original, port)) => first_difference(&format!("{path}/{name}"), original, port),
        None => format!("{path}\n--- original\n{original}\n--- port\n{port}"),
    }
}

/// Whether the errors are about the same: the original leaves out some or all parts of paths, and
/// has no order for actions that accept something wrong.
fn is_same_error(original: &Json, port: &Json) -> bool {
    let accepting = |error: &Json| {
        let is_about_accept = error[1].as_array().unwrap().last()? == "accept";
        let mut lines: Vec<String> =
            error[2].as_str().unwrap().split("\nactions -> ").map(str::to_owned).collect();
        lines[0] = lines[0].trim_start_matches("actions -> ").to_owned();
        lines.sort();
        is_about_accept.then_some(lines)
    };
    if let (Some(original), Some(port)) = (accepting(original), accepting(port)) {
        return original == port;
    }
    let texts = [original, port].map(|error| error[2].as_str().unwrap());
    // Options of built ins are checked when they are built.
    let is_option =
        || texts[1].starts_with("invalid options for `") && texts[1].ends_with(texts[0]);
    // Several names can be given twice, and the arguments of actions are a set.
    let is_shared = |shared: &str| texts.iter().all(|text| text.contains(shared));
    let arguments = |error: &Json| {
        let text = error[2].as_str()?.split_once("Available arguments: ")?;
        let mut names: Vec<String> =
            text.1.split(", ").map(|n| n.replace(['[', ']'], "")).collect();
        names.sort();
        Some((text.0.to_owned(), names))
    };
    if is_option() || is_shared("share the name `") || is_shared("Multiple actions (") {
        return original[0] == port[0];
    }
    if arguments(original).is_some() && arguments(original) == arguments(port) {
        return original[1] == port[1];
    }
    let mut path = port[1].as_array().unwrap().iter();
    let is_shorter_path =
        original[1].as_array().unwrap().iter().all(|part| path.any(|other| other == part));
    original[0] == port[0] && original[2] == port[2] && is_shorter_path
}

/// The original stops at the first problem that a verifier finds. The port reports all of them, and
/// the types of calculations are only resolved by its verifiers, and `build` is allowed in pipelines
/// of generic actions. Definitions that the original can not compile for reasons of its own can be
/// anything.
fn is_same_report(original: &Json, port: &Json) -> bool {
    let list = |report: &Json, name: &str| report[name].as_array().cloned().unwrap_or_default();
    let errors = list(port, "errors");
    let is_reported = |error: &Json| errors.iter().any(|other| is_same_error(error, other));
    let failure = &original["error"];
    if let Some(message) = failure[2].as_str() {
        let reasons = [
            "schema does not have the field",
            "already exists on schema",
            "Exception in transformer",
            "Preparation `Ash.Resource.Preparation.Build` in pipeline",
        ];
        let crashes = ["key :private? not found", "expected a map, got", "argument error"];
        // The message has all the state of the compiler
        let is_auto = |error: &Json| {
            error[2].as_str().is_some_and(|text| text.starts_with("Failed to resolve `:auto` type"))
        };
        if is_auto(failure) && message.contains("Macro.Env") {
            return errors.iter().any(is_auto);
        }
        // The original makes built in checks before it looks at anything else.
        if message.starts_with("Invalid action type") {
            return port["error"].is_array();
        }
        return is_same_error_or_none(failure, &port["error"])
            || (message.contains("Failed to resolve `:auto` type") && is_reported(failure))
            || reasons.iter().chain(&crashes).any(|reason| message.contains(reason));
    }
    let sorted = |mut list: Vec<Json>| {
        list.sort_by_key(Json::to_string);
        list
    };
    let originals = list(original, "errors");
    let sections: Vec<&Json> = originals.iter().map(|error| &error[1][0]).collect();
    let is_similar = |error: &Json| {
        sections.contains(&&error[1][0])
            || originals.iter().any(|other| is_same_error(other, error))
    };
    port.get("error").is_none()
        && originals.iter().all(is_reported)
        && errors.iter().all(is_similar)
        && sorted(list(original, "warnings")) == sorted(list(port, "warnings"))
}
fn is_same_error_or_none(original: &Json, port: &Json) -> bool {
    port.is_array() && is_same_error(original, port)
}

/// The second of two identities with the same name replaces the first one in the original, where only
/// the second one is checked then.
fn without_replaced(definition: &Definition, mut port: Json) -> Json {
    let resource = match definition {
        Definition::Resource(_, build) => build().ok(),
        Definition::Domain(..) => None,
    };
    let is_replaced = |error: &Json| {
        let count = |resource: ash::Resource| {
            resource
                .identities()
                .iter()
                .filter(|identity| error[1][1] == identity.name.as_str())
                .count()
        };
        error[1][0] == "identities" && resource.map_or(0, count) > 1
    };
    if let Some(errors) = port.get_mut("errors").and_then(Json::as_array_mut) {
        errors.retain(|error| !is_replaced(error));
    }
    port
}

/// The original does not look for names that do not exist, except for a few. What the port says about them is
/// tested in `suite/names.rs`.
fn without_wrong_names(mut port: Json) -> Json {
    let is_about_name = |text: &Json| {
        text.as_str().is_some_and(|text| text.contains(" has a wrong name: there is no "))
    };
    if let Some(errors) = port.get_mut("errors").and_then(Json::as_array_mut) {
        errors.retain(|error| !is_about_name(&error[2]));
    }
    if let Some(warnings) = port.get_mut("warnings").and_then(Json::as_array_mut) {
        warnings.retain(|warning| !is_about_name(warning));
    }
    port
}

fn compare(file: &str, definitions: Vec<Definition>) {
    crate::configure();
    support::configure();
    let intended = intended();
    let definitions: BTreeMap<&str, Definition> =
        definitions.into_iter().map(|definition| (definition.name(), definition)).collect();
    let mut differences = vec![];
    for line in lines(file) {
        let name = line[0].as_str().unwrap();
        let (definition, original) = (&definitions[name], &line[1]);
        let port = without_wrong_names(report::report(definition));
        let mut original_report = original.clone();
        for part in ["info", "manifests"] {
            let Some(expected) = original_report.as_object_mut().unwrap().remove(part) else {
                continue;
            };
            if expected.is_null() || port.get("error").is_some() {
                continue;
            }
            let actual = if part == "info" {
                info(definition)
            } else {
                manifests(definition, file == "upstream.jsonl")
            };
            let (expected, mut actual) = (without_functions(expected), without_functions(actual));
            if part == "info" && expected.is_string() {
                actual = hash(&sorted_text(&actual)).into();
            }
            if actual != expected {
                differences.push(first_difference(&format!("{name}/{part}"), &expected, &actual));
            }
        }
        let is_expected = match intended.get(name) {
            Some((_, report)) => port == *report,
            None => is_same_report(&original_report, &without_replaced(definition, port.clone())),
        };
        if !is_expected {
            differences.push(format!("{name}\n--- original\n{original_report}\n--- port\n{port}"));
        }
    }
    assert_none(&differences);
}

#[test]
fn invalid_definitions() {
    compare("invalid.jsonl", invalid::definitions());
}
#[test]
fn random_definitions() {
    compare("random.jsonl", random::definitions());
}
/// Random definitions with several mistakes.
#[test]
fn broken_definitions() {
    compare("broken.jsonl", broken::definitions());
}
/// Definitions in the tests of the original.
#[test]
fn upstream_definitions() {
    compare("upstream.jsonl", upstream::definitions());
}
