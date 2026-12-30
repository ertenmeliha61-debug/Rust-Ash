//! Results as short texts, the same as `Locks.Encode` in `tools/differential/concurrency/worker.exs`
//! makes.

use ash::notifier::Notification;
use ash::prelude::*;
use ash::{BulkResult, BulkStatus};
use serde_json::{Map as Object, Value as Json, json};

pub fn name(resource: Resource) -> String {
    resource.name().as_str().rsplit('.').next().expect("a name").to_owned()
}
fn text(record: &Record) -> String {
    let fields = ["id", "name", "n", "version", "ref"].map(|field| match record.value(field) {
        Value::Nil => "-".to_owned(),
        Value::NotLoaded(_) => "?".to_owned(),
        value => value.to_string(),
    });
    format!("{}({})", name(record.resource), fields.join(" "))
}
pub fn record(record: &Record) -> Json {
    text(record).into()
}
pub fn records(records: &[Record]) -> Json {
    records.iter().map(record).collect()
}
pub fn result<T>(result: &ash::Result<T>, ok: impl Fn(&T) -> Json) -> Json {
    match result {
        Ok(value) => ok(value),
        Err(error) => self::error(error).into(),
    }
}
pub fn notification(notification: &Notification) -> String {
    let resource = notification.resource.map(name).unwrap_or_default();
    let action = notification.action_name().unwrap_or("".into());
    let id = notification.data.as_ref().map(|data| data.value("id").to_string());
    let from = notification.metadata.get_atom("from").map(|from| format!(" {from}"));
    format!("{resource}.{action} {}{}", id.unwrap_or_default(), from.unwrap_or_default())
}
pub fn bulk(result: &BulkResult) -> Json {
    let sorted = |mut items: Vec<String>| {
        items.sort();
        json!(items)
    };
    let status = match result.status {
        BulkStatus::Success => "success",
        BulkStatus::PartialSuccess => "partial_success",
        BulkStatus::Error => "error",
    };
    let mut json = Object::new();
    json.insert("status".into(), status.into());
    if let Some(errors) = result.errors.as_ref().filter(|errors| !errors.is_empty()) {
        json.insert("errors".into(), sorted(errors.iter().map(error).collect()));
    }
    if let Some(records) = result.records.as_ref().filter(|records| !records.is_empty()) {
        json.insert("records".into(), sorted(records.iter().map(text).collect()));
    }
    json.into()
}

/// The class and the errors inside of it.
pub fn error(error: &AshError) -> String {
    let error = ash::error::to_error_class(error.clone());
    let mut parts = vec![];
    flatten(&error, &mut parts);
    parts.sort();
    parts.insert(0, error.class().as_str().to_owned());
    parts.join(" | ")
}
fn flatten(error: &AshError, parts: &mut Vec<String>) {
    if !error.errors().is_empty() {
        return error.errors().iter().for_each(|error| flatten(error, parts));
    }
    if error.is_class() {
        return;
    }
    let text = clean(&error.message_text());
    let kind = error.name();
    let kind = kind.rsplit('.').next().expect("a name");
    if kind == "UnknownError" {
        return parts.push(text);
    }
    let field = error.get("field").filter(|field| !field.is_nil());
    let field = field.or_else(|| error.get("fields")).cloned().unwrap_or(Value::Nil);
    let field = match &field {
        Value::Nil => String::new(),
        Value::List(names) => names.iter().map(Value::to_string).collect::<Vec<_>>().join(","),
        name => name.to_string(),
    };
    parts.push(format!("{kind}({field}) {text}"));
}
/// Filters and hints are shown in the syntax of the language, and Mnesia has no message for transactions that would
/// have to start again.
fn clean(text: &str) -> String {
    if text.starts_with("the transaction was aborted, because another one holds a lock") {
        return ":nomore".into();
    }
    let text = text.split(" with filter: ").next().unwrap_or_default();
    if let Some((what, limit)) = text.split_once(" timed out after ") {
        let limit = limit.split('.').next().unwrap_or_default();
        return format!("{what} timed out after {limit}");
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
