//! Results, written as JSON like `Diff.Encode` in `tools/differential/writes/run.exs` does it.

use ash::changeset::ChangesetData;
use ash::notifier::Notification;
use ash::prelude::*;
use ash::resource::ActionType;
use ash::value::RecordState;
use chrono::{Datelike, SecondsFormat, Timelike};
use serde_json::{Map as Object, Value as Json, json};

pub fn value(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(value) => json!(*value as i64),
        Value::Float(value) => json!({"$float": value}),
        Value::Str(value) => json!(&**value),
        Value::Atom(name) => json!(format!(":{name}")),
        Value::Resource(resource) => json!({"$module": resource.name()}),
        Value::Domain(domain) => json!({"$module": domain.name()}),
        Value::Decimal(value) => json!({"$dec": value.to_plain_string()}),
        Value::CiString(value) => json!({"$ci": value.as_str()}),
        Value::Date(value) => json!({"$date": value.to_string()}),
        Value::DateTime(value) if value.year() > 2025 => json!("$now"),
        Value::DateTime(value) => {
            let format =
                if value.nanosecond() == 0 { SecondsFormat::Secs } else { SecondsFormat::Micros };
            json!({"$at": value.to_rfc3339_opts(format, true)})
        }
        Value::Union(union) => {
            json!({"$union": [format!(":{}", union.type_name), self::value(&union.value)]})
        }
        Value::List(items) => items.iter().map(self::value).collect(),
        Value::Tuple(items) => json!({"$tuple": items.iter().map(self::value).collect::<Json>()}),
        Value::Keyword(keyword) if keyword.is_empty() => json!([]),
        Value::Keyword(keyword) => {
            let items =
                keyword.iter().map(|(name, value)| json!([name.as_str(), self::value(value)]));
            json!({"$kw": items.collect::<Json>()})
        }
        Value::Map(map) => self::map(map.iter().map(|(key, value)| (self::value(key), value))),
        Value::Record(record) => self::record(record),
        Value::Regex(regex) => json!({"$regex": regex.0.as_str()}),
        Value::NotLoaded(_) => json!("$not_loaded"),
        Value::ForbiddenField(_) => json!("$forbidden"),
        Value::Function(_) => json!("$function"),
        Value::Expr(_) => json!("$expr"),
        other => json!({"$struct": format!("{other:?}")}),
    }
}
fn map<'a>(items: impl Iterator<Item = (Json, &'a Value)>) -> Json {
    let mut pairs: Vec<Json> = items.map(|(key, value)| json!([key, self::value(value)])).collect();
    pairs.sort_by_key(|pair| pair[0].to_string());
    json!({"$map": pairs})
}
fn names<'a>(items: impl Iterator<Item = (&'a Atom, &'a Value)>) -> Json {
    map(items.map(|(name, value)| (json!(format!(":{name}")), value)))
}
/// Leaves out what is empty.
fn compact(fields: impl IntoIterator<Item = (&'static str, Json)>) -> Json {
    let empty =
        |value: &Json| value.is_null() || *value == json!([]) || *value == json!({"$map": []});
    fields
        .into_iter()
        .filter(|(_, value)| !empty(value))
        .map(|(name, value)| (name.to_owned(), value))
        .collect::<Object<_, _>>()
        .into()
}

pub fn record(record: &Record) -> Json {
    let resource = record.resource;
    let mut fields = Object::new();
    for (name, value) in &record.fields {
        let json = self::value(value);
        let attribute = resource.attribute(*name).is_some();
        if !json.is_null() && (attribute || json != "$not_loaded") {
            fields.insert(name.to_string(), json);
        }
    }
    // Related records have no defined order.
    for relationship in resource.relationships() {
        if let Some(Json::Array(related)) = fields.get_mut(relationship.name.as_str()) {
            related.sort_by_key(|record| match &record["id"] {
                Json::Null => json!([record["item_id"], record["label_id"]]).to_string(),
                id => id.to_string(),
            });
        }
    }
    let name = resource.name();
    fields.insert("$is".into(), json!(name.rsplit('.').next()));
    let state = match record.state {
        RecordState::Loaded => None,
        _ if resource.is_embedded() => None,
        RecordState::Built => Some("built"),
        RecordState::Deleted => Some("deleted"),
    };
    fields.extend(state.map(|state| ("$state".to_owned(), json!(state))));
    fields.into()
}
pub fn attributes<'a>(attributes: impl IntoIterator<Item = (&'a Atom, &'a Value)>) -> Json {
    names(attributes.into_iter())
}

pub fn notification(notification: &Notification) -> Json {
    let resource = notification.resource.map_or(Json::Null, |r| json!({"$module": r.name()}));
    // What hooks return is completed in different cases, see `docs/porting.md`.
    if let Some(from) = notification.metadata.get_atom("from") {
        return compact([("resource", resource), ("from", value(from))]);
    }
    let changeset = notification.changeset.as_deref();
    let before = changeset.map(|changeset| match &changeset.data {
        ChangesetData::NotAvailable => json!("$not_available"),
        ChangesetData::Record(data) if changeset.action_type != ActionType::Create => record(data),
        _ => Json::Null,
    });
    let for_ = notification.for_.iter().flatten();
    let for_: Json = for_.map(|notifier| json!({"$module": notifier.name().as_str()})).collect();
    compact([
        ("resource", resource),
        ("action", notification.action_name().map_or(Json::Null, |name| value(&name.into()))),
        ("data", notification.data.as_ref().map_or(Json::Null, record)),
        ("actor", notification.actor.as_ref().map_or(Json::Null, value)),
        ("metadata", value(&Value::map(notification.metadata.clone()))),
        ("for", for_),
        ("changes", changeset.map_or(Json::Null, |c| attributes(&c.attributes))),
        ("arguments", changeset.map_or(Json::Null, |c| attributes(&c.arguments))),
        ("before", before.unwrap_or_default()),
    ])
}

/// The valid inputs are listed in no particular order. Expressions, names of functions and modules
/// are written in the syntax of the language.
fn text(error: &AshError) -> String {
    let mut text = error.message_text();
    if let Some(filter) = text.find(" with filter: ")
        && let Some(at) = text[filter..].rfind(" if ")
    {
        text.truncate(filter + at + " if ".len());
    }
    let text = text.replace("differential::writes::support::", "Diff.").replace(
        "is only atomic in actions with `require_atomic? true`",
        "does not implement `atomic`",
    );
    if let Some(keys) = text.strip_prefix("record with ").and_then(|t| t.strip_suffix(" not found"))
    {
        let mut keys: Vec<&str> = keys.split(" | ").collect();
        keys.sort();
        return format!("record with {} not found", keys.join(" | "));
    }
    let mut items: Vec<&str> = text.split("\n* ").collect();
    items[1..].sort();
    items.join("\n* ")
}
pub fn error(error: &AshError) -> Json {
    let class = format!(":{}", error.class().as_str());
    if error.is_class() {
        return json!({"class": class, "errors": errors(error.errors())});
    }
    let field = |name: &str| error.get(name).map_or(Json::Null, value);
    let data = error.data();
    let vars = data.vars.iter().filter(|(_, var)| !var.is_nil());
    let mut vars: Vec<Json> = vars.map(|(name, var)| json!([name.as_str(), value(var)])).collect();
    vars.sort_by_key(|pair| pair[0].to_string());
    compact([
        ("kind", json!(error.name())),
        ("class", json!(class)),
        ("path", data.path.iter().map(value).collect()),
        ("crumbs", json!(data.bread_crumbs)),
        ("field", field("field")),
        ("fields", field("fields")),
        ("value", field("value")),
        ("vars", json!({"$map": vars})),
        ("text", json!(text(error))),
    ])
}
pub fn errors(errors: &[AshError]) -> Json {
    errors.iter().map(error).collect()
}
