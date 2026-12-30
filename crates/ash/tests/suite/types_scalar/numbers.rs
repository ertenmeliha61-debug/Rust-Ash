//! Integers, floats, decimals and booleans.

use super::*;
use ash::expr::Expr;
use ash::types::Atomic;
use ash::{Atom, atom, expr};

fn check(type_: &str, value: impl Into<Value>, constraints: Keyword) -> TypeResult {
    types::cast(&TypeRef::from(type_), value.into(), &init(type_, constraints))
}

#[test]
fn integers() {
    let none = kw! {};
    assert_eq!(cast("integer", "10", &none), Ok(10.into()));
    assert_eq!(cast("integer", "-1", &none), Ok((-1).into()));
    assert_eq!(cast("integer", (), &none), Ok(Value::Nil));
    assert_eq!(cast("integer", "", &none), Ok(Value::Nil));
    for invalid in [Value::from("1.0"), 1.0.into(), " 1".into(), true.into(), decimal("1")] {
        assert_eq!(cast("integer", invalid, &none), Err(TypeError::Invalid));
    }
    let limits = kw! { min: 2, max: 4 };
    assert_eq!(check("integer", 3, limits.clone()), Ok(3.into()));
    assert_eq!(
        check("integer", 1, limits.clone()),
        Err(TypeError::detail("must be greater than or equal to %{min}", kw! { min: 2 }))
    );
    assert_eq!(
        check("integer", 5, limits.clone()),
        Err(TypeError::detail("must be less than or equal to %{max}", kw! { max: 4 }))
    );
    for value in generate(&"integer".into(), &limits, 50) {
        assert!(apply("integer", value, &limits).is_ok());
    }
}

#[test]
fn atomic_integers() {
    let integer = TypeRef::from("integer");
    let cast = |value: Expr| types::cast_atomic(&integer, value, &kw! { min: 0, max: 2 });
    assert_eq!(cast(1.into()), Ok(Atomic::Atomic(1.into())));
    assert!(cast(3.into()).is_err());
    let field = Expr::field("score");
    assert_eq!(cast(field.clone()), Ok(Atomic::Atomic(field)));
}

/// Evaluates the checks that constraints add to an atomic update.
fn eval_checked(
    type_: &str,
    value: impl Into<Value>,
    constraints: Keyword,
) -> Result<Value, String> {
    use ash::expr::function::Evaluated;
    let constraints = init(type_, constraints);
    // A literal would be checked right away, so hide it behind an expression.
    let hidden = Expr::call("if", vec![true.into(), Expr::Value(value.into()), ().into()]);
    let expr = types::apply_atomic_constraints(&type_.into(), hidden, &constraints).unwrap();
    match ash::expr::eval(&expr, &Default::default()) {
        Ok(Evaluated::Known(value)) => Ok(value),
        Ok(Evaluated::Unknown) => panic!("{expr:?} is unknown"),
        Err(error) => Err(error.message_text()),
    }
}

#[test]
fn atomic_constraints_are_checked_when_evaluated() {
    let limits = kw! { min: 2, max: 4 };
    assert_eq!(eval_checked("integer", 3, limits.clone()), Ok(3.into()));
    assert_eq!(eval_checked("integer", (), limits.clone()), Ok(Value::Nil));
    let error = eval_checked("integer", 1, limits.clone()).unwrap_err();
    assert!(error.contains("must be greater than or equal to 2"), "{error}");
    let error = eval_checked("integer", 5, limits).unwrap_err();
    assert!(error.contains("must be less than or equal to 4"), "{error}");

    for type_ in ["float", "decimal"] {
        let limits = kw! { greater_than: 0, less_than: 10 };
        assert!(eval_checked(type_, 5.0, limits.clone()).is_ok());
        assert_eq!(eval_checked(type_, (), limits.clone()), Ok(Value::Nil));
        let error = eval_checked(type_, 10.0, limits.clone()).unwrap_err();
        assert!(error.contains("must be less than "), "{error}");
        let error = eval_checked(type_, 0.0, limits).unwrap_err();
        assert!(error.contains("must be greater than "), "{error}");
    }

    let text = format!("a{}", "\u{301}".repeat(10));
    for unit in ["codepoints", "bytes"] {
        let limits = |max: i32| kw! { max_length: max, length_count: Atom::new(unit) };
        let error = eval_checked("string", text.clone(), limits(2)).unwrap_err();
        assert!(error.contains("length must be less than or equal to 2"), "{error}");
        assert_eq!(eval_checked("string", "abc", limits(5)), Ok("abc".into()));
    }
}

#[test]
fn floats() {
    let none = kw! {};
    for (text, value) in [("1", 1.0), ("1.5", 1.5), ("-1.5e3", -1500.0), ("+2.0", 2.0)] {
        assert_eq!(cast("float", text, &none), Ok(value.into()));
    }
    assert_eq!(cast("float", 1, &none), Ok(1.0.into()));
    for invalid in ["a", "1.", ".5", "inf", "NaN", "1.0 ", "1e999"] {
        assert_eq!(cast("float", invalid, &none), Err(TypeError::Invalid), "{invalid}");
    }
    let positive = kw! { greater_than: 0 };
    assert!(check("float", 1.0, positive.clone()).is_ok());
    for invalid in [0, -1] {
        let result = check("float", invalid, positive.clone());
        assert_eq!(messages(result), ["must be greater than 0.0"]);
    }
    let negative = kw! { less_than: 0 };
    assert!(check("float", -1.0, negative.clone()).is_ok());
    for invalid in [0, 1] {
        let result = check("float", invalid, negative.clone());
        assert_eq!(messages(result), ["must be less than 0.0"]);
    }
    let limits = init("float", kw! { min: -1.5, less_than: 2 });
    for value in generate(&"float".into(), &limits, 50) {
        assert!(apply("float", value, &limits).is_ok());
    }
}

mod decimals {
    use super::*;

    #[test]
    fn casting() {
        let none = kw! {};
        for value in [Value::from("1.5"), 1.5.into(), decimal("1.5")] {
            assert_eq!(cast("decimal", value.clone(), &none), Ok(decimal("1.5")));
            assert_eq!(load("decimal", value, &none), Ok(decimal("1.5")));
        }
        assert_eq!(cast("decimal", 1, &none), Ok(decimal("1")));
        for invalid in ["Infinity", "-Infinity", "Inf", "-Inf", "NaN", "sNaN", "a", "1.5a"] {
            assert_eq!(cast("decimal", invalid, &none), Err(TypeError::Invalid));
            assert_eq!(load("decimal", invalid, &none), Err(TypeError::Invalid));
        }
        assert!(types::equal(&"decimal".into(), &decimal("1.0"), &decimal("1.00"), &none));
        assert!(!types::equal(&"decimal".into(), &decimal("1.0"), &Value::Nil, &none));
    }

    #[test]
    fn exclusive_limits() {
        let positive = |value: i32| check("decimal", value, kw! { greater_than: 0 });
        let negative = |value: i32| check("decimal", value, kw! { less_than: 0 });
        assert_eq!((positive(1), negative(-1)), (Ok(decimal("1")), Ok(decimal("-1"))));
        for invalid in [0, 1] {
            assert_eq!(messages(positive(-invalid)), ["must be greater than 0"]);
            assert_eq!(messages(negative(invalid)), ["must be less than 0"]);
        }
    }

    #[test]
    fn arithmetic_with_other_numbers() {
        let price = || decimal("10.50");
        for (expr, expected) in [
            (expr!(^price() * 2), "21.00"),
            (expr!(2 * ^price()), "21.00"),
            (expr!(^price() + 1), "11.50"),
            (expr!(^price() - 1), "9.50"),
            (expr!(^price() / 2), "5.25"),
            (expr!(^price() * 2.0), "21.00"),
            (expr!(^price() * ^decimal("2")), "21.00"),
        ] {
            let result = ash::eval(&expr, &Default::default()).unwrap();
            assert_eq!(result, decimal(expected), "{expr:?}");
        }
    }

    #[test]
    fn precision_and_scale() {
        let precision = kw! { precision: 3 };
        for valid in ["123", "12.3", "1.23", "0.123"] {
            assert!(check("decimal", valid, precision.clone()).is_ok(), "{valid}");
        }
        for invalid in ["1234", "12.34"] {
            assert_eq!(
                messages(check("decimal", invalid, precision.clone())),
                ["must have no more than 3 significant digits"]
            );
        }
        let scale = kw! { scale: 2 };
        for valid in ["123", "12.3", "1.23", "1e5"] {
            assert!(check("decimal", valid, scale.clone()).is_ok(), "{valid}");
        }
        for invalid in ["1.234", "12.345"] {
            let result = check("decimal", invalid, scale.clone());
            assert_eq!(messages(result), ["must have no more than 2 decimal places"]);
        }
        assert!(check("decimal", "123.456", kw! { scale: 3 }).is_ok());
        assert!(check("decimal", "123.4567", kw! { scale: 3 }).is_err());
        let both = kw! { precision: 5, scale: 2 };
        assert!(check("decimal", "123.45", both.clone()).is_ok());
        let error = |value: &str| messages(check("decimal", value, both.clone()));
        assert!(error("123456.78")[0].contains("no more than 5 significant digits"));
        let places = "must have no more than 2 decimal places";
        assert!(error("123.456").iter().any(|message| message == places));
        assert_eq!(error("123456.789").len(), 2);
        let arbitrary = kw! { precision: atom!("arbitrary"), scale: atom!("arbitrary") };
        for constraints in [arbitrary, kw! {}] {
            assert!(check("decimal", "12345678901234567890.1234567890123", constraints).is_ok());
        }
        assert!(init_error("decimal", kw! { precision: 0 }).contains("expected positive integer"));
    }

    #[test]
    fn atomics() {
        let decimal = TypeRef::from("decimal");
        let cast = |constraints: Keyword| {
            types::cast_atomic(&decimal, Expr::field("amount"), &init("decimal", constraints))
        };
        for (constraints, name) in [
            (kw! { precision: 3 }, "precision"),
            (kw! { scale: 2 }, "scale"),
            (kw! { precision: 5, scale: 2 }, "precision"),
        ] {
            let Ok(Atomic::NotAtomic(reason)) = cast(constraints) else { panic!() };
            assert!(reason.contains(name), "{reason}");
        }
        assert!(matches!(cast(kw! { min: "0", max: "100" }), Ok(Atomic::Atomic(_))));
    }

    #[test]
    fn generator() {
        for constraints in [
            kw! { min: 1.23 },
            kw! { min: -10.0 },
            kw! { max: 1.23 },
            kw! { max: -10.0 },
            kw! { greater_than: 1.23 },
            kw! { greater_than: -10.0 },
            kw! { less_than: 1.23 },
            kw! { less_than: -10.0 },
            kw! { scale: 3 },
            kw! { precision: 7 },
            kw! {
                scale: 3,
                precision: 5,
                min: -1000.49,
                greater_than: -1100.23,
                max: 5000.23,
                less_than: 4000.234
            },
        ] {
            let constraints = init("decimal", constraints);
            for value in generate(&"decimal".into(), &constraints, 100) {
                let result = apply("decimal", value.clone(), &constraints);
                assert!(result.is_ok(), "{value:?} violates {constraints:?}");
            }
        }
    }
}

#[test]
fn booleans() {
    let none = kw! {};
    for (value, expected) in [("true", true), ("1", true), ("false", false), ("0", false)] {
        assert_eq!(cast("boolean", value, &none), Ok(expected.into()));
    }
    assert_eq!(cast("boolean", true, &none), Ok(true.into()));
    assert_eq!(cast("boolean", 1, &none), Err(TypeError::Invalid));
    assert_eq!(cast("boolean", "yes", &none), Err(TypeError::Invalid));
    assert_eq!(cast("boolean", "", &none), Ok(Value::Nil));
}
