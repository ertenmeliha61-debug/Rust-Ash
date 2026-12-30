//! Construction and simplification of boolean expressions (`Ash.Query.BooleanExpression`).

use super::predicate::are_compared_loosely;
use crate::expr::{BoolOp, Operator, OperatorExpr, chain};
use crate::process::with_stack;
use crate::{Expr, Value, comparable};
use std::sync::Arc;

/// Combines expressions without simplifying them. `nil` is no statement: it is dropped from an
/// `or`, and makes an `and` false (`BooleanExpression.new/3`).
pub fn combine(op: BoolOp, left: Expr, right: Expr) -> Expr {
    match (op, left.is_nil(), right.is_nil()) {
        (_, true, true) | (BoolOp::And, true, _) | (BoolOp::And, _, true) => false.into(),
        (BoolOp::Or, false, true) => left,
        (BoolOp::Or, true, false) => right,
        _ => chain::append(op, left, right),
    }
}

/// The negation of an expression, dropping double negations (`Ash.Query.Not.new/1`).
pub fn negate(expr: Expr) -> Expr {
    match expr {
        Expr::Value(Value::Nil) => Expr::Value(Value::Nil),
        Expr::Value(Value::Bool(value)) => (!value).into(),
        Expr::Not(inner) => Arc::unwrap_or_clone(inner),
        expr => Expr::Not(Arc::new(expr)),
    }
}

/// Combines expressions, dropping `true`, and collapsing to `false`
/// (`BooleanExpression.optimized_new/3`).
///
/// Predicates on the same ref are merged where possible: `x in [1, 2, 3] and x != 1` becomes
/// `x in [2, 3]`. Contradictions such as `x == 1 and x in [2, 3]` are left alone, since a filter
/// that turns into `false` would be confusing.
pub fn optimized(op: BoolOp, left: Expr, right: Expr) -> Expr {
    use BoolOp::{And, Or};
    use Operator::{Eq, In, NotEq};

    if left.is_nil() && right.is_nil() {
        return false.into();
    }
    match op {
        And if left.is_false() || right.is_false() || left.is_nil() || right.is_nil() => {
            return false.into();
        }
        And if left.is_true() => return reoptimize(right),
        And if right.is_true() => return reoptimize(left),
        Or if left.is_true() || right.is_true() => return true.into(),
        Or if left.is_nil() || left.is_false() => return reoptimize(right),
        Or if right.is_nil() || right.is_false() => return reoptimize(left),
        _ => {}
    }

    match (&left, &right) {
        (Expr::Bool(left_op, ..), Expr::Bool(right_op, l, r))
            if *left_op == op && op == *right_op =>
        {
            let (l, r) = ((**l).clone(), (**r).clone());
            return with_stack(|| {
                let left = optimized(op, left, l);
                optimized(op, left, r)
            });
        }
        (Expr::Bool(..), Expr::Bool(..)) => return join(op, left, right),
        (_, Expr::Bool(..)) => return optimized(op, right, left),
        _ => {}
    }

    if let (Expr::Op(l), Expr::Op(r)) = (&left, &right) {
        match (l.op, r.op) {
            (In, NotEq | Eq) => return optimized(op, right, left),
            (NotEq, Eq) if !compares_refs(l) && !compares_refs(r) => {
                return optimized(op, right, left);
            }
            _ => {}
        }
    }
    if op == Or || is_ref_comparison(&left) || is_ref_comparison(&right) {
        return join(op, left, right);
    }

    if let (Expr::Op(l), Expr::Op(r)) = (&left, &right)
        && l.left == r.left
        && let Some(merged) = merge_predicates(l, r)
    {
        return merged;
    }
    if let (Expr::Bool(And, ..), Expr::Op(operator)) = (&left, &right)
        && matches!(operator.op, In | Eq)
        && let Some(merged) =
            merge_into(&left, operator, &right, crate::config::get().max_simplification_depth)
    {
        return merged;
    }
    join(op, left, right)
}

fn reoptimize(expr: Expr) -> Expr {
    match expr {
        Expr::Bool(op, left, right) => {
            optimized(op, Arc::unwrap_or_clone(left), Arc::unwrap_or_clone(right))
        }
        expr => expr,
    }
}
fn join(op: BoolOp, left: Expr, right: Expr) -> Expr {
    if left == right { left } else { chain::append(op, left, right) }
}
fn compares_refs(op: &OperatorExpr) -> bool {
    matches!(op.op, Operator::Eq | Operator::NotEq) && matches!(op.right, Expr::Ref(_))
}
fn is_ref_comparison(expr: &Expr) -> bool {
    matches!(expr, Expr::Op(op) if compares_refs(op))
}
/// The literal right side of an operator.
fn literal(op: &OperatorExpr) -> Option<&Value> {
    if op.right.is_expr() { None } else { op.right.as_value() }
}
/// The literal values of `ref in [..]`.
pub(crate) fn in_values(op: &OperatorExpr) -> Option<&[Value]> {
    match (&op.left, op.op) {
        (Expr::Ref(_), Operator::In) => literal(op)?.as_list(),
        _ => None,
    }
}
/// `left in values`, or `left == value` for a single value.
pub(crate) fn in_or_eq(left: &Expr, values: Vec<Value>) -> Expr {
    match <[Value; 1]>::try_from(values) {
        Ok([value]) => Expr::operator(Operator::Eq, left.clone(), value),
        Err(values) => Expr::operator(Operator::In, left.clone(), Value::List(Arc::new(values))),
    }
}

/// Merges two predicates with the same left side that both have to be true.
fn merge_predicates(left: &OperatorExpr, right: &OperatorExpr) -> Option<Expr> {
    use Operator::{Eq, In, NotEq};
    // Values that are only equal in an expression, such as `1` and `1.0`, can not be told apart here.
    let values =
        |op| in_values(op).or_else(|| literal(op).map(std::slice::from_ref)).unwrap_or_default();
    let (left_values, right_values) = (values(left), values(right));
    if right.op == In && are_compared_loosely(left_values.iter().chain(right_values)) {
        let is_ambiguous = |(a, b): (&Value, &Value)| a != b && comparable::equal(a, b);
        if left_values.iter().any(|a| right_values.iter().any(|b| is_ambiguous((a, b)))) {
            return None;
        }
    }
    match (left.op, right.op) {
        (Eq, In) => {
            let (value, values) = (literal(left)?, in_values(right)?);
            values.contains(value).then(|| Expr::Op(Arc::new(left.clone())))
        }
        (NotEq, In) => {
            // Nothing is known to be different from `nil`, so that does not match any of the values.
            let value = literal(left).filter(|value| !value.is_nil())?;
            let values = in_values(right)?;
            let rest: Vec<Value> = values.iter().filter(|v| *v != value).cloned().collect();
            Some(Expr::operator(In, right.left.clone(), Value::List(Arc::new(rest))))
        }
        (Eq, Eq) | (NotEq, NotEq) => {
            literal(left)?.loose_eq(literal(right)?).then(|| Expr::Op(Arc::new(left.clone())))
        }
        (In, In) => {
            let (left_values, right_values) = (in_values(left)?, in_values(right)?);
            let both: Vec<Value> =
                left_values.iter().filter(|v| right_values.contains(v)).cloned().collect();
            Some(if both.is_empty() { false.into() } else { in_or_eq(&left.left, both) })
        }
        _ => None,
    }
}
/// Merges a predicate into the first predicate of a conjunction that it can be merged with. Only the
/// last `count` operands are looked at, so that adding to a long filter does not get slower and slower.
fn merge_into(expr: &Expr, operator: &OperatorExpr, addition: &Expr, count: usize) -> Option<Expr> {
    let last = last_operands(expr, count);
    let mergeable = &mut |e: &Expr| matches!(e, Expr::Op(op) if can_merge(op, operator));
    let first = last.iter().rposition(|operand| find(operand, mergeable, false, true).is_some())?;
    let merged = optimized(BoolOp::And, last[first].clone(), addition.clone());
    if last.len() == count && matches!(merged, Expr::Bool(..)) {
        // They only go next to each other. That is not worth it in a long filter, which would nest
        // deeper each time.
        return None;
    }
    replace_operand(expr, &mut { first }, merged).ok()
}
/// The last operands of a conjunction, the very last one first.
fn last_operands(expr: &Expr, count: usize) -> Vec<&Expr> {
    let mut operands = vec![];
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            _ if operands.len() == count => break,
            Expr::Bool(BoolOp::And, left, right) => pending.extend([&**left, right]),
            expr => operands.push(expr),
        }
    }
    operands
}
/// Replaces the operand that `skip` others come after. Returns the replacement when there are fewer.
fn replace_operand(expr: &Expr, skip: &mut usize, replacement: Expr) -> Result<Expr, Expr> {
    match expr {
        Expr::Bool(BoolOp::And, left, right) => {
            with_stack(|| match replace_operand(right, skip, replacement) {
                Ok(right) => Ok(Expr::Bool(BoolOp::And, left.clone(), Arc::new(right))),
                Err(replacement) => replace_operand(left, skip, replacement)
                    .map(|left| Expr::Bool(BoolOp::And, Arc::new(left), right.clone())),
            })
        }
        _ if *skip == 0 => Ok(replacement),
        _ => {
            *skip -= 1;
            Err(replacement)
        }
    }
}
fn can_merge(left: &OperatorExpr, addition: &OperatorExpr) -> bool {
    use Operator::{Eq, In, NotEq};
    if left.left != addition.left || literal(left).is_none() {
        return false;
    }
    match (left.op, addition.op) {
        (Eq | NotEq, In) => in_values(addition).is_some(),
        (Eq, Eq) => literal(addition).is_some(),
        _ => false,
    }
}

/// What to do after visiting an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Go on with the expressions inside of it.
    Continue,
    /// Go on, but skip the expressions inside of it.
    Skip,
    /// Stop.
    Halt,
}
/// Visits expressions, parents first, except for the ones inside of `parent` and `exists`, which
/// are about other resources (`Ash.Filter.reduce/3`). Returns whether it was not halted.
pub(crate) fn visit<'a>(expr: &'a Expr, f: &mut dyn FnMut(&'a Expr) -> Step) -> bool {
    let mut halted = false;
    expr.walk(&mut |expr| {
        let step = if halted { Step::Halt } else { f(expr) };
        halted = step == Step::Halt;
        step == Step::Continue && !matches!(expr, Expr::Exists(_) | Expr::Parent(_))
    });
    !halted
}

/// Finds an expression that matches, not looking into containers, `exists` and `parent`, nor into
/// `or` or `and` unless told to (`Ash.Filter.find/5`).
pub fn find<'a>(
    expr: &'a Expr,
    pred: &mut dyn FnMut(&Expr) -> bool,
    ors: bool,
    ands: bool,
) -> Option<&'a Expr> {
    let mut found = None;
    visit(expr, &mut |e| {
        if pred(e) {
            found = Some(e);
            return Step::Halt;
        }
        match e {
            Expr::Bool(BoolOp::Or, ..) if !ors => Step::Skip,
            Expr::Bool(BoolOp::And, ..) if !ands => Step::Skip,
            Expr::Custom(_) | Expr::List(_) | Expr::Tuple(_) | Expr::Map(_) => Step::Skip,
            _ => Step::Continue,
        }
    });
    found
}
