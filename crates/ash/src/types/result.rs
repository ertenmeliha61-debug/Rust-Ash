//! Checks that a value that Rust code returns is what the definition says.

use super::{TypeRef, api, new_type};
use crate::{Keyword, Value};

/// What is wrong with a value that should already be of a type, or `None`. Nothing is cast: clients get the
/// value as it is, and were told what to expect.
///
/// The text says where it is and which kind of value it was, but not the value, which can be a secret.
pub(crate) fn mismatch(type_: &TypeRef, value: &Value, constraints: &Keyword) -> Option<String> {
    if value.is_nil() {
        return None;
    }
    // Types of applications do not have to say what matches them. A value of theirs stays the same
    // when it is cast.
    let is_same =
        || api::cast_input(type_, value.clone(), constraints).is_ok_and(|cast| cast == *value);
    let (base, inner) = new_type::unwrap(type_, constraints);
    if let (Some(item), Value::List(items)) = (base.array_inner(), value) {
        let constraints = api::item_constraints(&inner);
        let mut items = items.iter().enumerate();
        let wrong =
            items.find_map(|(index, value)| Some((index, mismatch(item, value, constraints)?)));
        if let Some((index, problem)) = wrong {
            return Some(format!("at [{index}], {problem}"));
        }
    } else if !api::matches_type(type_, value, constraints) && !is_same() {
        return Some(format!("expected {type_}, got a value of the kind {}", value.kind()));
    }
    let fields = inner.get_keyword("fields").filter(|_| base.array_inner().is_none());
    for (index, (name, field)) in fields.into_iter().flat_map(|fields| fields.iter()).enumerate() {
        let field = field.as_keyword()?;
        let value = match value {
            Value::Tuple(items) => items.get(index),
            value => value.get_field(*name),
        };
        let value = value.unwrap_or(&Value::Nil);
        if value.is_nil() && field.get_bool("allow_nil?") == Some(false) {
            return Some(format!("the field `{name}` is missing"));
        }
        let constraints = field.get_keyword("constraints").cloned().unwrap_or_default();
        let type_ = field.get("type").and_then(Value::as_type);
        if let Some(problem) = type_.and_then(|type_| mismatch(type_, value, &constraints)) {
            return Some(format!("in the field `{name}`, {problem}"));
        }
    }
    if fields_are_checked(&inner) {
        return None;
    }
    let error = api::apply_constraints(type_, value.clone(), constraints).err()?;
    Some(crate::AshError::from(error).message_text())
}
/// The constraints of a map with fields are those of its fields.
fn fields_are_checked(constraints: &Keyword) -> bool {
    constraints.get_keyword("fields").is_some()
}
