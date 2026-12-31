//! The `Debug` output of records, queries and changesets, which is that of `inspect/1`.

use super::terms::{decode, pairs};
use super::{assert_none, lines};
use ash::changeset::ManageOpts;
use ash::load::LoadStatement;
use ash::page::PageOpts;
use ash::{Changeset, Keyword, Map, Query, Record, Resource, Value};
use serde_json::Value as Json;

fn resource(case: &Json) -> Resource {
    match decode(&case["resource"]) {
        Value::Resource(resource) => resource,
        other => panic!("not a resource: {other:?}"),
    }
}
fn map(json: &Json) -> Map {
    decode(json).as_map().cloned().unwrap_or_default()
}
fn keyword(json: &Json) -> Keyword {
    json.get("keyword").map(pairs).unwrap_or_default()
}
fn record(case: &Json) -> Record {
    let mut record = Record::new(resource(case));
    for (name, value) in &keyword(&case["fields"]) {
        match (name.as_str(), value) {
            ("calculations", Value::Map(map)) => record.calculations = (**map).clone(),
            ("aggregates", Value::Map(map)) => record.aggregates = (**map).clone(),
            _ => _ = record.put(*name, value.clone()),
        }
    }
    record
}

fn query(case: &Json) -> Query {
    let mut query = Query::new(resource(case));
    if !case["tenant"].is_null() {
        query = query.set_tenant(decode(&case["tenant"]));
    }
    query = Query::build(query, &keyword(&case["options"]));
    if !case["page"].is_null() {
        query = query.page(PageOpts::from_value(&decode(&case["page"])).unwrap());
    }
    if let Some(action) = decode(&case["action"]).as_tuple() {
        let input = action[1].as_map().cloned().unwrap_or_default();
        query = query.for_read(action[0].as_atom().unwrap(), input, ());
    }
    query.errors.clear();
    // The original has no order here
    query.aggregates.sort_keys();
    query.calculations.sort_keys();
    if let Some(select) = &mut query.select {
        select.sort_by_key(|name| name.as_str());
    }
    query
}

fn changeset(case: &Json) -> Changeset {
    let action = decode(&case["action"]);
    let is_create = action.is_nil() || ["create", "register"].contains(&action.as_text().unwrap());
    let mut changeset =
        if is_create { Changeset::new(resource(case)) } else { Changeset::new(record(case)) };
    if !case["tenant"].is_null() {
        changeset = changeset.set_tenant(decode(&case["tenant"]));
    }
    for (name, value) in &keyword(&case["steps"]) {
        let parts = value.as_tuple().unwrap_or_default();
        let name_of = |value: &Value| value.as_atom().unwrap();
        changeset = match name.as_str() {
            "change_attribute" => changeset.change_attribute(name_of(&parts[0]), parts[1].clone()),
            "force_change_attribute" => {
                changeset.force_change_attribute(name_of(&parts[0]), parts[1].clone())
            }
            "set_argument" => changeset.set_argument(name_of(&parts[0]), parts[1].clone()),
            "set_context" => changeset.set_context(value.as_map().unwrap().clone()),
            "filter" => changeset.filter(value.clone()),
            "select" => {
                let names = value.as_list().unwrap().iter().filter_map(Value::as_text);
                changeset.select(&names.collect::<Vec<_>>())
            }
            "load" => changeset.load(LoadStatement::from_value(value).unwrap()),
            "manage_relationship" => {
                let options = ManageOpts::from_keyword(parts[2].as_keyword().unwrap()).unwrap();
                changeset.manage_relationship(name_of(&parts[0]), parts[1].clone(), options)
            }
            other => panic!("unknown step {other}"),
        };
    }
    let input = map(&case["input"]);
    if let Some(action) = action.as_atom().filter(|action| *action != "nil") {
        changeset = match action.as_str() {
            "create" | "register" => Changeset::for_create(changeset, action, input, ()),
            "destroy" => Changeset::for_destroy(changeset, action, input, ()),
            _ => Changeset::for_update(changeset, action, input, ()),
        };
    }
    changeset.errors.clear();
    changeset
}

#[test]
fn debug_output() {
    crate::configure();
    let mut differences = vec![];
    for case in lines("shown.jsonl") {
        let port = match case["kind"].as_str().unwrap() {
            "record" => format!("{:?}", record(&case)),
            "query" => format!("{:?}", query(&case)),
            _ => format!("{:?}", changeset(&case)),
        };
        let original = case["shown"].as_str().unwrap();
        // An intended difference: upstream shows sensitive attributes that are about to be written.
        let hidden = "password: \"**redacted**\"";
        let original = match case["kind"] == "changeset" {
            true => original.replace("password: \"secret\"", hidden),
            false => original.to_owned(),
        };
        if port != original {
            differences.push(format!("{case}\n--- original\n{original}\n--- port\n{port}"));
        }
    }
    assert_none(&differences);
}
