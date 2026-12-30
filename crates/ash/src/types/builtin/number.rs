use super::*;
use crate::comparable;
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::types::{Atomic, ConstraintFn, ConstraintKind, ConstraintSpec};
use crate::value::decimal;
use bigdecimal::{BigDecimal, ToPrimitive};
use rand::Rng;

/// `:float`
pub struct FloatType;
/// `:decimal`: numbers of arbitrary precision.
pub struct DecimalType;

fn bound_specs(kind: ConstraintKind) -> Vec<ConstraintSpec> {
    vec![
        ConstraintSpec::new("max", kind.clone(), "Enforces a maximum on the value"),
        ConstraintSpec::new("min", kind.clone(), "Enforces a minimum on the value"),
        ConstraintSpec::new(
            "greater_than",
            kind.clone(),
            "Enforces a minimum on the value (exclusive)",
        ),
        ConstraintSpec::new("less_than", kind, "Enforces a maximum on the value (exclusive)"),
    ]
}
/// The bounds as floats: the inclusive lower and upper one, for the generators.
fn float_range(constraints: &Keyword) -> (f64, f64) {
    let bound = |name| constraints.get(name).and_then(Value::as_f64);
    let highest = |a: Option<f64>, b: Option<f64>| a.into_iter().chain(b).reduce(f64::max);
    let lowest = |a: Option<f64>, b: Option<f64>| a.into_iter().chain(b).reduce(f64::min);
    let min = highest(bound("min"), bound("greater_than"));
    let max = lowest(bound("max"), bound("less_than"));
    match (min, max) {
        (Some(min), Some(max)) => (min, max.max(min)),
        (Some(min), None) => (min, min + min.abs().max(1000.0)),
        (None, Some(max)) => (max - max.abs().max(1000.0), max),
        (None, None) => (-1000.0, 1000.0),
    }
}
/// Tries random numbers until one satisfies the constraints.
fn bounded_generator(
    type_: &'static dyn Type,
    constraints: &Keyword,
    convert: impl Fn(f64) -> Value + Send + Sync + 'static,
) -> Gen {
    let (min, max) = float_range(constraints);
    let constraints = constraints.clone();
    Gen::new(move |rng| {
        let mut value = Value::Nil;
        for _ in 0..1000 {
            value = convert(rng.random_range(min..=max));
            if type_.apply_constraints(value.clone(), &constraints).is_ok() {
                break;
            }
        }
        value
    })
}

fn to_float(value: Value) -> TypeResult {
    match &value {
        Value::Nil => Ok(value),
        Value::Float(float) if float.is_finite() => Ok(value),
        Value::Int(int) => Ok(Value::Float(*int as f64)),
        _ => Err(TypeError::Invalid),
    }
}
/// `Float.parse/1`: digits, with an optional fraction and exponent.
fn parse_float(text: &str) -> Option<f64> {
    let (mantissa, _) = text.split_once(['e', 'E']).unwrap_or((text, ""));
    let digits = mantissa.strip_prefix(['+', '-']).unwrap_or(mantissa);
    let (int, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !is_number(int) || !is_number(fraction) {
        return None;
    }
    text.parse().ok().filter(|float: &f64| float.is_finite())
}

impl Type for FloatType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Float")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Float
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        bound_specs(ConstraintKind::Custom(ConstraintFn(|value| {
            FloatType
                .cast_input(value, &Keyword::new())
                .map_err(|_| "cannot be casted to float".to_owned())
        })))
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Float(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let errors = bounds::check(&value, constraints);
        unless_errors(value, errors)
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Str(text) => parse_float(text).map(Value::Float).ok_or(TypeError::Invalid),
            _ => to_float(value),
        }
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_float(value)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        if matches!(value, Value::Int(_)) { Err(TypeError::Invalid) } else { to_float(value) }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        Ok(bounds::check_atomic(value, constraints))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        Some(bounded_generator(&FloatType, constraints, Value::Float))
    }
}

fn to_decimal(value: Value) -> TypeResult {
    match &value {
        Value::Nil | Value::Decimal(_) => Ok(value),
        Value::Str(text) => decimal::parse(text).map(Value::from).ok_or(TypeError::Invalid),
        _ => decimal::from_number(&value).map(Value::from).ok_or(TypeError::Invalid),
    }
}
/// `:arbitrary` for no limit, or a number that `valid` accepts.
fn digits_kind(kind: ConstraintKind) -> ConstraintKind {
    ConstraintKind::Or(vec![ConstraintKind::OneOf(vec![Value::atom("arbitrary")]), kind])
}
fn scale(value: &BigDecimal) -> i64 {
    value.fractional_digit_count().max(0)
}
/// Cuts off digits, for the generator.
fn truncate(value: BigDecimal, constraints: &Keyword) -> BigDecimal {
    let value = match constraints.get_int("scale").and_then(|scale| scale.to_i64()) {
        Some(limit) if scale(&value) > limit => value.with_scale(limit),
        _ => value,
    };
    match constraints.get_int("precision").and_then(|precision| precision.to_u64()) {
        Some(precision) if value.digits() > precision => value.with_prec(precision).normalized(),
        _ => value,
    }
}

impl Type for DecimalType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Decimal")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Decimal
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let mut specs = vec![
            ConstraintSpec::new(
                "precision",
                digits_kind(ConstraintKind::PosInteger),
                "Enforces a maximum number of significant digits. Set to :arbitrary for no limit.",
            )
            .default(Value::atom("arbitrary")),
            ConstraintSpec::new(
                "scale",
                digits_kind(ConstraintKind::NonNegInteger),
                "Enforces a maximum number of decimal places. Set to :arbitrary for no limit.",
            )
            .default(Value::atom("arbitrary")),
        ];
        specs.extend(bound_specs(ConstraintKind::Custom(ConstraintFn(|value| {
            to_decimal(value).map_err(|_| "cannot be casted to decimal".to_owned())
        }))));
        specs
    }
    fn init(&self, mut constraints: Keyword) -> TypeResult<Keyword> {
        for name in ["scale", "precision"] {
            let limit = constraints.delete(name).and_then(Value::into_option);
            constraints.put_first(name, limit.unwrap_or(Value::atom("arbitrary")));
        }
        Ok(constraints)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Decimal(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let Value::Decimal(decimal) = &value else { return Ok(value) };
        let mut errors = vec![];
        for (name, limit) in constraints.iter().rev() {
            match (name.as_str(), limit) {
                ("precision", Value::Int(limit)) if i128::from(decimal.digits()) > *limit => {
                    errors.push(detail(
                        error_message("must have no more than %{precision} significant digits"),
                        crate::kw! { precision: *limit },
                    ));
                }
                ("scale", Value::Int(limit)) if i128::from(scale(decimal)) > *limit => {
                    errors.push(detail(
                        error_message("must have no more than %{scale} decimal places"),
                        crate::kw! { scale: *limit },
                    ));
                }
                (_, limit) => errors.extend(bounds::check_one(&value, *name, limit)),
            }
        }
        unless_errors(value, errors)
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_decimal(value)
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_decimal(value)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(_) => Err(TypeError::Invalid),
            value => to_decimal(value),
        }
    }
    fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        for name in ["precision", "scale"] {
            if constraints.get_int(name).is_some() {
                return Ok(Atomic::NotAtomic(format!(
                    "cannot atomically validate the `{name}` of a decimal with an expression"
                )));
            }
        }
        Ok(Atomic::Atomic(value))
    }
    fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        match value.to_value() {
            Some(value) => self.apply_constraints(value, constraints).map(Expr::Value),
            None => Ok(bounds::check_atomic(value, constraints)),
        }
    }
    fn equal(&self, left: &Value, right: &Value, _constraints: &Keyword) -> bool {
        match (left, right) {
            (Value::Nil, _) | (_, Value::Nil) => left == right,
            _ => comparable::equal(left, right),
        }
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let limits = constraints.clone();
        Some(bounded_generator(&DecimalType, constraints, move |float| {
            decimal::from_float(float).map(|value| truncate(value, &limits)).into()
        }))
    }
}
