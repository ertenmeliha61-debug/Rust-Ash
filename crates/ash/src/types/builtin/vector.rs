use super::*;
use crate::generator::Gen;
use crate::types::{Atomic, ConstraintKind, ConstraintSpec};
use crate::value::Vector;
use rand::Rng;

/// `:vector`: a list of 32 bit floats.
pub struct VectorType;

impl Type for VectorType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Vector")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Vector
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![ConstraintSpec::new(
            "dimensions",
            ConstraintKind::Integer,
            "The dimensions of the vector",
        )]
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Vector(_))
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let vector = Vector::from_value(&value).ok_or(TypeError::Invalid)?;
        match constraints.get_int("dimensions") {
            Some(dimensions) if dimensions != vector.0.len() as i128 => {
                Err(format!("must have {dimensions} dimensions").into())
            }
            _ => Ok(vector.into()),
        }
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        self.cast_input(value, &Keyword::new())
    }
    /// The vector itself, which is a list of numbers in JSON.
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if matches!(value, Value::Vector(_)) {
            return Ok(value);
        }
        self.cast_input(value, constraints)
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let dimensions = constraints.get_int("dimensions").and_then(|n| usize::try_from(n).ok());
        Some(Gen::new(move |rng| {
            let length = dimensions.unwrap_or_else(|| rng.random_range(0..8));
            Vector((0..length).map(|_| rng.random_range(-1.0..=1.0)).collect()).into()
        }))
    }
}
