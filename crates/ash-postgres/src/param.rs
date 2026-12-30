//! Sending values to PostgreSQL, and reading them, in its binary format.
//!
//! Values only reach the database as parameters. The formats are described with the functions `*_send`
//! and `*_recv` of the types in the source of PostgreSQL.

use crate::types::SqlType;
use ash::Value;
use ash::value::{Duration, decimal};
use bigdecimal::num_bigint::{BigInt, Sign};
use bigdecimal::{BigDecimal, ToPrimitive};
use bytes::{BufMut, BytesMut};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike};
use postgres::types::{FromSql, IsNull, ToSql, Type};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::error::Error;

type SqlResult<T> = Result<T, Box<dyn Error + Sync + Send>>;

/// A value for a statement.
#[derive(Clone, Debug)]
pub(crate) struct Param {
    pub type_: SqlType,
    value: Encoded,
}
#[derive(Clone, Debug)]
enum Encoded {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Decimal(BigDecimal),
    Text(String),
    Bytes(Vec<u8>),
    Date(i32),
    /// Microseconds.
    Micros(i64),
    Interval {
        months: i32,
        days: i32,
        micros: i64,
    },
    Json(String),
    Array(SqlType, Vec<Encoded>),
}

/// The limits of `numeric`.
const MAX_SCALE: i64 = 16_383;
const MAX_INTEGER_DIGITS: i64 = 131_072;

/// The day that PostgreSQL counts from.
fn epoch() -> NaiveDate {
    NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or_default()
}
/// The number of the first day that PostgreSQL has, 4714-11-24 BC.
const FIRST_DAY: i64 = -2_451_545;
fn days(date: &NaiveDate) -> i64 {
    date.signed_duration_since(epoch()).num_days()
}

impl Param {
    pub fn null(type_: SqlType) -> Self {
        Param { type_, value: Encoded::Null }
    }
    pub fn text(text: impl Into<String>) -> Self {
        Param { type_: SqlType::Text, value: Encoded::Text(text.into()) }
    }
    pub fn int(int: i64) -> Self {
        Param { type_: SqlType::Int, value: Encoded::Int(int) }
    }
    /// An array of values of one type.
    pub fn array(item_type: SqlType, items: Vec<Param>) -> Self {
        let items = items.into_iter().map(|item| item.value).collect();
        let value = Encoded::Array(item_type.clone(), items);
        Param { type_: SqlType::Array(Box::new(item_type)), value }
    }
    pub fn is_null(&self) -> bool {
        matches!(self.value, Encoded::Null)
    }
    /// What to compare a date or datetime with that is before all that PostgreSQL has. `None` for
    /// everything else. There are none that are after them.
    pub fn before_everything(value: &Value, type_: &SqlType) -> Option<Self> {
        let value = match (type_, value) {
            (SqlType::Date, Value::Date(date)) if days(date) < FIRST_DAY => Encoded::Date(i32::MIN),
            (SqlType::Naive, Value::NaiveDateTime(datetime))
                if days(&datetime.date()) < FIRST_DAY =>
            {
                Encoded::Micros(i64::MIN)
            }
            (SqlType::Utc, Value::DateTime(datetime))
                if days(&datetime.date_naive()) < FIRST_DAY =>
            {
                Encoded::Micros(i64::MIN)
            }
            _ => return None,
        };
        Some(Param { type_: type_.clone(), value })
    }
    /// The value as a type. Fails with the reason when the type can not hold it.
    pub fn new(value: &Value, type_: &SqlType) -> Result<Self, String> {
        Ok(Param { type_: type_.clone(), value: encode(value, type_)? })
    }
}

fn encode(value: &Value, type_: &SqlType) -> Result<Encoded, String> {
    let text = |text: &str| match text.contains('\0') {
        true => Err("PostgreSQL can not store a null character".to_owned()),
        false => Ok(Encoded::Text(text.to_owned())),
    };
    Ok(match (type_, value) {
        (_, Value::Nil) => Encoded::Null,
        (SqlType::Bool, Value::Bool(value)) => Encoded::Bool(*value),
        (SqlType::Int, Value::Int(value)) => {
            Encoded::Int(i64::try_from(*value).map_err(|_| "is out of range for a bigint")?)
        }
        (SqlType::WideInt, Value::Int(value)) => Encoded::Decimal(BigDecimal::from(*value)),
        (SqlType::Float, Value::Float(value)) => Encoded::Float(*value),
        (SqlType::Decimal, value @ (Value::Decimal(_) | Value::Int(_) | Value::Float(_))) => {
            let number = decimal::from_number(value).ok_or("is not a finite number")?;
            let (digits, scale) = (number.digits() as i64, number.fractional_digit_count());
            if scale > MAX_SCALE || digits - scale > MAX_INTEGER_DIGITS {
                return Err("has too many digits for a numeric".into());
            }
            Encoded::Decimal(number)
        }
        (SqlType::Text | SqlType::CiText, value) => {
            text(value.as_text().ok_or_else(|| mismatch(value, type_))?)?
        }
        (SqlType::Uuid, Value::Binary(bytes)) if bytes.len() == 16 => {
            Encoded::Bytes(bytes.to_vec())
        }
        (SqlType::Uuid, Value::Str(text)) => {
            Encoded::Bytes(parse_uuid(text).ok_or_else(|| mismatch(value, type_))?.to_vec())
        }
        (SqlType::Bytes, Value::Binary(bytes)) => Encoded::Bytes(bytes.to_vec()),
        (SqlType::Bytes, Value::Str(text)) => Encoded::Bytes(text.as_bytes().to_vec()),
        (SqlType::Date, Value::Date(date)) => {
            let days = i32::try_from(days(date)).ok().filter(|days| i64::from(*days) >= FIRST_DAY);
            Encoded::Date(days.ok_or("is out of range for a date")?)
        }
        (SqlType::Time, Value::Time(time)) => {
            check_leap_second(time)?;
            let seconds = i64::from(time.num_seconds_from_midnight());
            Encoded::Micros(seconds * 1_000_000 + i64::from(time.nanosecond() / 1000))
        }
        (SqlType::Naive, Value::NaiveDateTime(datetime)) => Encoded::Micros(micros(datetime)?),
        (SqlType::Utc, Value::DateTime(datetime)) => {
            Encoded::Micros(micros(&datetime.naive_utc())?)
        }
        (SqlType::Interval, Value::Duration(duration)) => {
            let out_of_range = |_| "is out of range for an interval".to_owned();
            Encoded::Interval {
                months: duration.total_months().try_into().map_err(out_of_range)?,
                days: duration.total_days().try_into().map_err(out_of_range)?,
                micros: duration.time_microseconds().try_into().map_err(out_of_range)?,
            }
        }
        (SqlType::Json, value) => {
            let mut json = String::new();
            write_json(value, &mut json)?;
            Encoded::Json(json)
        }
        (SqlType::Array(inner), Value::List(items)) => {
            let items = items.iter().map(|item| encode(item, inner)).collect::<Result<_, _>>()?;
            Encoded::Array((**inner).clone(), items)
        }
        (type_, value) => return Err(mismatch(value, type_)),
    })
}
fn mismatch(value: &Value, type_: &SqlType) -> String {
    format!("a value of the kind {} can not be stored as {}", value.kind(), type_.name())
}
fn micros(datetime: &NaiveDateTime) -> Result<i64, String> {
    check_leap_second(datetime)?;
    let start = epoch().and_time(NaiveTime::MIN);
    let micros = datetime.signed_duration_since(start).num_microseconds();
    micros
        .filter(|_| days(&datetime.date()) >= FIRST_DAY)
        .ok_or_else(|| "is out of range for a timestamp".into())
}
/// PostgreSQL makes the next second out of 23:59:60.
fn check_leap_second(time: &impl Timelike) -> Result<(), String> {
    match time.nanosecond() >= 1_000_000_000 {
        true => Err("PostgreSQL can not store a leap second".into()),
        false => Ok(()),
    }
}
/// Writes a value as JSON, with all digits of its numbers. PostgreSQL reads them as decimals, so that
/// floats keep a point, which tells them from integers.
fn write_json(value: &Value, out: &mut String) -> Result<(), String> {
    fn quoted(text: &str) -> Result<String, String> {
        match text.contains('\0') {
            true => Err("PostgreSQL can not store a null character".to_owned()),
            false => Ok(serde_json::Value::from(text).to_string()),
        }
    }
    stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
        match value {
            Value::Str(value) => out.push_str(&quoted(value)?),
            Value::Int(value) => out.push_str(&value.to_string()),
            Value::Float(value) if value.is_finite() => {
                let digits = value.to_string();
                let point = if digits.contains('.') { "" } else { ".0" };
                out.push_str(&digits);
                out.push_str(point);
            }
            Value::List(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_json(item, out)?;
                }
                out.push(']');
            }
            Value::Map(map) => {
                out.push('{');
                for (index, (key, value)) in map.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    let key = if key.is_nil() { "nil".to_owned() } else { key.to_string() };
                    out.push_str(&quoted(&key)?);
                    out.push(':');
                    write_json(value, out)?;
                }
                out.push('}');
            }
            value => match value.to_json() {
                serde_json::Value::String(value) => out.push_str(&quoted(&value)?),
                json @ (serde_json::Value::Array(_) | serde_json::Value::Object(_)) => {
                    write_json(&Value::from(json), out)?;
                }
                json => out.push_str(&json.to_string()),
            },
        }
        Ok(())
    })
}
/// The bytes of a UUID in the form that Ash gives them: lowercase, with hyphens.
pub(crate) fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let is_canonical = text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        });
    if !is_canonical {
        return None;
    }
    let digits = text.replace('-', "");
    let mut bytes = [0; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

impl ToSql for Param {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> SqlResult<IsNull> {
        write(&self.value, out)
    }
    /// The statement is sent with the type of every parameter.
    fn accepts(_: &Type) -> bool {
        true
    }
    fn to_sql_checked(&self, type_: &Type, out: &mut BytesMut) -> SqlResult<IsNull> {
        self.to_sql(type_, out)
    }
}
fn write(value: &Encoded, out: &mut BytesMut) -> SqlResult<IsNull> {
    match value {
        Encoded::Null => return Ok(IsNull::Yes),
        Encoded::Bool(value) => out.put_u8(u8::from(*value)),
        Encoded::Int(value) | Encoded::Micros(value) => out.put_i64(*value),
        Encoded::Float(value) => out.put_f64(*value),
        Encoded::Decimal(value) => write_decimal(value, out)?,
        Encoded::Text(value) => out.put_slice(value.as_bytes()),
        Encoded::Bytes(value) => out.put_slice(value),
        Encoded::Date(value) => out.put_i32(*value),
        Encoded::Interval { months, days, micros } => {
            out.put_i64(*micros);
            out.put_i32(*days);
            out.put_i32(*months);
        }
        Encoded::Json(value) => {
            out.put_u8(1);
            out.put_slice(value.as_bytes());
        }
        Encoded::Array(type_, items) => write_array(type_, items, out)?,
    }
    Ok(IsNull::No)
}
fn write_array(type_: &SqlType, items: &[Encoded], out: &mut BytesMut) -> SqlResult<()> {
    out.put_i32(if items.is_empty() { 0 } else { 1 });
    out.put_i32(items.iter().any(|item| matches!(item, Encoded::Null)).into());
    out.put_u32(type_.wire().oid());
    if items.is_empty() {
        return Ok(());
    }
    out.put_i32(items.len().try_into()?);
    out.put_i32(1);
    for item in items {
        let start = out.len();
        out.put_i32(-1);
        if let IsNull::No = write(item, out)? {
            let length = i32::try_from(out.len() - start - 4)?;
            out[start..start + 4].copy_from_slice(&length.to_be_bytes());
        }
    }
    Ok(())
}
/// A `numeric` consists of groups of four digits.
fn write_decimal(value: &BigDecimal, out: &mut BytesMut) -> SqlResult<()> {
    let (coefficient, scale) = value.as_bigint_and_exponent();
    let mut digits = coefficient.magnitude().to_string();
    if scale < 0 {
        digits.push_str(&"0".repeat(usize::try_from(-scale)?));
    }
    let scale = usize::try_from(scale.max(0))?;
    digits.push_str(&"0".repeat((4 - scale % 4) % 4));
    let digits = format!("{}{digits}", "0".repeat((4 - digits.len() % 4) % 4));
    let mut groups = digits
        .as_bytes()
        .chunks(4)
        .map(|group| group.iter().fold(0, |n, d| n * 10 + i16::from(d - b'0')));
    let mut groups: Vec<i16> = groups.by_ref().collect();
    let mut weight = i64::try_from(groups.len())? - i64::try_from(scale.div_ceil(4))? - 1;
    let leading = groups.iter().take_while(|group| **group == 0).count();
    groups.drain(..leading);
    weight -= i64::try_from(leading)?;
    while groups.last() == Some(&0) {
        groups.pop();
    }
    if groups.is_empty() {
        weight = 0;
    }
    out.put_i16(groups.len().try_into()?);
    out.put_i16(weight.try_into()?);
    out.put_u16(if coefficient.sign() == Sign::Minus { 0x4000 } else { 0 });
    out.put_i16(scale.try_into()?);
    groups.iter().for_each(|group| out.put_i16(*group));
    Ok(())
}

/// The bytes of a value that was selected.
pub(crate) struct Raw<'a>(&'a [u8]);
impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> SqlResult<Self> {
        Ok(Raw(raw))
    }
    fn accepts(_: &Type) -> bool {
        true
    }
}
impl Raw<'_> {
    /// Reads a value that was selected as this type. The result is what types get to cast from
    /// their stored form.
    pub fn read(&self, type_: &SqlType) -> SqlResult<Value> {
        read(self.0, type_)
    }
}

/// Reads numbers one after another.
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> SqlResult<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or("the value is too short")?;
        self.0 = rest;
        Ok(taken)
    }
    fn i16(&mut self) -> SqlResult<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into()?))
    }
    fn i32(&mut self) -> SqlResult<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn i64(&mut self) -> SqlResult<i64> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into()?))
    }
}
fn read(raw: &[u8], type_: &SqlType) -> SqlResult<Value> {
    let mut reader = Reader(raw);
    Ok(match type_ {
        SqlType::Bool => Value::Bool(reader.take(1)? != [0]),
        SqlType::Int => Value::from(reader.i64()?),
        SqlType::WideInt => {
            let number = read_decimal(&mut reader)?;
            Value::Int(number.to_i128().ok_or("the integer has more than 128 bits")?)
        }
        SqlType::Float => Value::Float(f64::from_bits(reader.i64()?.cast_unsigned())),
        SqlType::Decimal => Value::decimal(read_decimal(&mut reader)?),
        SqlType::Text | SqlType::CiText => Value::str(std::str::from_utf8(raw)?),
        SqlType::Uuid | SqlType::Bytes => Value::binary(raw),
        SqlType::Date => Value::Date(
            epoch()
                .checked_add_signed(TimeDelta::days(reader.i32()?.into()))
                .ok_or("the date is out of range")?,
        ),
        SqlType::Time => Value::Time(read_time(reader.i64()?)?),
        SqlType::Naive => Value::NaiveDateTime(read_datetime(reader.i64()?)?),
        SqlType::Utc => Value::DateTime(read_datetime(reader.i64()?)?.and_utc()),
        SqlType::Interval => {
            let (micros, days, months) = (reader.i64()?, reader.i32()?, reader.i32()?);
            Value::from(Duration {
                month: months.into(),
                day: days.into(),
                second: micros / 1_000_000,
                microsecond: (micros % 1_000_000, 6),
                ..Duration::default()
            })
        }
        SqlType::Json => {
            reader.take(1)?;
            read_json(std::str::from_utf8(reader.0)?)?
        }
        SqlType::Array(inner) => read_array(&mut reader, inner)?,
    })
}
fn read_array(reader: &mut Reader<'_>, inner: &SqlType) -> SqlResult<Value> {
    let (dimensions, _has_nulls, _type) = (reader.i32()?, reader.i32()?, reader.i32()?);
    match dimensions {
        0 => return Ok(Value::from(Vec::<Value>::new())),
        1 => {}
        _ => return Err("arrays of arrays are not supported".into()),
    }
    let (count, _first_index) = (reader.i32()?, reader.i32()?);
    let mut items = Vec::with_capacity(usize::try_from(count)?.min(1024));
    for _ in 0..count {
        items.push(match usize::try_from(reader.i32()?) {
            Ok(length) => read(reader.take(length)?, inner)?,
            Err(_) => Value::Nil,
        });
    }
    Ok(Value::from(items))
}
/// Reads JSON without losing digits of large integers. Its containers are taken apart one after the
/// other for that, which costs little unless they nest deeply.
fn read_json(json: &str) -> SqlResult<Value> {
    stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
        let json = json.trim_ascii();
        Ok(match json.as_bytes().first() {
            Some(b'{') => {
                let fields: BTreeMap<String, &RawValue> = serde_json::from_str(json)?;
                let fields = fields.into_iter();
                let read =
                    fields.map(|(key, value)| Ok((Value::from(key), read_json(value.get())?)));
                Value::map(read.collect::<SqlResult<ash::Map>>()?)
            }
            Some(b'[') => {
                let items: Vec<&RawValue> = serde_json::from_str(json)?;
                let read = items.into_iter().map(|item| read_json(item.get()));
                Value::from(read.collect::<SqlResult<Vec<Value>>>()?)
            }
            _ => match json.parse::<i128>() {
                Ok(integer) => Value::Int(integer),
                Err(_) => Value::from(serde_json::from_str::<serde_json::Value>(json)?),
            },
        })
    })
}
fn read_time(micros: i64) -> SqlResult<NaiveTime> {
    let seconds = u32::try_from(micros / 1_000_000)?;
    let nanos = u32::try_from(micros % 1_000_000 * 1000)?;
    NaiveTime::from_num_seconds_from_midnight_opt(seconds, nanos)
        .ok_or_else(|| "24:00 is not a time in Ash".into())
}
fn read_datetime(micros: i64) -> SqlResult<NaiveDateTime> {
    if [i64::MIN, i64::MAX].contains(&micros) {
        return Err("infinite timestamps are not supported".into());
    }
    epoch()
        .and_time(NaiveTime::MIN)
        .checked_add_signed(TimeDelta::microseconds(micros))
        .ok_or_else(|| "the timestamp is out of range".into())
}
fn read_decimal(reader: &mut Reader<'_>) -> SqlResult<BigDecimal> {
    let (count, weight, sign, scale) =
        (reader.i16()?, i64::from(reader.i16()?), reader.i16()?, i64::from(reader.i16()?));
    let mut coefficient = BigInt::default();
    for _ in 0..count {
        coefficient = coefficient * 10_000 + reader.i16()?;
    }
    match sign {
        0 => {}
        0x4000 => coefficient = -coefficient,
        _ => return Err("NaN and infinite numbers are not supported".into()),
    }
    let last_group = i64::from(count) - weight - 1;
    Ok(BigDecimal::new(coefficient, last_group * 4).with_scale(scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::{list, map};

    fn round_trip(value: impl Into<Value>, type_: &SqlType) -> Value {
        let mut out = BytesMut::new();
        let param = Param::new(&value.into(), type_).unwrap();
        assert!(matches!(param.to_sql(&type_.wire(), &mut out).unwrap(), IsNull::No));
        read(&out, type_).unwrap()
    }

    #[test]
    fn decimals() {
        for text in [
            "0",
            "0.00",
            "1",
            "-1",
            "1.5",
            "1.50",
            "10000",
            "9999.9999",
            "0.0001",
            "0.00001",
            "123456789012345678901234.5678",
            "-0.000000000000000000000000000001",
            "1e30",
            "100200",
        ] {
            let value = Value::from(decimal::parse(text).unwrap());
            let read = round_trip(value.clone(), &SqlType::Decimal);
            assert_eq!(read, value, "{text}");
        }
        // The digits after the point are kept.
        assert_eq!(
            round_trip(decimal::parse("1.50").unwrap(), &SqlType::Decimal).to_string(),
            "1.50"
        );
        assert_eq!(round_trip(i128::MAX, &SqlType::WideInt), i128::MAX.into());
        let tiny = Value::from(decimal::parse("1e-6000").unwrap());
        assert_eq!(round_trip(tiny.clone(), &SqlType::Decimal), tiny);
    }

    #[test]
    fn dates_and_times() {
        for text in ["1969-12-31", "2000-01-01", "2024-02-29", "0001-01-01", "9999-12-31"] {
            let date: NaiveDate = text.parse().unwrap();
            assert_eq!(round_trip(date, &SqlType::Date), date.into());
            let datetime = date.and_hms_micro_opt(23, 59, 59, 999_999).unwrap();
            assert_eq!(round_trip(datetime, &SqlType::Naive), datetime.into());
            assert_eq!(round_trip(datetime.and_utc(), &SqlType::Utc), datetime.and_utc().into());
            assert_eq!(round_trip(datetime.time(), &SqlType::Time), datetime.time().into());
        }
        let duration = Duration { year: 1, day: -3, hour: 2, ..Duration::default() };
        let read = round_trip(duration, &SqlType::Interval);
        assert!(ash::comparable::equal(&read, &duration.into()));
    }

    #[test]
    fn arrays_and_json() {
        let array = SqlType::Array(Box::new(SqlType::Text));
        for value in [list![], list!["a", "", Value::Nil, "b, \"c\""], list![Value::Nil]] {
            assert_eq!(round_trip(value.clone(), &array), value);
        }
        let json = map! { ("a"): [1, 2], ("b"): map! { ("c"): Value::Nil }, ("d"): 1.5 };
        assert_eq!(round_trip(json.clone(), &SqlType::Json), json.into());
    }

    #[test]
    fn json_keeps_the_digits_and_kinds_of_numbers() {
        for number in [
            Value::Int(i128::MIN),
            Value::Int(0),
            Value::Float(1e16),
            Value::Float(-1e300),
            Value::Float(f64::MIN_POSITIVE),
            Value::Float(0.1 + 0.2),
        ] {
            let read = round_trip(map! { ("a"): [number.clone()] }, &SqlType::Json);
            let read = read.field("a").into_list().unwrap().remove(0);
            assert_eq!((read.kind(), &read), (number.kind(), &number));
        }
        // More than 128 bits can only come from others.
        assert!(matches!(read_json(&"9".repeat(50)).unwrap(), Value::Float(_)));
        assert!(read_json("[1, 2").is_err() && read_json("").is_err());
    }
    #[test]
    fn json_can_nest_deeply() {
        let json = format!("{}{}", "[".repeat(500), "]".repeat(500));
        let mut depth = 0;
        let mut value = read_json(&json).unwrap();
        while let Some(inner) = value.into_list().and_then(|mut items| items.pop()) {
            depth += 1;
            value = inner;
        }
        assert_eq!(depth, 499);
    }

    #[test]
    fn only_what_is_before_the_first_day_is_before_everything() {
        let first = NaiveDate::from_ymd_opt(-4713, 11, 24).unwrap();
        let day_before = first.pred_opt().unwrap();
        assert_eq!(days(&first), FIRST_DAY);
        assert_eq!(round_trip(first, &SqlType::Date), first.into());
        assert!(Param::new(&day_before.into(), &SqlType::Date).is_err());
        assert!(Param::before_everything(&first.into(), &SqlType::Date).is_none());
        assert!(Param::before_everything(&day_before.into(), &SqlType::Date).is_some());
        let last = NaiveDate::MAX.and_hms_opt(0, 0, 0).unwrap();
        assert_eq!(round_trip(last, &SqlType::Naive), last.into());
    }

    #[test]
    fn what_can_not_be_stored() {
        let refused = |value: Value, type_| Param::new(&value, &type_).unwrap_err();
        assert!(refused((1i128 << 64).into(), SqlType::Int).contains("out of range"));
        assert!(refused("a\0b".into(), SqlType::Text).contains("null character"));
        assert!(refused(map! { a: ["\0"] }.into(), SqlType::Json).contains("null character"));
        let leap = NaiveTime::from_num_seconds_from_midnight_opt(86_399, 1_000_000_000).unwrap();
        assert!(refused(leap.into(), SqlType::Time).contains("leap second"));
        assert!(refused("x".into(), SqlType::Int).contains("can not be stored as bigint"));
        assert!(refused("x".into(), SqlType::Uuid).contains("can not be stored as uuid"));
        assert!(refused(decimal::parse("1e-20").unwrap().into(), SqlType::Int).contains("kind"));
    }

    #[test]
    fn values_that_were_cut_off_are_an_error() {
        assert!(read(&[0, 0], &SqlType::Int).is_err());
        assert!(read(&[0, 5, 0, 0, 0, 0, 0, 0], &SqlType::Decimal).is_err());
        assert!(read(&i64::MAX.to_be_bytes(), &SqlType::Utc).is_err());
    }
}
