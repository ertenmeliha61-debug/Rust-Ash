//! Functions on lists.

use super::{any_can_return_nil, first_can_return_nil};
use crate::expr::function::Evaluated;
use crate::expr::{Function, FunctionExpr};
use crate::{AshError, Atom, Expr, Result, Value, atom, comparable, signatures};

/// `at(list, index)`: an element of a list. Negative indexes count from the end.
pub struct At;
impl Function for At {
    signatures! { ["[any]", "integer"] => "same" }
    fn name(&self) -> Atom {
        atom!("at")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [list @ Value::List(_), index] => list.get_path(std::slice::from_ref(index)).into(),
            [Value::Map(map), index] => {
                let entries = map.iter().map(|(k, v)| Value::tuple([k.clone(), v.clone()]));
                Value::list(entries).get_path(std::slice::from_ref(index)).into()
            }
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `count_nils(list)`: the number of `nil` elements.
pub struct CountNils;
impl Function for CountNils {
    signatures! { ["[any]"] => "integer" }
    fn name(&self) -> Atom {
        atom!("count_nils")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            [Value::List(list)] => Ok(list.iter().filter(|item| item.is_nil()).count().into()),
            _ => Err(AshError::unknown("Cannot use count_nils/1 on non-list inputs")),
        }
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `length(list)`: the number of elements.
pub struct Length;
impl Function for Length {
    signatures! { ["[any]"] => "integer" }
    fn name(&self) -> Atom {
        atom!("length")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            [Value::List(list)] => Ok(list.len().into()),
            [Value::Keyword(keyword)] => Ok(keyword.len().into()),
            _ => Err(AshError::unknown("Cannot use length/1 on non-list inputs")),
        }
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `has(list, element)`: whether a list contains an element.
pub struct Has;
impl Function for Has {
    signatures! { ["[any]", "same"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("has")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::List(list), element] => comparable::try_contains(list, element)?.into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `intersects(list, list)`: whether two lists have an element in common.
pub struct Intersects;
impl Function for Intersects {
    signatures! { ["[any]", "[same]"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("intersects")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(match args {
            [Value::List(left), Value::List(right)] => right
                .iter()
                .any(|item| left.iter().any(|other| comparable::equal(other, item)))
                .into(),
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        any_can_return_nil(args)
    }
}
