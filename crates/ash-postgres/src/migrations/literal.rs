//! Values as literals, for definitions, which can not have parameters.
//!
//! The database could quote them, but migrations are generated without one, for example in CI.

use crate::param::{Param, Raw};
use crate::types::SqlType;
use ash::Value;
use bytes::BytesMut;
use jiff::civil::{Date, DateTime, Time};
use postgres::types::{FromSql, ToSql};

/// A text in single quotes, like `quote_literal` does it. It means the same with every value of
/// `standard_conforming_strings`.
pub(crate) fn quoted(text: &str) -> String {
    let text = text.replace('\'', "''");
    match text.contains('\\') {
        true => format!("E'{}'", text.replace('\\', "\\\\")),
        false => format!("'{text}'"),
    }
}
/// A parameter as a literal with its type. Fails with the reason when it has no text.
pub(crate) fn of(param: &Param) -> Result<String, String> {
    let type_ = param.type_.name();
    Ok(match written(param)? {
        Some(text) => format!("{}::{type_}", quoted(&text)),
        None => format!("NULL::{type_}"),
    })
}

/// The text that PostgreSQL reads a value from, or `None` for `NULL`.
fn written(param: &Param) -> Result<Option<String>, String> {
    if param.is_null() {
        return Ok(None);
    }
    let type_ = &param.type_;
    let failed = |error: Box<dyn std::error::Error + Sync + Send>| error.to_string();
    // What is sent to the database says best what the value is.
    let mut raw = BytesMut::new();
    param.to_sql(&type_.wire(), &mut raw).map_err(failed)?;
    let first_of_all = match type_ {
        SqlType::Date => raw[..] == i32::MIN.to_be_bytes(),
        SqlType::Naive | SqlType::Utc => raw[..] == i64::MIN.to_be_bytes(),
        _ => false,
    };
    if first_of_all {
        return Ok(Some("-infinity".to_owned()));
    }
    match type_ {
        // After the version of the format.
        SqlType::Json => return Ok(Some(String::from_utf8_lossy(&raw[1..]).into_owned())),
        SqlType::Interval => return Ok(Some(interval(&raw)?)),
        _ => {}
    }
    let value = Raw::from_sql(&type_.wire(), &raw).and_then(|raw| raw.read(type_));
    Ok(Some(match (value.map_err(failed)?, type_) {
        (Value::Bool(value), _) => value.to_string(),
        (Value::Int(value), _) => value.to_string(),
        // The shortest text that is read as the same number.
        (Value::Float(value), _) => format!("{value:?}"),
        (Value::Decimal(value), _) => value.to_plain_string(),
        (Value::Str(value), _) => value.to_string(),
        (Value::Binary(value), SqlType::Uuid) => uuid(&value),
        (Value::Binary(value), _) => format!("\\x{}", hex(&value)),
        (Value::Date(value), _) => in_era(value, String::new()),
        (Value::Time(value), _) => time(value),
        (Value::NaiveDateTime(value), _) => datetime(value),
        (Value::DateTime(value), _) => datetime(value.civil()),
        (Value::List(items), SqlType::Array(inner)) => array(&items, inner)?,
        (value, _) => return Err(format!("a value of the kind {} has no literal", value.kind())),
    }))
}
fn array(items: &[Value], type_: &SqlType) -> Result<String, String> {
    let item = |item: &Value| -> Result<String, String> {
        Ok(match written(&Param::new(item, type_)?)? {
            Some(text) => format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
            None => "NULL".to_owned(),
        })
    };
    let items = items.iter().map(item).collect::<Result<Vec<_>, _>>()?;
    Ok(format!("{{{}}}", items.join(",")))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn uuid(bytes: &[u8]) -> String {
    let digits = hex(bytes);
    let parts = [(0, 8), (8, 12), (12, 16), (16, 20), (20, 32)];
    parts.map(|(start, end)| digits.get(start..end).unwrap_or_default()).join("-")
}
fn time(time: Time) -> String {
    let whole = format!("{:02}:{:02}:{:02}", time.hour(), time.minute(), time.second());
    match time.subsec_nanosecond() / 1000 {
        0 => whole,
        micros => format!("{whole}.{micros:06}"),
    }
}
fn datetime(datetime: DateTime) -> String {
    in_era(datetime.date(), format!(" {}", time(datetime.time())))
}
/// There is no year 0 in PostgreSQL.
fn in_era(date: Date, time: String) -> String {
    let (year, era) = match date.year() {
        year if year > 0 => (year, ""),
        year => (1 - year, " BC"),
    };
    format!("{year:04}-{:02}-{:02}{time}{era}", date.month(), date.day())
}
/// Microseconds, days and months. Each of them can be negative.
fn interval(raw: &[u8]) -> Result<String, String> {
    let too_short = || "the interval is too short".to_owned();
    let (micros, rest) = raw.split_first_chunk().ok_or_else(too_short)?;
    let (days, rest) = rest.split_first_chunk().ok_or_else(too_short)?;
    let (months, _) = rest.split_first_chunk().ok_or_else(too_short)?;
    let micros = i64::from_be_bytes(*micros);
    let (days, months) = (i32::from_be_bytes(*days), i32::from_be_bytes(*months));
    let sign = if micros < 0 { "-" } else { "" };
    let (seconds, rest) = (micros.unsigned_abs() / 1_000_000, micros.unsigned_abs() % 1_000_000);
    Ok(format!("{months} months {days} days {sign}{seconds}.{rest:06} seconds"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use ash::value::{Duration, decimal};
    use ash::{UtcDateTime, list, map};

    /// Values of all types, with the texts that end up in a migration.
    pub fn samples() -> Vec<(SqlType, Value, &'static str)> {
        let date = |year| Date::constant(year, 3, 5);
        let at = date(2024).at(1, 2, 3, 45_000);
        let array = |type_| SqlType::Array(Box::new(type_));
        let number = |text| Value::from(decimal::parse(text).unwrap());
        let duration = Duration { month: -2, day: 3, microsecond: (-1, 6), ..Duration::default() };
        vec![
            (SqlType::Bool, true.into(), "'true'::boolean"),
            (SqlType::Int, i64::MIN.into(), "'-9223372036854775808'::bigint"),
            (SqlType::Float, 1e300.into(), "'1e300'::double precision"),
            (SqlType::Float, 0.1.into(), "'0.1'::double precision"),
            (SqlType::Decimal, number("-1.50"), "'-1.50'::numeric"),
            (SqlType::Decimal, number("1e30"), "'1000000000000000000000000000000'::numeric"),
            (SqlType::Text, "it's $1; --\n".into(), "'it''s $1; --\n'::text"),
            (SqlType::Text, r"a\'b".into(), r"E'a\\''b'::text"),
            (SqlType::CiText, "Ab".into(), "'Ab'::citext"),
            (
                SqlType::Uuid,
                "6b2f5a0e-93c3-4a6f-8a52-000000000001".into(),
                "'6b2f5a0e-93c3-4a6f-8a52-000000000001'::uuid",
            ),
            (SqlType::Bytes, Value::binary([0, 255]), r"E'\\x00ff'::bytea"),
            (SqlType::Date, date(2024).into(), "'2024-03-05'::date"),
            (SqlType::Date, date(9999).into(), "'9999-03-05'::date"),
            (SqlType::Date, date(0).into(), "'0001-03-05 BC'::date"),
            (SqlType::Time, at.time().into(), "'01:02:03.000045'::time"),
            (SqlType::Naive, at.into(), "'2024-03-05 01:02:03.000045'::timestamp"),
            (
                SqlType::Utc,
                UtcDateTime::from_civil(date(-43).at(4, 5, 6, 0)).into(),
                "'0044-03-05 04:05:06 BC'::timestamp",
            ),
            (SqlType::Interval, duration.into(), "'-2 months 3 days -0.000001 seconds'::interval"),
            (
                SqlType::Json,
                map! { ("a"): list!["'", "\\", 1.0] }.into(),
                r#"E'{"a":["''","\\\\",1.0]}'::jsonb"#,
            ),
            (array(SqlType::Text), list![], "'{}'::text[]"),
            (
                array(SqlType::Text),
                list!["a", "", Value::Nil, "NULL", "\"\\,{'"],
                r#"E'{"a","",NULL,"NULL","\\"\\\\,{''"}'::text[]"#,
            ),
            (
                array(SqlType::Json),
                list![map! { ("a"): "b" }],
                r#"E'{"{\\"a\\":\\"b\\"}"}'::jsonb[]"#,
            ),
            (array(SqlType::Int), list![1, Value::Nil], r#"'{"1",NULL}'::bigint[]"#),
        ]
    }

    #[test]
    fn values_become_literals() {
        for (type_, value, expected) in samples() {
            assert_eq!(of(&Param::new(&value, &type_).unwrap()).unwrap(), expected, "{value:?}");
        }
        assert_eq!(of(&Param::null(SqlType::Int)).unwrap(), "NULL::bigint");
        let before = Date::constant(-9000, 1, 1);
        let before = Param::before_everything(&before.into(), &SqlType::Date).unwrap();
        assert_eq!(of(&before).unwrap(), "'-infinity'::date");
    }

    /// PostgreSQL has to read the same value that it gets as a parameter.
    #[test]
    fn literals_mean_the_same_as_parameters() {
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else { return };
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client.batch_execute("SELECT pg_advisory_lock(42)").unwrap();
        client.batch_execute("CREATE EXTENSION IF NOT EXISTS citext SCHEMA public").unwrap();
        client.batch_execute("SELECT pg_advisory_unlock(42)").unwrap();
        for setting in ["on", "off"] {
            client.batch_execute(&format!("SET standard_conforming_strings = {setting}")).unwrap();
            for (type_, value, _) in samples() {
                let param = Param::new(&value, &type_).unwrap();
                let (literal, name) = (of(&param).unwrap(), type_.name());
                let query =
                    format!("SELECT ({literal})::text IS NOT DISTINCT FROM ($1::{name})::text");
                let row = client.query_typed(&query, &[(&param, type_.wire())]).unwrap();
                assert!(row[0].get::<_, bool>(0), "{literal}");
            }
        }
    }
}
