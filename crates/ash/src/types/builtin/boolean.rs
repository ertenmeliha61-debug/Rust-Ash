use super::*;
use crate::generator::Gen;
use crate::types::Atomic;
use rand::Rng;

/// `:boolean`. The strings `"true"`, `"1"`, `"false"` and `"0"` are valid input.
pub struct BooleanType;

impl Type for BooleanType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Boolean")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Boolean
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Bool(_))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Bool(_) => Ok(value),
            Value::Str(text) => match &*text {
                "true" | "1" => Ok(Value::Bool(true)),
                "false" | "0" => Ok(Value::Bool(false)),
                _ => Err(TypeError::Invalid),
            },
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.dump_to_native(value, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Bool(_) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(Gen::new(|rng| Value::Bool(rng.random())))
    }
}
