//! Tests for the evaluation of expressions: operators, functions and templates.

use ash::UtcDateTime;
use ash::expr::function::{Evaluated, builtin};
use ash::expr::{EvalOpts, FunctionExpr, Operator, TemplateOpts, eval, fill_template, template};
use ash::prelude::*;
use ash::value::{Bounds, CiString, Duration, Range};
use bigdecimal::BigDecimal;
use jiff::civil::{Date, DateTime};

fn known(expr: Expr) -> Value {
    match eval(&expr, &EvalOpts::default()) {
        Ok(Evaluated::Known(value)) => value,
        other => panic!("{expr:?} is {other:?}"),
    }
}
fn error(expr: Expr) -> AshError {
    match eval(&expr, &EvalOpts::default()) {
        Err(error) => error,
        Ok(value) => panic!("{expr:?} is {value:?}"),
    }
}
/// Calls a function on values, without building an expression first.
fn call(name: &str, args: impl IntoIterator<Item = Value>) -> Value {
    let args: Vec<Value> = args.into_iter().collect();
    match FunctionExpr::new(builtin(name).unwrap(), vec![]).evaluate(&args) {
        Ok(Evaluated::Known(value)) => value,
        other => panic!("{name}{args:?} is {other:?}"),
    }
}
fn op(operator: &str, left: impl Into<Value>, right: impl Into<Value>) -> Value {
    let (left, right) = (left.into(), right.into());
    match Operator::from_symbol(operator).unwrap().cast_and_evaluate(&left, &right) {
        Ok(Evaluated::Known(value)) => value,
        other => panic!("{left:?} {operator} {right:?} is {other:?}"),
    }
}
fn decimal(text: &str) -> Value {
    Value::from(text.parse::<BigDecimal>().unwrap())
}
fn ci(text: &str) -> Value {
    Value::from(CiString::new(text))
}
fn date(text: &str) -> Value {
    Value::from(text.parse::<Date>().unwrap())
}
fn datetime(text: &str) -> Value {
    Value::from(text.parse::<UtcDateTime>().unwrap())
}
fn naive(text: &str) -> Value {
    Value::from(text.parse::<DateTime>().unwrap())
}
fn duration(amount: i64, unit: &str) -> Value {
    Value::from(Duration::of(amount, unit).unwrap())
}
const T: Value = Value::Bool(true);
const F: Value = Value::Bool(false);
const NIL: Value = Value::Nil;

mod operators {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(op("+", 1, 2), Value::from(3));
        assert_eq!(op("-", 1, 2.5), Value::from(-1.5));
        assert_eq!(op("*", 3, 2), Value::from(6));
        assert_eq!(op("/", 1, 2), Value::from(0.5));
        assert_eq!(op("/", 4, 2), Value::from(2.0));
        assert_eq!(op("+", decimal("1"), decimal("2")), decimal("3"));
        assert_eq!(op("+", decimal("1.5"), 2), decimal("3.5"));
        assert_eq!(op("*", 0.1, decimal("3")), decimal("0.3"));
        assert_eq!(op("/", decimal("1"), decimal("4")), decimal("0.25"));
        assert_eq!(op("/", 1, decimal("3")), decimal("0.3333333333333333333333333333333333"));
        assert_eq!(op("/", decimal("2"), 3), decimal("0.6666666666666666666666666666666667"));
    }
    #[test]
    fn arithmetic_errors() {
        for (operator, left, right) in [
            ("/", Value::from(1), Value::from(0)),
            ("/", decimal("1"), decimal("0")),
            ("+", Value::from(i128::MAX), Value::from(1)),
            ("*", Value::from(f64::MAX), Value::from(2.0)),
        ] {
            let operator = Operator::from_symbol(operator).unwrap();
            assert!(operator.cast_and_evaluate(&left, &right).is_err(), "{operator:?}");
        }
    }
    #[test]
    fn dates_and_durations() {
        assert_eq!(
            op("-", datetime("2024-02-01T10:00:00Z"), datetime("2024-01-31T10:00:00Z")),
            Value::from(86_400)
        );
        // The seconds that passed
        assert_eq!(
            op("-", datetime("2024-02-01T10:00:00.1Z"), datetime("2024-02-01T09:59:59.9Z")),
            Value::from(0)
        );
        assert_eq!(
            op("-", datetime("2024-02-01T09:59:59.9Z"), datetime("2024-02-01T10:00:00.1Z")),
            Value::from(-1)
        );
        // Naive datetimes are cut off to seconds first
        assert_eq!(
            op("-", naive("2024-02-01T10:00:00.1"), naive("2024-02-01T09:59:59.9")),
            Value::from(1)
        );
        assert_eq!(op("-", date("2024-03-01"), date("2024-02-28")), Value::from(2));
        assert_eq!(
            op("-", naive("2024-03-01T00:00:00"), naive("2024-03-01T00:01:00")),
            Value::from(-60)
        );
        let day = duration(1, "day");
        assert_eq!(op("+", date("2024-02-28"), day.clone()), date("2024-02-29"));
        assert_eq!(op("+", day.clone(), date("2024-02-28")), date("2024-02-29"));
        assert_eq!(op("-", date("2024-03-01"), day.clone()), date("2024-02-29"));
        assert_eq!(
            op("+", datetime("2024-01-31T10:00:00Z"), duration(1, "month")),
            datetime("2024-02-29T10:00:00Z")
        );
        assert_eq!(op("+", day.clone(), day.clone()), duration(2, "day"));
        assert_eq!(op("-", day.clone(), day.clone()), duration(0, "day"));
        assert_eq!(op("*", day.clone(), 3), duration(3, "day"));
        assert_eq!(op("*", -3, day), duration(-3, "day"));

        let parse = |text: &str| Value::from(Duration::from_iso8601(text).unwrap());
        let (year, half_hour) = (parse("P1Y"), parse("PT30M"));
        assert_eq!(op("+", year.clone(), parse("P5M")), parse("P1Y5M"));
        assert_eq!(op("-", year.clone(), parse("P5M")), parse("P1Y-5M"));
        assert_eq!(op("*", year.clone(), 2), parse("P2Y"));
        let time = |text: &str| Value::from(text.parse::<jiff::civil::Time>().unwrap());
        for (before, duration, after) in [
            (date("2024-03-01"), &year, date("2025-03-01")),
            (datetime("2024-03-01T10:00:00.5Z"), &year, datetime("2025-03-01T10:00:00.5Z")),
            (naive("2024-03-01T10:00:00.5"), &year, naive("2025-03-01T10:00:00.5")),
            (time("23:45:00.5"), &half_hour, time("00:15:00.5")),
        ] {
            assert_eq!(op("+", before.clone(), duration.clone()), after);
            assert_eq!(op("-", after, duration.clone()), before);
        }
        for (operator, left, right, expected) in [
            (">", "PT25H", "P1D", T),
            ("<", "PT25H", "P1D", F),
            ("==", "PT60M", "PT1H", T),
            ("==", "P1Y6M", "P18M", T),
        ] {
            assert_eq!(op(operator, parse(left), parse(right)), expected);
        }
    }
    #[test]
    fn concatenation() {
        assert_eq!(op("<>", "foo", "bar"), Value::from("foobar"));
        assert_eq!(op("<>", "foo", 2024), Value::from("foo2024"));
        assert!(matches!(op("<>", ci("Foo"), "bar"), Value::CiString(s) if s.string == "Foobar"));
        assert!(matches!(op("<>", "Foo", ci("bar")), Value::CiString(s) if s.string == "Foobar"));
    }
    #[test]
    fn logical_operators_return_an_operand() {
        assert_eq!(op("||", NIL, 1), Value::from(1));
        assert_eq!(op("||", F, NIL), NIL);
        assert_eq!(op("||", 2, 1), Value::from(2));
        assert_eq!(op("&&", 2, 1), Value::from(1));
        assert_eq!(op("&&", NIL, 1), NIL);
        assert_eq!(op("&&", F, 1), F);
    }
    #[test]
    fn nil_operands() {
        for operator in ["==", "!=", "<", "<=", ">", ">=", "in", "+", "-", "*", "/", "<>"] {
            assert_eq!(op(operator, NIL, 1), NIL, "nil {operator} 1");
            assert_eq!(op(operator, 1, NIL), NIL, "1 {operator} nil");
        }
        assert_eq!(op("is_nil", NIL, true), T);
        assert_eq!(op("is_nil", NIL, false), F);
        assert_eq!(op("is_nil", 1, false), T);
        assert_eq!(op("is_nil", 1, NIL), NIL);
    }
    #[test]
    fn comparison() {
        assert_eq!(op("==", 1, 1.0), T);
        assert_eq!(op("==", decimal("1.0"), 1), T);
        assert_eq!(op("==", ci("FOO"), "foo"), T);
        assert_eq!(op("!=", "FOO", "foo"), T);
        assert_eq!(op("<", date("2024-01-31"), date("2024-02-01")), T);
        assert_eq!(op(">=", 2, decimal("2")), T);
        assert_eq!(op(">", "b", "a"), T);
    }

    // Membership is about equality of what values mean, not of how they are represented.
    #[test]
    fn membership() {
        assert_eq!(op("in", "b", list!["a", "b"]), T);
        assert_eq!(op("in", "z", list!["a", "b"]), F);
        assert_eq!(op("in", "a", Value::list(Vec::<Value>::new())), F);
        assert_eq!(op("in", 1, list![1.0]), T);
        assert_eq!(op("in", 1.0, list![1]), T);
        assert_eq!(op("in", decimal("1"), list![1]), T);
        assert_eq!(op("in", decimal("1"), list!["1"]), T);
        assert_eq!(op("in", decimal("1.0"), list![decimal("1.00")]), T);
        assert_eq!(op("in", ci("FOO"), list!["foo"]), T);
        assert_eq!(op("in", "FOO", list![ci("foo")]), T);
        assert_eq!(op("in", atom!("foo"), list!["foo"]), T);
        assert_eq!(op("in", 1, list![decimal("1")]), T);
        for (left, right) in
            [(0.0, -0.0), (-0.0, 0.0)].map(|(a, b): (f64, f64)| (Value::from(a), Value::from(b)))
        {
            assert_eq!(op("in", left.clone(), list![right]), T);
            assert_eq!(op("in", left, list![0]), T);
        }
        assert_eq!(op("in", decimal("-0.0"), list![decimal("0.0")]), T);
        assert_eq!(op("in", decimal("-0.0"), list![0]), T);
    }
    // `ash::comparable::register` makes values of any kind comparable, which `in` respects.
    #[test]
    fn membership_of_custom_structs() {
        ash::comparable::register("Expr.Version", "string", |left, right| {
            let version = left.as_struct().and_then(|version| version.get("number")).cloned();
            ash::comparable::compare(&version.unwrap_or_default(), right)
        });
        let version = |number: &str| {
            let mut version = ash::value::StructValue::new("Expr.Version");
            version.fields.insert(atom!("number"), number.into());
            Value::from(version)
        };
        assert_eq!(op("in", version("1.0"), list!["1.0"]), T);
        assert_eq!(op("in", version("1.0"), list!["2.0"]), F);
        assert_eq!(op("in", "1.0", list![version("1.0")]), T);
        assert_eq!(op("in", version("1.0"), list![version("1.0")]), T);
        // How one pair of types is compared does not decide about others
        for _ in 0..3 {
            assert_eq!(op("in", 1, list![1.0]), T);
            assert_eq!(op("in", atom!("foo"), list!["foo"]), T);
            assert_eq!(op("in", "z", list!["a", "b"]), F);
            assert_eq!(op("in", decimal("1"), list!["1"]), T);
            assert_eq!(op("in", version("1.0"), list!["1.0"]), T);
        }
    }
    #[test]
    fn sets_are_sorted() {
        let expr = Operator::In.apply(Expr::field("a"), Expr::from(vec![3, 1, 3, 2]));
        assert_eq!(expr, Operator::In.apply(Expr::field("a"), Expr::from(vec![1, 2, 3])));
        let Expr::Op(op) = Operator::In.apply(1.into(), Expr::from(vec![3, 1])) else { panic!() };
        assert_eq!(op.right, Expr::from(vec![3, 1]));
        assert_eq!(Operator::IsNil.apply(NIL.into(), true.into()), Expr::from(true));
    }
    #[test]
    fn casting_fails() {
        let error = Operator::Div.cast_and_evaluate(&"abc".into(), &1.into()).unwrap_err();
        assert_eq!(error.message_text(), "Could not cast \"abc\" as :float");
    }
    #[test]
    fn signatures_are_complete() {
        for operator in Operator::ALL {
            assert!(!operator.signatures().is_empty(), "{operator:?}");
        }
        assert_eq!(Operator::Plus.signatures().len(), 16);
        assert_eq!(Operator::Minus.signatures().len(), 16);
    }
}

mod functions {
    use super::*;

    #[test]
    fn lists() {
        assert_eq!(call("at", [list![1, 2, 3], 0.into()]), Value::from(1));
        assert_eq!(call("at", [list![1, 2, 3], (-1).into()]), Value::from(3));
        assert_eq!(call("at", [list![1, 2, 3], 5.into()]), NIL);
        assert_eq!(call("count_nils", [list![NIL, 1, NIL]]), Value::from(2));
        assert_eq!(call("length", [list![1, 2]]), Value::from(2));
        assert_eq!(call("length", [NIL]), NIL);
        assert_eq!(call("has", [list![1, 2, 3], 1.into()]), T);
        assert_eq!(call("has", [list![1, 2, 3], 5.into()]), F);
        assert_eq!(call("has", [list![1.0], 1.into()]), T);
        assert_eq!(call("has", [NIL, 5.into()]), NIL);
        assert_eq!(call("intersects", [list![1, 2, 3], list![1]]), T);
        assert_eq!(call("intersects", [list![1, 2, 3], list![5]]), F);
        assert_eq!(call("intersects", [list![1], list![1.0]]), T);
        assert_eq!(call("intersects", [list![decimal("1.0")], list![1]]), T);
        assert_eq!(call("intersects", [list![1.5], list![1]]), F);
        assert_eq!(call("intersects", [list![1], NIL]), NIL);
        assert_eq!(call("intersects", [NIL, list![5]]), NIL);
    }
    #[test]
    fn numbers() {
        assert_eq!(call("rem", [5.into(), 3.into()]), Value::from(2));
        assert_eq!(call("rem", [(-5).into(), 3.into()]), Value::from(-2));
        assert_eq!(call("round", [1.5.into()]), Value::from(2.0));
        assert_eq!(call("round", [5.015.into(), 2.into()]), Value::from(5.01));
        assert_eq!(call("round", [2.675.into(), 1.into()]), Value::from(2.7));
        assert_eq!(call("round", [decimal("1.255"), 2.into()]), decimal("1.26"));
        assert_eq!(call("round", [decimal("-1.5")]), decimal("-2"));
        assert_eq!(call("round", [7.into(), 2.into()]), Value::from(7.0));
        assert_eq!(call("-", [7.into()]), Value::from(-7));
        assert_eq!(call("-", [duration(1, "day")]), duration(-1, "day"));
    }
    #[test]
    fn string_tests() {
        for (name, yes, no) in [
            ("contains", "oba", "baz"),
            ("string_starts_with", "foo", "bar"),
            ("string_ends_with", "bar", "foo"),
        ] {
            assert_eq!(call(name, ["foobar".into(), yes.into()]), T, "{name}");
            assert_eq!(call(name, ["foobar".into(), no.into()]), F, "{name}");
            assert_eq!(call(name, [ci("FooBar"), yes.into()]), T, "{name}");
            assert_eq!(call(name, ["FooBar".into(), ci(&yes.to_uppercase())]), T, "{name}");
            assert_eq!(call(name, ["FooBar".into(), yes.to_uppercase().into()]), F, "{name}");
            assert_eq!(call(name, [NIL, yes.into()]), NIL, "{name}");
            assert_eq!(call(name, ["foo".into(), NIL]), NIL, "{name}");
        }
    }
    #[test]
    fn strings() {
        assert_eq!(call("string_downcase", ["FoO".into()]), Value::from("foo"));
        assert_eq!(call("string_trim", [" a b ".into()]), Value::from("a b"));
        assert!(matches!(call("string_trim", [ci(" A ")]), Value::CiString(s) if s.string == "A"));
        assert_eq!(call("string_position", ["foo-bar".into(), "foo".into()]), Value::from(0));
        assert_eq!(call("string_position", ["🥳 Woo!".into(), "Woo".into()]), Value::from(2));
        assert_eq!(call("string_position", ["foo".into(), "bar".into()]), NIL);
        assert_eq!(call("string_position", [ci("FOO"), "oo".into()]), Value::from(1));
        assert_eq!(call("string_position", ["FOO".into(), ci("oo")]), Value::from(1));
        assert_eq!(call("string_position", [ci("FOO"), ci("oo")]), Value::from(1));
    }
    #[test]
    fn string_join() {
        let join =
            |values, joiner: Option<Value>| call("string_join", [values].into_iter().chain(joiner));
        assert_eq!(join(list!["one", "two"], Some(", ".into())), Value::from("one, two"));
        assert_eq!(join(list!["one", NIL], Some(", ".into())), Value::from("one"));
        assert_eq!(join(list![NIL, NIL], Some(", ".into())), Value::from(""));
        assert_eq!(join(list!["one", "two"], None), Value::from("onetwo"));
        assert_eq!(join(list!["one", NIL], None), Value::from("one"));
        for (values, joiner) in [
            (list![ci("one"), ci("two")], ci(", ")),
            (list![ci("one"), "two"], ", ".into()),
            (list!["one", ci("two")], ", ".into()),
            (list!["one", "two"], ci(", ")),
        ] {
            assert!(
                matches!(join(values, Some(joiner)), Value::CiString(s) if s.string == "one, two")
            );
        }
        for (values, joiner, expected) in [
            (list![ci("one"), NIL], Some(ci(", ")), "one"),
            (list![NIL, NIL], Some(ci(", ")), ""),
            (list![ci("one"), ci("two")], None, "onetwo"),
            (list![ci("one"), "two"], None, "onetwo"),
            (list![ci("one"), NIL], None, "one"),
        ] {
            assert!(matches!(join(values, joiner), Value::CiString(s) if s.string == expected));
        }
        assert_eq!(join(list![NIL, NIL], None), Value::from(""));
    }
    #[test]
    fn string_length_units() {
        let combining = format!("a{}", "\u{301}".repeat(10));
        let length =
            |unit: &str| call("string_length", [combining.clone().into(), Atom::new(unit).into()]);
        assert_eq!(length("graphemes"), Value::from(1));
        assert_eq!(length("codepoints"), Value::from(11));
        assert_eq!(length("bytes"), Value::from(21));
        for text in [combining.as_str().into(), ci(&combining)] {
            assert_eq!(call("string_length", [text.clone()]), Value::from(11));
            assert_eq!(call("string_length", [text, atom!("codepoints").into()]), Value::from(11));
        }
        assert_eq!(call("string_length", [ci("abc"), atom!("bytes").into()]), Value::from(3));
        let error = error(expr!(string_length("a", :words)));
        assert!(error.message_text().contains("Invalid unit :words"), "{error}");
    }
    #[test]
    fn string_split() {
        assert_eq!(known(expr!(string_split("foo-bar", "o-b"))), list!["fo", "ar"]);
        assert_eq!(known(expr!(string_split("a b"))), list!["a", "b"]);
        assert_eq!(known(expr!(string_split("ab", ""))), list!["", "a", "b", ""]);
        assert_eq!(known(expr!(string_split("ab", "", trim?: true))), list!["a", "b"]);
        // Options that do not exist change nothing
        assert_eq!(known(expr!(string_split("ab", "", split?: true))), list!["", "a", "b", ""]);
    }

    fn range(lower: impl Into<Value>, upper: impl Into<Value>) -> Value {
        Value::from(Range::new(lower, upper))
    }
    fn range_with(lower: impl Into<Value>, upper: impl Into<Value>, bounds: &str) -> Value {
        Value::from(Range::new(lower, upper).with_bounds(Bounds::parse(bounds).unwrap()))
    }
    #[test]
    fn range_functions() {
        assert_eq!(call("range_overlaps", [range(1, 10), range(5, 15)]), T);
        assert_eq!(call("range_overlaps", [range(1, 5), range(5, 10)]), F);
        assert_eq!(call("range_overlaps", [range_with(1, 5, "[]"), range(5, 10)]), T);
        assert_eq!(call("range_overlaps", [range(NIL, 5), range(3, NIL)]), T);
        assert_eq!(call("range_overlaps", [NIL, range(1, 5)]), NIL);
        assert_eq!(call("range_adjacent", [range(1, 5), range(5, 9)]), T);
        assert_eq!(call("range_adjacent", [range_with(1, 5, "[]"), range(5, 9)]), F);
        assert_eq!(call("range_contains", [range(1, 10), 5.into()]), T);
        assert_eq!(call("range_contains", [range(1, 10), 10.into()]), F);
        assert_eq!(call("range_contains", [range(1, 10), range(3, 5)]), T);
        assert_eq!(call("range_contains", [range(1, 10), NIL]), NIL);
        assert_eq!(call("range_lower", [range(1, 10)]), Value::from(1));
        assert_eq!(call("range_upper", [range(1, NIL)]), NIL);
        assert_eq!(call("range_lower", [Range::empty().into()]), NIL);
    }
    #[test]
    fn ranges_that_overlap() {
        let empty = || Value::from(Range::empty());
        for (left, right, expected) in [
            (range(5, 15), range(1, 10), T),
            (range(1, 10), range(2, 3), T),
            (range(1, 5), range(6, 10), F),
            // They only share a boundary
            (range_with(1, 5, "(]"), range_with(5, 10, "[]"), T),
            (range_with(1, 5, "[]"), range_with(5, 10, "()"), F),
            (range(1, 5), range_with(5, 10, "[]"), F),
            (range(NIL, NIL), range(100, 200), T),
            (range(NIL, 5), range(5, NIL), F),
            // Empty ranges
            (range(5, 5), range(1, 10), F),
            (range(1, 10), range_with(5, 5, "()"), F),
            (range(10, 1), range(1, 100), F),
            (empty(), range(1, 100), F),
            // A single value is not empty
            (range_with(5, 5, "[]"), range(1, 10), T),
            (range_with(5, 5, "[]"), range(6, 10), F),
            (range(1, 5), NIL, NIL),
        ] {
            assert_eq!(call("range_overlaps", [left.clone(), right.clone()]), expected);
            assert_eq!(call("range_overlaps", [right, left]), expected);
        }
    }
    #[test]
    fn ranges_next_to_each_other() {
        let empty = || Value::from(Range::empty());
        for (left, right, expected) in [
            (range_with(1, 5, "()"), range(5, 9), T),
            (range_with(1, 5, "()"), range_with(5, 9, "()"), F),
            (range(1, 5), range(6, 9), F),
            (empty(), range(1, 9), F),
            (empty(), empty(), F),
            (range(1, 5), NIL, NIL),
        ] {
            assert_eq!(call("range_adjacent", [left.clone(), right.clone()]), expected);
            assert_eq!(call("range_adjacent", [right, left]), expected);
        }
    }
    #[test]
    fn what_ranges_contain() {
        let empty = || Value::from(Range::empty());
        for (outer, inner, expected) in [
            (range(1, 10), 20.into(), F),
            (range(1, 10), 1.into(), T),
            (range_with(1, 10, "[]"), 10.into(), T),
            (range_with(1, 10, "()"), 1.into(), F),
            (range(1, 10), range(1, 10), T),
            (range(1, 10), range(5, 20), F),
            (range(NIL, 10), (-999).into(), T),
            (range(1, NIL), 999.into(), T),
            (empty(), 5.into(), F),
            (range(1, 10), empty(), T),
            (empty(), empty(), T),
            (NIL, 5.into(), NIL),
        ] {
            let text = format!("{outer:?} {inner:?}");
            assert_eq!(call("range_contains", [outer, inner]), expected, "{text}");
        }
    }
    #[test]
    fn bounds_of_ranges() {
        let (from, to) = (datetime("2026-01-01T00:00:00Z"), datetime("2026-02-01T00:00:00Z"));
        for (range, lower, upper) in [
            (NIL, NIL, NIL),
            (range_with(1, 10, "(]"), 1.into(), 10.into()),
            (range(NIL, 10), NIL, 10.into()),
            (range(1, NIL), 1.into(), NIL),
            (Range::empty().into(), NIL, NIL),
            (range(&from, &to), from, to),
        ] {
            assert_eq!(call("range_lower", [range.clone()]), lower);
            assert_eq!(call("range_upper", [range]), upper);
        }
    }

    #[test]
    fn dates() {
        let year = UtcDateTime::now().date().year();
        for (name, expected) in [("ago", year - 1), ("from_now", year + 1)] {
            for args in [vec![1.into(), atom!("year").into()], vec![duration(1, "year")]] {
                let Value::DateTime(shifted) = call(name, args) else { panic!() };
                assert_eq!(shifted.date().year(), expected);
            }
        }
        assert!(matches!(call("now", []), Value::DateTime(_)));
        assert_eq!(call("today", []), Value::from(UtcDateTime::now().date()));
        let day = atom!("day");
        assert_eq!(
            call("date_add", [date("2024-01-31"), 1.into(), atom!("month").into()]),
            date("2024-02-29")
        );
        assert_eq!(
            call("date_add", [date("2024-01-31"), 25.into(), atom!("hour").into()]),
            date("2024-02-01")
        );
        assert_eq!(call("date_add", [date("2024-01-31"), duration(1, "week")]), date("2024-02-07"));
        assert_eq!(
            call("datetime_add", [datetime("2024-01-31T12:00:00Z"), (-1).into(), day.into()]),
            datetime("2024-01-30T12:00:00Z")
        );
        assert_eq!(
            call("datetime_add", [naive("2024-01-31T12:00:00"), 30.into(), atom!("second").into()]),
            naive("2024-01-31T12:00:30")
        );
        assert_eq!(
            call("datetime_add", [naive("2024-01-31T12:00:00"), duration(1, "week")]),
            naive("2024-02-07T12:00:00")
        );
    }
    #[test]
    fn datetime_add_clamps() {
        let add = |start: &str, amount, unit| {
            ash::filter::functions::datetime_add(&datetime(start), amount, Atom::new(unit)).unwrap()
        };
        assert_eq!(add("2020-02-29T00:00:00Z", 3, "year"), datetime("2023-02-28T00:00:00Z"));
        assert_eq!(add("2020-02-29T00:00:00Z", 4, "year"), datetime("2024-02-29T00:00:00Z"));
        assert_eq!(add("2020-01-30T00:00:00Z", 1, "month"), datetime("2020-02-29T00:00:00Z"));
        assert_eq!(add("2021-10-31T00:00:00Z", -16, "month"), datetime("2020-06-30T00:00:00Z"));
        assert_eq!(add("2021-12-15T00:00:00Z", 3, "week"), datetime("2022-01-05T00:00:00Z"));
        assert_eq!(add("2021-03-05T00:00:00Z", -5, "day"), datetime("2021-02-28T00:00:00Z"));
        assert_eq!(add("2021-03-05T00:00:00Z", 90, "minute"), datetime("2021-03-05T01:30:00Z"));
        assert_eq!(add("0000-01-04T00:00:00Z", -6, "month"), datetime("-0001-07-04T00:00:00Z"));
        let now = Value::now();
        for (amount, unit, same_amount, same_unit) in
            [(3, "hour", 180, "minute"), (-5, "minute", -300, "second")]
        {
            let add = |amount: i64, unit: &str| {
                let args = [now.clone(), amount.into(), Atom::new(unit).into()];
                let shifted = call("datetime_add", args);
                assert_eq!(shifted, call("datetime_add", [now.clone(), duration(amount, unit)]));
                shifted
            };
            assert_eq!(add(amount, unit), add(same_amount, same_unit));
        }
    }
    #[test]
    fn start_of_day() {
        assert_eq!(call("start_of_day", [date("2024-01-31")]), datetime("2024-01-31T00:00:00Z"));
        let evening = datetime("2025-04-09T19:00:00Z");
        assert_eq!(call("start_of_day", [evening.clone()]), datetime("2025-04-09T00:00:00Z"));
        // It is the 10th in New Zealand
        assert_eq!(
            call("start_of_day", [evening, "Pacific/Auckland".into()]),
            datetime("2025-04-09T12:00:00Z")
        );
        // Clocks were changed at midnight
        assert_eq!(
            call("start_of_day", [date("2018-11-04"), "America/Sao_Paulo".into()]),
            datetime("2018-11-04T03:00:00Z")
        );
        let call = FunctionExpr::new(builtin("start_of_day").unwrap(), vec![]);
        assert!(call.evaluate(&[date("2024-01-31"), "Nowhere".into()]).is_err());
    }
    #[test]
    fn errors() {
        let failed = |args: [Value; 2]| {
            FunctionExpr::new(builtin("error").unwrap(), vec![]).evaluate(&args).unwrap_err()
        };
        let error = failed([
            ErrorKind::InvalidAttribute.into(),
            map! {
                field: atom!("title"),
                message: "must not equal %{value}",
                vars: map! { value: "x" },
                path: list!["a", 1],
            }
            .into(),
        ]);
        assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
        assert_eq!(error.get_field(), Some(atom!("title")));
        assert!(error.message_text().contains("must not equal \"x\""), "{error}");
        assert_eq!(error.path(), [Value::from("a"), Value::from(1)]);
        let custom = ErrorKind::Custom("Expr.TooLong", ErrorClass::Invalid);
        assert_eq!(failed([custom.into(), map! { max: 1 }.into()]).kind(), custom);
        let unknown = failed([atom!("Nope").into(), map! {}.into()]);
        assert!(unknown.message_text().contains("is not a known error"));
        assert_eq!(ErrorKind::from_name("Query.NotFound"), Some(ErrorKind::NotFound));
        assert_eq!(ErrorKind::from_name("Ash.Error.Query.NotFound"), Some(ErrorKind::NotFound));
        assert_eq!(ErrorKind::from_name("NotFound"), Some(ErrorKind::NotFound));
    }
}

mod expressions {
    use super::*;

    #[test]
    fn literals_and_containers() {
        assert_eq!(known(expr!(1 + 2)), Value::from(3));
        assert_eq!(known(expr!([1 + 1, "a"])), list![2, "a"]);
        assert_eq!(known(expr!(%{total: 1 + 1})), Value::from(map! { total: 2 }));
        assert_eq!(known(expr!(rem(1, 2) == 0)), F);
        assert_eq!(known(expr!(rem(2, 2) == 0)), T);
        assert_eq!(known(expr!("foo" <> type(2024, :string))), Value::from("foo2024"));
    }
    #[test]
    fn three_valued_logic() {
        // Without the simplifications of the macro
        let eval = |expr: Expr| match ash::expr::eval_hydrated(&expr, &EvalOpts::default()) {
            Ok(Evaluated::Known(value)) => value,
            other => panic!("{expr:?} is {other:?}"),
        };
        let (yes, no, nil) = (Expr::from(true), Expr::from(false), Expr::from(()));
        assert_eq!(eval(nil.clone().and(&no)), NIL);
        assert_eq!(eval(no.clone().and(&nil)), F);
        assert_eq!(eval(yes.clone().and(&nil)), NIL);
        assert_eq!(eval(yes.clone().and(1)), T);
        assert_eq!(eval(nil.clone().or(&yes)), T);
        assert_eq!(eval(nil.clone().or(&no)), F);
        assert_eq!(eval(no.clone().or(&nil)), NIL);
        assert_eq!(eval(nil.not()), NIL);
        assert_eq!(eval(Expr::from(1).not()), F);
    }
    #[test]
    fn conditions_only_evaluate_the_chosen_branch() {
        let failing = expr!(error(^ErrorKind::InvalidAttribute, %{message: "no"}));
        assert_eq!(known(expr!(if 1 == 1 { 1 } else { ^failing })), Value::from(1));
        assert_eq!(known(expr!(if nil { ^failing } else { 2 })), Value::from(2));
        assert_eq!(
            known(expr!(if 1 == 2 {
                1
            })),
            NIL
        );
        assert_eq!(error(failing).get_message(), Some("no"));
    }
    #[test]
    fn nil_checks() {
        assert_eq!(known(expr!(is_nil(nil))), T);
        assert_eq!(known(expr!(is_nil(1))), F);
        assert_eq!(known(expr!(is_distinct_from(1, nil))), T);
        assert_eq!(known(expr!(is_distinct_from(nil, nil))), F);
        assert_eq!(known(expr!(is_not_distinct_from(nil, nil))), T);
        assert_eq!(known(expr!(is_not_distinct_from(1, 1.0))), T);
    }
    #[test]
    fn paths() {
        let data = Value::from(map! { a: map! { ("b"): list![1, 2] }, ("c"): 3 });
        assert_eq!(known(expr!((^data)[:a][:b][1])), Value::from(2));
        assert_eq!(known(expr!((^data)["a"]["b"][-1])), Value::from(2));
        assert_eq!(known(expr!((^data)[:c])), Value::from(3));
        assert_eq!(known(expr!((^data)[:x][:y])), NIL);
        // There is nothing in a number to look into
        assert_eq!(known(expr!((^data)[:c][:d])), NIL);
    }
    #[test]
    fn paths_into_dates_and_other_values() {
        let day = jiff::civil::date(2024, 2, 29);
        assert_eq!(known(expr!((^day)[:year])), Value::from(2024));
        assert_eq!(known(expr!((^day)["month"])), Value::from(2));
        assert_eq!(known(expr!((^day)[:hour])), NIL);
        let at = day.at(10, 11, 12, 345_000);
        assert_eq!(known(expr!((^at)[:day])), Value::from(29));
        assert_eq!(known(expr!((^at)[:microsecond])), Value::tuple([345, 6]));
        assert_eq!(known(expr!((^at)[:time_zone])), NIL);
        assert_eq!(
            known(expr!((^UtcDateTime::from_civil(at))[:time_zone])),
            Value::from("Etc/UTC")
        );
        assert_eq!(known(expr!((^at.time())[:minute])), Value::from(11));
        let duration = ash::value::Duration { week: 2, ..Default::default() };
        assert_eq!(known(expr!((^duration)[:week])), Value::from(2));
        let price = Value::decimal(BigDecimal::new((-150).into(), 2));
        assert_eq!(known(expr!((^price.clone())[:sign])), Value::from(-1));
        assert_eq!(known(expr!((^price)[:coef])), Value::from(150));
        let union = Value::union("day", day);
        assert_eq!(known(expr!((^union.clone())[:value][:year])), Value::from(2024));
        assert_eq!(known(expr!((^union)[:type])), Value::atom("day"));
    }
    #[test]
    fn fragments_with_functions() {
        fn add(args: &[Value]) -> i128 {
            args.iter().filter_map(Value::as_int).sum()
        }
        assert_eq!(known(expr!(fragment(add, 1, 2))), Value::from(3));
        assert_eq!(known(expr!(lazy(|| 1 + 1) == 2)), T);
        assert_eq!(expr!(fragment(r"? > ?", 2, 1)), expr!(fragment("? > ?", 2, 1)));
        let raw = expr!(fragment(r"'#{a}' > ?", 1));
        assert!(format!("{raw:?}").contains("'\\#{a}' > ?"), "{raw:?}");
        let error = error(expr!(fragment("lower(?)")));
        assert!(error.message_text().contains("the same amount of question marks"), "{error}");
        let opts = EvalOpts { unknown_on_unknown_refs: true, ..Default::default() };
        assert_eq!(eval(&expr!(fragment("lower(?)", "A")), &opts).unwrap(), Evaluated::Unknown);
        // Only a function is `nil` for `nil`: the text could do anything with it.
        let result = eval(&expr!(fragment("coalesce(?, 1)", nil)), &opts).unwrap();
        assert_eq!(result, Evaluated::Unknown);
        assert_eq!(known(expr!(fragment(add, 1, nil))), NIL);
    }
    #[test]
    fn required() {
        let attribute = Value::from(map! { name: atom!("title"), resource: "Post" });
        assert_eq!(known(expr!(required!(1, ^attribute))), Value::from(1));
        let error = error(expr!(required!(nil, ^attribute)));
        assert_eq!(error.kind(), ErrorKind::Required);
        assert_eq!(error.get_field(), Some(atom!("title")));
        assert_eq!(error.get("type"), Some(&atom!("attribute").into()));
        assert_eq!(error.get("resource"), Some(&"Post".into()));

        for present in [F, 0.into(), "".into()] {
            assert_eq!(call("required!", [present.clone(), attribute.clone()]), present);
        }
        // The attribute only matters for the error
        assert_eq!(call("required!", ["x".into(), map! { resource: "Post" }.into()]), "x".into());
        let failed = |attribute: Map| {
            FunctionExpr::new(builtin("required!").unwrap(), vec![])
                .evaluate(&[NIL, attribute.into()])
                .unwrap_err()
        };
        let named = failed(map! { ("name"): atom!("title"), resource: "Post" });
        assert_eq!(named.get_field(), Some(atom!("title")));
        let text = failed(map! { name: atom!("title") }).message_text();
        assert!(text.contains("attribute must have :resource for required!"), "{text}");
        let text = failed(map! { resource: "Post" }).message_text();
        assert!(text.contains("attribute must have :name for required!"), "{text}");
        let function = builtin("required!").unwrap();
        for args in [vec![], vec![1.into()]] {
            assert!(ash::expr::function::build(function, args.clone()).is_err());
            let error = function.build(function, args).unwrap_err();
            assert_eq!(error.message_text(), "required! expects (value, attribute)");
        }
        assert!(!function.can_return_nil(&[]));
    }
    #[test]
    fn values_can_be_inserted_everywhere() {
        let name = "foo";
        assert_eq!(known(expr!("#{^name}-#{^name}")), Value::from("foo-foo"));
        assert_eq!(known(expr!(^1 + ^2)), Value::from(3));
        let (now, week) = (Value::now(), duration(1, "week"));
        assert_eq!(known(expr!((^now + ^week) - ^now)), Value::from(7 * 86_400));
        assert_eq!(known(expr!(^week + ^week)), duration(2, "week"));
        assert_eq!(known(expr!(^date("2024-02-28") + ^week)), date("2024-03-06"));
        assert_eq!(known(expr!(from_now(^week) > now())), T);
        assert_eq!(known(expr!(datetime_add(^naive("2024-01-31T12:00:00"), 30, :second))), {
            naive("2024-01-31T12:00:30")
        });
    }
    #[test]
    fn sigils_are_literals() {
        assert_eq!(expr!(~D[2024-01-01]), date("2024-01-01").into());
        assert_eq!(expr!(~U[2024-01-01 00:00:00Z]), datetime("2024-01-01T00:00:00Z").into());
        assert_eq!(expr!(~w(a b)a), [atom!("a"), atom!("b")].into());
        assert_eq!(expr!(~w(a b)), ["a", "b"].into());
        assert_eq!(expr!(ci("Foo")), ci("Foo").into());
    }
    #[test]
    fn semantic_equality() {
        assert_eq!(known(expr!(intersects([1.0], [1]))), T);
        assert_eq!(known(expr!(has([1.0], 1))), T);
        assert_eq!(known(expr!(1 in [1.0])), T);
        assert_eq!(known(expr!(intersects([1.5], [1]))), F);
    }
}

/// What the macro knows by name is everything there is.
#[test]
fn every_operator_and_aggregate_can_be_written() {
    let names = |exprs: &[Expr]| -> Vec<(Atom, bool)> {
        let call = |expr: &Expr| match expr {
            Expr::Call(call) => (call.name, call.operator),
            other => panic!("{other:?}"),
        };
        exprs.iter().map(call).collect()
    };
    let operators = names(&[
        expr!(a == b),
        expr!(a != b),
        expr!(a in b),
        expr!(is_nil(a)),
        expr!(a < b),
        expr!(a <= b),
        expr!(a > b),
        expr!(a >= b),
        expr!(a + b),
        expr!(a - b),
        expr!(a * b),
        expr!(a / b),
        expr!(a <> b),
        expr!(a && b),
        expr!(a || b),
    ]);
    let expected = Operator::ALL.map(|operator| (Atom::new(operator.symbol()), true));
    for ((name, is_operator), expected) in operators.into_iter().zip(expected) {
        // `is_nil(..)` looks like a function.
        assert_eq!((name, is_operator || name == "is_nil"), expected);
    }

    use ash::resource::AggregateKind;
    let aggregates = names(&[
        expr!(count(Profile)),
        expr!(first(Profile, field: :name)),
        expr!(sum(Profile, field: :name)),
        expr!(list(Profile, field: :name)),
        expr!(avg(Profile, field: :name)),
        expr!(max(Profile, field: :name)),
        expr!(min(Profile, field: :name)),
    ]);
    use AggregateKind::*;
    let kinds = [Count, First, Sum, List, Avg, Max, Min];
    assert_eq!(aggregates, kinds.map(|kind| (Atom::new(kind.as_str()), false)));
    assert!(matches!(expr!(exists(Profile, name == "a")), Expr::Exists(_)));
    let custom = expr!(custom_aggregate(Profile, field: :name));
    assert_eq!(names(&[custom]), [(atom!("custom_aggregate"), false)]);
}
resource! {
    Profile, data_layer: Ets, name: "ExprTest.Profile", validate_domain_inclusion?: false;
    attributes { uuid_primary_key :id  attribute :name, :string }
}

/// Visiting and replacing the parts of expressions.
mod traversal {
    use super::*;

    fn visited(expr: &Expr, mut f: impl FnMut(&Expr) -> bool) -> Vec<String> {
        let mut names = vec![];
        expr.walk(&mut |node| {
            names.extend(node.as_ref_expr().map(|reference| reference.name().to_string()));
            f(node)
        });
        names
    }
    #[test]
    fn walking() {
        let expr = expr!(title == "a").or(expr!(points > 1 and contents == "b"));
        assert_eq!(visited(&expr, |_| true), ["title", "points", "contents"]);
        // Skips what is inside of the `and`
        let and = |node: &Expr| matches!(node, Expr::Bool(ash::expr::BoolOp::And, ..));
        assert_eq!(visited(&expr, |node| !and(node)), ["title"]);
        assert!(expr.any(&mut |node| *node == Expr::from("b")));
        assert!(!expr.any(&mut |node| *node == Expr::from("c")));
        // Stops at the first one
        let mut refs = 0;
        assert!(expr.any(&mut |node| {
            refs += usize::from(node.as_ref_expr().is_some());
            refs > 0
        }));
        assert_eq!(refs, 1);
        assert_eq!(visited(&expr!([a, {b, %{key: c}}]), |_| true), ["a", "b", "c"]);
    }
    #[test]
    fn replacing() {
        let expr = expr!(points > 1 and not (points < 10));
        let mut count = 0;
        let mapped = expr.map(&mut |node| {
            count += 1;
            (*node == Expr::from(1)).then(|| 5.into())
        });
        assert_eq!(mapped, expr!(points > 5 and not (points < 10)));
        assert!(count > 6);
        // What replaces a part is not visited again
        let nested = expr.map(&mut |node| matches!(node, Expr::Not(_)).then(|| node.clone().not()));
        assert_eq!(nested, expr!(points > 1).and(expr!(points < 10).not().not()));
        assert_eq!(expr.map(&mut |_| None), expr);
        let failed = expr.try_map(&mut |node| match node {
            Expr::Not(_) => Err("no"),
            _ => Ok(None),
        });
        assert_eq!(failed, Err("no"));
    }
}

mod templates {
    use super::*;

    fn fill(expr: Expr) -> Expr {
        let actor = Value::from(map! { id: 1, org: map! { id: 2 } });
        let args = map! { q: "text", ("s"): 3 };
        let context = map! { shared: map! { key: "value" } };
        let tenant = Value::from("org_1");
        fill_template(
            &expr,
            &TemplateOpts {
                actor: Some(&actor),
                tenant: Some(&tenant),
                args: Some(&args),
                context: Some(&context),
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn values() {
        assert_eq!(fill(expr!(a == ^actor(:id))), expr!(a == 1));
        assert_eq!(fill(expr!(a == ^actor([:org, :id]))), expr!(a == 2));
        assert_eq!(fill(expr!(a || ^actor(:missing))), expr!(a || nil));
        assert_eq!(fill(expr!(a == ^arg(:q))), expr!(a == "text"));
        assert_eq!(fill(expr!(a == ^arg(:s))), expr!(a == 3));
        assert_eq!(fill(expr!(a == ^context([:shared, :key]))), expr!(a == "value"));
        assert_eq!(fill(expr!(a == ^tenant())), expr!(a == "org_1"));
        assert_eq!(fill(expr!(^ref(:title) == 1)), expr!(title == 1));
        assert_eq!(fill(expr!(^ref([:author], :name) == 1)), expr!(author.name == 1));
        assert_eq!(
            fill(expr!(exists(comments, a in [^arg(:q), "x"]) and not (b == ^arg(:q)))),
            expr!(exists(comments, a in ["text", "x"]) and not (b == "text"))
        );
    }
    #[test]
    fn templates_without_a_source_are_left_alone() {
        let expr = expr!(a == ^actor(:id) and b == ^arg(:x) and c == ^atomic_ref(:c));
        assert_eq!(fill_template(&expr, &TemplateOpts::default()).unwrap(), expr);
        let opts = EvalOpts { unknown_on_unknown_refs: true, ..Default::default() };
        assert_eq!(eval(&expr!(^actor(:id)), &opts).unwrap(), Evaluated::Unknown);
        assert_eq!(known(expr!(^actor(:id))), NIL);
    }
    #[test]
    fn actor_fields_have_to_be_loaded() {
        let not_loaded = ash::value::NotLoaded {
            field: atom!("org"),
            kind: ash::value::NotLoadedType::Relationship,
            resource: None,
        };
        let actor = Value::from(map! { org: Value::NotLoaded(not_loaded.into()) });
        let opts = TemplateOpts { actor: Some(&actor), ..Default::default() };
        let error = fill_template(&expr!(a == ^actor([:org, :id])), &opts).unwrap_err();
        assert!(error.message_text().contains("Actor field is not loaded"), "{error}");
    }
    #[test]
    fn references() {
        assert!(template::references_actor(&expr!(a == 1 or b == ^actor(:id))));
        assert!(!template::references_actor(&expr!(a == ^arg(:id))));
        assert!(template::references_argument(&expr!(exists(b, a == ^arg(:id)))));
        assert!(template::references_context(&expr!(if a { ^context(:b) })));
        assert!(template::references_relative_time(&expr!(a > ago(1, :day))));
        assert!(!template::references_relative_time(&expr!(a > 1)));
    }
    #[test]
    fn relative_time_is_anchored() {
        let as_of = "2024-01-31T10:00:00Z".parse::<UtcDateTime>().unwrap();
        let opts = TemplateOpts { as_of: Some(as_of), ..Default::default() };
        let fill = |expr: Expr| fill_template(&expr, &opts).unwrap();
        assert_eq!(fill(expr!(now())), Expr::from(as_of));
        let context = map! { shared: map! { as_of: as_of } };
        let shared = TemplateOpts { context: Some(&context), ..Default::default() };
        assert_eq!(fill_template(&expr!(a > now()), &shared).unwrap(), expr!(a > ^as_of));
        // A write to a period happens at its start.
        let portion = ash::value::Range::new(as_of, datetime("2024-07-01T00:00:00Z"));
        let context = map! { private: map! { as_of: portion } };
        let private = TemplateOpts { context: Some(&context), ..Default::default() };
        assert_eq!(fill_template(&expr!(now()), &private).unwrap(), Expr::from(as_of));
        for expr in [expr!(now()), expr!(today()), expr!(ago(7, :day)), expr!(from_now(7, :day))] {
            assert_eq!(fill_template(&expr, &TemplateOpts::default()).unwrap(), expr);
        }
        assert_eq!(fill(expr!(today())), date("2024-01-31").into());
        assert_eq!(fill(expr!(ago(1, :day))), datetime("2024-01-30T10:00:00Z").into());
        assert_eq!(fill(expr!(from_now(1, :month))), datetime("2024-02-29T10:00:00Z").into());
        let week = duration(1, "week");
        assert_eq!(fill(expr!(ago(^week))), datetime("2024-01-24T10:00:00Z").into());
        assert_eq!(
            format!("{:?}", fill(expr!(ago(amount, :day)))),
            format!("datetime_add({as_of:?}, -(amount), :day)")
                .replace(&format!("{as_of:?}"), &format!("{:?}", Value::from(as_of)))
        );
    }
    #[test]
    fn ad_hoc_calculations() {
        let calculation =
            ash::expr::calc(expr!(fragment("similarity(id, ?)", ^arg(:q))), None).unwrap();
        let args = map! { q: "text" };
        let opts = TemplateOpts { args: Some(&args), ..Default::default() };
        let filled = template::fill_calculation_template(&calculation, &opts).unwrap();
        let expected = expr!(fragment("similarity(id, ?)", "text"));
        assert_eq!(filled.module.opts().get("expr"), Some(&Value::expr(expected)));
    }
    #[test]
    fn what_can_be_nil() {
        assert!(template::can_return_nil(&expr!(nil)));
        assert!(!template::can_return_nil(&expr!(1)));
        assert!(template::can_return_nil(&expr!(title)));
        assert!(!template::can_return_nil(&expr!(exists(comments, a == 1))));
    }
}

mod overloads {
    use super::*;
    use ash::expr::OperatorExpr;
    use ash::types::resolver::find_overload;
    use ash::types::{StorageType, TypeResult};
    use ash::value::StructValue;
    use std::sync::Once;

    /// An amount in a currency.
    struct Money;
    impl Money {
        const NAME: &'static str = "Expr.Money";

        fn type_ref() -> TypeRef {
            TypeRef::new(&Money)
        }
        fn of(amount: i64) -> Value {
            let mut money = StructValue::new(Money::NAME);
            money.fields.insert(atom!("amount"), Value::from(amount));
            Value::from(money)
        }
        fn amount(value: &Value) -> Option<i128> {
            value.as_struct().map_or(value.as_int(), |money| money.get("amount")?.as_int())
        }
    }
    impl Type for Money {
        fn name(&self) -> Atom {
            atom!(Money::NAME)
        }
        fn storage_type(&self, _constraints: &Keyword) -> StorageType {
            StorageType::Map
        }
        fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
            if self.matches_type(&value, constraints) {
                Ok(value)
            } else {
                Err("is invalid".into())
            }
        }
        fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
            self.cast_input(value, constraints)
        }
        fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
            value.as_struct().is_some_and(|money| money.name == Money::NAME)
        }
        fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
            let money = Money::type_ref();
            vec![
                (Operator::Plus, [money.clone(), money.clone()], money.clone()),
                (Operator::LessThan, [money.clone(), "integer".into()], "boolean".into()),
                (Operator::Times, [money.clone(), "integer".into()], money),
            ]
        }
        fn evaluate_operator(
            &self,
            op: Operator,
            left: &Value,
            right: &Value,
        ) -> Result<Evaluated> {
            let (Some(left), Some(right)) = (Money::amount(left), Money::amount(right)) else {
                return Ok(Evaluated::Unknown);
            };
            Ok(match op {
                Operator::Plus => Money::of((left + right) as i64).into(),
                Operator::LessThan => (left < right).into(),
                _ => Evaluated::Unknown,
            })
        }
    }
    fn register() {
        static REGISTER: Once = Once::new();
        REGISTER
            .call_once(|| ash::config::update(|config| config.known_types.push(Money::type_ref())));
    }

    #[test]
    fn types_evaluate_operators() {
        register();
        assert_eq!(op("+", Money::of(1), Money::of(2)), Money::of(3));
        assert_eq!(op("<", Money::of(1), 2), T);
        assert_eq!(op("<", Money::of(3), 2), F);
        assert_eq!(op("+", Money::of(1), NIL), NIL);
        // Values of other types are none of its business
        assert_eq!(op("+", 1, 2), Value::from(3));
        assert_eq!(op("<", 3, 2), F);
        let overload = |op, left: Value| {
            let call = OperatorExpr { op, left: left.into(), right: 2.into() };
            find_overload(&call).map(|type_| type_.name())
        };
        assert_eq!(overload(Operator::Plus, 1.into()), None);
        // The type declares this one, but does not evaluate it
        assert_eq!(overload(Operator::Times, Money::of(1)), Some(atom!(Money::NAME)));
        let result = Operator::Times.evaluate(&Money::of(1), &2.into()).unwrap();
        assert_eq!(result, Evaluated::Unknown);
        assert_eq!(
            Operator::Plus.build(Money::of(1).into(), Money::of(2).into()).unwrap(),
            Money::of(3).into()
        );
    }
}

mod custom_expressions {
    use super::*;
    use ash::expr::CustomExpression;
    use std::sync::Once;

    /// The number of characters two strings have in common at the start.
    struct CommonPrefix;
    impl CustomExpression for CommonPrefix {
        fn name(&self) -> Atom {
            atom!("expr_common_prefix")
        }
        fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
            vec![vec![("string".into(), kw! {}), ("string".into(), kw! {})]]
        }
        fn expression(&self, data_layer: Atom, arguments: &[Expr]) -> Option<Expr> {
            fn common_prefix(args: &[Value]) -> usize {
                let text = |index: usize| args[index].as_str().unwrap_or_default().chars();
                text(0).zip(text(1)).take_while(|(a, b)| a == b).count()
            }
            let [left, right] = arguments else { return None };
            let is_simple =
                ["Ash.DataLayer.Simple", "Ash.DataLayer.Ets"].contains(&data_layer.as_str());
            is_simple.then(|| expr!(fragment(common_prefix, ^left, ^right)))
        }
    }

    #[test]
    fn are_callable_and_evaluate() {
        static REGISTER: Once = Once::new();
        REGISTER.call_once(|| {
            ash::config::update(|config| config.custom_expressions.push(&CommonPrefix))
        });
        assert_eq!(known(expr!(expr_common_prefix("foobar", "foobaz"))), Value::from(5));
        assert_eq!(known(expr!(expr_common_prefix("a" <> "b", "abc") + 1)), Value::from(3));
        assert_eq!(known(expr!(expr_common_prefix(nil, "abc"))), NIL);
    }
}
