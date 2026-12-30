//! The `min`, `max`, `less_than` and `greater_than` constraints of numbers.

use super::{detail, error_if};
use crate::comparable;
use crate::error::ErrorDetail;
use crate::expr::Expr;
use crate::gettext::error_message;
use crate::{Atom, Keyword, Map, Value};
use std::cmp::Ordering;

struct Bound {
    name: &'static str,
    message: &'static str,
    /// The operator that holds for values outside of the bound.
    violated_by: &'static str,
    violated: fn(Ordering) -> bool,
}
const BOUNDS: [Bound; 4] = [
    Bound {
        name: "max",
        message: error_message("must be less than or equal to %{max}"),
        violated_by: ">",
        violated: Ordering::is_gt,
    },
    Bound {
        name: "min",
        message: error_message("must be greater than or equal to %{min}"),
        violated_by: "<",
        violated: Ordering::is_lt,
    },
    Bound {
        name: "less_than",
        message: error_message("must be less than %{less_than}"),
        violated_by: ">=",
        violated: Ordering::is_ge,
    },
    Bound {
        name: "greater_than",
        message: error_message("must be greater than %{greater_than}"),
        violated_by: "<=",
        violated: Ordering::is_le,
    },
];

/// The given bounds, in the order of the constraints.
fn given(constraints: &Keyword) -> impl DoubleEndedIterator<Item = (&'static Bound, &Value)> {
    constraints
        .iter()
        .filter(|(_, limit)| !limit.is_nil())
        .filter_map(|(key, limit)| Some((BOUNDS.iter().find(|b| b.name == key.as_str())?, limit)))
}
/// The violated bounds, the last constraint first.
pub(super) fn check(value: &Value, constraints: &Keyword) -> Vec<ErrorDetail> {
    constraints.iter().rev().filter_map(|(name, limit)| check_one(value, *name, limit)).collect()
}
/// The error of a constraint, if it is a violated bound.
pub(super) fn check_one(value: &Value, name: Atom, limit: &Value) -> Option<ErrorDetail> {
    let bound = BOUNDS.iter().find(|bound| bound.name == name.as_str() && !limit.is_nil())?;
    (bound.violated)(comparable::compare(value, limit))
        .then(|| detail(bound.message, Keyword::new().with(bound.name, limit)))
}
/// Checks the value of the expression, in the order of the constraints. `nil` passes all of them.
pub(super) fn check_atomic(value: Expr, constraints: &Keyword) -> Expr {
    given(constraints).rev().fold(value.clone(), |checked, (bound, limit)| {
        let condition = Expr::op(bound.violated_by, value.clone(), limit);
        error_if(condition, bound.message, Map::new().with(bound.name, limit), checked)
    })
}
