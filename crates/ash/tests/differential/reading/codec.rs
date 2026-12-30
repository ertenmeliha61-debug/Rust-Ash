//! Requests and results as JSON, in the format of `Q.Codec` in `tools/differential/reading/run.exs`.

use super::Layer;
use ash::__private as private;
use ash::expr::Template;
use ash::page::{Page, PageType, Results};
use ash::prelude::*;
use ash::value::{Bounds, CiString, Range};
use chrono::{Datelike, SecondsFormat, Timelike};
use serde_json::{Map as JsonMap, Value as Json, json};
use std::sync::LazyLock;

// Values

pub fn text(json: &Json) -> &str {
    json.as_str().unwrap_or_else(|| panic!("expected a string: {json}"))
}
pub fn items(json: &Json) -> &[Json] {
    json.as_array().unwrap_or_else(|| panic!("expected a list: {json}"))
}
pub fn atoms(json: &Json) -> Vec<Atom> {
    items(json).iter().map(|name| Atom::new(text(name))).collect()
}
pub fn count(json: &Json) -> usize {
    json.as_u64().unwrap_or_else(|| panic!("expected a number: {json}")) as usize
}
/// `[[key, value], ..]`
fn pairs(json: &Json) -> impl Iterator<Item = (&Json, &Json)> {
    items(json).iter().map(|pair| (&pair[0], &pair[1]))
}

pub fn decode(json: &Json, layer: Layer) -> Value {
    match json {
        Json::Null => Value::Nil,
        Json::Bool(value) => (*value).into(),
        Json::Number(number) => match number.as_i64() {
            Some(int) => int.into(),
            None => number.as_f64().unwrap().into(),
        },
        Json::String(text) => text.into(),
        Json::Array(items) => Value::list(items.iter().map(|item| decode(item, layer))),
        Json::Object(object) => {
            let (tag, json) = object.iter().next().unwrap();
            match tag.as_str() {
                "a" => Value::atom(text(json)),
                "d" => Value::decimal(ash::value::decimal::parse(text(json)).unwrap()),
                "date" => Value::Date(text(json).parse().unwrap()),
                "dt" => Value::DateTime(text(json).parse().unwrap()),
                "ci" => CiString::new(text(json)).into(),
                "dur" => ash::value::iso8601::parse_duration(text(json)).unwrap().into(),
                "range" => {
                    let bounds = Bounds::parse(text(&json[2])).unwrap();
                    let range = Range::new(decode(&json[0], layer), decode(&json[1], layer));
                    range.with_bounds(bounds).into()
                }
                "t" => Value::tuple(items(json).iter().map(|item| decode(item, layer))),
                "m" => Value::map(
                    pairs(json).map(|(k, v)| (decode(k, layer), decode(v, layer))).collect(),
                ),
                "k" => Value::keyword(Keyword(
                    pairs(json).map(|(k, v)| (Atom::new(text(k)), decode(v, layer))).collect(),
                )),
                "e" => Value::expr(expr(json, layer)),
                "res" => layer.resource(text(json)).into(),
                "new" => {
                    let Value::Map(fields) = decode(&json[1], layer) else { panic!("no fields") };
                    Record::build(layer.resource(text(&json[0])), (*fields).clone()).into()
                }
                _ => panic!("unknown value: {tag}"),
            }
        }
    }
}

// Expressions

pub fn expr(json: &Json, layer: Layer) -> Expr {
    let node = items(json);
    let inner = |index: usize| expr(&node[index], layer);
    let path = |index: usize| {
        let path = items(&node[index]).iter();
        path.map(text).collect::<Vec<_>>()
    };
    match text(&node[0]) {
        "v" => Expr::value(decode(&node[1], layer)),
        "ref" => Expr::related_field(&path(1), text(&node[2])),
        "op" => Expr::op(text(&node[1]), inner(2), inner(3)),
        "and" => private::and(inner(1), inner(2)),
        "or" => private::or(inner(1), inner(2)),
        "not" => private::not(inner(1)),
        "parent" => Expr::parent(inner(1)),
        "list" => private::expr_list(items(&node[1]).iter().map(|e| expr(e, layer)).collect()),
        "arg" => Expr::arg(text(&node[1])),
        "actor" => Expr::actor(text(&node[1])),
        "context" => Expr::context(text(&node[1])),
        "tenant" => Expr::Template(Template::Tenant),
        "combinations" => Expr::Template(Template::Combinations(Atom::new(text(&node[1])))),
        "if" => Expr::call("if", vec![inner(1), inner(2), inner(3)]),
        "exists" => private::exists(atoms(&node[1]), atoms(&node[2]), None, inner(3)),
        "exists_in" => {
            let resource = layer.reference(text(&node[1]));
            private::exists(vec![], vec![], Some(resource), inner(2))
        }
        "path" => {
            let keys = items(&node[2]).iter().map(|key| Expr::value(decode(key, layer)));
            private::get_path(inner(1), keys.collect())
        }
        "call" => {
            let args = items(&node[3]).iter().map(|e| expr(e, layer)).collect();
            let named: Vec<_> = pairs(&node[4])
                .map(|(name, value)| (Atom::new(text(name)), expr(value, layer)))
                .collect();
            let named = (!named.is_empty()).then_some(named);
            private::call(&path(1), text(&node[2]), args, named)
        }
        "kw" => {
            let pair = |(name, value): (&Json, &Json)| {
                (Atom::new(text(name)), Value::expr(expr(value, layer)))
            };
            Expr::value(Value::keyword(Keyword(pairs(&node[1]).map(pair).collect())))
        }
        "res" => Expr::resource(layer.reference(text(&node[1]))),
        kind => panic!("unknown expression: {kind}"),
    }
}

// Results

pub fn encode(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(value) => json!(*value as i64),
        Value::Float(value) => json!({ "f": value }),
        Value::Str(value) => json!(clean(value)),
        Value::Atom(value) => json!({ "a": clean(value.as_str()) }),
        Value::Decimal(value) => json!({ "d": ash::value::decimal::to_string(value) }),
        Value::Date(value) if (2026..=2080).contains(&value.year()) => json!({ "date": "today" }),
        Value::Date(value) => json!({ "date": value.to_string() }),
        // Calculated from the current time
        Value::DateTime(value) if (2026..=2080).contains(&value.year()) => json!({ "dt": "now" }),
        Value::DateTime(value) => {
            let format =
                if value.nanosecond() == 0 { SecondsFormat::Secs } else { SecondsFormat::Micros };
            json!({ "dt": value.to_rfc3339_opts(format, true) })
        }
        Value::Range(range) if range.empty => json!({ "range": [] }),
        Value::Range(range) => {
            let bound = |bound: &Option<Value>| bound.as_ref().map(encode);
            json!({ "range": [bound(&range.lower), bound(&range.upper), range.bounds.as_str()] })
        }
        Value::CiString(value) => json!({ "ci": value.as_str() }),
        Value::NotLoaded(_) => json!({ "not_loaded": true }),
        Value::ForbiddenField(field) => json!({ "forbidden": { "a": field.field.as_str() } }),
        Value::List(list) => list.iter().map(encode).collect(),
        Value::Tuple(list) => json!({ "t": list.iter().map(encode).collect::<Json>() }),
        Value::Keyword(keyword) => {
            keyword.iter().map(|(k, v)| json!({ "t": [{ "a": k.as_str() }, encode(v)] })).collect()
        }
        Value::Map(map) => json!({ "m": encode_map(map) }),
        Value::Union(union) => json!({ "u": [union.type_name.as_str(), encode(&union.value)] }),
        Value::Record(record) => encode_record(record),
        value => match value.as_page() {
            Some(page) => encode_page(page),
            None => json!({ "other": clean(&format!("{value:?}")) }),
        },
    }
}
fn encode_map(map: &Map) -> Json {
    map.iter().map(|(key, value)| json!([encode(key), encode(value)])).collect()
}
pub fn encode_records(records: &[Record]) -> Json {
    records.iter().map(encode_record).collect()
}
pub fn encode_results(results: &Results) -> Json {
    match results.page() {
        Some(page) => encode_page(page),
        None => encode_records(results),
    }
}
pub fn encode_page(page: &Page) -> Json {
    let mut json = json!({
        "limit": page.limit,
        "count": page.count,
        "more": page.more,
        "results": encode_records(&page.results),
    });
    match page.type_ {
        PageType::Offset => {
            json["page"] = json!("offset");
            json["offset"] = json!(page.offset);
        }
        PageType::Keyset => {
            json["page"] = json!("keyset");
            json["before"] = json!(page.before);
            json["after"] = json!(page.after);
        }
    }
    json
}
pub fn encode_record(record: &Record) -> Json {
    let loaded = record.fields.iter().filter(|(_, value)| !value.is_not_loaded());
    let fields: JsonMap<_, _> =
        loaded.map(|(name, value)| (name.to_string(), encode(value))).collect();
    let mut json = json!({ "r": clean(&format!("{:?}", record.resource)), "f": fields });
    for name in ["keyset", "tenant", "as_of"] {
        if let Some(value) = record.get_metadata(name) {
            json[name] = encode(value);
        }
    }
    let names = |value: &Value| {
        let mut names: Vec<String> =
            value.clone().wrap_list().iter().map(Value::to_string).collect();
        names.sort();
        names.join(" ")
    };
    // Only if it is not everything
    let default = names(&Value::list(record.resource.selected_by_default_attribute_names()));
    let selected = record.get_metadata("selected").map_or(default.clone(), names);
    if selected != default {
        json["selected"] = selected.into();
    }
    for (name, map) in [("calculations", &record.calculations), ("aggregates", &record.aggregates)]
    {
        if !map.is_empty() {
            json[name] = json!({ "m": encode_map(map) });
        }
    }
    json
}
pub fn encode_error(error: &AshError) -> Json {
    if error.kind() == ErrorKind::MultipleResults && !error.get("query").is_none_or(Value::is_nil) {
        // The original shows the query with syntax colors.
        return encode_error(&error.clone().with("query", Value::Nil));
    }
    if error.is_class() {
        let errors: Json = error.errors().iter().map(encode_error).collect();
        return json!({ "class": error.class().as_str(), "errors": errors });
    }
    let mut crumbs = error.data().bread_crumbs.clone();
    crumbs.dedup();
    json!({
        "kind": error.name(),
        "class": error.class().as_str(),
        "path": error.path().iter().map(encode).collect::<Json>(),
        "field": error.get("field").map(encode),
        "message": clean(&error.message_text()),
        "crumbs": crumbs.iter().map(|crumb| clean_crumb(crumb)).collect::<Json>(),
    })
}
/// Without the expression, which is shown in another way.
fn clean_crumb(crumb: &str) -> String {
    let building = "Building expression for calculation";
    if crumb.starts_with(building) { building.to_owned() } else { clean(crumb) }
}
/// Without the names of modules, which are different.
pub fn clean(text: &str) -> String {
    static NAMES: LazyLock<regex::Regex> = LazyLock::new(|| {
        let test = "differential::(?:reading::(?:ets|mnesia)|stories::support)::";
        regex::Regex::new(&format!(r"{test}|\bQ\.[A-Z]\w*\.\b")).unwrap()
    });
    NAMES.replace_all(text, "").into_owned()
}
