//! Durations: units, signs and normalization.

use super::*;
use ash::Atom;
use ash::value::Duration;

/// `[units: .., signs: ..]`
fn units(units: &[&str]) -> Keyword {
    kw! { units: units.iter().map(|unit| Atom::new(unit)).collect::<Vec<_>>() }
}
fn signs(signs: &[&str]) -> Keyword {
    kw! { signs: signs.iter().map(|sign| Atom::new(sign)).collect::<Vec<_>>() }
}
/// Checks that reading and writing a duration give the same result: another duration, or an error
/// when `expected` is `None`. The result can be written and read again.
fn check(input: &str, constraints: Keyword, expected: Option<&str>) {
    let constraints = init("duration", constraints);
    let write = apply("duration", duration(input), &constraints);
    let read = load("duration", duration(input), &constraints);
    assert_eq!(write, read);
    match expected {
        Some(expected) => {
            let expected = duration(expected);
            assert_eq!(write, Ok(expected.clone()), "{input} {constraints:?}");
            for again in [apply, load] {
                let result = again("duration", expected.clone(), &constraints);
                assert_eq!(result, Ok(expected.clone()));
            }
        }
        None => assert!(write.is_err(), "{input} {constraints:?}"),
    }
}

#[test]
fn casting() {
    assert_eq!(cast("duration", "P1Y2M", &kw! {}), Ok(duration("P1Y2M")));
    assert_eq!(cast("duration", "banana", &kw! {}), Err(TypeError::Invalid));
    assert_eq!(cast("duration", 5, &kw! {}), Err(TypeError::Invalid));
    assert_eq!(load("duration", "P7D", &units(&["week"])), Ok(duration("P1W")));
    assert_eq!(load("duration", (), &units(&["week"])), Ok(Value::Nil));
    assert_eq!(dump_embedded("duration", duration("P1W"), &kw! {}), Ok("P1W".into()));
}

#[test]
fn durations_are_expressed_in_the_largest_units() {
    for (input, expected) in [
        ("P7D", "P1W"),
        ("P18M", "P1Y6M"),
        ("PT90M", "PT1H30M"),
        ("P365D", "P52W1D"),
        ("P1Y5D", "P1Y5D"),
        // Hours never become days, and days never months
        ("PT36H", "PT36H"),
        ("P1DT5H3M0.000007S", "P1DT5H3M0.000007S"),
        ("P1Y", "P1Y"),
        ("P1Y2M", "P1Y2M"),
    ] {
        check(input, kw! {}, Some(expected));
    }
    // Also when only the units are the default
    check("PT36H", kw! { units: Atom::new("day_time") }, Some("PT36H"));
    check("P10D", kw! { units: Atom::new("day_time") }, Some("P1W3D"));
    for (input, expected) in [("P18M", "P1Y6M"), ("P1Y", "P1Y")] {
        check(input, kw! { units: Atom::new("year_month") }, Some(expected));
    }
}

#[test]
fn units_constraint() {
    check("P3DT4H30M", units(&["week", "day", "hour", "minute"]), Some("P3DT4H30M"));
    check("P21D", kw! { units: Atom::new("week") }, Some("P3W"));
    check("P22D", kw! { units: Atom::new("week") }, None);
    check("P3DT4H", kw! { units: Atom::new("day_time") }, Some("P3DT4H"));
    check("P1M", kw! { units: Atom::new("day_time") }, None);
    check("P2Y6M", kw! { units: Atom::new("year_month") }, Some("P2Y6M"));
    check("P1D", kw! { units: Atom::new("year_month") }, None);
    check("PT10800S", units(&["hour"]), Some("PT3H"));
    check("PT10801S", units(&["hour"]), None);
    check("PT5400S", units(&["hour", "minute"]), Some("PT1H30M"));
    check("P1WT2H30M", units(&["week", "minute"]), Some("P1WT150M"));
    check("P1W3D", units(&["day"]), Some("P10D"));
    check("P2D", units(&["hour"]), None);
    check("P12M7D", units(&["year", "week"]), Some("P1Y1W"));
    check("P-7D", units(&["week"]), Some("P-1W"));
    let calendar_free = ["week", "day", "hour", "minute", "second", "microsecond"];
    check("P2W", units(&calendar_free), Some("P2W"));
    check("P1M3D", units(&calendar_free), None);
    check("P14D", units(&["week"]), Some("P2W"));
    check("P2W", units(&["day"]), Some("P14D"));
    check("P7D", units(&["week", "hour"]), Some("P1W"));
    for (input, unit) in [
        ("P1DT5H3M", "day"),
        ("P1Y", "day"),
        ("P18M", "week"),
        ("P365D", "week"),
        ("PT129600S", "week"),
        ("P6M", "year"),
        ("PT5.000001S", "second"),
    ] {
        check(input, units(&[unit]), None);
    }
    // One side can not be expressed
    check("P12MT10801S", units(&["year", "hour"]), None);
    for constraints in [units(&["day"]), signs(&["positive"])] {
        assert_eq!(apply("duration", (), &constraints), Ok(Value::Nil));
    }
    assert!(init_error("duration", kw! { units: Atom::new("century") }).contains(":units"));
}

#[test]
fn unit_errors_name_the_units() {
    let error = |input: &str, constraints: Keyword| {
        let result = apply("duration", duration(input), &constraints);
        let Err(TypeError::Details(details)) = result else { panic!() };
        details[0].clone()
    };
    let detail = error("P1M", kw! { units: Atom::new("day_time") });
    assert_eq!(detail.message, "must only use the units %{units}");
    assert_eq!(
        detail.vars,
        kw! { units: "week, day, hour, minute, second, microsecond", disallowed: "month" }
    );
    let detail = error("P1D", kw! { units: Atom::new("year_month") });
    assert_eq!(detail.vars, kw! { units: "year, month", disallowed: "day" });
    let detail = error("P1M3D", units(&["week", "day", "hour"]));
    assert_eq!(detail.vars, kw! { units: "week, day, hour", disallowed: "month" });
    let detail = error("P12MT10801S", units(&["year", "hour"]));
    assert_eq!(detail.vars.get_str("disallowed"), Some("second"));
}

#[test]
fn precision_is_kept() {
    let stored = Duration { second: 10_800, microsecond: (0, 6), ..Default::default() };
    let expected = Duration { hour: 3, microsecond: (0, 6), ..Default::default() };
    assert_eq!(load("duration", stored, &units(&["hour"])), Ok(expected.into()));
    let second = Duration { second: 5, microsecond: (0, 6), ..Default::default() };
    assert!(apply("duration", second, &units(&["second"])).is_ok());
}

#[test]
fn negative_durations_have_a_consistent_sign() {
    for (input, expected) in [
        ("P-10D", "P-1W-3D"),
        ("P-18M", "P-1Y-6M"),
        ("PT1H-5M", "PT55M"),
        ("P-2W3D", "P-1W-4D"),
        ("P1W-10D", "P-3D"),
        ("PT-1H90M", "PT30M"),
        ("P1Y-18M", "P-6M"),
        ("P1Y-400D", "P1Y-57W-1D"),
        ("P1Y-5D", "P1Y-5D"),
        ("P1W-7D", "PT0S"),
        ("PT-1.500000S", "PT-1.500000S"),
    ] {
        check(input, kw! {}, Some(expected));
    }
}

#[test]
fn negative_microseconds_become_seconds() {
    let given = Duration { microsecond: (-1_500_000, 6), ..Default::default() };
    let expected = Duration { second: -1, microsecond: (-500_000, 6), ..Default::default() };
    assert_eq!(load("duration", given, &kw! {}), Ok(expected.into()));
}

#[test]
fn signs_constraint() {
    for any in ["PT1H", "PT-1H", "PT0S"] {
        check(any, kw! {}, Some(any));
    }
    check("PT1H", signs(&["positive", "zero"]), Some("PT1H"));
    check("PT1H", signs(&["positive", "negative"]), Some("PT1H"));
    check("PT0S", signs(&["positive", "negative"]), None);
    check("PT1H", kw! { signs: Atom::new("positive") }, Some("PT1H"));
    check("PT-36H", units(&["hour"]).merge(&signs(&["positive"])), None);
    check("PT1H", signs(&["positive"]), Some("PT1H"));
    check("PT-1H", signs(&["positive"]), None);
    check("PT0S", signs(&["positive"]), None);
    check("PT0S", signs(&["positive", "zero"]), Some("PT0S"));
    check("PT-1H", signs(&["positive", "zero"]), None);
    check("PT-1H", signs(&["positive", "negative"]), Some("PT-1H"));
    // The sign is the one of the whole duration
    check("P1DT-5H", signs(&["positive"]), Some("P1DT-5H"));
    check("P1W-10D", signs(&["positive"]), None);
    check("PT129600S", units(&["hour"]).merge(&signs(&["positive"])), Some("PT36H"));
    let single = init("duration", kw! { signs: Atom::new("positive") });
    let error = apply("duration", duration("PT-1H"), &single);
    assert_eq!(messages(error), ["must be positive"]);
    let error = apply("duration", duration("PT-1H"), &signs(&["positive", "zero"]));
    assert_eq!(messages(error), ["must be positive or zero"]);
}

#[test]
fn normalized_durations_shift_to_the_same_instant() {
    let anchors = ["2024-01-01T00:00:00Z", "2024-02-29T00:00:00Z", "2025-03-01T00:00:00Z"];
    for input in [
        "PT36H",
        "PT90M",
        "P365D",
        "P18M",
        "P1Y",
        "P1Y5D",
        "P1W1DT5H",
        "PT129600S",
        "P-10D",
        "P-18M",
        "P1DT-5H",
        "P1Y-5D",
    ] {
        let given = Duration::from_iso8601(input).unwrap();
        let Ok(Value::Duration(normalized)) = load("duration", given, &kw! {}) else { panic!() };
        for anchor in anchors {
            let anchor = iso8601::parse_datetime(anchor).unwrap();
            assert_eq!(given.shift_datetime(anchor), normalized.shift_datetime(anchor), "{input}");
        }
    }
}

#[test]
fn a_year_is_not_a_number_of_days() {
    let shifted = |input: &str, day: &str| {
        let loaded = load("duration", duration(input), &kw! {});
        let Ok(Value::Duration(normalized)) = loaded else { panic!() };
        Value::from(normalized.shift_date(iso8601::parse_date(day).unwrap()).unwrap())
    };
    assert_eq!(shifted("P1Y", "2024-02-29"), date("2025-02-28"));
    // 2024 is a leap year
    assert_eq!(shifted("P365D", "2024-01-01"), date("2024-12-31"));
    assert_eq!(shifted("P1Y", "2024-01-01"), date("2025-01-01"));
}

#[test]
fn units_can_not_be_checked_atomically() {
    let supports = |constraints| types::may_support_atomic_update(&"duration".into(), &constraints);
    assert!(supports(kw! {}));
    assert!(!supports(units(&["hour"])));
}

#[test]
fn duration_names() {
    assert_eq!(cast("duration_name", "Day", &kw! {}), Ok(Value::atom("day")));
    assert_eq!(cast("duration_name", Value::atom("week"), &kw! {}), Ok(Value::atom("week")));
    assert_eq!(cast("duration_name", "century", &kw! {}), Err(TypeError::Invalid));
    assert_eq!(dump("duration_name", Value::atom("week"), &kw! {}), Ok("week".into()));
    for value in generate(&"duration_name".into(), &kw! {}, 20) {
        assert!(types::matches_type(&"duration_name".into(), &value, &kw! {}));
    }
}
