//! Casting of dates and times, with the input formats of Ecto: ISO 8601 strings, other date and time
//! values, and maps with the parts, as sent by forms.

use crate::Value;
use crate::types::TypeResult;
use crate::value::iso8601;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, SubsecRound, Utc};

/// `None` when the input is invalid, `Some(None)` when it is blank.
type Cast<T> = Option<Option<T>>;

const DATE: [&str; 3] = ["year", "month", "day"];
const TIME: [&str; 2] = ["hour", "minute"];

/// The parts of a date or time in a map or struct. The keys are strings or atoms, but not both.
struct Parts<'a> {
    value: &'a Value,
    text_keys: bool,
}
impl<'a> Parts<'a> {
    /// `None` when one of the required parts is missing.
    fn new(value: &'a Value, required: &[&str]) -> Option<Self> {
        [true, false]
            .map(|text_keys| Parts { value, text_keys })
            .into_iter()
            .find(|parts| required.iter().all(|name| parts.get(name).is_some()))
    }
    fn get(&self, name: &str) -> Option<Value> {
        match self.value {
            Value::Map(map) if self.text_keys => map.get(&Value::str(name)).cloned(),
            _ if self.text_keys => None,
            Value::Map(map) => map.get_atom(name).cloned(),
            Value::Struct(_) | Value::Record(_) => self.value.get_field(name).cloned(),
            // It has the same fields as a date and time.
            Value::Duration(duration) => Some(match name {
                "year" => duration.year.into(),
                "month" => duration.month.into(),
                "day" => duration.day.into(),
                "hour" => duration.hour.into(),
                "minute" => duration.minute.into(),
                "second" => duration.second.into(),
                "microsecond" => {
                    let (microsecond, precision) = duration.microsecond;
                    Value::tuple([microsecond, i64::from(precision)])
                }
                _ => return None,
            }),
            _ => None,
        }
    }
    fn number<T: TryFrom<i64>>(&self, name: &str) -> Option<T> {
        number(&self.get(name)?)
    }
    /// Whether the parts are all `nil`, or all empty strings.
    fn are_blank(&self, names: &[&str]) -> bool {
        [Value::Nil, "".into()].iter().any(|blank| {
            names.iter().all(|name| self.get(name).is_some_and(|value| value == *blank))
        })
    }
    fn date(&self) -> Option<NaiveDate> {
        let year = self.number("year").filter(|year: &i32| year.abs() <= 9999)?;
        NaiveDate::from_ymd_opt(year, self.number("month")?, self.number("day")?)
    }
    /// Seconds and microseconds that are not numbers count as 0.
    fn time(&self) -> Option<NaiveTime> {
        let second = self.get("second").and_then(|second| number::<i64>(&second)).unwrap_or(0);
        let microsecond = match self.get("microsecond") {
            Some(Value::Tuple(parts)) if !self.text_keys && self.get("second").is_some() => {
                let [microsecond, precision] = &parts[..] else { return None };
                number(precision).filter(|precision: &u8| *precision <= 6)?;
                number(microsecond)?
            }
            microsecond => microsecond.and_then(|it| number::<i64>(&it)).unwrap_or(0),
        };
        // More microseconds than fit in a second would be a leap second.
        let microsecond = u32::try_from(microsecond).ok().filter(|value| *value < 1_000_000)?;
        let (hour, minute) = (self.number("hour")?, self.number("minute")?);
        NaiveTime::from_hms_micro_opt(hour, minute, second.try_into().ok()?, microsecond)
    }
}
fn number<T: TryFrom<i64>>(value: &Value) -> Option<T> {
    let number: i64 = match value {
        Value::Str(text) if text.len() < 32 => text.parse().ok()?,
        Value::Int(number) => i64::try_from(*number).ok()?,
        _ => return None,
    };
    number.try_into().ok()
}
fn number_at<T: TryFrom<i64>>(text: &str, range: std::ops::Range<usize>) -> Option<T> {
    number(&text.get(range)?.into())
}

fn date_from_parts(value: &Value) -> Cast<NaiveDate> {
    let parts = Parts::new(value, &DATE)?;
    if parts.are_blank(&DATE) { Some(None) } else { parts.date().map(Some) }
}
fn time_from_parts(value: &Value) -> Cast<NaiveTime> {
    let parts = Parts::new(value, &TIME)?;
    if parts.are_blank(&TIME) { Some(None) } else { parts.time().map(Some) }
}
fn naive_from_parts(value: &Value) -> Cast<NaiveDateTime> {
    let all = [DATE[0], DATE[1], DATE[2], TIME[0], TIME[1]];
    if Parts::new(value, &all).is_some_and(|parts| parts.are_blank(&all)) {
        return Some(None);
    }
    Some(Some(date_from_parts(value)??.and_time(time_from_parts(value)??)))
}
/// `HH:MM`
fn time_without_seconds(text: &str) -> Option<NaiveTime> {
    if text.len() != 5 || text.as_bytes()[2] != b':' {
        return None;
    }
    NaiveTime::from_hms_opt(number_at(text, 0..2)?, number_at(text, 3..5)?, 0)
}
/// `YYYY-MM-DDTHH:MM`, which browsers send for `datetime-local` inputs.
fn naive_without_seconds(text: &str) -> Option<NaiveDateTime> {
    if let Some(text) = text.strip_prefix('-') {
        let datetime = naive_without_seconds(text).filter(|datetime| datetime.year() >= 0)?;
        return datetime.with_year(-datetime.year());
    }
    let bytes = text.as_bytes();
    if bytes.len() != 16
        || (bytes[4], bytes[7]) != (b'-', b'-')
        || !matches!(bytes[10], b' ' | b'T')
    {
        return None;
    }
    let (month, day) = (number_at(text, 5..7)?, number_at(text, 8..10)?);
    let date = NaiveDate::from_ymd_opt(number_at(text, 0..4)?, month, day)?;
    Some(date.and_time(time_without_seconds(text.get(11..)?)?))
}

pub(super) fn cast_date(value: &Value) -> Cast<NaiveDate> {
    match value {
        Value::Nil => Some(None),
        Value::Date(date) => Some(Some(*date)),
        Value::NaiveDateTime(datetime) => Some(Some(datetime.date())),
        Value::DateTime(datetime) => Some(Some(datetime.date_naive())),
        Value::Str(text) => iso8601::parse_date(text)
            .or_else(|| iso8601::parse_naive_datetime(text).map(|datetime| datetime.date()))
            .map(Some),
        value => date_from_parts(value),
    }
}
pub(super) fn cast_time(value: &Value) -> Cast<NaiveTime> {
    match value {
        Value::Nil => Some(None),
        Value::Time(time) => Some(Some(*time)),
        Value::NaiveDateTime(datetime) => Some(Some(datetime.time())),
        Value::DateTime(datetime) => Some(Some(datetime.time())),
        Value::Str(text) => {
            time_without_seconds(text).or_else(|| iso8601::parse_time(text)).map(Some)
        }
        value => time_from_parts(value),
    }
}
pub(super) fn cast_naive_datetime(value: &Value) -> Cast<NaiveDateTime> {
    match value {
        Value::Nil => Some(None),
        Value::NaiveDateTime(datetime) => Some(Some(*datetime)),
        Value::DateTime(datetime) => Some(Some(datetime.naive_utc())),
        Value::Str(text) => {
            naive_without_seconds(text).or_else(|| iso8601::parse_naive_datetime(text)).map(Some)
        }
        value => naive_from_parts(value),
    }
}
/// Datetimes without an offset are taken as UTC.
pub(super) fn cast_datetime(value: &Value) -> Cast<DateTime<Utc>> {
    match value {
        Value::DateTime(datetime) => Some(Some(*datetime)),
        Value::Str(text) => naive_without_seconds(text)
            .map(|naive| naive.and_utc())
            .or_else(|| iso8601::parse_datetime(text))
            .or_else(|| iso8601::parse_naive_datetime(text).map(|naive| naive.and_utc()))
            .map(Some),
        value => cast_naive_datetime(value).map(|naive| naive.map(|naive| naive.and_utc())),
    }
}

/// The result of casting `value` as input. The years in text have four digits, like in Elixir, while
/// dates that were calculated or stored can go beyond that.
pub(super) fn checked_input(value: Value, cast: impl Fn(Value) -> TypeResult) -> TypeResult {
    if let Value::Str(text) = &value {
        let year = text.strip_prefix(['+', '-']).unwrap_or(text);
        if year.bytes().take_while(u8::is_ascii_digit).count() > 4 {
            // Any text that is not a date.
            return cast("-".into());
        }
    }
    cast(value)
}

/// Truncates to the precision of a type: microseconds or seconds.
pub(super) fn truncate<T: SubsecRound>(value: T, microseconds: bool) -> T {
    value.trunc_subsecs(if microseconds { 6 } else { 0 })
}
