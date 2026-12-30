//! Rendering of filters, without the values that sensitive fields are compared with.

use super::Filter;
use super::boolean::find;
use crate::expr::{OperatorExpr, Ref, RefField};
use crate::{Expr, Value};
use std::fmt;
use std::sync::Arc;

impl fmt::Debug for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.expression {
            Some(expression) => write!(f, "#Ash.Filter<{:?}>", redact(expression)),
            None => f.write_str("#Ash.Filter<nil>"),
        }
    }
}

/// Hides the values that are used together with sensitive fields.
pub(crate) fn redact(expr: &Expr) -> Expr {
    if crate::config::show_sensitive() {
        return expr.clone();
    }
    expr.map(&mut |e| match e {
        Expr::Op(op) => Some(Expr::Op(Arc::new(redact_operator(op)))),
        Expr::Function(_) | Expr::Call(_) => Some(redact_operands(e)),
        Expr::Value(_) | Expr::Ref(_) | Expr::Custom(_) => Some(e.clone()),
        _ => None,
    })
}
fn redact_operator(op: &OperatorExpr) -> OperatorExpr {
    let sensitive = is_sensitive(&op.left) || is_sensitive(&op.right);
    let side = |e: &Expr| if sensitive { scrub(e) } else { e.clone() };
    OperatorExpr { op: op.op, left: side(&op.left), right: side(&op.right) }
}
fn redact_operands(expr: &Expr) -> Expr {
    let sensitive = expr.children().into_iter().any(is_sensitive);
    if sensitive { expr.map_children(&mut |e| scrub(e)) } else { expr.clone() }
}
/// Hides every value in an expression that is used together with a sensitive field.
fn scrub(expr: &Expr) -> Expr {
    match expr {
        Expr::Ref(_) => expr.clone(),
        Expr::Bool(..) | Expr::Not(_) => expr.map_children(&mut |e| scrub(e)),
        Expr::Op(op) => Expr::Op(Arc::new(redact_operator(op))),
        Expr::Function(_) | Expr::Call(_) => redact_operands(expr),
        _ => Expr::Value(Value::str("**redacted**")),
    }
}
fn is_sensitive(expr: &Expr) -> bool {
    let is_sensitive_ref = |r: &Ref| match &r.field {
        RefField::Name(_) => false,
        RefField::Attribute(attribute) => attribute.sensitive,
        RefField::Calculation(calculation) => calculation.sensitive,
        RefField::Aggregate(aggregate) => aggregate.sensitive,
    };
    find(expr, &mut |e| matches!(e, Expr::Ref(r) if is_sensitive_ref(r)), true, true).is_some()
}
