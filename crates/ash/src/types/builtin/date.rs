use super::*;
use crate::generator::Gen;
use crate::types::Atomic;

/// `:date`
pub struct DateType;

fn cast(value: Value) -> TypeResult {
    calendar::cast_date(&value).map(Value::from).ok_or(TypeError::Invalid)
}

impl Type for DateType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Date")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Date
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Date(_))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        calendar::checked_input(value, cast)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(_) => cast(value),
            value => self.dump_to_native(value, constraints),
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
            Value::Nil | Value::Date(_) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(Gen::new(|_| crate::temporal::utc_now().date_naive().into()))
    }
}
