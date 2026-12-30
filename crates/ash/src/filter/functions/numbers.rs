//! Functions on numbers.

use super::first_can_return_nil;
use crate::expr::function::Evaluated;
use crate::expr::{Function, FunctionExpr, Operator};
use crate::{AshError, Atom, Expr, Result, Value, atom, signatures};
use bigdecimal::{BigDecimal, RoundingMode, ToPrimitive};

/// `-value`: negates a number or duration.
pub struct Minus;
impl Function for Minus {
    signatures! { ["any"] => "same" }
    fn name(&self) -> Atom {
        atom!("-")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            [value] => Operator::Times.evaluate(value, &Value::Int(-1)),
            _ => Ok(Evaluated::Unknown),
        }
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `rem(dividend, divisor)`: the remainder of an integer division.
pub struct Rem;
impl Function for Rem {
    signatures! { ["integer", "integer"] => "integer" }
    fn name(&self) -> Atom {
        atom!("rem")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            [Value::Int(left), Value::Int(right)] => left
                .checked_rem(*right)
                .map(Evaluated::from)
                .ok_or_else(|| AshError::unknown("bad argument in arithmetic expression")),
            _ => Ok(Evaluated::Unknown),
        }
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// `round(number)` or `round(number, digits)`: rounds a float, decimal or integer, halves away
/// from zero.
pub struct Round;
impl Function for Round {
    signatures! {
        ["float", "integer"] => "float",
        ["decimal", "integer"] => "decimal",
        ["integer", "integer"] => "integer",
        ["float"] => "float",
        ["decimal"] => "decimal",
        ["integer"] => "integer",
    }
    fn name(&self) -> Atom {
        atom!("round")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let (value, digits) = match args {
            [value] => (value, 0),
            [value, Value::Int(digits)] => (value, *digits),
            _ => return Ok(Evaluated::Unknown),
        };
        match value {
            Value::Int(_) => Ok(value.into()),
            Value::Float(value) => {
                if !(0..=15).contains(&digits) {
                    return Err(AshError::unknown(format!(
                        "precision {digits} is out of valid range of 0..15"
                    )));
                }
                // The conversion is exact, so that halves are recognized like `Float.round/2` does.
                let rounded = BigDecimal::try_from(*value)
                    .ok()
                    .and_then(|v| v.with_scale_round(digits as i64, RoundingMode::HalfUp).to_f64());
                Ok(rounded.map_or(*value, |rounded| rounded.copysign(*value)).into())
            }
            Value::Decimal(value) => {
                let digits = i64::try_from(digits).unwrap_or(i64::MAX);
                if value.fractional_digit_count() <= digits {
                    return Ok(value.normalized().into());
                }
                Ok(value.with_scale_round(digits, RoundingMode::HalfUp).normalized().into())
            }
            _ => Ok(Evaluated::Unknown),
        }
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}
