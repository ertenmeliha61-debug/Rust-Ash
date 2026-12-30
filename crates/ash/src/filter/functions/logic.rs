//! Conditions, comparison with `nil`, and errors.

use super::any_can_return_nil;
use crate::expr::function::Evaluated;
use crate::expr::template::can_return_nil;
use crate::expr::{Function, FunctionExpr, FunctionRef, Operator};
use crate::{
    AshError, Atom, ErrorKind, Expr, Keyword, Result, Value, atom, comparable, signatures,
};
use std::sync::Arc;

/// `if(condition, do: value, else: other)`: only the branch that is chosen is evaluated.
pub struct If;
impl If {
    /// The branches in `[do: .., else: ..]`.
    fn branches(block: &Expr) -> Option<(Expr, Expr)> {
        let entries: Vec<(Atom, Expr)> = match block {
            Expr::Value(Value::Keyword(keyword)) => {
                keyword.iter().map(|(key, value)| (*key, Expr::value(value.clone()))).collect()
            }
            Expr::List(items) => items
                .iter()
                .map(|item| match item {
                    Expr::Tuple(pair) => match &pair[..] {
                        [Expr::Value(Value::Atom(key)), value] => Some((*key, value.clone())),
                        _ => None,
                    },
                    Expr::Value(Value::Tuple(pair)) => match &pair[..] {
                        [Value::Atom(key), value] => Some((*key, Expr::value(value.clone()))),
                        _ => None,
                    },
                    _ => None,
                })
                .collect::<Option<_>>()?,
            _ => return None,
        };
        let get = |name: &str| entries.iter().find(|(key, _)| *key == name).map(|(_, v)| v.clone());
        Some((get("do")?, get("else").unwrap_or(Expr::Value(Value::Nil))))
    }
    /// The branch for a condition that is known.
    fn choose(args: &[Expr]) -> Option<&Expr> {
        let [condition, when_true, when_false] = args else { return None };
        match condition {
            Expr::Value(value) => Some(if value.is_truthy() { when_true } else { when_false }),
            condition if !condition.is_expr() => Some(when_true),
            _ => None,
        }
    }
}
impl Function for If {
    signatures! {
        ["boolean", "any"] => "same",
        ["boolean", "any", "same"] => "same",
    }
    fn name(&self) -> Atom {
        atom!("if")
    }
    fn evaluate_nil_inputs(&self) -> bool {
        true
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        let args = match <[Expr; 2]>::try_from(args) {
            Ok([condition, block]) => {
                let (when_true, when_false) =
                    If::branches(&block).unwrap_or_else(|| (block, Expr::Value(Value::Nil)));
                vec![condition, when_true, when_false]
            }
            Err(args) => args,
        };
        match &args[..] {
            [Expr::Value(Value::Bool(true)), when_true, _] => Ok(when_true.clone()),
            [Expr::Value(Value::Bool(false) | Value::Nil), _, when_false] => Ok(when_false.clone()),
            _ => Ok(Expr::function(this, args)),
        }
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [condition, when_true, _] if condition.is_truthy() => when_true.into(),
            [_, _, when_false] => when_false.into(),
            [condition, when_true] if condition.is_truthy() => when_true.into(),
            _ => Evaluated::Known(Value::Nil),
        })
    }
    fn has_partial_evaluate(&self) -> bool {
        true
    }
    fn partial_evaluate(&self, call: &FunctionExpr) -> Result<Expr> {
        Ok(match If::choose(&call.args) {
            Some(branch) => branch.clone(),
            None => Expr::Function(Arc::new(call.clone())),
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        any_can_return_nil(args.get(1..).unwrap_or_default())
    }
}

/// `is_nil(value)`
pub struct IsNil;
impl Function for IsNil {
    signatures! { ["any"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("is_nil")
    }
    fn evaluate_nil_inputs(&self) -> bool {
        true
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        match <[Expr; 1]>::try_from(args) {
            Ok([value]) => Operator::IsNil.build(value, true.into()),
            Err(args) => Ok(Expr::function(this, args)),
        }
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(args.first().is_none_or(Value::is_nil).into())
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// Builds `operator` when neither side can be `nil`, which data layers can run faster.
fn distinct_or(operator: Operator, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
    match <[Expr; 2]>::try_from(args) {
        Ok([left, right]) if !can_return_nil(&left) && !can_return_nil(&right) => {
            operator.build(left, right)
        }
        Ok(args) => Ok(Expr::function(this, args.into())),
        Err(args) => Ok(Expr::function(this, args)),
    }
}

/// `is_distinct_from(left, right)`: like `!=`, but `nil` is a value like any other.
pub struct IsDistinctFrom;
impl Function for IsDistinctFrom {
    signatures! { ["any", "same"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("is_distinct_from")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate_nil_inputs(&self) -> bool {
        true
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        distinct_or(Operator::NotEq, this, args)
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [left, right] => (!comparable::try_equal(left, right)?).into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// `is_not_distinct_from(left, right)`: like `==`, but `nil` is equal to `nil`.
pub struct IsNotDistinctFrom;
impl Function for IsNotDistinctFrom {
    signatures! { ["any", "same"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("is_not_distinct_from")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate_nil_inputs(&self) -> bool {
        true
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        distinct_or(Operator::Eq, this, args)
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [left, right] => comparable::try_equal(left, right)?.into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// The entries of a map or keyword with names.
fn named_entries(value: &Value) -> Vec<(Atom, Value)> {
    match value {
        Value::Map(map) => map
            .iter()
            .filter_map(|(key, value)| Some((Atom::new(key.as_text()?), value.clone())))
            .collect(),
        Value::Keyword(keyword) => keyword.iter().cloned().collect(),
        _ => vec![],
    }
}

/// `error(kind, %{field: ..})`: the evaluation of the whole expression fails with an error. The kind
/// is an [`ErrorKind`] or its [name](ErrorKind::name), and the map has the fields of the error; the
/// field `vars` holds interpolation variables, and `path` the path.
pub struct Error;
impl Function for Error {
    signatures! { ["atom", "any"] => "no_return" }
    fn name(&self) -> Atom {
        atom!("error")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn private(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let [kind, fields] = args else { return Ok(Evaluated::Unknown) };
        let Some(kind) = kind.as_text().and_then(ErrorKind::from_name) else {
            return Err(AshError::framework(format!("{kind:?} is not a known error")));
        };
        let mut error = AshError::new(kind);
        for (name, value) in named_entries(fields) {
            error = match name.as_str() {
                "vars" => error.vars(&named_entries(&value).into_iter().collect::<Keyword>()),
                "path" => error.at_path(&value.wrap_list()),
                "field" | "fields" => error.with(name, crate::error::to_names(&value)),
                _ => error.with(name, value),
            };
        }
        Err(error)
    }
}

/// `required!(value, attribute)`: the value, or a `Required` error when it is `nil`. The attribute is
/// a map with at least its `name` and `resource`.
pub struct RequiredError;
impl Function for RequiredError {
    signatures! { ["any", "any"] => "unknown" }
    fn name(&self) -> Atom {
        atom!("required!")
    }
    fn private(&self) -> bool {
        true
    }
    fn evaluate_nil_inputs(&self) -> bool {
        true
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        let is_attribute = |expr: &Expr| {
            matches!(
                expr,
                Expr::Value(Value::Map(_) | Value::Keyword(_) | Value::Struct(_)) | Expr::Map(_)
            )
        };
        match &args[..] {
            [_, attribute] if is_attribute(attribute) => Ok(Expr::function(this, args)),
            _ => Err(AshError::unknown("required! expects (value, attribute)")),
        }
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let [value, attribute] = args else { return Ok(Evaluated::Unknown) };
        if !value.is_nil() {
            return Ok(value.into());
        }
        let field = |name: &str| {
            attribute.field(name).into_option().ok_or_else(|| {
                AshError::framework(format!("attribute must have :{name} for required!"))
            })
        };
        Err(AshError::new(ErrorKind::Required)
            .with("resource", field("resource")?)
            .with("field", field("name")?)
            .with("type", atom!("attribute")))
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}
