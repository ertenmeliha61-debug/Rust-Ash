//! What paths can get out of values that are structs in Elixir.

use super::{Duration, Value};
use crate::atom;
use chrono::{Datelike, NaiveDate, NaiveTime, Timelike, Utc};

impl Value {
    /// The field of a date, time, duration, decimal, case insensitive string, range or union, by the
    /// name that it has in Elixir, such as `year` or `microsecond`. `nil` when there is no such field.
    pub(crate) fn struct_field(&self, name: &str) -> Value {
        let time_zone = |offset| -> Value {
            match offset {
                "time_zone" => "Etc/UTC".into(),
                "zone_abbr" => "UTC".into(),
                "utc_offset" | "std_offset" => 0.into(),
                _ => Value::Nil,
            }
        };
        match self {
            Value::Date(date) => date_field(*date, name),
            Value::Time(time) => time_field(*time, name),
            Value::NaiveDateTime(datetime) => {
                date_field(datetime.date(), name).or(|| time_field(datetime.time(), name))
            }
            Value::DateTime(datetime) => {
                let datetime = datetime.with_timezone(&Utc).naive_utc();
                date_field(datetime.date(), name)
                    .or(|| time_field(datetime.time(), name))
                    .or(|| time_zone(name))
            }
            Value::Duration(duration) => duration_field(duration, name),
            Value::Decimal(decimal) => {
                let (coefficient, scale) = decimal.as_bigint_and_exponent();
                match name {
                    "sign" if coefficient.sign() == bigdecimal::num_bigint::Sign::Minus => {
                        (-1).into()
                    }
                    "sign" => 1.into(),
                    "coef" => i128::try_from(coefficient.magnitude().clone()).ok().into(),
                    "exp" => (-scale).into(),
                    _ => Value::Nil,
                }
            }
            Value::CiString(text) => match name {
                "string" => text.string.as_str().into(),
                "casted?" => text.casted.into(),
                _ => Value::Nil,
            },
            Value::Range(range) => match name {
                "lower" => range.lower.clone().into(),
                "upper" => range.upper.clone().into(),
                "bounds" => Value::atom(range.bounds.as_str()),
                "empty?" => range.empty.into(),
                _ => Value::Nil,
            },
            Value::Union(union) => match name {
                "type" => union.type_name.into(),
                "value" => union.value.clone(),
                _ => Value::Nil,
            },
            _ => Value::Nil,
        }
    }
    fn or(self, other: impl FnOnce() -> Value) -> Value {
        if self.is_nil() { other() } else { self }
    }
}
fn date_field(date: NaiveDate, name: &str) -> Value {
    match name {
        "year" => date.year().into(),
        "month" => date.month().into(),
        "day" => date.day().into(),
        "calendar" => atom!("Calendar.ISO").into(),
        _ => Value::Nil,
    }
}
fn time_field(time: NaiveTime, name: &str) -> Value {
    match name {
        "hour" => time.hour().into(),
        "minute" => time.minute().into(),
        "second" => time.second().into(),
        // Times do not know their precision.
        "microsecond" => {
            let microsecond = time.nanosecond() / 1000;
            let precision = if microsecond == 0 { 0 } else { 6 };
            Value::tuple([Value::from(microsecond), precision.into()])
        }
        "calendar" => atom!("Calendar.ISO").into(),
        _ => Value::Nil,
    }
}
fn duration_field(duration: &Duration, name: &str) -> Value {
    match name {
        "year" => duration.year.into(),
        "month" => duration.month.into(),
        "week" => duration.week.into(),
        "day" => duration.day.into(),
        "hour" => duration.hour.into(),
        "minute" => duration.minute.into(),
        "second" => duration.second.into(),
        "microsecond" => {
            let (microsecond, precision) = duration.microsecond;
            Value::tuple([Value::from(microsecond), precision.into()])
        }
        _ => Value::Nil,
    }
}
