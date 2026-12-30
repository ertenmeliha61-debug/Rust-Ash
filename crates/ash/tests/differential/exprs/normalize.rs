//! Comparison of results, except for what can not be equal, and the differences that
//! `docs/porting.md` lists.

use super::codec;
use super::sample::Facts;
use ash::filter::{HydrateContext, hydrate_refs};
use serde_json::{Value as Json, json};

pub enum Outcome {
    Same,
    /// Different on purpose, or because the original crashes.
    Expected(&'static str),
    Different(String),
}

/// Compares the recorded result of a case with the one of `run`.
pub fn compare(case: &Json, run: &dyn Fn(&Json) -> Json) -> Outcome {
    let (expected, actual) = (&case["result"], &run(case));
    if actual != "panicked" {
        if same(case, expected, actual) {
            return Outcome::Same;
        }
        if let Some(reason) = expected_difference(case, expected, actual) {
            return Outcome::Expected(reason);
        }
        // The original reads an `exists` that only contains another one as a single one, in which
        // `parent` has another meaning.
        let mut folded = with_folded_exists(case);
        folded["result"] = expected.clone();
        if folded != *case && !matches!(compare(&folded, run), Outcome::Different(_)) {
            return Outcome::Expected("an exists that only contains another one is folded");
        }
    }
    let mut input = case.clone();
    input.as_object_mut().unwrap().remove("result");
    let (expected, actual) = (normalized(expected), normalized(actual));
    Outcome::Different(format!("input:    {input}\noriginal: {expected}\nport:     {actual}"))
}

fn same(case: &Json, expected: &Json, actual: &Json) -> bool {
    if let (Some(expected), Some(actual)) = (expected.get("error"), actual.get("error")) {
        return same_errors(expected, actual);
    }
    match case["op"].as_str() {
        // Simplification is an implementation detail, but may not change the meaning.
        Some("solve") => {
            expected["satisfiable"] == actual["satisfiable"]
                && equivalent(&expected["simplified"], &actual["simplified"])
        }
        Some("scenarios") => {
            let formula = |scenarios: &Json| {
                let all = |op: &str, neutral: bool, parts: Vec<Json>| {
                    parts.into_iter().reduce(|l, r| json!([op, l, r])).unwrap_or(json!(neutral))
                };
                let literal = |literal: &Json| match literal[1].as_bool().unwrap() {
                    true => literal[0].clone(),
                    false => json!(["not", literal[0]]),
                };
                let scenario = |scenario: &Json| {
                    all("and", true, scenario.as_array().unwrap().iter().map(literal).collect())
                };
                all("or", false, scenarios.as_array().unwrap().iter().map(scenario).collect())
            };
            equivalent(&formula(&expected["scenarios"]), &formula(&actual["scenarios"]))
        }
        _ => normalized(expected) == normalized(actual),
    }
}
fn same_errors(expected: &Json, actual: &Json) -> bool {
    let (Some(expected), Some(actual)) = (expected.as_array(), actual.as_array()) else {
        return false;
    };
    let same = |(expected, actual): (&Json, &Json)| {
        let message = |error: &Json| text(error["message"].as_str().unwrap_or_default());
        let (left, right) = (message(expected), message(actual));
        // Maps are shown in another order.
        let is_map = left.contains("%{") && letters(&json!(left)) == letters(&json!(right));
        if left != right && !is_map {
            return false;
        }
        // Plain texts become errors of class unknown.
        let is_text = expected.get("kind").is_none();
        // The path is added by the query, unless the sort can not be read at all.
        let path = expected["path"] != json!([{"a": "sort"}]) || actual.get("path").is_some();
        let fields = ["kind", "class", "field", "path"];
        let fields = &fields[..if path { 4 } else { 3 }];
        is_text || fields.iter().all(|field| expected.get(field) == actual.get(field))
    };
    expected.len() == actual.len() && expected.iter().zip(actual).all(same)
}

fn normalized(json: &Json) -> Json {
    match json {
        Json::Object(object) if object.contains_key("error") => {
            let errors = object["error"].as_array().unwrap().iter();
            errors.map(|error| json!(text(error["message"].as_str().unwrap_or_default()))).collect()
        }
        // The arguments of custom expressions name types in other ways.
        Json::Object(object) if object.len() == 1 && object.contains_key("type") => {
            json!({"a": object["type"]})
        }
        // The list may come from a set.
        Json::Object(object)
            if object.contains_key("function") && is_one_of(&object["function"]) =>
        {
            let mut items: Vec<Json> = object["function"][1].as_array().unwrap().clone();
            sort_list(&mut items[2]);
            json!({"one_of": normalized(&items.into())})
        }
        Json::Object(object) if object.contains_key("custom") => {
            let mut parts = object["custom"].clone();
            if is_one_of(&parts[1]["function"]) {
                sort_list(&mut parts[0][1]);
            }
            json!({"custom ": normalized(&parts)})
        }
        Json::Object(object) => {
            // Sets are sorted, but by the text of values that are made equal here.
            if let Some([name, field, Json::Array(items)]) = operator(json)
                && name == "in"
            {
                let mut items: Vec<Json> = items.iter().map(normalized).collect();
                items.sort_by_key(Json::to_string);
                return json!({"operator": ["in", normalized(field), items]});
            }
            let field = |(name, value): (&String, &Json)| {
                let value = match value {
                    Json::String(value) if name == "text" || name == "message" => {
                        json!(text(value))
                    }
                    value => normalized(value),
                };
                (name.clone(), value)
            };
            Json::Object(object.iter().map(field).collect())
        }
        Json::Array(items) => {
            // The constraints of lists have their defaults here.
            let is_default = |json: &&Json| {
                [":empty_values", ":nil_items?", ":remove_nil_items?"]
                    .iter()
                    .any(|name| *json == name)
            };
            items.iter().filter(|json| !is_default(json)).map(normalized).collect()
        }
        Json::String(text)
            if text.starts_with('-')
                && text.split('E').next().unwrap().trim_matches(['-', '0', '.']).is_empty() =>
        {
            json!(text[1..])
        }
        // Datetimes do not remember their precision.
        Json::String(text) => match text.split_once('.') {
            Some((start, rest))
                if text.starts_with(|c: char| c.is_ascii_digit()) && text.contains(':') =>
            {
                let end = rest.trim_start_matches(|c: char| c.is_ascii_digit());
                let fraction = rest[..rest.len() - end.len()].trim_end_matches('0');
                let dot = if fraction.is_empty() { "" } else { "." };
                json!(format!("{start}{dot}{fraction}{end}"))
            }
            _ => json!(text),
        },
        other => other.clone(),
    }
}
/// The name and the operands of an operator.
fn operator(json: &Json) -> Option<&[Json]> {
    json.get("operator")?.as_array().map(Vec::as_slice)
}
fn with_folded_exists(json: &Json) -> Json {
    match json {
        Json::Object(object) => {
            let field = |(name, json): (&String, &Json)| (name.clone(), with_folded_exists(json));
            let object: serde_json::Map<String, Json> = object.iter().map(field).collect();
            folded_exists(&object).unwrap_or(Json::Object(object))
        }
        Json::Array(items) => items.iter().map(with_folded_exists).collect(),
        other => other.clone(),
    }
}
fn folded_exists(object: &serde_json::Map<String, Json>) -> Option<Json> {
    let [path, inner, at_path @ ..] = &object.get("exists")?.as_array()?[..] else { return None };
    let [inner_path, inner] = &inner.get("exists")?.as_array()?[..] else { return None };
    let path = [path, inner_path].iter().flat_map(|p| p.as_array().unwrap()).cloned().collect();
    let parts = [&[path, inner.clone()], at_path].concat();
    Some(json!({"exists": parts}))
}
/// How expressions are shown differs in spaces, in parentheses, which are only there when they are
/// needed, and in the syntax of `if`, which is the one of `expr!`.
fn text(text: &str) -> String {
    if text.contains("cond do") || text.contains("required!(") {
        return CONDITIONS.into();
    }
    let text = text.replace(r#", __meta__: #Ecto.Schema.Metadata<:built, "">"#, "");
    let text = without_precision(&text.replace(", action: :read", ""));
    // Decimals have no negative zero.
    let text = text.replace("\"-0E", "\"0E").replace("\"-0\"", "\"0\"");
    let line = |line: &str| {
        let (line, block) = match line.trim() {
            "else" => ("}else", "{"),
            line => line.strip_suffix(" do").map_or((line, ""), |line| (line, "{")),
        };
        match line.strip_prefix("end") {
            Some(rest) if !rest.starts_with(|c: char| c.is_alphanumeric()) => {
                format!("}}{rest}{block}")
            }
            _ => format!("{line}{block}"),
        }
    };
    let lines: String = text.lines().map(line).collect();
    lines.chars().filter(|c| !c.is_whitespace() && !matches!(c, '(' | ')')).collect()
}

fn is_one_of(function: &Json) -> bool {
    function[0] == "fragment" && function[1][0]["fn"][0] == "one_of"
}
fn sort_list(json: &mut Json) {
    if let Json::Array(items) = json {
        items.sort_by_key(Json::to_string);
    }
}

/// Drops zeros at the end of fractions of seconds.
fn without_precision(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(dot) = rest.find('.') {
        let (before, after) = rest.split_at(dot);
        let digits = after[1..].bytes().take_while(u8::is_ascii_digit).count();
        let (fraction, after) = after.split_at(1 + digits);
        let is_time = matches!(before.as_bytes(), [.., b':', a, b] if a.is_ascii_digit() && b.is_ascii_digit());
        result.push_str(before);
        result.push_str(match is_time {
            true => fraction.trim_end_matches('0').trim_end_matches('.'),
            false => fraction,
        });
        rest = after;
    }
    result + rest
}
/// Stands for the text of conditions in conditions, which are shown as `cond` in the original.
const CONDITIONS: &str = "conditions";

/// Whether two formulas have the same value for every assignment.
fn equivalent(left: &Json, right: &Json) -> bool {
    fn value(formula: &Json, assignment: u32) -> bool {
        match formula {
            Json::Bool(value) => *value,
            Json::Number(variable) => assignment >> variable.as_u64().unwrap() & 1 == 1,
            Json::Array(parts) => match (parts[0].as_str().unwrap(), &parts[1..]) {
                ("not", [inner]) => !value(inner, assignment),
                ("and", [l, r]) => value(l, assignment) && value(r, assignment),
                (_, parts) => value(&parts[0], assignment) || value(&parts[1], assignment),
            },
            other => panic!("not a formula: {other}"),
        }
    }
    (0..1 << 7).all(|assignment| value(left, assignment) == value(right, assignment))
}

/// The differences that are explained in `docs/porting.md`, or are not worth to be explained there.
fn expected_difference(case: &Json, expected: &Json, actual: &Json) -> Option<&'static str> {
    let error = &expected["error"][0];
    let message = error["message"].as_str().unwrap_or_default();
    let is_debugging = message.starts_with("Could not determine related resource for");
    match error["raised"].as_str() {
        Some("RuntimeError") | None if !message.starts_with("** (") && !is_debugging => {}
        _ => return Some("the original crashes"),
    }
    let has_ci = |json: &Json| {
        json["operator"][0] == "in" && contains(json, &|json| json.get("ci").is_some())
    };
    if contains(expected, &has_ci)
        && expected.get("error").is_none()
        && letters(&without_case(expected)) == letters(&without_case(actual))
    {
        return Some("texts that only differ in case are the same item of a set");
    }
    if contains(expected, &|json| {
        json["text"].as_str().is_some_and(|t| t.contains("#Inspect.Error"))
    }) {
        return Some("the original can not show the expression");
    }
    if normalized(expected) == json!([CONDITIONS]) && actual.get("error").is_some() {
        return Some("nested conditions are shown with cond");
    }
    let folded = |json: &Json| with_folded_exists(&without("text", json));
    if actual.get("error").is_none()
        && folded(expected) == folded(actual)
        && contains(expected, &|json| json.get("exists").is_some())
    {
        return Some("an exists that only contains another one is folded");
    }
    let other_message = actual["error"][0]["message"].as_str().unwrap_or_default();
    if other_message.contains(", ...]") {
        return Some("long lists in errors are cut off");
    }
    let reference = |message: &str| {
        let name = message.strip_prefix("Invalid reference ")?;
        name.split(' ').next().map(str::to_owned)
    };
    if reference(other_message).is_some()
        && expected.get("error").is_some()
        && reference(message) != reference(other_message)
    {
        return Some("another one of several errors");
    }
    if ["Must provide", "do not support the `uniq?`"].iter().any(|t| message.contains(t)) {
        return Some("the query of an inline aggregate is checked before its other options");
    }
    if message == ":invalid_duration" {
        return Some("another message for invalid durations");
    }
    if message.contains("time_zone_not_found") {
        return Some("another message for invalid time zones");
    }
    let is_inline =
        |json: &Json| json["aggregate"][1].as_str().is_some_and(|name| name.contains('('));
    // The types of averages, and of aggregates without a field, are only known here.
    let mut actual_type = actual.clone();
    if expected["type"].is_null() && is_inline(&expected["expr"]) {
        actual_type["type"] = Json::Null;
    }
    let actual_type = &actual_type;
    if contains(expected, &is_inline)
        && normalized(&without_inline_options(expected))
            == normalized(&without_inline_options(actual_type))
    {
        return Some("inline aggregates in input are input, and are named by all of their options");
    }
    let op = case["op"].as_str().unwrap();
    match op {
        "subset" => {
            let (filters, exprs) = (Facts::collect(case, true)?, Facts::collect(case, false)?);
            let compares_fields = |json: &Json| {
                json["op"].as_array().is_some_and(|op| is_ref(&op[1]) && is_ref(&op[2]))
            };
            if contains(case, &compares_fields) {
                return Some("the original takes fields for values");
            }
            let is_better = ["strict", "subset", "superset", "equivalent"].iter().all(|relation| {
                let (expected, actual) = (&expected[relation], &actual[relation]);
                let facts = if *relation == "strict" { &filters } else { &exprs };
                let was_wrong = || !facts.allow(relation, expected) || facts.are_empty(relation);
                expected == actual
                    || (facts.allow(relation, actual) && (!expected.is_boolean() || was_wrong()))
            });
            is_better.then_some("the original knows less about how predicates relate")
        }
        "hydrate"
            if expected["type"][1] == json!([":items"])
                && without("type", expected) == without("type", actual) =>
        {
            Some("the original mixes up the constraints of lists and items")
        }
        "parse" | "inspect" if calls_function_on_related(&case["filter"]) => {
            Some("the original does not apply functions in statements to related records")
        }
        "parse"
            if contains(&case["filter"], &has_empty_not)
                && letters(&normalized(expected)) == letters(&normalized(actual)) =>
        {
            Some("a not without predicates changes the order of the others")
        }
        "parse" | "inspect"
            if is_struct(&case["filter"]) || contains(&case["filter"], &has_struct_statement) =>
        {
            Some("the original takes every struct for a record")
        }
        "read"
            if other_message.starts_with("Invalid filter value `")
                && contains(&case["filter"], &is_struct) =>
        {
            Some("the original takes every struct for a record")
        }
        "read"
            if actual.get("error").is_some()
                && expected.get("error").is_some()
                && contains(&case["load"], &|name| name == "strict" || name == "pointed") =>
        {
            Some("any of several calculations that fail can be the first")
        }
        "parse" if case["filter"].as_array().is_some_and(|all| all.iter().any(is_ref)) => {
            Some("the original drops what comes before a boolean field")
        }
        "parse" | "inspect"
            if contains(&case["filter"], &|json| {
                json["exists"].as_array().is_some_and(|exists| exists[1].is_null())
            }) =>
        {
            Some("what is known to be nil is a statement that matches nothing")
        }
        "parse" | "inspect" | "combine"
            if contains(actual, &|json| {
                json["operator"][0] == "!=" && json["operator"][2].is_null()
            }) && contains(actual, &|json| json["operator"][0] == "in") =>
        {
            Some("nothing is different from nil, also when it is one of several values")
        }
        "parse" | "inspect" | "combine"
            if contains(actual, &|json| {
                json["operator"][0] == "in" && has_other_spelling(json)
            }) && contains(actual, &|json| {
                let is_equality = ["==", "!="].iter().any(|name| json["operator"][0] == *name);
                is_equality && has_other_spelling(&json["operator"][2])
            }) =>
        {
            Some("predicates are merged although their values are equal to others")
        }
        "parse" | "inspect"
            if contains(expected, &has_ci)
                && contains(expected, &|json| {
                    json["operator"][0] == "==" && json["operator"][2].get("ci").is_some()
                }) =>
        {
            Some("texts that only differ in case are the same item of a set")
        }
        "parse" | "inspect" | "combine"
            if contains(expected, &|json| {
                json["operator"][0] == "in" && has_datetimes(&json["operator"][2])
            }) && contains(expected, &|json| {
                json["operator"][0] == "==" && has_datetimes(&json["operator"][2])
            }) =>
        {
            Some("datetimes do not remember their precision")
        }
        "apply"
            if contains(&case["args"], &has_datetimes) && case["function"] == "string_length" =>
        {
            Some("datetimes do not remember their precision")
        }
        "parse" | "inspect" if joins_related_statements(&case["filter"]) => {
            Some("the original does not join statements about to-one relationships")
        }
        "types" | "inspect" if actual.get("error").or(expected.get("error")).is_some() => None,
        "inspect" => inspected_difference(case, expected, actual),
        "eval" if contains(&case["expr"], &is_related_calculation) => {
            Some("the original calculates related records with the fields of the record itself")
        }
        "eval"
            if expected == "unknown" && contains(&case["expr"], &|e| e.get("exists").is_some()) =>
        {
            Some("nothing exists in empty relationships")
        }
        "apply" if case["function"] == "type" && expected["value"].get("dt").is_some() => {
            Some("the original loses microseconds")
        }
        "apply" | "hydrate" | "eval" if contains(case, &goes_into_list) => {
            Some("paths can go into lists")
        }
        "types" => {
            let known =
                |types: &Json| types.as_array().is_some_and(|t| t.iter().all(|t| !t.is_null()));
            if expected["returns"].is_null() && known(&actual["types"]) {
                return Some("the original does not find the types of functions on lists");
            }
            if contains(expected, &|json| json == ":array") {
                return Some("the original does not find the types of functions on lists");
            }
            // The type of an item gets the constraints of the list.
            let of_list = |type_: &Json| type_[0].is_string() && type_[1] == json!([":items"]);
            let types = |json: &Json| {
                let mut types = json["types"].as_array().unwrap().clone();
                types.push(json["returns"].clone());
                types
            };
            let same = types(&normalized(expected)).iter().zip(types(&normalized(actual))).all(
                |(expected, actual)| {
                    *expected == actual || (of_list(expected) && expected[0] == actual[0])
                },
            );
            same.then_some("the original mixes up the constraints of lists and items")
        }
        "sort" if actual["error"][0]["kind"] == "Ash.Error.Query.InvalidSort" => {
            Some("the input of a sort is always checked")
        }
        _ => {
            let (expected, actual) = (normalized(expected), normalized(actual));
            let same = |field: &str| expected[field] == actual[field];
            if !expected["text"].is_null() && same("expr") && same("type") {
                let is_cond = expected["text"] == CONDITIONS;
                return if is_cond {
                    Some("nested conditions are shown with cond")
                } else if letters(&expected["text"]) == letters(&actual["text"]) {
                    Some("sets are shown in another order")
                } else {
                    None
                };
            }
            let is_literal = masked(&expected) == masked(&actual);
            let casted = matches!(op, "eval" | "combine" | "parse") && casts_literals(case);
            (is_literal || casted).then_some("== casts literals")
        }
    }
}

/// The differences in what is found in a filter.
fn inspected_difference(case: &Json, expected: &Json, actual: &Json) -> Option<&'static str> {
    let resolved = resolved(case);
    let has = |matches: &dyn Fn(&Json) -> bool| contains(&resolved, matches);
    let is_equality = |json: &Json| json["operator"][0] == "==";
    let has_equality = |json: &Json| contains(json, &is_equality);
    let is_related = |json: &Json| is_equality(json) && has_path(&json["operator"][1]);

    let not_simple = |json: &Json| {
        let inner = &json["not"];
        has_equality(inner) || contains(inner, &|j| j.get("and").or(j.get("not")).is_some())
    };
    let inside_of_call = |json: &Json| match operator(json) {
        Some(operands) => operands[1..].iter().any(has_equality),
        None => has_equality(&json["function"][1]),
    };
    let list_with_refs = |json: &Json| {
        json["operator"][0] == "in"
            && json["operator"][2].as_array().is_some_and(|items| {
                let is_field = |json: &Json| FIELDS.iter().any(|kind| json.get(kind).is_some());
                items.iter().any(|item| contains(item, &is_field))
            })
    };
    let crashes = expected["simple"]["error"][0]["raised"] == "FunctionClauseError";
    let is_error = |json: &Json| json["simple"].get("error").is_some();
    let reordered = is_error(expected)
        && letters(&normalized(&expected["simple"])) == letters(&normalized(&actual["simple"]));
    let is_cond = is_error(actual) && normalized(&expected["simple"]) == json!([CONDITIONS]);

    let explained: [(&[&str], bool, &str); 8] = [
        (
            &["refs", "expanded", "paths", "exists_paths"],
            has(&list_with_refs),
            "the original does not look for fields in lists",
        ),
        (&["simple", "lossy"], crashes, "the original crashes"),
        (&["simple"], is_cond, "nested conditions are shown with cond"),
        (&["simple"], reordered, "sets are shown in another order"),
        (
            &["simple", "lossy", "equal"],
            has(&not_simple),
            "the original looks for simple predicates in negations",
        ),
        (
            &["equal"],
            has(&inside_of_call),
            "the original looks for simple predicates in calls and alternatives",
        ),
        (
            &["equal"],
            has(&is_related),
            "the original does not look at the path of simple predicates",
        ),
        (&["simple", "lossy", "equal"], casts_literals(case), "== casts literals"),
    ];
    let (expected, actual) = (normalized(expected), normalized(actual));
    let different =
        expected.as_object()?.iter().filter(|(name, value)| masked(value) != masked(&actual[name]));
    let mut reason = "== casts literals";
    for (name, _) in different {
        let allows = |(names, applies, _): &&(&[&str], bool, &str)| {
            *applies && names.contains(&name.as_str())
        };
        reason = explained.iter().find(allows)?.2;
    }
    Some(reason)
}

/// The sorted letters of a text that shows sets, whose items have no order.
fn letters(json: &Json) -> Vec<char> {
    let mut letters: Vec<char> = json.to_string().chars().collect();
    letters.sort();
    letters
}
/// What the original does not know about inline aggregates, whose names have parentheses.
fn without_inline_options(json: &Json) -> Json {
    match json {
        Json::Object(object) => {
            if let Some([path, Json::String(name), _]) =
                object.get("aggregate").and_then(Json::as_array).map(Vec::as_slice)
                && name.contains('(')
            {
                let name = name.replace("include_nil?: true, ", "");
                let name = name.replace(", include_nil?: true", "");
                let name = name.replace("[include_nil?: true]", "");
                return json!({"aggregate": [path, text(&name)]});
            }
            let fields =
                object.iter().map(|(name, json)| (name.clone(), without_inline_options(json)));
            Json::Object(fields.collect())
        }
        Json::Array(items) => items.iter().map(without_inline_options).collect(),
        other => other.clone(),
    }
}
/// Whether a path has an index, or starts at a list.
fn goes_into_list(json: &Json) -> bool {
    let args = match json["call"][0] == "get_path" {
        true => &json["call"][1],
        false if json["function"] == "get_path" => &json["args"],
        false => return false,
    };
    let is_list = |name: &str| args[0]["ref"][1] == name;
    args[0].is_array()
        || args[0].get("kw").is_some()
        || ["tags", "nums", "atoms", "child_names"].into_iter().any(is_list)
        || contains(&args[1], &Json::is_number)
}
/// What a resolved ref can be.
const FIELDS: [&str; 3] = ["field", "calculation", "aggregate"];

fn is_ref(json: &Json) -> bool {
    json.get("ref").is_some()
}
fn has_path(field: &Json) -> bool {
    FIELDS.iter().any(|kind| field[kind][0].as_array().is_some_and(|path| !path.is_empty()))
}
/// A normalized result without one of its fields.
fn without(field: &str, json: &Json) -> Json {
    let mut json = normalized(json);
    if let Some(object) = json.as_object_mut() {
        object.remove(field);
    }
    json
}
/// Whether there are maps or durations, which can be equal without being the same.
fn has_other_spelling(json: &Json) -> bool {
    contains(json, &|json| json.get("m").is_some() || json.get("dur").is_some())
}
/// Whether datetimes that only differ in their precision could be in a set.
fn has_datetimes(json: &Json) -> bool {
    contains(json, &|json| ["dt", "ndt"].iter().any(|kind| json.get(kind).is_some()))
}
/// Sets of case insensitive texts keep all spellings in the original.
fn without_case(json: &Json) -> Json {
    if let Some([name, field, Json::Array(items)]) = operator(json)
        && name == "in"
    {
        let fold = |item: &Json| match item["ci"].as_str() {
            Some(text) => json!({"ci": text.to_lowercase()}),
            None => item.clone(),
        };
        return json!({"operator": [name, field, codec::set(items.iter().map(fold))]});
    }
    match json {
        Json::Object(object) if object.contains_key("error") => json!("error"),
        Json::Object(object) => {
            let fields = object.iter().filter(|(name, _)| *name != "text");
            Json::Object(fields.map(|(name, json)| (name.clone(), without_case(json))).collect())
        }
        Json::Array(items) => items.iter().map(without_case).collect(),
        other => other.clone(),
    }
}
fn is_related_calculation(json: &Json) -> bool {
    let names = ["shout", "nested", "off", "sum", "double", "positive", "glue", "plus", "whisper"];
    let is_related = json["ref"][0].as_array().is_some_and(|path| !path.is_empty());
    is_related && names.iter().any(|name| json["ref"][1] == *name)
}
/// The keys and values of a map or keyword list.
fn pairs(json: &Json) -> impl Iterator<Item = (&str, &Json)> {
    let pairs = json.get("kw").or(json.get("m")).and_then(Json::as_array);
    pairs.into_iter().flatten().filter_map(|pair| {
        let name = pair[0].get("a").unwrap_or(&pair[0]);
        Some((name.as_str()?, &pair[1]))
    })
}
const TO_ONE: [&str; 5] = ["parent", "owner", "keeper", "first_child", "locked"];
const TO_MANY: [&str; 4] = ["children", "grandchildren", "friends", "things"];
fn has_empty_not(json: &Json) -> bool {
    pairs(json).any(|(name, value)| {
        let items = value.get("m").or(value.get("kw")).unwrap_or(value);
        name == "not" && items.as_array().is_some_and(Vec::is_empty)
    })
}
/// Whether a statement, or one in a list of them, is a struct that is not a record.
fn is_struct(json: &Json) -> bool {
    let structs = ["d", "ci", "date", "time", "ndt", "dt", "dur", "meta", "money"];
    let mut items = json.as_array().into_iter().flatten().chain([json]);
    items.any(|json| structs.iter().any(|kind| json.get(kind).is_some()))
}
fn has_struct_statement(json: &Json) -> bool {
    let mut operands = ["and", "or", "not"].iter().filter_map(|name| json.get(name));
    operands.any(is_struct)
        || is_struct(&json["exists"][1])
        || pairs(json).any(|(name, statement)| {
            [&TO_ONE[..], &TO_MANY, &["and", "or", "not"]].concat().contains(&name)
                && is_struct(statement)
        })
}

fn contains(json: &Json, matches: &dyn Fn(&Json) -> bool) -> bool {
    matches(json)
        || match json {
            Json::Object(object) => object.values().any(|json| contains(json, matches)),
            Json::Array(items) => items.iter().any(|json| contains(json, matches)),
            _ => false,
        }
}
/// Whether there is an `and`, `or` or `not` in a statement about a relationship to the primary key
/// of another record, or another statement next to it, which the original then repeats.
fn joins_related_statements(filter: &Json) -> bool {
    contains(filter, &|json| {
        pairs(json).any(|(name, statement)| {
            ["parent", "owner", "keeper"].contains(&name) && statement.is_object()
        })
    })
}
/// Whether a statement about a relationship calls a function, as in `[children: [has: {tags, "a"}]]`.
fn calls_function_on_related(filter: &Json) -> bool {
    let is_call = |(name, args): (&str, &Json)| {
        ["contains", "has"].contains(&name) && args.get("t").is_some()
    };
    contains(filter, &|json| {
        pairs(json).any(|(name, statement)| {
            [&TO_ONE[..], &TO_MANY].concat().contains(&name)
                && contains(statement, &|json| pairs(json).any(is_call))
        })
    })
}

/// Leaves out what literals are compared with by `==`.
fn masked(json: &Json) -> Json {
    match json {
        Json::Object(object) => {
            if let Some([name, left, right]) = operator(json)
                && name == "=="
            {
                let is_field = |json: &Json| FIELDS.iter().any(|kind| json.get(kind).is_some());
                let mask = |json: &Json| if is_field(json) { json.clone() } else { json!("_") };
                if is_field(left) || is_field(right) {
                    return json!({"operator": ["==", mask(left), mask(right)]});
                }
            }
            let fields = object.iter().filter(|(name, _)| *name != "text");
            Json::Object(fields.map(|(name, json)| (name.clone(), masked(json))).collect())
        }
        Json::Array(items) => items.iter().map(masked).collect(),
        other => other.clone(),
    }
}
/// Whether `==` compares a field with something that is not in the input.
fn casts_literals(case: &Json) -> bool {
    fn values<'a>(json: &'a Json, found: &mut Vec<&'a Json>) {
        found.push(json);
        match json {
            Json::Object(object) => object.values().for_each(|json| values(json, found)),
            Json::Array(items) => items.iter().for_each(|json| values(json, found)),
            _ => {}
        }
    }
    fn compared<'a>(json: &'a Json, found: &mut Vec<&'a Json>) {
        match json {
            Json::Object(object) => {
                if let Some([name, left, right]) = operator(json)
                    && name == "=="
                {
                    let is_literal = |json: &&Json| {
                        json.as_object().is_none_or(|o| {
                            !["field", "calculation", "aggregate", "operator", "function"]
                                .iter()
                                .any(|kind| o.contains_key(*kind))
                        })
                    };
                    found.extend([left, right].into_iter().filter(is_literal));
                }
                object.values().for_each(|json| compared(json, found));
            }
            Json::Array(items) => items.iter().for_each(|json| compared(json, found)),
            _ => {}
        }
    }
    let mut given = vec![];
    values(case, &mut given);
    let resolved = resolved(case);
    let mut literals = vec![];
    compared(&resolved, &mut literals);
    let mut original = vec![];
    compared(&case["result"], &mut original);
    let is_castable = |json: &Json| json.is_string() || json.is_array() || json.get("m").is_some();
    literals.iter().any(|literal| !given.contains(literal))
        || original.iter().any(|literal| is_castable(literal) && !literals.contains(literal))
}
/// The expressions of a case with resolved names.
fn resolved(case: &Json) -> Json {
    ["expr", "filter", "left", "right"]
        .iter()
        .filter_map(|field| {
            let context = HydrateContext::new(codec::resource("Thing"));
            Some(match *field {
                "filter" => {
                    let filter = super::parse_filter(case, field).ok()?;
                    codec::encode_expr(&filter.expression?)
                }
                field => {
                    let expr = codec::expr(case.get(field)?);
                    codec::encode_expr(&hydrate_refs(&expr, &context).ok()?)
                }
            })
        })
        .collect()
}
