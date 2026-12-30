//! Tests for the types that contain other values.

mod attributes;
mod containers;
mod enums;
mod keywords;
mod loading;
mod maps;
mod new_types;
mod stability;
mod structs;
mod tuples;
mod typed_structs;
mod unions;

use ash::error::{ErrorDetail, TypeError};
use ash::types::{self, StorageType, Type, TypeResult};
use ash::{AshError, Atom, ErrorKind, Keyword, TypeRef, Value};

/// A type that marks what happened to its values.
pub struct DumpTest;
impl Type for DumpTest {
    fn name(&self) -> Atom {
        "types_composite.DumpTest".into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn matches_type(&self, _: &Value, _: &Keyword) -> bool {
        true
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(strip(value, "native:"))
    }
    fn cast_from_embedded(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(strip(value, "embedded:"))
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(if value.is_nil() { value } else { format!("native:{value}").into() })
    }
    fn dump_to_embedded(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(if value.is_nil() { value } else { format!("embedded:{value}").into() })
    }
}
fn strip(value: Value, prefix: &str) -> Value {
    match value.as_str().and_then(|text| text.strip_prefix(prefix)) {
        Some(rest) => rest.into(),
        None => value,
    }
}
pub fn dump_test() -> TypeRef {
    TypeRef::new(&DumpTest)
}

/// A type that accepts anything, and has constraints that always fail in the same way.
struct Failing {
    name: &'static str,
    cast: fn(Value) -> TypeResult,
    check: fn(Value) -> TypeResult,
}
impl Type for Failing {
    fn name(&self) -> Atom {
        self.name.into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        (self.cast)(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn apply_constraints(&self, value: Value, _: &Keyword) -> TypeResult {
        (self.check)(value)
    }
}
/// Casting fails with a complete error that does not name a field.
pub fn exception_error() -> TypeRef {
    TypeRef::new(&Failing {
        name: "types_composite.ExceptionError",
        cast: |_| Err(AshError::new(ErrorKind::InvalidAttribute).message("rejected").into()),
        check: Ok,
    })
}
/// The constraints fail with a complete error that does not name a field.
pub fn exception_constraint() -> TypeRef {
    TypeRef::new(&Failing {
        name: "types_composite.ExceptionConstraint",
        cast: Ok,
        check: |_| Err(AshError::new(ErrorKind::InvalidAttribute).message("rejected").into()),
    })
}
/// Casting fails with an error that does not come from Ash.
pub fn runtime_error() -> TypeRef {
    TypeRef::new(&Failing {
        name: "types_composite.RuntimeError",
        cast: |_| Err(AshError::unknown("boom").into()),
        check: Ok,
    })
}
/// The constraints fail with nothing but a text.
pub fn text_constraint() -> TypeRef {
    TypeRef::new(&Failing {
        name: "types_composite.TextConstraint",
        cast: Ok,
        check: |_| Err("too_long".into()),
    })
}
/// The constraints fail with an error about `inner`, which is named with `fields`.
pub fn fields_constraint() -> TypeRef {
    TypeRef::new(&Failing {
        name: "types_composite.FieldsConstraint",
        cast: Ok,
        check: |_| {
            let fields = ash::kw! { fields: ash::list![ash::atom!("inner")] };
            Err(TypeError::detail("rejected", fields))
        },
    })
}

/// Initializes the constraints of a type.
pub fn init(type_: impl Into<TypeRef>, constraints: Keyword) -> Keyword {
    types::init(&type_.into(), constraints).unwrap()
}
pub fn details(error: TypeError) -> Vec<ErrorDetail> {
    match error {
        TypeError::Details(details) => details,
        other => panic!("expected details, got {other:?}"),
    }
}
/// The error detail with a message and vars, in the form it is compared in tests.
pub fn detail(message: &str, vars: Keyword) -> ErrorDetail {
    ErrorDetail { message: message.into(), vars }
}
/// What a map looks like after it was stored as JSON.
pub fn through_json(value: &Value) -> Value {
    Value::from(serde_json::from_str::<serde_json::Value>(&value.to_json().to_string()).unwrap())
}
/// The map with string instead of atom keys.
pub fn string_keys(value: &Value) -> Value {
    let map = value.as_map().unwrap();
    Value::map(map.iter().map(|(key, value)| (key.to_string(), value.clone())).collect())
}
