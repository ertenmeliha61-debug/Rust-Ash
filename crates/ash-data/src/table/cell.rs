//! One value as a cell, and back.

use ash::types::StorageType;
use ash::value::decimal;
use ash::{UtcDateTime, Value};
use calamine::DataRef;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// The characters that begin a formula, or that a spreadsheet skips before one.
const FORMULA: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// A value, as far as spreadsheets know them.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cell {
    Empty,
    Text(String),
    /// A number with all of its digits.
    Number(String),
    Bool(bool),
    Date(jiff::civil::Date),
    /// At the clock on the wall, and with its offset.
    DateTime(DateTime, String),
}
impl Cell {
    pub fn of(value: &Value, timezone: &TimeZone) -> Cell {
        match value {
            Value::Nil | Value::NotLoaded(_) | Value::ForbiddenField(_) => Cell::Empty,
            Value::Bool(value) => Cell::Bool(*value),
            Value::Int(value) => Cell::Number(value.to_string()),
            Value::Float(value) if value.is_finite() => Cell::Number(value.to_string()),
            Value::Decimal(value) => Cell::Number(decimal::to_plain_string(value)),
            Value::Date(value) => Cell::Date(*value),
            Value::NaiveDateTime(value) => Cell::DateTime(*value, String::new()),
            Value::DateTime(value) => match Timestamp::from_microsecond(value.as_microsecond()) {
                Ok(time) => {
                    let local = time.to_zoned_datetime(timezone.clone());
                    let offset = match local.offset().is_zero() {
                        true => "Z".to_owned(),
                        false => local.strftime("%:z").to_string(),
                    };
                    Cell::DateTime(local.datetime(), offset)
                }
                Err(_) => Cell::Text(value.to_string()),
            },
            Value::List(_)
            | Value::Tuple(_)
            | Value::Map(_)
            | Value::Keyword(_)
            | Value::Record(_)
            | Value::Struct(_)
            | Value::Union(_)
            | Value::Range(_)
            | Value::Vector(_) => Cell::Text(value.to_json().to_string()),
            value => Cell::Text(value.to_string()),
        }
    }
    /// As a field of a CSV file. A text never begins like a formula, because spreadsheets would run it.
    pub fn to_csv(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Text(text) if text.starts_with(FORMULA) => format!("'{text}"),
            Cell::Text(text) | Cell::Number(text) => text.clone(),
            Cell::Bool(value) => value.to_string(),
            Cell::Date(date) => date.to_string(),
            Cell::DateTime(time, offset) => format!("{time}{offset}"),
        }
    }
    pub fn from_csv(text: &str) -> Cell {
        let text = text.trim();
        match text.strip_prefix('\'') {
            _ if text.is_empty() => Cell::Empty,
            Some(rest) if rest.starts_with(FORMULA) => Cell::Text(rest.to_owned()),
            _ => Cell::Text(text.to_owned()),
        }
    }
    /// The error is about a cell that has one itself, such as `#REF!`.
    pub fn from_xlsx(cell: &DataRef<'_>) -> Result<Cell, String> {
        Ok(match cell {
            DataRef::Empty => Cell::Empty,
            DataRef::Int(value) => Cell::Number(value.to_string()),
            DataRef::Float(value) => Cell::Number(value.to_string()),
            DataRef::Bool(value) => Cell::Bool(*value),
            DataRef::String(text) => Cell::from_text(text),
            DataRef::SharedString(text) => Cell::from_text(text),
            DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => Cell::from_text(text),
            DataRef::DateTime(time) => {
                let (year, month, day, hour, minute, second, milli) = time.to_ymd_hms_milli();
                let date = i16::try_from(year).ok().and_then(|year| {
                    let nanos = i32::from(milli) * 1_000_000;
                    let [month, day, hour, minute, second] =
                        [month, day, hour, minute, second].map(|part| part as i8);
                    DateTime::new(year, month, day, hour, minute, second, nanos).ok()
                });
                match date {
                    Some(time) => Cell::DateTime(time, String::new()),
                    None => Cell::Number(time.as_f64().to_string()),
                }
            }
            DataRef::Error(error) => return Err(format!("the cell has the error {error}")),
        })
    }
    fn from_text(text: &str) -> Cell {
        match text.trim() {
            "" => Cell::Empty,
            text => Cell::Text(text.to_owned()),
        }
    }

    /// As input for a field that is stored like this. The type of the field does the rest.
    pub fn into_value(self, storage: &StorageType, timezone: &TimeZone) -> Option<Value> {
        let is_time = matches!(storage, StorageType::UtcDatetime | StorageType::UtcDatetimeUsec);
        Some(match self {
            Cell::Empty => return None,
            Cell::Bool(value) => Value::Bool(value),
            Cell::Date(date) => date.into(),
            Cell::DateTime(time, _) => match storage {
                StorageType::Date => time.date().into(),
                StorageType::Time | StorageType::TimeUsec => time.time().into(),
                _ if is_time => in_utc(time, timezone),
                _ => time.into(),
            },
            Cell::Text(text) if is_time => match text.replacen(' ', "T", 1).parse::<DateTime>() {
                // With an offset, it is no clock on the wall.
                Ok(time) if text.parse::<Timestamp>().is_err() => in_utc(time, timezone),
                _ => text.into(),
            },
            Cell::Text(text) | Cell::Number(text) if *storage == StorageType::Boolean => {
                match text.to_lowercase().as_str() {
                    "true" | "1" | "yes" => true.into(),
                    "false" | "0" | "no" => false.into(),
                    _ => text.into(),
                }
            }
            Cell::Text(text) => match storage {
                StorageType::Array(_) | StorageType::Map => {
                    match serde_json::from_str::<serde_json::Value>(&text) {
                        Ok(json) => Value::from(json),
                        Err(_) => text.into(),
                    }
                }
                _ => text.into(),
            },
            Cell::Number(number) => number.into(),
        })
    }
}
/// The type of the field refuses a time that there is not.
fn in_utc(time: DateTime, timezone: &TimeZone) -> Value {
    let zoned = timezone.to_ambiguous_zoned_datetime(time).compatible().ok();
    let utc = zoned.and_then(|zoned| {
        let time = zoned.timestamp();
        UtcDateTime::from_unix(time.as_second(), u32::try_from(time.subsec_nanosecond()).ok()?)
    });
    utc.map_or_else(|| time.to_string().into(), Value::from)
}
