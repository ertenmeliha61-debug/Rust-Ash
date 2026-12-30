//! Comparison of predicates on the same field, for reasoning about filters.

use super::boolean::negate;
use crate::comparable;
use crate::expr::{Operator, OperatorExpr};
use crate::{Expr, Value};
use std::cmp::Ordering;
use std::collections::BTreeSet;

/// How two predicates relate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredicateComparison {
    /// They always have the same result.
    MutuallyInclusive,
    /// They are never both true.
    MutuallyExclusive,
    /// Exactly one of them is true.
    MutuallyExclusiveAndCollectivelyExhaustive,
    /// The right one is true whenever the left one is.
    RightIncludesLeft,
    LeftIncludesRight,
    Unknown,
}
impl PredicateComparison {
    /// The comparison with the sides swapped.
    pub fn flip(self) -> Self {
        match self {
            PredicateComparison::RightIncludesLeft => PredicateComparison::LeftIncludesRight,
            PredicateComparison::LeftIncludesRight => PredicateComparison::RightIncludesLeft,
            other => other,
        }
    }
}

/// What a predicate says about its left side.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Claim {
    /// `x == 1` or `x in [1, 2]`: it is one of these values.
    OneOf(BTreeSet<Value>),
    LessThan(Value),
    IsNil(bool),
}
impl Claim {
    pub fn of(op: &OperatorExpr) -> Option<Claim> {
        let value = op.right.to_value().filter(|_| !op.right.is_expr())?;
        let set = |value: &Value| value.as_list().map(|values| values.iter().cloned().collect());
        match op.op {
            Operator::Eq if value.is_nil() => Some(Claim::IsNil(true)),
            Operator::Eq => Some(Claim::OneOf(BTreeSet::from([value]))),
            // Nothing is equal to `nil`.
            Operator::In => set(&value).map(|mut values: BTreeSet<Value>| {
                values.remove(&Value::Nil);
                Claim::OneOf(values)
            }),
            Operator::LessThan => Some(Claim::LessThan(value)),
            Operator::IsNil => value.as_bool().map(Claim::IsNil),
            _ => None,
        }
    }
    pub fn compare(&self, other: &Claim) -> PredicateComparison {
        use Claim::{IsNil, LessThan, OneOf};
        use PredicateComparison::*;
        match (self, other) {
            (a, b) if a == b => MutuallyInclusive,
            (OneOf(a), OneOf(b)) if a.is_disjoint(b) => match () {
                () if !have_equal_values(a, b) => MutuallyExclusive,
                () if a.len() == 1 => RightIncludesLeft,
                () if b.len() == 1 => LeftIncludesRight,
                () => Unknown,
            },
            (OneOf(a), OneOf(b)) => {
                if a.is_subset(b) {
                    RightIncludesLeft
                } else if b.is_subset(a) {
                    LeftIncludesRight
                } else {
                    Unknown
                }
            }
            (LessThan(a), LessThan(b)) => match comparable::try_compare(a, b) {
                Ok(Ordering::Less) => RightIncludesLeft,
                Ok(Ordering::Equal) => MutuallyInclusive,
                Ok(Ordering::Greater) => LeftIncludesRight,
                Err(_) => Unknown,
            },
            (OneOf(values), LessThan(limit)) => {
                let mut below = values.iter().map(|value| is_less(value, limit));
                match below.next() {
                    Some(Some(first)) if below.all(|b| b == Some(first)) => {
                        if first {
                            RightIncludesLeft
                        } else {
                            MutuallyExclusive
                        }
                    }
                    _ => Unknown,
                }
            }
            (IsNil(_), IsNil(_)) => MutuallyExclusiveAndCollectivelyExhaustive,
            (IsNil(true), _) => MutuallyExclusive,
            (IsNil(false), _) => LeftIncludesRight,
            (LessThan(_), OneOf(_)) | (_, IsNil(_)) => other.compare(self).flip(),
        }
    }
}
/// Whether values can be equal in an expression without being the same, like `1` and `1.0`. That is
/// only possible for values of different kinds, and for some kinds. `nil` does not count.
pub(crate) fn are_compared_loosely<'a>(values: impl IntoIterator<Item = &'a Value>) -> bool {
    let is_strict = |value: &Value| {
        matches!(
            value,
            Value::Bool(_)
                | Value::Int(_)
                | Value::Float(_)
                | Value::Decimal(_)
                | Value::Atom(_)
                | Value::Str(_)
                | Value::CiString(_)
                | Value::Date(_)
                | Value::Time(_)
                | Value::NaiveDateTime(_)
                | Value::DateTime(_)
        )
    };
    let mut values = values.into_iter().filter(|value| !value.is_nil());
    let Some(first) = values.next() else { return false };
    let kind = std::mem::discriminant(first);
    !is_strict(first) || values.any(|value| std::mem::discriminant(value) != kind)
}
/// Whether a value from each side is equal to one of the other.
pub(crate) fn have_equal_values(left: &BTreeSet<Value>, right: &BTreeSet<Value>) -> bool {
    if !are_compared_loosely(left.iter().chain(right)) {
        return !left.is_disjoint(right);
    }
    left.iter().any(|value| right.iter().any(|other| comparable::equal(value, other)))
}
/// `None` when the values can not be compared.
pub(crate) fn is_less(value: &Value, limit: &Value) -> Option<bool> {
    comparable::try_compare(value, limit).ok().map(Ordering::is_lt)
}

/// Compares two predicates with resolved names (`Ash.Filter.Predicate.compare/2`).
pub fn compare(left: &Expr, right: &Expr) -> PredicateComparison {
    if left == right {
        return PredicateComparison::MutuallyInclusive;
    }
    match (left, right) {
        (Expr::Op(a), Expr::Op(b)) if a.left == b.left => match (Claim::of(a), Claim::of(b)) {
            (Some(a), Some(b)) => a.compare(&b),
            _ => PredicateComparison::Unknown,
        },
        _ => PredicateComparison::Unknown,
    }
}

/// Rewrites an operator in terms of `==`, `<` and their negations, so that only those have to be
/// compared. For example, `x >= 1` is `not (x < 1)`, and for integers and dates `x <= 1` is
/// `x < 2`.
pub fn simplify(operator: &OperatorExpr) -> Option<Expr> {
    use Operator::{Eq, GreaterThan, GreaterThanOrEqual, LessThan, LessThanOrEqual, NotEq};
    let with = |op: Operator| Expr::operator(op, operator.left.clone(), operator.right.clone());
    let less_or_equal = || match next_value(&operator.right) {
        Some(next) => Some(Expr::operator(LessThan, operator.left.clone(), next)),
        None if operator.right.is_expr() => None,
        None => Some(with(LessThan).or(with(Eq))),
    };
    match operator.op {
        NotEq => Some(negate(with(Eq))),
        GreaterThanOrEqual => Some(negate(with(LessThan))),
        LessThanOrEqual => less_or_equal(),
        GreaterThan => less_or_equal().map(negate),
        _ => None,
    }
}
/// The smallest value that is greater, for types that have one.
fn next_value(value: &Expr) -> Option<Value> {
    match value.as_value()? {
        Value::Int(i) => i.checked_add(1).map(Value::Int),
        Value::Date(date) => date.tomorrow().ok().map(Value::Date),
        _ => None,
    }
}
