use super::*;
use crate::generator::Gen;
use crate::types::{Atomic, ConstraintFn, ConstraintKind, ConstraintSpec};
use rand::Rng;

/// `:integer`
pub struct IntegerType;

/// Longer text is refused, however many zeros it starts with.
const MAX_INPUT_LENGTH: usize = 31;

fn integer() -> ConstraintKind {
    ConstraintKind::Custom(ConstraintFn(|value| match value {
        Value::Int(_) => Ok(value),
        _ => Err("must be an integer".into()),
    }))
}
fn parse(text: &str) -> TypeResult {
    text.parse().map(Value::Int).map_err(|_| TypeError::Invalid)
}

impl Type for IntegerType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Integer")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Integer
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new("max", integer(), "Enforces a maximum on the value"),
            ConstraintSpec::new("min", integer(), "Enforces a minimum on the value"),
        ]
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let errors = bounds::check(&value, constraints);
        unless_errors(value, errors)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Int(_))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Int(_) => Ok(value),
            Value::Str(text) if text.len() <= MAX_INPUT_LENGTH => parse(&text),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Int(_) => Ok(value),
            Value::Str(text) => parse(&text),
            _ => Err(TypeError::Invalid),
        }
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Int(_) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        let (min, max) = (constraints.take(&["min"]), constraints.take(&["max"]));
        Ok(bounds::check_atomic(value, &min.merge(&max)))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let min = constraints.get_int("min");
        let max = constraints.get_int("max");
        let min = min.unwrap_or_else(|| max.unwrap_or(0).min(i32::MIN.into()));
        let max = max.unwrap_or_else(|| min.max(i32::MAX.into()));
        Some(Gen::new(move |rng| Value::Int(rng.random_range(min..=max.max(min)))))
    }
}
