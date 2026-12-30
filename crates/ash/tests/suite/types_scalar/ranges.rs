//! The range type: casting, canonical forms, limits, and grids.

use super::*;
use ash::types::StorageType;
use ash::types::builtin::{period, resolution};
use ash::types::new_type::NewTypeDef;
use ash::value::{Bounds, Range};
use ash::{Atom, atom, map};

const LOWER: &str = "2026-01-01T00:00:00Z";
const UPPER: &str = "2026-02-01T00:00:00Z";

fn of(inner_type: &str) -> Keyword {
    kw! { inner_type: Atom::new(inner_type) }
}
/// `range(1, 5, "[)")`
fn range(lower: impl Into<Value>, upper: impl Into<Value>, bounds: &str) -> Value {
    Range::new(lower, upper).with_bounds(Bounds::parse(bounds).unwrap()).into()
}
fn cast_with(value: Value, constraints: Keyword) -> TypeResult {
    cast("range", value, &init("range", constraints))
}
fn apply_with(value: Value, constraints: Keyword) -> TypeResult {
    apply("range", value, &init("range", constraints))
}
fn bound(options: Keyword) -> Value {
    options.into()
}
fn datetimes(lower: &str, upper: &str, bounds: &str) -> Value {
    range(utc(lower), utc(upper), bounds)
}

#[test]
fn inner_types() {
    assert!(init_error("range", kw! {}).contains("required :inner_type option not found"));
    assert!(init_error("range", of("string")).starts_with(
        "invalid value for :inner_type option: expected one of [:date, :integer, \
         :naive_datetime, :datetime], or a NewType of one of them, got: :string"
    ));
    for (inner, storage) in [("datetime", StorageType::UtcDatetime), ("date", StorageType::Date)] {
        let stored = types::storage_type(&"range".into(), &init("range", of(inner)));
        assert_eq!(stored, StorageType::Range(Box::new(storage)));
    }
    let lower = utc("2026-01-01T00:00:00.123456Z");
    let value = map! { lower: lower.clone(), upper: () };
    assert_eq!(cast_with(value.into(), of("utc_datetime_usec")), Ok(range(lower, (), "[)")));
}

#[test]
fn input_formats() {
    let expected = Ok(datetimes(LOWER, UPPER, "[)"));
    for input in [
        datetimes(LOWER, UPPER, "[)"),
        Value::tuple([utc(LOWER), utc(UPPER)]),
        map! { lower: LOWER, upper: UPPER }.into(),
        map! { ("lower"): LOWER, ("upper"): UPPER, ("bounds"): "[)" }.into(),
    ] {
        assert_eq!(cast_with(input, of("datetime")), expected);
    }
    let inclusive = map! { lower: LOWER, upper: UPPER, bounds: "[]" };
    let expected = Ok(datetimes(LOWER, UPPER, "[]"));
    assert_eq!(cast_with(inclusive.into(), of("datetime")), expected);
    for bounds in [Value::atom("nope"), "nonsense".into(), 5.into()] {
        let input = map! { lower: 1, upper: 9, bounds: bounds };
        assert_eq!(
            cast_with(input.into(), of("integer")),
            Err("bounds is not a valid bounds specifier".into())
        );
    }
    let stored = map! { ("lower"): 1, ("upper"): 9, ("bounds"): "nonsense" };
    assert!(load("range", stored, &init("range", of("integer"))).is_err());
    let constraints = init("range", of("datetime"));
    for input in [utc(LOWER), date("2026-01-01"), decimal("1"), "nope".into(), 5.into()] {
        let error = Err("is not a valid range".into());
        assert_eq!(cast("range", input.clone(), &constraints), error);
        assert_eq!(load("range", input.clone(), &constraints), error);
        assert_eq!(apply("range", input, &constraints), error);
    }
    assert!(apply_with(map! { lower: 1, upper: 5 }.into(), of("integer")).is_err());
}

#[test]
fn storage() {
    let constraints = init("range", of("integer"));
    let value = range(1, 5, "[)");
    let native = dump("range", value.clone(), &constraints).unwrap();
    assert_eq!(load("range", native, &constraints), Ok(value));
    let inclusive = range(1, 9, "[]");
    assert_eq!(dump("range", inclusive.clone(), &constraints), Ok(inclusive));
    let empty = Value::from(Range::empty());
    let native = dump("range", empty.clone(), &constraints).unwrap();
    assert_eq!(load("range", native, &constraints), Ok(empty));
}

mod bounds {
    use super::*;

    #[test]
    fn order() {
        let result = apply_with(datetimes(UPPER, LOWER, "[)"), of("datetime"));
        let message = "range lower bound must not be greater than upper bound";
        assert_eq!(result, Err(message.into()));
        for value in [range(5, 1, "[]"), range(9, 2, "[)")] {
            let cast = cast_with(value, of("integer")).unwrap();
            assert!(matches!(&cast, Value::Range(range) if !range.empty));
            assert_eq!(apply_with(cast, of("integer")), Err(message.into()));
        }
        assert!(apply_with(range((), (), "()"), of("integer")).is_ok());
    }

    #[test]
    fn required() {
        let constraints = of("integer").with("lower", bound(kw! { "required?": true }));
        assert_eq!(
            apply_with(range((), 5, "()"), constraints.clone()),
            Err(TypeError::detail(
                "range must have a %{bound} bound",
                kw! { bound: atom!("lower") }
            ))
        );
        assert!(apply_with(range(1, 5, "[)"), constraints).is_ok());
        let constraints = of("integer").with("upper", bound(kw! { "required?": true }));
        assert!(apply_with(range(1, (), "[)"), constraints.clone()).is_err());
        assert!(apply_with(range((), 5, "()"), constraints).is_ok());
    }

    #[test]
    fn inclusivity() {
        let constraints = of("datetime").with("upper", bound(kw! { "inclusive?": false }));
        assert!(apply_with(datetimes(LOWER, UPPER, "[)"), constraints.clone()).is_ok());
        assert_eq!(
            apply_with(datetimes(LOWER, UPPER, "[]"), constraints),
            Err(TypeError::detail(
                "range %{bound} bound must be %{required}",
                kw! { bound: atom!("upper"), required: "exclusive" }
            ))
        );
        let constraints = of("datetime").with("lower", bound(kw! { "inclusive?": true }));
        assert!(apply_with(range((), utc(UPPER), "()"), constraints).is_ok());
        let constraints = of("integer").with("lower", bound(kw! { "inclusive?": true }));
        let cast = cast_with(range((), 5, "(]"), constraints.clone()).unwrap();
        assert!(apply_with(cast, constraints).is_ok());
    }

    #[test]
    fn all_of_them() {
        let period = of("utc_datetime_usec")
            .with("lower", bound(kw! { "required?": true, "inclusive?": true }))
            .with("upper", bound(kw! { "inclusive?": false }));
        assert!(apply_with(range(utc(LOWER), (), "[)"), period.clone()).is_ok());
        for invalid in
            [range((), utc(UPPER), "()"), datetimes(LOWER, UPPER, "[]"), Range::empty().into()]
        {
            assert!(apply_with(invalid.clone(), period.clone()).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn inclusivity_that_is_impossible() {
        for constraints in
            [of("integer"), of("date"), of("datetime").with("resolution", duration("PT1H"))]
        {
            let with = |lower: bool, upper: bool| {
                constraints
                    .clone()
                    .with("lower", bound(kw! { "inclusive?": lower }))
                    .with("upper", bound(kw! { "inclusive?": upper }))
            };
            assert!(
                init_error("range", with(false, false)).starts_with("`lower: [inclusive?: false]`")
            );
            assert!(
                init_error("range", with(true, true)).starts_with("`upper: [inclusive?: true]`")
            );
            init("range", with(true, false));
        }
        let continuous = of("datetime").with("lower", bound(kw! { "inclusive?": false }));
        init("range", continuous.with("upper", bound(kw! { "inclusive?": true })));
    }

    #[test]
    fn limits() {
        let lower = of("datetime").with("lower", bound(kw! { limit: LOWER }));
        for bounds in ["[)", "()"] {
            assert!(apply_with(datetimes(LOWER, UPPER, bounds), lower.clone()).is_ok());
        }
        assert_eq!(
            messages(apply_with(datetimes("2025-12-31T23:59:59Z", UPPER, "(]"), lower)),
            ["range lower bound must be within its limit 2026-01-01 00:00:00Z"]
        );
        let upper = of("datetime").with("upper", bound(kw! { limit: UPPER }));
        assert!(apply_with(datetimes(LOWER, UPPER, "[)"), upper.clone()).is_ok());
        assert!(apply_with(datetimes(LOWER, UPPER, "[]"), upper.clone()).is_err());
        assert!(apply_with(datetimes(LOWER, "2026-01-31T23:59:59Z", "[]"), upper.clone()).is_ok());
        let late = datetimes(LOWER, "2026-02-01T00:00:00.000001Z", "[)");
        assert!(apply_with(late, upper.clone()).is_err());
        // An infinite end is beyond any limit
        assert!(apply_with(range(utc(LOWER), (), "[)"), upper).is_err());
        let lower = of("integer").with("lower", bound(kw! { limit: 1 }));
        assert!(apply_with(range((), 5, "()"), lower).is_err());

        let integers = of("integer").with("upper", bound(kw! { limit: 10 }));
        let cast = |upper: i32| cast_with(range(1, upper, "[]"), integers.clone()).unwrap();
        assert!(apply_with(cast(10), integers.clone()).is_err());
        assert_eq!(apply_with(cast(9), integers.clone()), Ok(range(1, 10, "[)")));
    }

    #[test]
    fn limits_are_cast() {
        let constraints = of("date").with("lower", bound(kw! { limit: "2025-01-01" }));
        let constraints = init("range", constraints);
        let limit = constraints.get_keyword("lower").unwrap().fetch("limit");
        assert_eq!(limit, date("2025-01-01"));
        let early = range(date("2024-12-31"), date("2025-02-01"), "[)");
        assert!(apply("range", early, &constraints).is_err());
        let invalid = of("date").with("lower", bound(kw! { limit: "never" }));
        assert_eq!(
            init_error("range", invalid),
            "the lower limit \"never\" is not a value of the inner type"
        );
    }

    #[test]
    fn names_of_the_limits() {
        let full = || range(atom!("start"), atom!("end"), "[)");
        let limits = of("integer")
            .with("lower", bound(kw! { limit: 1 }))
            .with("upper", bound(kw! { limit: 10 }));
        assert_eq!(cast_with(full(), limits.clone()), Ok(range(1, 10, "[)")));
        assert_eq!(cast_with(full(), of("integer")), Ok(range((), (), "()")));
        let from_one = of("integer").with("lower", bound(kw! { limit: 1 }));
        assert_eq!(cast_with(full(), from_one), Ok(range(1, (), "[)")));
        assert_eq!(
            cast_with(range(atom!("end"), 5, "[)"), limits.clone()),
            Err(":end cannot be the lower bound".into())
        );
        assert!(cast_with(range(2, atom!("start"), "[)"), limits).is_err());
    }
}

mod discrete {
    use super::*;

    #[test]
    fn integers_and_dates_are_half_open() {
        for (input, expected) in [
            (range(1, 5, "[]"), range(1, 6, "[)")),
            (range(1, 5, "()"), range(2, 5, "[)")),
            (range(1, 5, "(]"), range(2, 6, "[)")),
            (range(1, 5, "[)"), range(1, 5, "[)")),
            (range(5, 5, "[]"), range(5, 6, "[)")),
            (range((), 5, "[]"), range((), 6, "()")),
            (range(1, (), "[]"), range(1, (), "[)")),
            (range(1, 2, "()"), Range::empty().into()),
            // Invalid, but not empty
            (range(5, 1, "[]"), range(5, 1, "[]")),
        ] {
            let constraints = init("range", of("integer"));
            assert_eq!(cast("range", input.clone(), &constraints), Ok(expected.clone()));
            assert_eq!(load("range", input, &constraints), Ok(expected));
        }
        let days = range(date("2026-01-01"), date("2026-01-08"), "[]");
        let expected = range(date("2026-01-01"), date("2026-01-09"), "[)");
        assert_eq!(cast_with(days, of("date")), Ok(expected));
        let continuous = datetimes(LOWER, UPPER, "[]");
        assert_eq!(cast_with(continuous.clone(), of("datetime")), Ok(continuous));
        assert_eq!(apply_with(range(1, 5, "[]"), of("integer")), Ok(range(1, 6, "[)")));
    }

    #[test]
    fn ranges_without_a_gap() {
        let cast = |value| match cast_with(value, of("integer")) {
            Ok(Value::Range(range)) => range,
            other => panic!("{other:?} is not a range"),
        };
        let given = [range(1, 4, "[]"), range(5, 8, "[]"), range(8, 13, "(]")];
        let tiles = given.clone().map(cast);
        assert!(tiles.windows(2).all(|pair| pair[0].is_adjacent(&pair[1])));
        // The numbers between them could still be missing before the cast
        let given = given.map(|range| match range {
            Value::Range(range) => range,
            other => panic!("{other:?} is not a range"),
        });
        assert!(!given[0].is_adjacent(&given[1]));
    }

    #[test]
    fn empty_ranges() {
        let empty = Value::from(Range::empty());
        for bounds in ["[)", "(]", "()"] {
            assert_eq!(cast_with(range(5, 5, bounds), of("integer")), Ok(empty.clone()));
        }
        for value in [LOWER, UPPER] {
            assert_eq!(cast_with(datetimes(value, value, "[)"), of("datetime")), Ok(empty.clone()));
        }
        let unbounded = cast_with(range((), (), "[)"), of("datetime")).unwrap();
        assert!(matches!(unbounded, Value::Range(range) if !range.is_empty()));
        let single = datetimes(LOWER, LOWER, "[]");
        assert_eq!(cast_with(single.clone(), of("datetime")), Ok(single));
        assert_eq!(
            apply_with(empty.clone(), of("datetime")),
            Err("range must not be empty".into())
        );
        let allowed = of("integer").with("allow_empty?", true);
        assert_eq!(apply_with(empty.clone(), allowed), Ok(empty));
    }
}

/// The half open form of a range can end after the last value that input can have.
#[test]
fn the_end_of_the_calendar() {
    let constraints = init("range", of("date"));
    let forever = map! { lower: "2026-01-01", upper: "9999-12-31", bounds: "[]" };
    let range = cast("range", forever, &constraints).unwrap();
    assert!(matches!(&range, Value::Range(r) if r.contains(&date("9999-12-31"))));
    let embedded = dump_embedded("range", range.clone(), &constraints).unwrap();
    assert_eq!(load_embedded("range", embedded, &constraints), Ok(range));
}

/// Moving a bound never drops a value, even when the inner type rejects the moved bound.
#[test]
fn inner_types_with_a_maximum() {
    fn limits() -> Keyword {
        kw! { min: 5, max: 100 }
    }
    let percentage = NewTypeDef::new("types_scalar.Percentage", || "integer".into(), limits);
    let new_type = kw! { inner_type: TypeRef::from_dynamic(percentage.into_type()) };
    let constraints = init("range", new_type.clone());
    let moved = Ok(range(5, 101, "[)"));
    assert_eq!(cast("range", range(5, 100, "[]"), &constraints), moved);
    assert_eq!(load("range", range(5, 100, "[]"), &constraints), moved);
    let plain = init("range", of("integer").with("inner_constraints", limits()));
    let error = types::cast(&"range".into(), range(5, 100, "[]"), &constraints);
    assert!(error.is_err());
    assert_eq!(error, types::cast(&"range".into(), range(5, 100, "[]"), &plain));

    assert_eq!(period(100.into(), &constraints).map(Value::from), Ok(range(100, 101, "[)")));
    let tens = init("range", new_type.with("resolution", 10));
    assert_eq!(period(7.into(), &tens).map(Value::from), Ok(range(0, 10, "[)")));
}

#[test]
fn bounds_without_a_next_value() {
    let constraints = init("range", of("integer"));
    let all = cast("range", range(1, i128::MAX, "[]"), &constraints);
    assert_eq!(all, Ok(range(1, (), "[)")));
    let none = cast("range", range(i128::MAX, (), "()"), &constraints);
    assert_eq!(none, Ok(Range::empty().into()));
    let last = period(i128::MAX.into(), &constraints).unwrap();
    assert!(last.contains(&i128::MAX.into()));
}

#[test]
fn the_smallest_and_largest_integers() {
    let constraints = init("range", of("integer").with("resolution", 7).with("anchor", 3));
    for value in [i128::MIN, i128::MAX] {
        assert!(period(value.into(), &constraints).is_ok());
        assert!(apply("range", range(value, (), "[)"), &constraints).is_err());
    }
}

mod grid {
    use super::*;

    fn with(inner_type: &str, resolution: impl Into<Value>, anchor: impl Into<Value>) -> Keyword {
        of(inner_type).with("resolution", resolution).with("anchor", anchor)
    }
    fn period_of(value: Value, constraints: Keyword) -> Value {
        period(value, &init("range", constraints)).unwrap().into()
    }

    #[test]
    fn the_default_resolution_is_the_precision() {
        let default = |type_: &str| resolution(&init("range", of(type_)));
        assert_eq!(default("integer"), 1.into());
        assert_eq!(default("date"), duration("P1D"));
        assert_eq!(default("utc_datetime"), duration("PT1S"));
        assert_eq!(default("naive_datetime"), duration("PT1S"));
        assert_eq!(default("utc_datetime_usec"), duration("PT0.000001S"));
    }

    #[test]
    fn resolutions_are_normalized() {
        let resolution = |constraints| resolution(&init("range", constraints));
        assert_eq!(resolution(with("date", "P2W", ())), duration("P2W"));
        let months = with("date", duration("P15M"), date("2025-07-01"));
        assert_eq!(resolution(months), duration("P1Y3M"));
        let minutes = with("utc_datetime", duration("PT90M"), ());
        assert_eq!(resolution(minutes), duration("PT1H30M"));
    }

    #[test]
    fn bounds_must_be_on_the_grid() {
        let five_minutes = with("utc_datetime", duration("PT5M"), ());
        let (a, b, c) = ("2026-10-07T10:05:00Z", "2026-10-07T10:10:00Z", "2026-10-07T10:15:00Z");
        let cast = |value| cast_with(value, five_minutes.clone());
        assert_eq!(cast(datetimes(a, b, "[]")), Ok(datetimes(a, c, "[)")));
        assert_eq!(cast(datetimes(a, c, "()")), Ok(datetimes(b, c, "[)")));
        assert_eq!(cast_with(range(0, 10, "[]"), with("integer", 10, ())), Ok(range(0, 20, "[)")));
        assert!(apply_with(datetimes(a, b, "[)"), five_minutes.clone()).is_ok());
        let off = apply_with(datetimes("2026-10-07T10:06:00Z", b, "[)"), five_minutes.clone());
        let Err(TypeError::Details(details)) = off else { panic!() };
        assert!(details[0].message.contains("must be on the grid of its resolution"));
        assert_eq!(details[0].vars.fetch("bound"), Value::atom("lower"));
        assert!(apply_with(datetimes(a, "2026-10-07T10:10:30Z", "[)"), five_minutes).is_err());
    }

    #[test]
    fn periods() {
        let dates = |lower: &str, upper: &str| range(date(lower), date(upper), "[)");
        let quarters = || with("date", duration("P3M"), date("2025-07-01"));
        assert_eq!(period_of(date("2026-02-14"), quarters()), dates("2026-01-01", "2026-04-01"));
        assert_eq!(period_of(date("2025-06-30"), quarters()), dates("2025-04-01", "2025-07-01"));
        let fortnights = with("date", duration("P2W"), date("2025-06-23"));
        assert_eq!(period_of(date("2019-03-05"), fortnights), dates("2019-02-25", "2019-03-11"));
        assert_eq!(period_of((-3).into(), with("integer", 10, ())), range(-10, 0, "[)"));
        for resolution in ["P1Y3M", "P15M"] {
            let grid = with("date", duration(resolution), date("2025-07-01"));
            assert_eq!(period_of(date("2026-12-01"), grid), dates("2026-10-01", "2028-01-01"));
        }
        let monthly = || with("date", duration("P1M"), date("2025-01-15"));
        assert_eq!(period_of(date("2025-03-10"), monthly()), dates("2025-02-15", "2025-03-15"));
        assert_eq!(period_of(date("2025-03-15"), monthly()), dates("2025-03-15", "2025-04-15"));
        // Weeks start on Monday
        let weeks = with("date", duration("P1W"), ());
        assert_eq!(period_of(date("2026-10-07"), weeks), dates("2026-10-05", "2026-10-12"));

        let five_minutes = with("utc_datetime", duration("PT5M"), ());
        assert_eq!(
            period_of(utc("2026-10-07T10:07:30Z"), five_minutes),
            datetimes("2026-10-07T10:05:00Z", "2026-10-07T10:10:00Z", "[)")
        );

        assert_eq!(period_of(5.into(), of("integer")), range(5, 6, "[)"));
        assert_eq!(period_of(date("2026-10-07"), of("date")), dates("2026-10-07", "2026-10-08"));
        assert_eq!(
            period_of(utc("2026-10-07T10:00:00.5Z"), of("utc_datetime_usec")),
            datetimes("2026-10-07T10:00:00.5Z", "2026-10-07T10:00:00.500001Z", "[)")
        );
        assert_eq!(
            period_of(naive("2026-10-07T10:00:00.5"), of("naive_datetime")),
            range(naive("2026-10-07T10:00:00"), naive("2026-10-07T10:00:01"), "[)")
        );
        assert_eq!(
            period_of(utc("2026-10-07T10:00:00.5Z"), of("utc_datetime")),
            datetimes("2026-10-07T10:00:00Z", "2026-10-07T10:00:01Z", "[)")
        );
        for (value, type_) in [(Value::from("banana"), "date"), (Value::Nil, "integer")] {
            assert!(period(value, &init("range", of(type_))).is_err());
        }
    }

    #[test]
    fn invalid_grids() {
        let limited = with("integer", 10, ()).with("lower", bound(kw! { limit: 5 }));
        for constraints in [
            with("date", duration("P0D"), ()),
            with("date", duration("P-1D"), ()),
            with("date", "banana", ()),
            with("date", bound(kw! { week: 2 }), ()),
            with("date", duration("P1M3D"), date("2025-01-01")),
            with("date", duration("PT36H"), ()),
            with("utc_datetime", duration("PT0.5S"), ()),
            with("date", duration("P3M"), ()),
            with("date", duration("P1M"), date("2025-01-31")),
            with("date", duration("P2W"), "never"),
            with("date", (), date("2025-06-23")),
            with("integer", duration("P1D"), ()),
            limited,
        ] {
            let result = types::init(&"range".into(), constraints.clone());
            assert!(result.is_err(), "{constraints:?} is valid");
        }
        init("range", with("utc_datetime_usec", duration("PT0.5S"), ()));
        let anchor = utc("2025-07-01T00:00:00.000000Z");
        let precise = init("range", with("utc_datetime", duration("P1D"), anchor));
        assert_eq!(precise.fetch("anchor"), utc("2025-07-01T00:00:00Z"));
        for anchor in [utc("2025-07-01T00:00:00.5Z"), date("2025-07-01")] {
            let error = init_error("range", with("utc_datetime", duration("P1D"), anchor));
            assert!(error.contains("is not a value of the inner type as it holds it"), "{error}");
        }
    }

    /// The anchor for midnight on 1 July 2025 in Sydney, or a later time on that day.
    fn sydney(instant: &str) -> Value {
        Value::tuple([utc(instant), "Australia/Sydney".into()])
    }

    #[test]
    fn anchors_in_a_timezone_follow_its_clocks() {
        let midnight = || sydney("2025-06-30T14:00:00Z");
        let period = |value: &str, resolution: &str, anchor: Value| {
            period_of(utc(value), with("utc_datetime", duration(resolution), anchor))
        };
        assert_eq!(
            period("2026-01-15T00:00:00Z", "P1Y", midnight()),
            datetimes("2025-06-30T14:00:00Z", "2026-06-30T14:00:00Z", "[)")
        );
        assert_eq!(
            period("2025-11-15T00:00:00Z", "P1M", midnight()),
            datetimes("2025-10-31T13:00:00Z", "2025-11-30T13:00:00Z", "[)")
        );
        // The day that clocks go forward is 23 hours long
        assert_eq!(
            period("2025-10-05T01:00:00Z", "P1D", midnight()),
            datetimes("2025-10-04T14:00:00Z", "2025-10-05T13:00:00Z", "[)")
        );
        assert_eq!(
            period("2025-10-09T21:00:00Z", "P1D", sydney("2025-06-30T23:00:00Z")),
            datetimes("2025-10-08T22:00:00Z", "2025-10-09T22:00:00Z", "[)")
        );
        let adelaide = Value::tuple([utc("2025-06-30T14:30:00Z"), "Australia/Adelaide".into()]);
        assert_eq!(
            period("2025-07-01T03:10:00Z", "PT1H", adelaide),
            datetimes("2025-07-01T02:30:00Z", "2025-07-01T03:30:00Z", "[)")
        );
    }

    #[test]
    fn anchors_that_a_timezone_skips_or_splits() {
        let half_past_two = || sydney("2025-06-30T16:30:00Z");
        let error = init_error("range", with("utc_datetime", duration("P1D"), half_past_two()));
        assert_eq!(
            error,
            "the anchor's time of day, 02:30:00, falls in a gap or an overlap of Australia/Sydney"
        );
        let split = with("utc_datetime", duration("P1DT12H"), sydney("2025-06-30T14:00:00Z"));
        assert!(init_error("range", split).contains("is a whole number of days"));
        init("range", with("utc_datetime", duration("PT1H"), half_past_two()));
    }
}

mod embedded {
    use super::*;

    #[test]
    fn round_trip() {
        let constraints = init("range", of("date"));
        let value = range(date("2026-01-01"), date("2026-02-01"), "[)");
        let embedded = dump_embedded("range", value.clone(), &constraints).unwrap();
        let json = Value::from(embedded.to_json());
        let expected = map! { ("lower"): "2026-01-01", ("upper"): "2026-02-01", ("bounds"): "[)" };
        assert_eq!(json, expected.into());
        assert_eq!(load_embedded("range", json, &constraints), Ok(value));
        let empty = Value::from(map! { ("empty"): true });
        let range = Value::from(Range::empty());
        assert_eq!(dump_embedded("range", range.clone(), &constraints), Ok(empty.clone()));
        assert_eq!(load_embedded("range", empty, &constraints), Ok(range));
        let endless = super::range(date("2026-01-01"), (), "[)");
        let embedded = dump_embedded("range", endless.clone(), &constraints).unwrap();
        let json = Value::from(embedded.to_json());
        let expected = map! { ("lower"): "2026-01-01", ("upper"): (), ("bounds"): "[)" };
        assert_eq!(json, expected.into());
        assert_eq!(load_embedded("range", json, &constraints), Ok(endless));
        let array = TypeRef::array("range");
        let items = kw! { items: init("range", of("integer")) };
        let ranges = list![super::range(1, 3, "[)"), Range::empty()];
        let dumped = types::dump_to_embedded(&array, ranges.clone(), &items).unwrap();
        assert_eq!(types::cast_from_embedded(&array, dumped, &items), Ok(ranges));
        let inclusive = map! { ("lower"): "2026-01-01", ("upper"): "2026-01-10", ("bounds"): "[]" };
        assert_eq!(
            load_embedded("range", inclusive, &constraints),
            Ok(super::range(date("2026-01-01"), date("2026-01-11"), "[)"))
        );
    }

    #[test]
    fn untrusted_values() {
        let constraints = init("range", of("integer"));
        let cast = |value: Value| {
            types::cast_from_untrusted_embedded(&"range".into(), value, &constraints)
        };
        let embedded = |lower: Value, upper: Value, bounds: &str| {
            Value::from(map! { ("lower"): lower, ("upper"): upper, ("bounds"): bounds })
        };
        assert_eq!(cast(embedded(1.into(), 3.into(), "[)")), Ok(range(1, 3, "[)")));
        for invalid in [
            "[1,3)".into(),
            list![1, 3],
            map! { ("lower"): 1, ("upper"): 3 }.into(),
            embedded(1.into(), 3.into(), "<>"),
            embedded("one".into(), 3.into(), "[)"),
            embedded(9.into(), 2.into(), "[)"),
            map! { ("empty"): false }.into(),
            map! { ("empty"): true }.into(),
            map! { ("empty"): true, ("lower"): 1 }.into(),
        ] {
            assert!(cast(invalid.clone()).is_err(), "{invalid:?}");
        }
    }
}

#[test]
fn generator() {
    let bounded = of("integer").with("inner_constraints", bound(kw! { min: 0, max: 100 }));
    let gridded = of("date").with("resolution", duration("P1W"));
    for constraints in [bounded, gridded, of("utc_datetime")] {
        let constraints = init("range", constraints);
        for value in generate(&"range".into(), &constraints, 50) {
            assert!(apply("range", value.clone(), &constraints).is_ok(), "{value:?}");
        }
    }
    let bounded = of("integer").with("inner_constraints", bound(kw! { min: 0, max: 100 }));
    for value in generate(&"range".into(), &init("range", bounded), 50) {
        let Value::Range(range) = &value else { panic!("{value:?} is not a range") };
        let limits = [&range.lower, &range.upper].map(|limit| limit.clone().unwrap().as_int());
        assert!(limits.iter().all(|limit| (0..=100).contains(&limit.unwrap())), "{value:?}");
        assert!(limits[0] <= limits[1] && range.bounds == Bounds::IncludeLower, "{value:?}");
    }
}
