use super::precision::{fixed_precision, has_microseconds, init_precision, precision_spec};
use super::*;
use crate::generator::Gen;
use crate::types::{Atomic, ConstraintSpec, NewType};
use crate::value::datetime::Truncate;
use crate::value::display;

/// `:time`, with second precision by default.
pub struct TimeType;

impl Type for TimeType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Time")
    }
    fn storage_type(&self, constraints: &Keyword) -> StorageType {
        if has_microseconds(constraints) { StorageType::TimeUsec } else { StorageType::Time }
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![precision_spec()]
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        Ok(init_precision(constraints))
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Time(_))
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match calendar::cast_time(&value) {
            Some(time) => Ok(time.map(|time| time.truncate(has_microseconds(constraints))).into()),
            None => Err(TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(_) => self.cast_input(value, constraints),
            value => self.dump_to_native(value, constraints),
        }
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(value),
            Value::Time(time) => Ok(time.truncate(has_microseconds(constraints)).into()),
            _ => Err(TypeError::Invalid),
        }
    }
    /// Values with microsecond precision are text, so that they have all digits in JSON, also when
    /// they are zero.
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match self.dump_to_native(value, constraints)? {
            Value::Time(time) if has_microseconds(constraints) => {
                Ok(display::format_time_usec(&time).into())
            }
            value => Ok(value),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let precise = has_microseconds(constraints);
        Some(Gen::new(move |_| crate::temporal::utc_now().time().truncate(precise).into()))
    }
}

fixed_precision!(
    /// `:time_usec`: `:time` with microsecond precision.
    TimeUsecType,
    "Ash.Type.TimeUsec",
    TimeType,
    "microsecond",
    None
);
