//! Evaluation of `+`, `-`, `*`, `/` and `<>`.

use super::function::Evaluated;
use super::operator::Operator;
use crate::value::UtcDateTime;
use crate::value::datetime::{day_number, nanoseconds, seconds_of_day};
use crate::value::{CiString, Duration, decimal};
use crate::{AshError, Result, Value};
use bigdecimal::BigDecimal;

pub(super) fn invalid_arithmetic() -> AshError {
    AshError::unknown("bad argument in arithmetic expression")
}

/// Evaluates an arithmetic operator on two values that are not `nil`.
pub(super) fn evaluate(op: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
    use Value::{Decimal, Float, Int};
    match (left, right) {
        (Int(left), Int(right)) => integers(op, *left, *right),
        (Int(_) | Float(_), Int(_) | Float(_)) => {
            let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) else {
                return Err(invalid_arithmetic());
            };
            floats(op, left, right)
        }
        (Decimal(_), Decimal(_) | Int(_) | Float(_)) | (Int(_) | Float(_), Decimal(_)) => {
            let (Some(left), Some(right)) =
                (decimal::from_number(left), decimal::from_number(right))
            else {
                return Err(invalid_arithmetic());
            };
            decimals(op, &left, &right)
        }
        _ => temporal(op, left, right),
    }
}

fn integers(op: Operator, left: i128, right: i128) -> Result<Evaluated> {
    let result = match op {
        Operator::Plus => left.checked_add(right),
        Operator::Minus => left.checked_sub(right),
        Operator::Times => left.checked_mul(right),
        _ => return floats(op, left as f64, right as f64),
    };
    result.map(Evaluated::from).ok_or_else(invalid_arithmetic)
}

fn floats(op: Operator, left: f64, right: f64) -> Result<Evaluated> {
    let result = match op {
        Operator::Plus => left + right,
        Operator::Minus => left - right,
        Operator::Times => left * right,
        _ => left / right,
    };
    if result.is_finite() { Ok(result.into()) } else { Err(invalid_arithmetic()) }
}

fn decimals(op: Operator, left: &BigDecimal, right: &BigDecimal) -> Result<Evaluated> {
    let result = match op {
        Operator::Plus => decimal::add(left, right),
        Operator::Minus => decimal::subtract(left, right),
        Operator::Times => decimal::multiply(left, right),
        _ => decimal::divide(left, right).ok_or_else(|| AshError::unknown("division by zero"))?,
    };
    Ok(result.into())
}

/// Durations, dates and times.
fn temporal(op: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
    match (op, left, right) {
        (Operator::Plus, Value::Duration(left), Value::Duration(right)) => {
            left.add(right).map(Evaluated::from).ok_or_else(invalid_arithmetic)
        }
        (Operator::Plus, value, Value::Duration(duration))
        | (Operator::Plus, Value::Duration(duration), value) => shift(value, duration),
        (Operator::Minus, Value::Duration(left), Value::Duration(right)) => {
            left.subtract(right).map(Evaluated::from).ok_or_else(invalid_arithmetic)
        }
        (Operator::Minus, value, Value::Duration(duration)) => {
            shift(value, &duration.negate().ok_or_else(invalid_arithmetic)?)
        }
        (Operator::Minus, left, right) => Ok(difference(left, right)),
        (Operator::Times, Value::Duration(duration), Value::Int(factor))
        | (Operator::Times, Value::Int(factor), Value::Duration(duration)) => {
            i64::try_from(*factor)
                .ok()
                .and_then(|factor| duration.multiply(factor))
                .map(Evaluated::from)
                .ok_or_else(invalid_arithmetic)
        }
        _ => Ok(Evaluated::Unknown),
    }
}

/// Moves a date, time or datetime by a duration.
pub(crate) fn shift(value: &Value, duration: &Duration) -> Result<Evaluated> {
    let shifted = match value {
        Value::Date(date) => duration.shift_date(*date).map(Value::from),
        Value::Time(time) => duration.shift_time(*time).map(Value::from),
        Value::NaiveDateTime(datetime) => duration.shift_naive_datetime(*datetime).map(Value::from),
        Value::DateTime(datetime) => duration.shift_datetime(*datetime).map(Value::from),
        _ => return Ok(Evaluated::Unknown),
    };
    shifted.map(Evaluated::Known).ok_or_else(|| match value {
        Value::Date(_) if duration.has_time() => AshError::unknown(
            "cannot shift date by time scale unit. Expected :year, :month, :week, :day",
        ),
        Value::Time(_) if duration.has_date() => AshError::unknown(
            "cannot shift time by date scale unit. Expected :hour, :minute, :second, :microsecond",
        ),
        _ => AshError::unknown(format!("cannot shift {value:?} by {duration:?}")),
    })
}

/// The number of days between dates, or of seconds between times and datetimes. The time between
/// naive datetimes is counted from the start of their seconds.
fn difference(left: &Value, right: &Value) -> Evaluated {
    let date = |value: &Value| match value {
        Value::Date(date) => Some(*date),
        Value::NaiveDateTime(datetime) => Some(datetime.date()),
        Value::DateTime(datetime) => Some(datetime.date()),
        _ => None,
    };
    let seconds = |value: &Value| match value {
        Value::NaiveDateTime(datetime) => Some(UtcDateTime::from_civil(*datetime).as_second()),
        Value::DateTime(datetime) => Some(datetime.as_second()),
        _ => None,
    };
    let time_of_day = |value: &Value| {
        let time = match value {
            Value::Time(time) => *time,
            Value::NaiveDateTime(datetime) => datetime.time(),
            Value::DateTime(datetime) => datetime.time(),
            _ => return None,
        };
        let seconds = i64::from(seconds_of_day(time));
        Some(seconds * 1_000_000 + i64::from(nanoseconds(time) / 1000))
    };
    let result = match (left, right) {
        (Value::Date(left), right) => {
            date(right).map(|right| i64::from(day_number(*left) - day_number(right)))
        }
        (Value::Time(_), right) => time_of_day(left)
            .zip(time_of_day(right))
            .map(|(left, right)| (left - right).div_euclid(1_000_000)),
        (Value::DateTime(left), Value::DateTime(right)) => {
            let microseconds = left.as_microsecond() - right.as_microsecond();
            Some(microseconds.div_euclid(1_000_000))
        }
        (left, right) => match (seconds(left), seconds(right)) {
            (Some(left), Some(right)) => Some(left - right),
            _ => None,
        },
    };
    result.map_or(Evaluated::Unknown, Evaluated::from)
}

/// `<>`. The result is case insensitive when any of the strings is.
pub(super) fn concat(left: &Value, right: &Value) -> Result<Evaluated> {
    let text = to_text(left)? + &to_text(right)?;
    if matches!(left, Value::CiString(_)) || matches!(right, Value::CiString(_)) {
        Ok(CiString::new(text).into())
    } else {
        Ok(text.into())
    }
}
fn to_text(value: &Value) -> Result<String> {
    match value {
        Value::Duration(_) => Ok(value.to_string()),
        value => value.to_text().ok_or_else(|| {
            AshError::unknown(format!("{value:?} can not be converted to a string"))
        }),
    }
}
