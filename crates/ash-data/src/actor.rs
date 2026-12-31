//! Who somebody is, as a text.

use ash::{Map, Value};

/// The primary key as a text. When it has several attributes, it is a JSON object.
pub(crate) fn key_text(key: &Map) -> String {
    let mut values = key.values();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_string(),
        _ => Value::map(key.clone()).to_json().to_string(),
    }
}
/// The primary key of a record, the `id` of a map, or the actor itself.
pub(crate) fn key_of(actor: &Value) -> Option<String> {
    match actor {
        Value::Record(record) => Some(key_text(&record.primary_key())),
        Value::Map(map) => map.get_name("id").filter(|id| !id.is_nil()).map(|id| id.to_string()),
        Value::Str(_) | Value::Atom(_) | Value::Int(_) => Some(actor.to_string()),
        _ => None,
    }
}
