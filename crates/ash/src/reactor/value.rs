//! How the engine works with values.

use super::{IntoOutcome, Outcome};
use crate::notifier::Notification;
use crate::page::{Page, Results};
use crate::value::mismatch;
use crate::{
    ActionInput, Atom, BulkResult, BulkStatus, Changeset, Expr, FromValue, Keyword, Map, Query,
    Record, Resource, Result, Value,
};
use ::reactor::{Key, Name};

impl ::reactor::Value for Value {
    fn nil() -> Self {
        Value::Nil
    }
    fn get(&self, key: &Key) -> Option<Self> {
        match (self, key) {
            (Value::List(items) | Value::Tuple(items), Key::Index(index)) => {
                items.get(*index).cloned()
            }
            (Value::Map(map), Key::Index(index)) => map.get(&Value::from(*index)).cloned(),
            (_, Key::Index(_)) => None,
            (Value::Opaque(opaque), Key::Name(name)) => opaque_field(opaque, name.as_str()),
            (_, Key::Name(name)) => self.get_field(name.as_str()).cloned(),
        }
    }
    fn inspect(&self) -> String {
        format!("{self:?}")
    }
    fn explain_missing(&self, key: &Key, path: &[Key]) -> String {
        let kind = match self {
            Value::Map(_) => "map",
            Value::Record(_) | Value::Struct(_) | Value::Opaque(_) => "struct",
            Value::Keyword(_) => "keyword list",
            Value::List(items) if items.is_empty() => "keyword list",
            Value::List(_) => match key {
                Key::Index(_) => "list",
                Key::Name(_) => {
                    let path = inspect_path(path);
                    return format!("list at path `{path}` is not a keyword list.");
                }
            },
            _ => return "value is neither a map or keyword list.".into(),
        };
        let path = inspect_path(path);
        format!("key `{}` not present in {kind} at path `{path}`.", key.inspect())
    }
    fn items(&self) -> Option<Vec<Self>> {
        match self {
            Value::List(items) | Value::Tuple(items) => Some((**items).clone()),
            Value::Map(map) => {
                Some(map.iter().map(|(key, value)| pair(key.clone(), value.clone())).collect())
            }
            Value::Keyword(keyword) => {
                Some(keyword.iter().map(|(key, value)| pair(key.into(), value.clone())).collect())
            }
            Value::Opaque(opaque) => {
                let page = opaque.downcast_ref::<Page>()?;
                Some(page.results.iter().map(Value::from).collect())
            }
            _ => None,
        }
    }
    fn from_items(items: Vec<Self>) -> Self {
        items.into()
    }
    fn fields(&self) -> Option<Vec<(Name, Self)>> {
        let named = |(name, value): (&Atom, &Value)| (Name::from(name.as_str()), value.clone());
        Some(match self {
            Value::Map(map) => map
                .iter()
                .filter_map(|(key, value)| Some((Name::from(key.as_text()?), value.clone())))
                .collect(),
            Value::Keyword(keyword) => keyword.iter().map(|(k, v)| named((k, v))).collect(),
            Value::Record(record) => record.fields.iter().map(named).collect(),
            Value::Struct(value) => value.fields.iter().map(named).collect(),
            _ => return None,
        })
    }
    fn from_fields(fields: Vec<(Name, Self)>) -> Self {
        let fields = fields.into_iter().map(|(name, value)| (Atom::new(name.as_str()), value));
        Value::map(fields.collect())
    }
    fn to_text(&self) -> String {
        self.to_string()
    }
}

fn pair(key: Value, value: Value) -> Value {
    Value::Tuple(std::sync::Arc::new(vec![key, value]))
}
fn inspect_path(path: &[Key]) -> String {
    let keys: Vec<String> = path.iter().map(Key::inspect).collect();
    format!("[{}]", keys.join(", "))
}
/// The public fields of what actions return, for paths such as `result(:import, [:records])`.
fn opaque_field(opaque: &crate::value::Opaque, name: &str) -> Option<Value> {
    if let Some(result) = opaque.downcast_ref::<BulkResult>() {
        return Some(match name {
            "status" => Atom::new(match result.status {
                BulkStatus::Success => "success",
                BulkStatus::PartialSuccess => "partial_success",
                BulkStatus::Error => "error",
            })
            .into(),
            "records" => result.records.as_deref().map(Value::from).unwrap_or_default(),
            "error_count" => result.error_count.into(),
            _ => return None,
        });
    }
    if let Some(page) = opaque.downcast_ref::<Page>() {
        return Some(match name {
            "results" => page.results.as_slice().into(),
            "limit" => page.limit.into(),
            "count" => page.count.into(),
            "offset" => page.offset.into(),
            "more?" => page.more.into(),
            _ => return None,
        });
    }
    if let Some(changeset) = opaque.downcast_ref::<Changeset>() {
        return Some(match name {
            "attributes" => Value::from(Map::from(&changeset.attributes)),
            "arguments" => Value::from(Map::from(&changeset.arguments)),
            "context" => changeset.context.clone().into(),
            "tenant" => changeset.tenant.clone().unwrap_or_default(),
            "valid?" => changeset.valid.into(),
            _ => return None,
        });
    }
    None
}

/// Things that steps exchange, but that are not plain values, are wrapped in [`Value::Opaque`].
macro_rules! opaque_values {
    ($($type:ty),*) => {$(
        impl From<$type> for Value {
            fn from(value: $type) -> Self {
                Value::opaque(value)
            }
        }
        impl FromValue for $type {
            fn from_value(value: Value) -> Result<Self> {
                let known = match &value {
                    Value::Opaque(opaque) => opaque.downcast_ref::<$type>().cloned(),
                    _ => None,
                };
                known.ok_or_else(|| mismatch(stringify!($type), &value))
            }
        }
    )*};
}
opaque_values!(Changeset, Query, ActionInput, BulkResult, Page);
impl From<Results> for Value {
    fn from(value: Results) -> Self {
        match value {
            Results::List(records) => records.into(),
            Results::Page(page) => (*page).into(),
        }
    }
}

macro_rules! outcomes {
    ($($type:ty),* $(,)?) => {$(
        impl IntoOutcome<Value> for $type {
            fn into_outcome(self) -> Outcome<Value> {
                Outcome::done(self)
            }
        }
        impl super::IntoStepResult for $type {
            fn into_step_result(self) -> super::StepResult {
                Outcome::done(self).into()
            }
        }
    )*};
}
outcomes! {
    (), bool, i32, i64, u32, u64, usize, i128, f64, String, &str, Atom, Map, Keyword, Record,
    &Record, Resource, Expr, Changeset, Query, ActionInput, BulkResult, Page, Results,
}
macro_rules! generic_outcomes {
    ($($type:ty),*) => {$(
        impl<T: Into<Value>> IntoOutcome<Value> for $type {
            fn into_outcome(self) -> Outcome<Value> {
                Outcome::done(self)
            }
        }
        impl<T: Into<Value>> super::IntoStepResult for $type {
            fn into_step_result(self) -> super::StepResult {
                Outcome::done(self).into()
            }
        }
    )*};
}
generic_outcomes!(Vec<T>, Option<T>);
impl super::IntoStepResult for Value {
    fn into_step_result(self) -> super::StepResult {
        Outcome::done(self).into()
    }
}
impl super::IntoStepResult for Outcome<Value> {
    fn into_step_result(self) -> super::StepResult {
        self.into()
    }
}
/// The result, and the notifications to send when the reactor is complete.
impl<T: super::IntoStepResult> super::IntoStepResult for (T, Vec<Notification>) {
    fn into_step_result(self) -> super::StepResult {
        let mut result = self.0.into_step_result();
        result.notifications.extend(self.1);
        result
    }
}
