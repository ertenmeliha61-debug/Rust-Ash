//! Values as `encode.exs` writes them.

use super::error_json;
use ash::load::LoadStatement;
use ash::page::{Page, PageOpts, PageType, Results};
use ash::resource::{Accept, BulkStrategy};
use ash::{Atom, BulkResult, BulkStatus, Keyword, Map, Opts, Record, Resource, Result, Value};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;

thread_local! {
    static LOG: RefCell<Vec<Json>> = const { RefCell::new(vec![]) };
}
pub fn log(entry: Json) {
    LOG.with_borrow_mut(|log| log.push(entry));
}
pub fn take_log() -> Vec<Json> {
    LOG.take()
}

/// Atoms start with a colon, and records only have what is loaded.
pub fn encode(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(value) => json!(*value as i64),
        Value::Float(_) => json!({ "float": value.to_string() }),
        Value::Str(text) => json!(&**text),
        Value::Atom(name) => json!(format!("{name:?}")),
        Value::List(items) => items.iter().map(encode).collect(),
        Value::Tuple(items) => json!({ "tuple": items.iter().map(encode).collect::<Vec<_>>() }),
        Value::Keyword(items) => (items.iter())
            .map(|(name, value)| json!({ "tuple": [encode(&(*name).into()), encode(value)] }))
            .collect(),
        Value::Map(map) => map.iter().map(|(k, value)| (key(k), encode(value))).collect(),
        Value::NotLoaded(_) => json!("#not loaded"),
        Value::ForbiddenField(field) => json!(format!("#forbidden {}", field.field)),
        Value::CiString(_) => json!(format!("~i{value}")),
        Value::Decimal(_) => json!(format!("Decimal {value}")),
        Value::Date(_) => json!(format!("Date {value}")),
        Value::Time(_) => json!(format!("Time {value}")),
        Value::DateTime(_) => json!(format!("DateTime {value}")),
        Value::NaiveDateTime(_) => json!(format!("NaiveDateTime {value}")),
        Value::Struct(value) => {
            let fields = value.fields.iter();
            let mut fields: serde_json::Map<_, _> =
                fields.map(|(name, value)| (format!("{name:?}"), encode(value))).collect();
            fields.insert("__struct__".into(), value.name.to_string().into());
            fields.into()
        }
        Value::Record(record) => self::record(record),
        Value::Domain(domain) => json!(domain.name().to_string()),
        Value::Resource(resource) => json!(resource.name().to_string()),
        Value::Opaque(opaque) => match opaque.downcast_ref::<BulkResult>() {
            Some(result) => bulk(result),
            None => json!(format!("{value:?}")),
        },
        Value::Function(_) => json!("#function"),
        value => json!(format!("{value:?}")),
    }
}
fn key(key: &Value) -> String {
    match key {
        Value::Str(text) => text.to_string(),
        key => format!("{key:?}"),
    }
}
pub fn record(record: &Record) -> Json {
    let resource = record.resource;
    let names = (resource.attributes().iter().map(|a| a.name))
        .chain(resource.calculations().iter().map(|c| c.name))
        .chain(resource.aggregates().iter().map(|a| a.name))
        .chain(resource.relationships().iter().map(|r| r.name));
    let mut fields: serde_json::Map<_, _> = names
        .map(|name| (name, record.value(name)))
        .filter(|(_, value)| !value.is_not_loaded())
        .map(|(name, value)| (name.to_string(), encode(&value)))
        .collect();
    if !record.calculations.is_empty() {
        fields.insert("calculations".into(), encode(&record.calculations.clone().into()));
    }
    fields.insert("__struct__".into(), resource.name().to_string().into());
    fields.into()
}
pub fn bulk(result: &BulkResult) -> Json {
    // Only sorted when a bulk action was asked to do it
    let records = result.records.as_ref().map(|records| {
        let mut records: Vec<Json> = records.iter().map(record).collect();
        records.sort_by_key(|record| record["id"].to_string());
        records
    });
    let errors = result.errors.as_deref();
    json!({
        "status": match result.status {
            BulkStatus::Success => "success",
            BulkStatus::PartialSuccess => "partial_success",
            BulkStatus::Error => "error",
        },
        "error_count": result.error_count,
        "records": records,
        "errors": errors.map(|all| all.iter().map(error_json).collect::<Vec<_>>()),
    })
}
pub fn results(results: &Results) -> Json {
    match results {
        Results::List(records) => records.iter().map(record).collect(),
        Results::Page(page) => self::page(page),
    }
}
fn page(page: &Page) -> Json {
    let results: Vec<Json> = page.results.iter().map(record).collect();
    let mut json = json!({
        ":limit": page.limit, ":count": page.count, ":more?": page.more, "results": results,
    });
    if page.type_ == PageType::Offset {
        json[":offset"] = page.offset.into();
        json["__struct__"] = "Ash.Page.Offset".into();
    } else {
        json["__struct__"] = "Ash.Page.Keyset".into();
    }
    json
}
/// What a call returned, or that it panicked.
pub fn result(run: impl FnOnce() -> Result<Option<Value>>) -> Json {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(None)) => json!("ok"),
        Ok(Ok(Some(value))) => json!({ "ok": encode(&value) }),
        Ok(Err(error)) => json!({ "error": error_json(&error) }),
        Err(panic) => {
            let message = (panic.downcast_ref::<String>().cloned())
                .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
            json!({ "raised": { "text": message } })
        }
    }
}
/// The original raises some errors that are returned here.
pub fn same_result(original: &Json, port: &Json) -> bool {
    let text = |result: &Json, how: &str| result[how]["text"].as_str().map(str::to_owned);
    original == port
        || original["raised"].is_object()
            && text(original, "raised").is_some()
            && text(original, "raised") == text(port, "error")
}

/// Errors of a class in an order that does not depend on how they got there.
pub fn sort_errors(json: &mut Json) {
    match json {
        Json::Array(items) => items.iter_mut().for_each(sort_errors),
        Json::Object(fields) => {
            fields.values_mut().for_each(sort_errors);
            if let Some(Json::Array(errors)) = fields.get_mut("errors") {
                let text = |error: &Json| error["text"].as_str().map(str::to_owned);
                errors.sort_by_key(|error| (text(error), error["path"].to_string()));
            }
        }
        _ => {}
    }
}

/// Random identifiers get numbers, in the order in which they appear.
pub fn number_ids(json: &mut Json) {
    fn number(json: &mut Json, ids: &mut HashMap<String, String>) {
        static ID: LazyLock<regex::Regex> = LazyLock::new(|| {
            let pattern = "[0-9a-f]{8}-[0-9a-f]{4}-[47][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}";
            regex::Regex::new(pattern).unwrap()
        });
        match json {
            Json::String(text) if ID.is_match(text) => {
                let name = |found: &regex::Captures<'_>| {
                    if found[0].starts_with("00000000") {
                        return found[0].to_owned();
                    }
                    let next = format!("<id {}>", ids.len() + 1);
                    ids.entry(found[0].to_owned()).or_insert(next).clone()
                };
                *text = ID.replace_all(text, name).into_owned();
            }
            Json::Array(items) => items.iter_mut().for_each(|item| number(item, ids)),
            Json::Object(fields) => fields.values_mut().for_each(|value| number(value, ids)),
            _ => {}
        }
    }
    number(json, &mut HashMap::new());
}

/// JSON as values. Objects are maps with atoms as keys, and texts that start with a colon are atoms.
pub fn decode(json: &Json) -> Value {
    match json {
        Json::Null => Value::Nil,
        Json::Bool(value) => (*value).into(),
        Json::Number(number) => match number.as_i64() {
            Some(number) => number.into(),
            None => number.as_f64().unwrap().into(),
        },
        Json::String(text) => match text.strip_prefix(':') {
            Some(name) => Value::atom(name),
            None => text.as_str().into(),
        },
        Json::Array(items) => items.iter().map(decode).collect::<Vec<_>>().into(),
        Json::Object(fields) => {
            if let Some(strings) = fields.get("strings").and_then(Json::as_object) {
                return raw(strings, |name| name.into()).into();
            }
            raw(fields, |name| Atom::new(name).into()).into()
        }
    }
}
fn raw(fields: &serde_json::Map<String, Json>, name: impl Fn(&str) -> Value) -> Map {
    fields.iter().map(|(key, value)| (name(key), decode(value))).collect()
}
/// JSON as it is, like the input of a form.
pub fn params(json: &Json) -> Map {
    fn value(json: &Json) -> Value {
        match json {
            Json::Array(items) => items.iter().map(value).collect::<Vec<_>>().into(),
            Json::Object(fields) => fields
                .iter()
                .map(|(k, v)| (Value::from(k.as_str()), value(v)))
                .collect::<Map>()
                .into(),
            Json::String(text) => text.as_str().into(),
            other => decode(other),
        }
    }
    match value(json) {
        Value::Map(map) => Map::clone(&map),
        _ => Map::new(),
    }
}
/// The options of a call.
pub fn opts(json: &Json) -> Opts {
    let mut opts = Opts::new();
    for (name, value) in json.as_object().into_iter().flatten() {
        let flag = value.as_bool();
        opts = match name.as_str() {
            "actor" => opts.actor(decode(value)),
            "tenant" => opts.tenant(decode(value)),
            "authorize?" => opts.authorize(flag.unwrap()),
            "context" => opts.context(map(value)),
            "scope" => opts.scope(map(value)),
            "return_errors?" => opts.return_errors(flag.unwrap()),
            "return_records?" => opts.return_records(flag.unwrap()),
            "stop_on_error?" => opts.stop_on_error(flag.unwrap()),
            "notify?" => opts.notify(flag.unwrap()),
            "notification_metadata" => opts.notification_metadata(map(value)),
            "return_destroyed?" => opts.return_destroyed(flag.unwrap()),
            "stream?" => opts.stream(flag.unwrap()),
            "not_found_error?" => opts.not_found_error(flag.unwrap()),
            "private_arguments" => opts.private_arguments(map(value)),
            "bulk_options" => opts.bulk_options(self::opts(value)),
            "load" => opts.load(load(value)),
            "page" => opts.page(match flag {
                Some(_) => PageOpts::disabled(),
                None => PageOpts {
                    limit: value["limit"].as_u64().map(|n| n as usize),
                    offset: value["offset"].as_u64().map(|n| n as usize),
                    count: value["count"].as_bool(),
                    ..PageOpts::new()
                },
            }),
            "skip_unknown_inputs" => opts.skip_unknown_inputs(match value.as_str() {
                Some(_) => Accept::All,
                None => Accept::Names(vec!["nothing".into()]),
            }),
            "batch_size" => opts.batch_size(value.as_u64().unwrap() as usize),
            "strategy" => {
                let strategy = |name: &Json| match name.as_str().unwrap() {
                    ":atomic" => BulkStrategy::Atomic,
                    ":atomic_batches" => BulkStrategy::AtomicBatches,
                    _ => BulkStrategy::Stream,
                };
                let strategies: Vec<_> = value.as_array().unwrap().iter().map(strategy).collect();
                opts.strategy(&strategies)
            }
            other => panic!("unknown option {other}"),
        };
    }
    opts
}
/// Names, or an object with what to load on relationships.
pub fn load(json: &Json) -> LoadStatement {
    let value = match json.as_object() {
        Some(nested) => {
            let nested = nested.iter().map(|(name, load)| (Atom::new(name), decode(load)));
            Value::from(nested.collect::<Keyword>())
        }
        None => decode(json),
    };
    LoadStatement::from_value(&value).unwrap()
}
pub fn map(json: &Json) -> Map {
    match decode(json) {
        Value::Map(map) => Map::clone(&map),
        _ => Map::new(),
    }
}
/// The fields of a record, for `ash::seed`.
pub fn seeded(resource: Resource, json: &Json) -> Map {
    let cast = |(name, value): (&String, &Json)| {
        let attribute = resource.attribute(name.as_str()).unwrap();
        let value = decode(&json!({ "it": value })).field("it");
        let value =
            ash::types::cast_input(&attribute.type_, value, &attribute.constraints).unwrap();
        (Atom::new(name), value)
    };
    json.as_object().unwrap().iter().map(cast).collect()
}
/// Gives a resource that only one case uses the same name everywhere.
pub fn rename(json: &mut Json, name: &str) {
    match json {
        Json::String(text) if text.contains(name) => *text = text.replace(name, "Post"),
        Json::Array(items) => items.iter_mut().for_each(|item| rename(item, name)),
        Json::Object(fields) => fields.values_mut().for_each(|value| rename(value, name)),
        _ => {}
    }
}
