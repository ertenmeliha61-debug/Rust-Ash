use super::precision::{fixed_precision, has_microseconds, init_precision, precision_spec};
use super::*;
use crate::generator::Gen;
use crate::types::{Atomic, ConstraintKind, ConstraintSpec, NewType};
use crate::value::datetime::Truncate;
use crate::value::{UtcDateTime, display, iso8601};
use jiff::civil;

/// `:datetime`: a UTC datetime with configurable precision. Input with another offset is converted.
pub struct DateTimeType;
/// `:naive_datetime`: a datetime without a timezone, with second precision.
pub struct NaiveDatetimeType;

fn cast_datetime(value: Value, constraints: &Keyword) -> TypeResult {
    let precise = has_microseconds(constraints);
    // Dates contain no time, so only text and maps can be both.
    if let Some(datetime) = calendar::cast_datetime(&value) {
        return Ok(datetime.map(|datetime| datetime.truncate(precise)).into());
    }
    let is_date = matches!(value, Value::Date(_));
    if constraints.get_atom("cast_dates_as").is_some_and(|dates| dates == "error") {
        return Err("must be a datetime, got a date".into());
    }
    let date = match &value {
        // One with a time is out of range.
        Value::Str(text) => iso8601::parse_date(text).map(Some),
        value => calendar::cast_date(value),
    };
    match date {
        Some(date) => {
            Ok(date.map(|date| UtcDateTime::from_civil(civil::DateTime::from(date))).into())
        }
        None if is_date => Err("Date could not be converted to datetime".into()),
        None if matches!(&value, Value::Str(text) if text.is_empty()) => Ok(Value::Nil),
        None => Err("Could not cast input to datetime".into()),
    }
}
fn cast_naive(value: Value) -> TypeResult {
    match calendar::cast_naive_datetime(&value) {
        Some(datetime) => Ok(datetime.map(|datetime| datetime.truncate(false)).into()),
        None => Err(TypeError::Invalid),
    }
}

impl Type for DateTimeType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.DateTime")
    }
    fn storage_type(&self, constraints: &Keyword) -> StorageType {
        if has_microseconds(constraints) {
            StorageType::UtcDatetimeUsec
        } else {
            StorageType::UtcDatetime
        }
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let cast_dates_as = vec![Value::atom("start_of_day"), Value::atom("error")];
        vec![
            precision_spec(),
            ConstraintSpec::new(
                "cast_dates_as",
                ConstraintKind::OneOf(cast_dates_as),
                "Whether dates are accepted, as the start of the day",
            )
            .default(Value::atom("start_of_day")),
            ConstraintSpec::new(
                "timezone",
                ConstraintKind::OneOf(vec![Value::atom("utc")]),
                "The timezone of the values",
            )
            .default(Value::atom("utc")),
        ]
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        Ok(init_precision(constraints))
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        match value {
            Value::DateTime(datetime) => {
                datetime.subsec_nanosecond() == 0 || has_microseconds(constraints)
            }
            _ => false,
        }
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        cast_datetime(value, constraints)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(_) | Value::Binary(_) => cast_datetime(value, constraints),
            Value::NaiveDateTime(naive) => {
                self.dump_to_native(UtcDateTime::from_civil(naive).into(), constraints)
            }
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
            Value::DateTime(datetime) => {
                Ok(datetime.truncate(has_microseconds(constraints)).into())
            }
            _ => Err(TypeError::Invalid),
        }
    }
    /// Values with microsecond precision are text, so that they have all digits in JSON, also when
    /// they are zero.
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match self.dump_to_native(value, constraints)? {
            Value::DateTime(datetime) if has_microseconds(constraints) => {
                let time = display::format_time_usec(&datetime.time());
                Ok(format!("{}T{time}Z", display::format_date(datetime.date())).into())
            }
            value => Ok(value),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let precise = has_microseconds(constraints);
        Some(Gen::new(move |_| crate::temporal::utc_now().truncate(precise).into()))
    }
}

fixed_precision!(
    /// `:utc_datetime`: `:datetime` with second precision.
    UtcDatetimeType,
    "Ash.Type.UtcDatetime",
    DateTimeType,
    "second",
    None
);
fixed_precision!(
    /// `:utc_datetime_usec`: `:datetime` with microsecond precision.
    UtcDatetimeUsecType,
    "Ash.Type.UtcDatetimeUsec",
    DateTimeType,
    "microsecond",
    Some(UtcDatetimeType::type_ref())
);

impl Type for NaiveDatetimeType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.NaiveDatetime")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::NaiveDatetime
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::NaiveDateTime(_))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        cast_naive(value)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(_) => cast_naive(value),
            Value::DateTime(datetime) => self.dump_to_native(datetime.civil().into(), constraints),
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
            Value::Nil => Ok(value),
            Value::NaiveDateTime(datetime) => Ok(datetime.truncate(false).into()),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(Gen::new(|_| crate::temporal::utc_now().civil().truncate(false).into()))
    }
}
