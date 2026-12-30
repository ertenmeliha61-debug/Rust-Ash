//! Dates and times.

use super::*;
use ash::types::StorageType;
use ash::{atom, map};
use chrono::NaiveTime;

fn time(text: &str) -> Value {
    iso8601::parse_time(text).unwrap().into()
}
fn usec() -> Keyword {
    kw! { precision: atom!("microsecond") }
}

#[test]
fn dates() {
    let none = kw! {};
    let expected = Ok(date("2020-01-31"));
    for value in [
        "2020-01-31".into(),
        "2020-01-31T10:20:30".into(),
        date("2020-01-31"),
        utc("2020-01-31T10:20:30Z"),
        naive("2020-01-31T10:20:30"),
        map! { year: 2020, month: 1, day: 31 }.into(),
        map! { ("year"): "2020", ("month"): "01", ("day"): "31" }.into(),
    ] {
        assert_eq!(cast("date", value, &none), expected);
    }
    assert_eq!(cast("date", map! { year: "", month: "", day: "" }, &none), Ok(Value::Nil));
    for invalid in [
        Value::from("2020-02-30"),
        // Blank in different ways, and different kinds of keys.
        map! { year: "", month: "", day: () }.into(),
        map! { ("year"): 2020, month: 1, day: 31 }.into(),
        "31.01.2020".into(),
        1.into(),
        map! { year: 2020, month: 13, day: 1 }.into(),
        map! { year: 2020 }.into(),
    ] {
        assert_eq!(cast("date", invalid, &none), Err(TypeError::Invalid));
    }
    assert_eq!(load("date", "2020-01-31", &none), expected);
    assert_eq!(load("date", 1, &none), Err(TypeError::Invalid));
}

#[test]
fn times() {
    let none = kw! {};
    assert_eq!(cast("time", "08:30:00.5", &none), Ok(time("08:30:00")));
    assert_eq!(cast("time", "08:30", &none), Ok(time("08:30:00")));
    assert_eq!(cast("time", map! { hour: "8", minute: 30 }, &none), Ok(time("08:30:00")));
    assert_eq!(cast("time", "24:00:00", &none), Err(TypeError::Invalid));
    let precise = time("09:53:47.984771");
    assert_eq!(cast("time_usec", precise.clone(), &none), Ok(precise.clone()));
    assert_eq!(cast("time", precise.clone(), &usec()), Ok(precise.clone()));
    assert_eq!(cast("time", precise, &none), Ok(time("09:53:47")));
    let storage = |type_: &str| types::storage_type(&type_.into(), &kw! {});
    assert_eq!(storage("time"), StorageType::Time);
    assert_eq!(storage("time_usec"), StorageType::TimeUsec);
}

#[test]
fn naive_datetimes() {
    let none = kw! {};
    let expected = Ok(naive("2022-04-17T08:30:00"));
    for value in [
        "2022-04-17T08:30:00".into(),
        "2022-04-17 08:30:00.123".into(),
        "2022-04-17T08:30".into(),
        "2022-04-17T08:30:00Z".into(),
        utc("2022-04-17T08:30:00Z"),
        naive("2022-04-17T08:30:00.5"),
        map! { year: 2022, month: 4, day: 17, hour: 8, minute: 30 }.into(),
    ] {
        assert_eq!(cast("naive_datetime", value, &none), expected);
    }
    assert_eq!(cast("naive_datetime", date("2022-04-17"), &none), Err(TypeError::Invalid));
}

#[test]
fn datetimes() {
    let none = kw! {};
    let expected = Ok(utc("2022-04-17T08:30:15Z"));
    for value in [
        Value::from("2022-04-17T08:30:15Z"),
        "2022-04-17 10:30:15.999+02:00".into(),
        "2022-04-17T08:30:15".into(),
        naive("2022-04-17T08:30:15"),
        utc("2022-04-17T08:30:15.123456Z"),
        map! { year: 2022, month: 4, day: 17, hour: 8, minute: 30, second: 15 }.into(),
    ] {
        for type_ in ["datetime", "utc_datetime"] {
            assert_eq!(cast(type_, value.clone(), &none), expected);
        }
    }
    assert_eq!(cast("datetime", "2022-04-17T08:30", &none), Ok(utc("2022-04-17T08:30:00Z")));
    let precise = utc("2022-04-17T08:30:15.123456Z");
    assert_eq!(cast("utc_datetime_usec", precise.clone(), &none), Ok(precise.clone()));
    assert_eq!(cast("datetime", precise.clone(), &usec()), Ok(precise.clone()));
    assert_eq!(load("utc_datetime", precise, &none), expected);
    assert_eq!(cast("datetime", "", &none), Ok(Value::Nil));
    assert_eq!(cast("datetime", (), &none), Ok(Value::Nil));
    assert_eq!(cast("datetime", "nope", &none), Err("Could not cast input to datetime".into()));
}

#[test]
fn input_is_limited_to_the_years_of_the_calendar() {
    let parts = |year: i64| map! { year: year, month: 12, day: 31, hour: 23, minute: 59 };
    for type_ in ["date", "naive_datetime", "datetime"] {
        assert!(cast(type_, parts(9999), &kw! {}).is_ok());
        assert!(cast(type_, parts(10_000), &kw! {}).is_err(), "{type_}");
        assert!(cast(type_, "+10000-01-01T00:00:00Z", &kw! {}).is_err(), "{type_}");
    }
    let next_year = cast("datetime", "9999-12-31T23:59:59-01:00", &kw! {}).unwrap();
    assert_eq!(next_year.to_string(), "+10000-01-01 00:59:59Z");
    // Later dates can be calculated, and stored
    let later = chrono::NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap();
    let dumped = Value::from(dump_embedded("date", later, &kw! {}).unwrap().to_json());
    assert_eq!(dumped, "+10000-01-01".into());
    assert_eq!(load_embedded("date", dumped, &kw! {}), Ok(later.into()));
}

#[test]
fn microseconds_are_less_than_a_second() {
    let time = |microsecond: i64| {
        let parts = map! { hour: 23, minute: 59, second: 59, microsecond: microsecond };
        cast("time_usec", parts, &kw! {})
    };
    assert_eq!(time(999_999), Ok(self::time("23:59:59.999999")));
    for invalid in [1_000_000, 1_999_999, -1] {
        assert_eq!(time(invalid), Err(TypeError::Invalid));
    }
}

#[test]
fn dates_as_datetimes() {
    let midnight = Ok(utc("2022-04-17T00:00:00Z"));
    assert_eq!(cast("utc_datetime", date("2022-04-17"), &kw! {}), midnight);
    assert_eq!(cast("utc_datetime", "2022-04-17", &kw! {}), midnight);
    let refused = init("utc_datetime", kw! { cast_dates_as: atom!("error") });
    for value in [date("2022-04-17"), "2022-04-17".into()] {
        assert_eq!(
            cast("utc_datetime", value, &refused),
            Err("must be a datetime, got a date".into())
        );
    }
}

#[test]
fn precision_of_the_aliases() {
    let constraints = init("utc_datetime_usec", kw! { cast_dates_as: atom!("error") });
    assert_eq!(constraints.get_atom("precision"), Some(atom!("microsecond")));
    assert_eq!(constraints.get_atom("cast_dates_as"), Some(atom!("error")));
    let storage = |type_: &str, constraints| types::storage_type(&type_.into(), &constraints);
    assert_eq!(storage("utc_datetime_usec", kw! {}), StorageType::UtcDatetimeUsec);
    assert_eq!(storage("utc_datetime", kw! {}), StorageType::UtcDatetime);
    assert_eq!(storage("datetime", usec()), StorageType::UtcDatetimeUsec);
    assert!(init_error("utc_datetime", kw! { foo: 1 }).ends_with("UtcDatetime`: [:foo]"));
    let matches = |type_: &str, value: &Value| {
        types::matches_type(&type_.into(), value, &init(type_, kw! {}))
    };
    let precise = utc("2022-04-17T08:30:15.123456Z");
    assert!(matches("utc_datetime_usec", &precise));
    assert!(!matches("utc_datetime", &precise));
    assert!(matches("utc_datetime", &utc("2022-04-17T08:30:15Z")));
}

#[test]
fn embedded_values_can_be_read_back() {
    for (type_, value) in [
        ("date", date("2020-01-31")),
        ("time", NaiveTime::from_hms_opt(8, 30, 0).unwrap().into()),
        ("naive_datetime", naive("2020-01-31T08:30:00")),
        ("utc_datetime_usec", utc("2020-01-31T08:30:00.5Z")),
        ("decimal", decimal("1.50")),
        ("duration", duration("P1DT1.5S")),
        ("atom", Value::atom("some_atom")),
        ("uuid", "a7cec9ba-15de-4c56-99e4-c2abc91a2209".into()),
        ("vector", cast("vector", list![1, 2.5], &kw! {}).unwrap()),
    ] {
        let constraints = init(type_, kw! {});
        let embedded = dump_embedded(type_, value.clone(), &constraints).unwrap();
        let json = Value::from(embedded.to_json());
        assert_eq!(load_embedded(type_, json, &constraints), Ok(value), "{type_}");
    }
}

#[test]
fn generators() {
    for type_ in ["date", "time", "time_usec", "naive_datetime", "utc_datetime", "datetime"] {
        let constraints = init(type_, kw! {});
        for value in generate(&type_.into(), &constraints, 3) {
            assert!(types::matches_type(&type_.into(), &value, &constraints), "{value:?}");
        }
    }
}
