//! Results as JSON, like `Diff.Results` in `tools/differential/policies/support.exs` writes them.

use ash::page::{Page, Results};
use ash::prelude::*;
use ash::{AshError, Record, Value};
use chrono::Datelike;
use serde_json::{Value as Json, json};

fn name(atom: &Atom) -> String {
    let text = format!("{atom:?}");
    text.strip_prefix(':').unwrap_or(&text).to_owned()
}
fn key(value: &Value) -> String {
    match value {
        Value::Atom(atom) => name(atom),
        other => format!("{other:?}"),
    }
}
pub fn value(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(value) => json!(*value as i64),
        Value::Str(value) => json!(**value),
        Value::Float(value) => json!({ "f": format!("{value:?}") }),
        Value::Atom(atom) => json!({ "a": name(atom) }),
        Value::Decimal(value) => json!({ "d": value.normalized().to_plain_string() }),
        // The time of the test is not the same on both sides.
        Value::DateTime(at) if at.year() > 2024 => json!({ "at": "now" }),
        Value::DateTime(at) => json!({ "at": at.date_naive().to_string() }),
        Value::Range(range) => {
            let bound = |bound: &Option<Value>| match bound {
                Some(bound) => self::value(bound),
                None => Json::Null,
            };
            json!({ "period": [bound(&range.lower), bound(&range.upper)] })
        }
        Value::NotLoaded(value) => json!({ "nl": format!("{:?}", value.kind).to_lowercase() }),
        Value::ForbiddenField(value) => {
            json!({ "ff": format!("{:?}", value.field), "t": format!("{:?}", value.kind).to_lowercase() })
        }
        Value::Record(value) => record(value),
        Value::List(items) => items.iter().map(self::value).collect(),
        Value::Tuple(items) => json!({ "t": items.iter().map(self::value).collect::<Vec<_>>() }),
        Value::Map(map) => {
            let mut items: Vec<(String, Json)> =
                map.iter().map(|(k, v)| (key(k), self::value(v))).collect();
            items.sort_by(|left, right| left.0.cmp(&right.0));
            json!({ "m": items })
        }
        other => json!({ "x": format!("{other:?}") }),
    }
}
pub fn page(page: &Page) -> Json {
    json!({
        "page": page.results.iter().map(record).collect::<Vec<_>>(),
        "more": page.more,
        "limit": page.limit,
        "count": page.count,
    })
}
pub fn results(results: &Results) -> Json {
    match results {
        Results::List(records) => records.iter().map(record).collect(),
        Results::Page(result) => page(result),
    }
}
/// Fields that are not loaded are left out.
pub fn record(record: &Record) -> Json {
    let resource = record.resource;
    let mut fields = serde_json::Map::new();
    for field in resource.fields() {
        let value = record.value(field.name());
        if !value.is_not_loaded() {
            fields.insert(field.name().to_string(), self::value(&value));
        }
    }
    let short = resource.name().rsplit('.').next().unwrap_or_default().to_owned();
    let mut json = json!({ "r": short, "v": fields });
    for (name, extra) in [("calcs", &record.calculations), ("aggs", &record.aggregates)] {
        if !extra.is_empty() {
            let items = extra.iter().map(|(k, v)| (key(k), value(v)));
            json[name] = Json::Object(items.collect());
        }
    }
    json
}

pub fn error(error: &AshError) -> Json {
    let class = ash::error::to_error_class(error.clone());
    let leaves: Vec<Json> = class.leaves().into_iter().map(leaf).collect();
    json!({ "class": class.class().as_str(), "errors": leaves })
}
fn leaf(error: &AshError) -> Json {
    let message = error.to_string();
    let mut json = json!({ "k": error.name(), "msg": message });
    if let Some(field) = error.get("field").filter(|field| !field.is_nil()) {
        json["field"] = format!("{field:?}").into();
    }
    if !error.path().is_empty() {
        json["path"] = format!("{:?}", Value::list(error.path().iter().cloned())).into();
    }
    // The message has the report as well, if the configuration allows that.
    if let Some(breakdown) = ash::policy::report::breakdown(error)
        && !message.contains(&breakdown.report(false))
    {
        json["report"] = breakdown.report(true).into();
    }
    json
}
