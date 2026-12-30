//! What seeds and generators make of input.

use super::terms::{decode, encode};
use super::{assert_none, lines};
use ash::{AshError, Map, Record, Resource, Result, Value, generator, opts, seed};
use serde_json::{Map as JsonMap, Value as Json, json};
use std::collections::BTreeMap;

const SAMPLES: usize = 300;

fn resource(case: &Json) -> Resource {
    match decode(&case["resource"]) {
        Value::Resource(resource) => resource,
        other => panic!("not a resource: {other:?}"),
    }
}
fn map(json: &Json) -> Map {
    decode(json).as_map().cloned().unwrap_or_default()
}

fn run(case: &Json) -> Result<Record> {
    let (resource, input) = (resource(case), map(&case["input"]));
    let opts = opts! { tenant: decode(&case["tenant"]) };
    let first = || seed::seed(resource, map(&case["first"]), opts.clone());
    match case["kind"].as_str().unwrap() {
        "seed" => seed::seed(resource, input, opts),
        "record" => seed::seed_record(Record::build(resource, input), ()),
        "upsert" => {
            first()?;
            let identity = decode(&case["identity"]);
            seed::upsert(resource, input, identity.as_text(), opts.clone())
        }
        "update" => seed::update(&first()?, input, opts.clone()),
        other => panic!("unknown kind {other}"),
    }
}

fn show(record: &Record) -> Json {
    let resource = record.resource;
    let names = resource.attributes().iter().map(|attribute| attribute.name);
    let names = names.chain(resource.relationships().iter().map(|relationship| relationship.name));
    let fields: JsonMap<String, Json> = names
        .filter_map(|name| Some((name, record.get(name).filter(|value| !value.is_not_loaded())?)))
        .filter(|(_, value)| !value.is_nil() && **value != Value::Bool(false))
        .map(|(name, value)| (name.to_string(), show_field(value)))
        .collect();
    let tenant = record.get_metadata("tenant").map_or(Json::Null, encode);
    json!({ "resource": resource.name().as_str(), "fields": fields, "tenant": tenant })
}
fn show_field(value: &Value) -> Json {
    match value {
        Value::Record(record) => show(record),
        Value::List(items) => items.iter().map(show_field).collect(),
        Value::Str(text) if text.len() == 36 && !text.starts_with("00000000") => "generated".into(),
        value => encode(value),
    }
}
fn show_error(error: &AshError) -> Json {
    let mut errors: Vec<(String, String)> = (error.leaves().iter())
        .map(|error| (error.kind().name().to_owned(), error.to_string()))
        .collect();
    errors.sort();
    json!(errors)
}

/// Which names input always has, may have, and the kinds of the values.
fn summary(inputs: &[Map]) -> Json {
    let mut values: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    for (name, value) in inputs.iter().flat_map(Map::iter) {
        values.entry(name.to_string()).or_default().push(kind(value));
    }
    let names: JsonMap<String, Json> = (values.into_iter())
        .map(|(name, mut kinds)| {
            let always = kinds.len() == inputs.len();
            kinds.sort();
            kinds.dedup();
            (name, json!({ "always": always, "kinds": kinds }))
        })
        .collect();
    names.into()
}
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Nil => "nil",
        Value::Atom(name) if *name == "__keep_nil__" => "keep nil",
        Value::Atom(_) => "atom",
        Value::Bool(_) => "boolean",
        Value::Int(_) => "integer",
        Value::Float(_) => "float",
        Value::Decimal(_) => "decimal",
        Value::Str(_) => "text",
        Value::CiString(_) => "case insensitive text",
        Value::List(_) => "list",
        _ => "map",
    }
}

#[test]
fn seeds_and_generators() {
    crate::configure();
    let mut differences = vec![];
    for case in lines("seeds.jsonl") {
        let (original, port) = if case["result"].is_object() {
            let result = match run(&case) {
                Ok(record) => json!({ "ok": show(&record) }),
                Err(error) => json!({ "error": show_error(&error) }),
            };
            (&case["result"], result)
        } else {
            let (resource, overrides) = (resource(&case), map(&case["overrides"]));
            let inputs = match case["action"].as_str() {
                Some(action) => generator::action_input(resource, action, overrides),
                None => generator::seed_input(resource, overrides),
            };
            (&case["names"], summary(&inputs.sample_many(SAMPLES)))
        };
        if *original != port {
            differences.push(format!("{case}\n--- original\n{original}\n--- port\n{port}"));
        }
    }
    assert_none(&differences);
}
