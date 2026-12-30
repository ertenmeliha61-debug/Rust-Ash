//! Functions on ranges.

use super::any_can_return_nil;
use crate::expr::function::Evaluated;
use crate::expr::{Function, FunctionExpr};
use crate::{Atom, Expr, Result, Value, atom, signatures};

/// `range_adjacent(range, range)`: whether two ranges meet with no gap and no shared point.
pub struct RangeAdjacent;
impl Function for RangeAdjacent {
    signatures! { ["range(any)", "range(same)"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("range_adjacent")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::Range(left), Value::Range(right)] => left.is_adjacent(right).into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        any_can_return_nil(args)
    }
}

/// `range_contains(range, value)`: whether a range holds a point or another range.
pub struct RangeContains;
impl Function for RangeContains {
    signatures! {
        ["range(any)", "range(same)"] => "boolean",
        ["range(any)", "same"] => "boolean",
    }
    fn name(&self) -> Atom {
        atom!("range_contains")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::Range(range), value] => range.contains(value).into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        any_can_return_nil(args)
    }
}

/// `range_overlaps(range, range)`: whether two ranges share at least one point.
pub struct RangeOverlaps;
impl Function for RangeOverlaps {
    signatures! { ["range(any)", "range(same)"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("range_overlaps")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::Range(left), Value::Range(right)] => left.intersects(right).into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        any_can_return_nil(args)
    }
}

/// `range_lower(range)`: the lower bound; `nil` when there is none, and for empty ranges.
pub struct RangeLower;
impl Function for RangeLower {
    signatures! { ["any"] => "range_bound" }
    fn name(&self) -> Atom {
        atom!("range_lower")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::Range(range)] => range.lower.clone().into(),
            _ => Evaluated::Unknown,
        })
    }
}

/// `range_upper(range)`: the upper bound; `nil` when there is none, and for empty ranges.
pub struct RangeUpper;
impl Function for RangeUpper {
    signatures! { ["any"] => "range_bound" }
    fn name(&self) -> Atom {
        atom!("range_upper")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::Range(range)] => range.upper.clone().into(),
            _ => Evaluated::Unknown,
        })
    }
}
