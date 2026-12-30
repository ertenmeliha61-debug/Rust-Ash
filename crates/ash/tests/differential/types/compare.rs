//! Compares the results, apart from what is different on purpose or by accident.

use super::Report;
use super::values::{group, index};
use serde_json::{Value as Json, json};

/// A result that is not in the recorded ones is the same as another one.
const REFERENCES: &[(&str, &str)] = &[
    ("embedded_back", "checked"),
    ("native_back", "checked"),
    ("json", "embedded"),
    ("embedded", "native"),
    ("native", "checked"),
    ("raw_embedded", "raw_native"),
    ("raw_native", "cast"),
    ("coerce", "cast"),
    ("untrusted", "from_embedded"),
    ("from_embedded", "stored"),
    ("stored", "cast"),
    ("checked", "cast"),
];

/// Upstream checks the result of every check with the next one, which is the same as checking the
/// value each time. And `nil` satisfies every constraint here, also in atomic updates, where upstream
/// reports an error for `less_than` and `greater_than`.
fn plain_checks(shape: &Json) -> Json {
    let Json::Array(parts) = shape else { return shape.clone() };
    let mut parts: Vec<Json> = parts.iter().map(plain_checks).collect();
    let is_error = |part: &Json| part[0] == "error";
    if parts.len() == 4 && parts[0] == "if" && is_error(&parts[3]) && !is_error(&parts[2]) {
        let opposite = match parts[1][0].as_str() {
            Some("<") => ">=",
            Some(">") => "<=",
            _ => return json!(parts),
        };
        parts[1][0] = json!(opposite);
        parts.swap(2, 3);
    }
    if let [_, condition, error, inner] = &parts[..]
        && is_error(error)
        && inner[0] == "if"
        && condition[1] == *inner
    {
        let rest = &inner[3];
        let checked = json!(["if", [condition[0], rest, condition[2]], error, rest]);
        return json!(["if", inner[1], inner[2], plain_checks(&checked)]);
    }
    json!(parts)
}

/// The keys of the maps that are generated.
const KEYS: [&str; 16] = [
    "a", "amount", "b", "c", "color", "currency", "day", "kind", "level", "name", "title", "total",
    "type", "value", "x", "y",
];

/// What upstream raises for is an error here.
pub fn same(expected: &Json, actual: &Json, types: &str) -> bool {
    if expected.get("raise").is_some() {
        return actual.get("error").is_some() || actual.get("raise").is_some();
    }
    match (expected.get("error"), actual.get("error")) {
        (Some(Json::Array(expected)), Some(Json::Array(actual))) => {
            // Of the errors in lists of embedded resources, upstream reports the first one in the
            // undefined order of maps.
            let embedded_list =
                types.contains("Person") || types.contains("Address") && types.contains("array");
            let allowed_nil = types.contains("[\"nil_items?\",true]")
                && expected.iter().any(|error| error.to_string().contains("no nil values"));
            same_errors(expected, actual) || embedded_list || allowed_nil
        }
        (Some(error), None) if types.contains("[\"nil_items?\",true]") => {
            error.to_string().contains("no nil values") || expected == actual
        }
        _ => expected == actual,
    }
}
const ZONE: &str = "Europe/Berlin";
const INVALID_VALUE: &str = "Invalid value provided for ";
const NIL_VALUE: &str = "\n\nValue: nil";

/// The order of errors depends on the order of maps in Elixir. The one of the errors of a field is
/// compared in other tests.
fn same_errors(expected: &[Json], actual: &[Json]) -> bool {
    // Upstream does not tell the value of errors without a message.
    if expected.iter().any(|error| error.get("hidden").is_some()) {
        let without = |errors: &[Json], name: &str| -> Vec<Json> {
            let mut errors = errors.to_vec();
            for error in &mut errors {
                error.as_object_mut().unwrap().remove("hidden");
                if let Some(Json::Array(vars)) = error.get_mut("vars") {
                    vars.retain(|var| var[0] != name);
                }
            }
            errors
        };
        return same_errors(&without(expected, "value"), &without(actual, "value"));
    }
    // The same in the text of the errors of actions.
    let is_silent = |error: &Json| {
        let line = error["text"].as_str().and_then(|text| text.lines().next());
        line.is_some_and(|line| line.starts_with(INVALID_VALUE) && line.ends_with('.'))
            && !line.is_some_and(|line| line.contains(": "))
    };
    let is_dump = |error: &Json| error["text"].as_str().is_some_and(|text| text.contains(": {:"));
    if expected.iter().any(is_dump) {
        return true;
    }
    if expected.iter().any(is_silent) {
        let silent = |errors: &[Json]| -> Vec<Json> {
            let mut errors = errors.to_vec();
            for error in &mut errors {
                let text = error["text"].as_str().unwrap_or_default().to_owned();
                let text = text.strip_suffix(NIL_VALUE).unwrap_or(&text);
                let (start, value) = text.split_once("\n\n").unwrap_or((text, ""));
                if start.starts_with(INVALID_VALUE) {
                    let start = start.split(": ").next().unwrap().trim_end_matches('.');
                    error["text"] = json!(format!("{start}, {value}"));
                }
            }
            errors
        };
        return same_errors(&silent(expected), &silent(actual));
    }
    let sorted = |errors: &[Json], f: fn(&Json) -> Json| {
        let mut errors: Vec<Json> = errors.iter().map(f).collect();
        errors.sort_by_cached_key(Json::to_string);
        errors
    };
    if sorted(expected, plain_error) == sorted(actual, plain_error) {
        return true;
    }
    // Unions that are given with several errors lose all but the first one, and other structs as
    // input for typed structs lead to unknown errors.
    let vars = |error: &Json| error["vars"].as_array().cloned().unwrap_or_default();
    let garbled = |error: &Json| {
        let names: Vec<Json> = vars(error).iter().map(|var| var[0].clone()).collect();
        names.windows(2).any(|names| names[0] == names[1])
            || error["errors"].as_array().is_some_and(|it| it.iter().any(|e| e["value"].is_object()))
            || error["kind"] == "UnknownError"
            // The wrong length of a list that has wrong items, too.
            || error["message"].as_str().is_some_and(|message| message.starts_with("{:"))
    };
    if expected.iter().any(garbled) {
        return true;
    }
    // Upstream loses the path of errors in embedded resources and in nested lists, and only tells
    // the value of some errors.
    let mut left = sorted(expected, without_path);
    let mut right = sorted(actual, without_path);
    if left == right {
        return true;
    }
    let values =
        |errors: &[Json]| errors.iter().filter(|e| e.to_string().contains("[\"value\",")).count();
    if values(&left) > values(&right) {
        return false;
    }
    for error in left.iter_mut().chain(&mut right) {
        if let Some(Json::Array(vars)) = error.get_mut("vars") {
            vars.retain(|var| var[0] != "value");
        }
    }
    left.sort_by_cached_key(Json::to_string);
    right.sort_by_cached_key(Json::to_string);
    left == right
}
/// Whether the errors have the same order. It depends on the order of maps for resources.
pub fn same_order(expected: &Json, actual: &Json, types: &str) -> bool {
    let plain = |result: &Json| -> Option<Vec<Json>> {
        let errors = result.get("error")?.as_array()?;
        // Upstream loses some values, paths and messages.
        let what = |error: &Json| {
            let field =
                error["vars"].as_array().and_then(|vars| vars.iter().find(|v| v[0] == "field"));
            let field = field.map_or(error["field"].clone(), |var| var[1].clone());
            let text = error["message"].as_str().or(error["text"].as_str()).unwrap_or_default();
            let text = plain_text(text.lines().next().unwrap_or_default());
            json!([field, text.starts_with(INVALID_VALUE) || text.is_empty(), text])
        };
        Some(errors.iter().map(what).collect())
    };
    let unordered = ["Address", "Person"].iter().any(|it| types.contains(it))
        || expected.to_string().contains("UnknownError");
    match (plain(expected), plain(actual)) {
        (Some(expected), Some(actual)) if !unordered && expected.len() == actual.len() => {
            expected.iter().zip(&actual).all(|(left, right)| {
                let silent = |error: &Json| {
                    let text = error[2].as_str().unwrap();
                    error[1] == true && !text.contains(": ")
                };
                left[0] == right[0] && (left[2] == right[2] || silent(left))
            })
        }
        _ => true,
    }
}
/// Without what is only different in how Elixir shows it.
fn plain_error(error: &Json) -> Json {
    let mut error = error.clone();
    for name in ["message", "text"] {
        if let Some(text) = error.get(name).and_then(Json::as_str) {
            error[name] = json!(plain_text(text));
        }
    }
    error
}
/// The errors of unions contain other errors as Elixir shows them: with one pair of brackets or
/// with two, and exceptions with all of their fields.
fn plain_text(text: &str) -> String {
    // Times do not know their precision here.
    let text = &text.replace(".000000", "");
    // Values that are not known are shown as `nil` there.
    let text = text.strip_suffix(NIL_VALUE).unwrap_or(text);
    if text.starts_with("No such input") {
        let mut lines: Vec<&str> = text.lines().collect();
        lines.sort();
        return lines.join("\n");
    }
    let is_union = text.contains("No union type matched");
    if is_union {
        return text.lines().map(union_line).collect::<Vec<_>>().join("\n");
    }
    let words = |line: &str| {
        let mut words: Vec<&str> = line
            .split([' ', ',', '[', ']', '{', '}'])
            .filter(|word| !["", "message:"].contains(word))
            .collect();
        words.sort();
        words.join(" ")
    };
    // Maps are shown in an undefined order.
    if text.contains("%{") {
        text.lines().map(words).collect::<Vec<_>>().join("\n")
    } else {
        text.to_owned()
    }
}
/// The messages and fields in the errors of a member of a union.
fn union_line(line: &str) -> String {
    let (name, errors) = line.split_once(": ").unwrap_or((line, ""));
    // The wrong length of a list that has wrong items, too, and errors with all of their fields.
    if errors.contains(" items\"") || errors.contains("%Ash.Error") {
        return name.to_owned();
    }
    if errors.starts_with("\"No union type matched") {
        let mut words: Vec<&str> = errors
            .split(['\\', '"', '[', ']', '{', '}', ',', ' '])
            .filter(|word| !["", "message:"].contains(word))
            .collect();
        words.sort();
        return format!("{name}: {}", words.join(" "));
    }
    let quoted = |text: &str| text.split('"').nth(1).unwrap_or_default().to_owned();
    let mut parts: Vec<String> = errors.split("message: ").skip(1).map(quoted).collect();
    if parts.is_empty() {
        parts.push(quoted(errors));
    }
    let field = |text: &str| text.split([',', ']']).next().unwrap_or_default().to_owned();
    let mut fields: Vec<String> = errors.split("field: ").skip(1).map(field).collect();
    parts.append(&mut fields);
    parts.sort();
    format!("{name}: {}", parts.join(" "))
}
/// Whether two results only differ in the order of items.
fn same_items(expected: &Json, actual: &Json) -> bool {
    match (expected, actual) {
        (Json::Array(expected), Json::Array(actual)) => {
            let mut rest = actual.clone();
            expected.len() == actual.len()
                && expected.iter().all(|item| {
                    let at = rest.iter().position(|other| same_items(item, other));
                    at.map(|at| rest.remove(at)).is_some()
                })
        }
        (Json::Object(expected), Json::Object(actual)) => {
            expected.len() == actual.len()
                && expected.iter().all(|(key, value)| {
                    actual.get(key).is_some_and(|other| same_items(value, other))
                })
        }
        _ => expected == actual,
    }
}
fn without_path(error: &Json) -> Json {
    let mut error = plain_error(error);
    let object = error.as_object_mut().unwrap();
    object.remove("path");
    if let Some(Json::Array(vars)) = object.get_mut("vars") {
        vars.retain(|var| var[0] != "path" && var[0] != "index");
        if vars.is_empty() {
            object.remove("vars");
        }
    }
    error
}

/// The defaults of the constraints of lists. Upstream documents them, but only adds them where it
/// validates constraints.
const LIST_DEFAULTS: [&str; 3] =
    ["remove_nil_items?: false", "nil_items?: false", "empty_values: [\"\"]"];

/// Constraints in a defined order, apart from the one of fields and members.
fn plain_constraints(constraints: &Json, sort: bool) -> Json {
    let Some(pairs) = constraints.get("kw") else { return constraints.clone() };
    let mut pairs: Vec<Json> = pairs
        .as_array()
        .unwrap()
        .iter()
        .filter(|pair| {
            ![json!(["remove_nil_items?", false]), json!(["nil_items?", false])].contains(pair)
                && **pair != json!(["empty_values", [""]])
        })
        .map(|pair| {
            let named = pair[0] == "fields" || pair[0] == "types";
            json!([pair[0], plain_constraints(&pair[1], !named)])
        })
        .collect();
    if sort {
        pairs.sort_by_cached_key(|pair| pair[0].to_string());
    }
    if pairs.is_empty() { json!([]) } else { json!({ "kw": pairs }) }
}
/// The parts of a description. Typed structs list their constraints in another order.
fn plain_description(description: &Json) -> Vec<String> {
    let mut text = description.as_str().unwrap_or_default().replace(".000000Z", "Z");
    // There is no negative zero.
    for zero in ["-0.0", "-0"] {
        text = text.replace(&format!("(\"{zero}\")"), &format!("(\"{}\")", &zero[1..]));
    }
    text = text.replace("[+10000", "[10000");
    text = text.replace("#DateTime<10000", "~U[10000").replace("Z>", "Z]");
    for default in LIST_DEFAULTS {
        text = text.replace(default, "");
    }
    let mut parts: Vec<String> =
        text.split([',', ' ', '[', ']']).filter(|part| !part.is_empty()).map(Into::into).collect();
    if text.contains("instance_of") || text.contains("%{") {
        let marks = |c| [':', '{', '}', '%'].contains(&c);
        parts.iter_mut().for_each(|part| *part = part.trim_matches(marks).to_owned());
        parts.retain(|part| !part.is_empty());
        parts.sort();
    }
    parts
}

/// Without what differs on purpose in the errors of constraints.
fn plain_invalid(result: &Json) -> Json {
    let Some(text) = result["invalid"].as_str() else { return result.clone() };
    // Datetimes with a time zone are tuples here.
    let text = match text.split_once(", got: ") {
        Some((text, value)) if value.contains(ZONE) => text,
        _ => text,
    };
    // More constraints of embedded resources are known here, functions take the place of tuples, and
    // times do not know their precision.
    let text = match text.split_once(", valid options are: [") {
        Some((text, options)) if options.contains(":on_update") => text,
        _ => text,
    };
    let text = text.replace("expected tuple {mod, fun, args}", "expected function");
    json!({ "invalid": plain_text(&text.replace(".000000", "")) })
}
fn temporal_text(value: &Json) -> Json {
    match value {
        Json::Array(items) => items.iter().map(temporal_text).collect(),
        // Rust has no negative zero.
        // Elixir writes the year 10000 without a sign, and can not read it.
        Json::String(text) if text.starts_with("+10000-") => json!(text[1..]),
        Json::String(text)
            if text.starts_with("-0") && text.trim_matches(['-', '0', '.']).is_empty() =>
        {
            json!(text[1..])
        }
        Json::Object(object) => {
            let (key, inner) = object.iter().next().unwrap();
            if ["dt", "time"].contains(&&**key) {
                return inner.clone();
            }
            object.iter().map(|(key, value)| (key.clone(), temporal_text(value))).collect()
        }
        value => value.clone(),
    }
}

/// Whether the type or the value itself is not the same thing in Elixir.
fn is_different(input: &Json, name: &str, value: &Json) -> bool {
    let types = format!("{name} {}", input["constraints"]);
    let text = value.to_string();
    let has = |names: &[&str]| names.iter().any(|name| types.contains(name));
    let array = types.contains("\"array\"");
    // Any bytes are text in Elixir.
    text.contains("{\"b\":") && !["binary", "uuid", "uuid_v7", "vector"].contains(&name)
        // Structs with fields but without a name are maps, which upstream always refuses.
        || name == "struct" && !has_name(input)
        // Upstream refuses `nil` in lists of new types.
        || name == "union" && text.contains("null") && has(&["[\"nil_items?\",true]"])
        // Empty text is an empty list by default, but only where upstream validates constraints.
        || array && has_blank(value)
        // Not a list of atoms at all.
        || has(&["[\"one_of\",{", "[\"one_of\",\"\"]"])
        // Keyword lists that are `nil` are empty lists there when they have no fields.
        || has(&["keyword"]) && has(&["[\"fields\",[]]"])
        // No input at all for the update action of an embedded resource.
        || has(&["Address", "Person"]) && *value == false
        // Dates and times have fields, such as `day`, there.
        || name == "union" && has(&["keyword", "map", "struct", "tuple"]) && kind(value) != "m"
        // The text of atoms that name modules starts with `Elixir.` there.
        || has(&["atom", "string", "hmac"]) && text.contains("{\"type\":")
        // `nil`, `true`, `false` and modules can be the keys of keyword lists there.
        || ["null,", "true,", "false,", "{\"type\":"]
            .iter()
            .any(|key| text.contains(&format!("{{\"t\":[{key}")))
        // There is no negative zero, which has another hash.
        || has(&["hmac"]) && text.contains("-0")
        // Neither have the items of maps an order, which the hash of a list depends on.
        || has(&["hmac"]) && array && text.contains("{\"m\":")
        // Too large for the floats of a vector.
        || has(&["vector"]) && text.contains("e+")
}
/// Unions that are given with several errors lose all but the first one.
fn loses_errors(value: &Json, expected: &Json, actual: &Json) -> bool {
    let count = |result: &Json| result["error"].as_array().map_or(0, Vec::len);
    let value = value.to_string();
    (value.contains("{\"u\":") || value.contains("_union_type"))
        && count(expected) > 0
        && (count(expected) < count(actual) || count(actual) > 1)
}
/// Whether the only difference is the exponent of decimals.
fn has_equal_decimals(expected: &Json, actual: &Json) -> bool {
    fn plain(value: &Json) -> Json {
        match value {
            Json::Array(items) => items.iter().map(plain).collect(),
            Json::Object(object) => {
                if let Some(parts) = object.get("dec") {
                    let digits = parts[0].as_str().unwrap().trim_end_matches('0');
                    return json!({ "dec": digits });
                }
                object.iter().map(|(key, value)| (key.clone(), plain(value))).collect()
            }
            value => value.clone(),
        }
    }
    expected != actual && plain(expected) == plain(actual)
}
/// Whether parts of the value are something else in Elixir: other atoms exist, and dates and times
/// are structs with a field `day`.
fn is_unlike(types: &str, value: &Json, expected: &Json, actual: &Json) -> bool {
    let text = value.to_string();
    let has_date = ["date", "dt", "ndt"].iter().any(|it| text.contains(&format!("{{\"{it}\":")));
    has_date && types.contains("[\"day\",") && types.matches("[\"fields\",").count() > 1
        || has_other_atoms(value, expected, actual)
}
/// Whether only one side knows a text in the value as the name of an atom. Other tests make atoms, too.
fn has_other_atoms(value: &Json, expected: &Json, actual: &Json) -> bool {
    fn any(value: &Json, is: &dyn Fn(&str) -> bool) -> bool {
        match value {
            Json::String(text) => is(text),
            Json::Array(items) => items.iter().any(|item| any(item, is)),
            Json::Object(object) => object.values().any(|item| any(item, is)),
            _ => false,
        }
    }
    let [left, right] = [expected, actual].map(Json::to_string);
    let is_error = |result: &Json| result.get("error").is_some();
    (is_error(expected) || is_error(actual))
        && any(value, &|text| {
            let atom = json!({ "a": text }).to_string();
            left.contains(&atom) != right.contains(&atom)
        })
}
fn has_name(input: &Json) -> bool {
    let constraints = input["constraints"]["kw"].as_array();
    constraints.is_some_and(|it| it.iter().any(|it| it[0] == "instance_of" && !it[1].is_null()))
}

pub fn values(input: &Json, _: usize, expected: &Json, report: &mut Report) {
    let actual = group(input);
    let name = match &input["type"] {
        Json::Null => String::new(),
        Json::String(name) => name.clone(),
        other => other.to_string(),
    };
    let subject = || format!("{name} {}", input["constraints"]);
    let types = subject();
    if let Some(expected) = expected.get("compare") {
        let values = input["compare"].as_array().unwrap();
        for (row, (expected, actual)) in expected
            .as_array()
            .unwrap()
            .iter()
            .zip(actual["compare"].as_array().unwrap())
            .enumerate()
        {
            let signs = expected.as_str().unwrap().chars().zip(actual.as_str().unwrap().chars());
            for (column, (expected, actual)) in signs.enumerate() {
                report.inputs += 1;
                report.results += 1;
                let (left, right) = (&values[row], &values[column]);
                // Decimals can be compared with infinite ones that are given as text.
                let infinite = |value: &Json| {
                    value.to_string().to_lowercase().contains("\"inf")
                        || value.to_string().to_lowercase().contains("\"-inf")
                };
                // The names of modules start with `Elixir.` there.
                let is_module = |value: &Json| value.to_string().contains("{\"type\":");
                let skip = |value| infinite(value) || is_module(value);
                if expected != actual && expected != '!' && !skip(left) && !skip(right) {
                    let kinds = [kind(left), kind(right)];
                    report.add(format!("compare {} {}", kinds[0], kinds[1]), || {
                        format!("{left} {expected} {right}, got {actual}")
                    });
                }
            }
        }
        return;
    }
    if let Some(expected) = expected.get("decimal") {
        let inputs = input["decimal"].as_array().unwrap().iter();
        let results =
            expected.as_array().unwrap().iter().zip(actual["decimal"].as_array().unwrap());
        for (input, (expected, actual)) in inputs.zip(results) {
            report.inputs += 1;
            for (name, actual) in actual.as_object().unwrap() {
                report.results += 1;
                match (name.as_str(), &expected[name], actual) {
                    ("operations", Json::Object(expected), Json::Object(actual)) => {
                        for (name, actual) in actual {
                            if !same(&expected[name], actual, "") {
                                report.add(format!("decimal {name}"), || {
                                    format!(
                                        "{input}\n  expected {}\n  got      {actual}",
                                        expected[name]
                                    )
                                });
                            }
                        }
                    }
                    (_, expected, actual) if expected == actual => {}
                    (_, expected, actual) => report.add(format!("decimal {name}"), || {
                        format!("{input}\n  expected {expected}\n  got      {actual}")
                    }),
                }
            }
        }
        return;
    }
    report.inputs += 1;
    report.results += 1;
    if expected.get("invalid").is_some() || actual.get("invalid").is_some() {
        let raised = expected["invalid"].as_str().is_some_and(|text| text.starts_with("raise: "));
        // The syntax of patterns is not the same.
        let pattern = expected.get("invalid").is_none()
            && actual["invalid"].as_str().is_some_and(|text| text.contains("regex parse error"));
        let [expected, actual] = [expected, &actual].map(plain_invalid);
        // `false` counts as no constraints at all.
        let falsy = actual["invalid"].as_str().is_some_and(|it| it.ends_with("got: false"));
        // The constraints of nested lists are not checked there.
        let nested = (input["type"][1].is_array() || types.contains("\"inner_type\",{\"t\":"))
            && expected.get("invalid").is_none();
        let raised = raised || falsy || nested;
        // Structs can also be named by a string there, and be `true`, members be a map, and patterns be
        // any bytes.
        let named =
            expected["invalid"].as_str().is_some_and(|it| it.contains(":instance_of option"))
                || types.contains("[\"instance_of\",true]")
                || types.contains("[\"types\",{\"m\":[]}]")
                || types.contains("[\"match\",{\"b\":")
                || types.contains("[\"keys\",null]")
                || types.contains("[\"key\",null]");
        if expected.get("invalid") != actual.get("invalid") && !raised && !named && !pattern {
            report.add(format!("init {name}"), || {
                format!(
                    "{}\n  expected {}\n  got      {}",
                    subject(),
                    expected["invalid"],
                    actual["invalid"]
                )
            });
        }
        return;
    }
    for name in ["values", "pairs", "atomics"] {
        report.inputs += input[name].as_array().map_or(0, Vec::len);
    }
    let mut check = |what: &str, input: &dyn Fn() -> String, expected: &Json, actual: &Json| {
        report.results += 1;
        let what =
            if expected.get("raise").is_some() { format!("raise {what}") } else { what.into() };
        if !same(expected, actual, &types) || !same_order(expected, actual, &types) {
            report.add(format!("{what} {name}"), || {
                format!("{} {}\n  expected {expected}\n  got      {actual}", subject(), input())
            });
        }
    };
    let init = [&expected["init"], &actual["init"]].map(|it| plain_constraints(it, true));
    check("init", &String::new, &init[0], &init[1]);
    for (name, actual) in actual["info"].as_object().unwrap() {
        let expected = &expected["info"][name];
        // Decimals are equal when their values are, so there is no need to convert them.
        let decimal = input["type"].to_string().contains("decimal");
        // Terms are stored as they are, and upstream forgets about the stability of tuples.
        // Long descriptions are cut off there.
        if expected.get("raise").is_some()
            || expected.as_str().is_some_and(|text| text.contains("...") || text.contains(ZONE))
            || name == "storage" && input["type"].to_string().contains("term")
            || name == "stability" && input["type"].to_string().contains("tuple")
            || name == "describe" && plain_description(expected) == plain_description(actual)
            || decimal && (name == "simple_equality" || name == "comparable")
        {
            continue;
        }
        if name == "parameter" {
            let [left, right] = [expected, actual].map(|it| plain_constraints(&it[1], true));
            check("info parameter", &String::new, &left, &right);
            continue;
        }
        check(&format!("info {name}"), &String::new, expected, actual);
    }
    // Constraints that are `nil` are ignored here, instead of raising or comparing with `nil`.
    if ["greater_than", "less_than", "match", "max", "min"]
        .iter()
        .any(|it| types.contains(&format!("[\"{it}\",null]")))
    {
        return;
    }
    let skip = input["skip"].as_array().cloned().unwrap_or_default();
    let values = input["values"].as_array().unwrap();
    let results = values.iter().zip(expected["values"].as_array().unwrap());
    for ((value, expected), actual) in results.zip(actual["values"].as_array().unwrap()) {
        // Upstream refuses `nil` in lists of new types, whatever their constraints say.
        let refused_nil = expected["checked"]["error"][0]["message"] == "no nil values";
        if is_different(input, &name, value)
            || refused_nil && types.contains("[\"nil_items?\",true]")
            || name == "atom" && has_other_atoms(value, &expected["cast"], &actual["cast"])
        {
            continue;
        }
        let has_bytes = value.to_string().contains("{\"b\":");
        let (input_value, all, all_actual) = (value, expected, actual);
        let value = || value.to_string();
        let raised = |name: &str| expected[name].get("raise").is_some();
        for (index, actual) in actual["matches"].as_array().unwrap().iter().enumerate() {
            let expected = &expected["matches"][index];
            // Upstream never recognizes instances of embedded resources.
            let embedded = ["Address", "Person"].iter().any(|it| types.contains(it));
            let raised = expected.get("raise").is_some()
                || index == 1 && (raised("cast") || raised("checked"));
            let unlike = is_unlike(&types, input_value, all, &all_actual["checked"]);
            if !raised && !(index == 1 && (embedded || unlike)) {
                check("matches", &value, expected, actual);
            }
        }
        for (name, result) in actual.as_object().unwrap() {
            if name == "matches"
                || skip.contains(&json!(name))
                || has_bytes && name.starts_with("raw")
            {
                continue;
            }
            let recorded = |name: &str| {
                let mut name = name;
                while expected.get(name).is_none() {
                    name = REFERENCES.iter().find(|(from, _)| *from == name)?.1;
                }
                expected.get(name)
            };
            let expected = recorded(name).unwrap_or(&Json::Null);
            let raised = expected.get("raise").is_some();
            // Upstream raises for values that were not cast, for keyword lists that are `nil`, for
            // maps in nested lists, for vectors that are made of anything but lists, and for patterns
            // that are `nil`.
            let accepted = ["vector", "keyword", "Settings", "union", "Shape", "one_of"];
            let is_struct = value().contains("{\"s\":") || types.contains("{\"type\":\"Ash.Type");
            if loses_errors(input_value, expected, result) {
                continue;
            }
            // Neither have the items of maps, or the ones with equal positions, a defined order.
            let is_error = |result: &Json| result.get("error").is_some();
            if types.contains("\"array\"")
                && value().contains("{\"m\":")
                && (is_error(expected) && is_error(result)
                    || same_items(&temporal_text(expected), &temporal_text(result)))
            {
                continue;
            }
            // Vectors, durations, ranges and tuples can not be written as JSON there, and the year
            // 10000 not be read.
            let unwritable = types.contains("vector")
                || ["dur", "kw", "range", "t"]
                    .iter()
                    .any(|it| value().contains(&format!("{{\"{it}\":")));
            let unreadable =
                value().contains("9999-12-31") || unwritable && types.contains("encrypted");
            if name.ends_with("_back") && unreadable {
                continue;
            }
            // Maps with the same key as an atom and as text, of which either one stays.
            let twice = |name: &&str| {
                value().contains(&format!("[\"{name}\","))
                    && value().contains(&format!("[{{\"a\":\"{name}\"}},"))
            };
            if ["json", "embedded_back"].contains(&&**name) && KEYS.iter().any(twice) {
                continue;
            }
            if raised
                && (is_struct
                    || !["cast", "checked", "coerce"].contains(&&**name)
                    || result.is_null()
                    || input["type"][1].is_array()
                    || accepted.iter().any(|it| types.contains(it)))
            {
                continue;
            }
            if !same(expected, result, &types) && is_unlike(&types, input_value, expected, result) {
                continue;
            }
            // The precision of times is only visible in their text.
            if ["embedded", "native", "json"].iter().any(|it| name.contains(it)) {
                check(name, &value, &temporal_text(expected), &temporal_text(result));
            } else {
                check(name, &value, expected, result);
            }
        }
    }
    let pairs = input["pairs"].as_array().cloned().unwrap_or_default();
    let results = pairs.iter().zip(expected["pairs"].as_array().unwrap());
    for ((pair, expected), actual) in results.zip(actual["pairs"].as_array().unwrap()) {
        let [left, right] = [0, 1].map(|side| &values[index(&pair[side])]);
        let vague = |value| has_blank(value) || value.to_string().contains("null");
        if (vague(left) || vague(right)) && types.contains("\"array\"") {
            continue;
        }
        let pair = || format!("{left} {right}");
        if let (Json::Object(_), Json::Object(actual)) = (expected, actual) {
            for (key, actual) in actual {
                let accepted = ["vector", "union"].iter().any(|it| types.contains(it));
                let raised = expected[key].get("raise").is_some() && (accepted || key == "compare");
                let decimals = key == "comparable" && name.contains("decimal");
                // A map in place of a list.
                let not_a_list = name.contains("array") && kind(right) == "m";
                if raised || decimals || not_a_list && key == "prepare" {
                    continue;
                }
                // The fields of maps and structs have no defined order in Elixir.
                const UNORDERED: [&str; 9] = [
                    "Address", "Invoice", "Money", "Person", "Point", "Shape", "map", "struct",
                    "union",
                ];
                if key == "compare" && UNORDERED.iter().any(|it| types.contains(it)) {
                    continue;
                }
                check(&format!("pair {key}"), &pair, &expected[key], actual);
            }
        }
    }
    let atomics = input["atomics"].as_array().cloned().unwrap_or_default();
    let results = atomics.iter().zip(expected["atomics"].as_array().unwrap());
    for ((atomic, expected), actual) in results.zip(actual["atomics"].as_array().unwrap()) {
        let mut expected = expected.clone();
        if expected.get("checked").is_some() {
            expected["checked"] = plain_checks(&expected["checked"]);
            // Upstream forgets the constraints of items here.
            if input["type"].is_array() && expected["checked"] == expected["cast"] {
                expected["checked"] = actual["checked"].clone();
            }
        }
        let expected = &expected;
        let has_bytes = atomic.to_string().contains("{\"b\":");
        let raised = expected.get("raise").is_some() && actual.get("value").is_some();
        // The constraints of encrypted values are not checked there.
        if types.contains("encrypted") && expected.get("value").is_some() {
            continue;
        }
        // Neither have the items of maps a defined order, and unions lose errors.
        let has_map = types.contains("\"array\"") && atomic.to_string().contains("{\"m\":");
        let is_union = name == "union" && expected.get("error").is_some();
        if has_blank(atomic) && types.contains("\"array\"") {
            continue;
        }
        if name == "union" && types.contains("\"day\"") && kind(atomic) != "m" {
            continue;
        }
        // Too large for the floats of a vector.
        if name.contains("vector") && atomic.to_string().contains("e+") {
            continue;
        }
        let refused_nil = expected["error"][0]["message"] == "no nil values"
            && types.contains("[\"nil_items?\",true]");
        if raised
            || refused_nil
            || has_bytes
            || has_map
            || is_union && actual.get("error").is_some()
        {
            continue;
        }
        check("atomic", &|| atomic.to_string(), expected, actual);
    }
}
fn has_blank(value: &Json) -> bool {
    value.to_string().replace("\\\"", "\"").contains("\"\"")
}
fn kind(value: &Json) -> String {
    match value {
        Json::Object(object) => object.keys().next().unwrap().clone(),
        Json::Null => "nil".into(),
        Json::Bool(_) => "bool".into(),
        Json::Number(number) if number.is_f64() => "float".into(),
        Json::Number(_) => "int".into(),
        Json::String(_) => "string".into(),
        Json::Array(_) => "list".into(),
    }
}
/// Without the number in the name of the resource.
fn plain(result: &Json) -> Json {
    match result {
        Json::String(text) => match text.split_once("Types.Thing") {
            Some((start, rest)) => {
                let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
                plain(&json!(format!("{start}Thing{rest}")))
            }
            None => result.clone(),
        },
        Json::Array(items) => items.iter().map(plain).collect(),
        Json::Object(object) => {
            object.iter().map(|(name, value)| (name.clone(), plain(value))).collect()
        }
        _ => result.clone(),
    }
}
/// Compares what the actions of a group do.
pub fn actions(input: &Json, index: usize, expected: &Json, report: &mut Report) {
    if expected.get("unusable").is_some() {
        return;
    }
    let actual = super::actions::group(input, index);
    let name = match &input["type"] {
        Json::String(name) => name.clone(),
        other => other.to_string(),
    };
    let types = format!("{name} {}", input["constraints"]);
    // The other comparison is about constraints.
    if expected.get("invalid").is_some() || actual.get("invalid").is_some() {
        return;
    }
    let results =
        [expected, &actual].map(|it| it["values"].as_array().cloned().unwrap_or_default());
    let values = input["values"].as_array().into_iter().flatten();
    // The value before an update may already be another one.
    let mut same_before = !types.contains("[\"nil_items?\",true]");
    for ((value, expected), actual) in values.zip(&results[0]).zip(&results[1]) {
        // ETS can not read anything there when it can not read one of the records.
        let is_readable = !expected.to_string().contains("InvalidStoredData");
        if !is_readable && actual["create"].get("error").is_none() {
            return;
        }
        report.inputs += 1;
        // The variables of the message are also put into the value.
        let has_variable = value.to_string().contains("%{");
        if has_variable || is_different(input, &name, value) {
            same_before = false;
            continue;
        }
        for action in ["create", "stored", "argument", "changed", "update", "atomic", "echo"] {
            report.results += 1;
            let get = |result: &Json| match action {
                "stored" if result.get("stored").is_none() => result["create"].clone(),
                "changed" => result["update"]["changed"].clone(),
                "update" => result["update"]["result"].clone(),
                action => result[action].clone(),
            };
            // Raised while it made the changeset.
            let raised = expected["update"].get("raise").is_some();
            let merges = ["Address", "Person", "union"].iter().any(|it| types.contains(it));
            // Encrypted resources are never equal there, because of their metadata.
            let changes = types.contains("encrypted") && merges;
            let unknown = !same_before && (merges || action == "changed") || changes;
            if raised && action == "changed"
                || unknown && ["changed", "update", "atomic"].contains(&action)
            {
                continue;
            }
            let (expected, actual) = match action {
                // The constraints of encrypted values are not checked there in atomic updates. The
                // latest error comes first in bulk actions.
                "atomic" if name == "encrypted" => {
                    let mut expected = expected["create"].clone();
                    if let Some(Json::Array(errors)) = expected.get_mut("error") {
                        errors.reverse();
                    }
                    (expected, plain(&get(actual)))
                }
                "update" if raised => (expected["update"].clone(), get(actual)),
                _ => (get(expected), plain(&get(actual))),
            };
            // Reading crashes there for unions of structs and for keyword lists with resources,
            // and writing for vectors in unions. Keyword lists can not be `nil`, or be part of an
            // expression. Maps have no order, and dates have fields.
            let failed = expected["error"][0]["text"].as_str().unwrap_or_default();
            let crashes = expected["raise"] == "Ash.Error.Unknown"
                || expected["raise"] == "FunctionClauseError" && types.contains("_than\",null]")
                || types.contains("encrypted") && failed.starts_with("Failed to dump")
                || expected.get("raise").is_some()
                    && ["keyword", "Settings", "union"].iter().any(|it| types.contains(it));
            let has_map = name.contains("array") && value.to_string().contains("{\"m\":");
            if crashes {
                same_before = false;
                continue;
            }
            if has_other_atoms(value, &expected, &actual) {
                same_before = false;
                continue;
            }
            // Decimals like `0` and `0.0` are equal here, also in structs, so nothing changes.
            if ["changed", "update"].contains(&action) && has_equal_decimals(&expected, &actual) {
                same_before = false;
                continue;
            }
            if has_map && same_items(&expected, &actual) {
                continue;
            }
            if loses_errors(value, &expected, &actual) {
                continue;
            }
            if !same(&expected, &actual, &types) || !same_order(&expected, &actual, &types) {
                report.add(format!("{action} {name}"), || {
                    format!("{types} {value}\n  expected {expected}\n  got      {actual}")
                });
            }
        }
    }
}
