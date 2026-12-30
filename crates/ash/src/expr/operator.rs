//! Operators. The counterpart of `Ash.Query.Operator.*`.

use super::function::{ArgType, Evaluated, cast_value, try_cast};
use super::signature::OperandTypes;
use super::template::can_return_nil;
use super::{Expr, RefField, arithmetic};
use crate::{AshError, Atom, Keyword, Result, TypeRef, Value, atom, comparable};
use std::fmt;
use std::sync::Arc;

/// Every built in operator. All of them are binary; `IsNil` takes a boolean on its right side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operator {
    Eq,
    NotEq,
    In,
    IsNil,
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
    Plus,
    Minus,
    Times,
    Div,
    /// `<>`
    Concat,
    /// `&&`: like `and`, but returns one of its operands.
    AndThen,
    /// `||`: like `or`, but returns one of its operands.
    OrElse,
}

impl Operator {
    pub const ALL: [Operator; 15] = [
        Operator::Eq,
        Operator::NotEq,
        Operator::In,
        Operator::IsNil,
        Operator::LessThan,
        Operator::LessThanOrEqual,
        Operator::GreaterThan,
        Operator::GreaterThanOrEqual,
        Operator::Plus,
        Operator::Minus,
        Operator::Times,
        Operator::Div,
        Operator::Concat,
        Operator::AndThen,
        Operator::OrElse,
    ];
    /// The symbol, as written in expressions.
    pub fn symbol(&self) -> &'static str {
        match self {
            Operator::Eq => "==",
            Operator::NotEq => "!=",
            Operator::In => "in",
            Operator::IsNil => "is_nil",
            Operator::LessThan => "<",
            Operator::LessThanOrEqual => "<=",
            Operator::GreaterThan => ">",
            Operator::GreaterThanOrEqual => ">=",
            Operator::Plus => "+",
            Operator::Minus => "-",
            Operator::Times => "*",
            Operator::Div => "/",
            Operator::Concat => "<>",
            Operator::AndThen => "&&",
            Operator::OrElse => "||",
        }
    }
    /// The name used in filter input maps, such as `%{age: %{less_than: 10}}`.
    pub fn name(&self) -> Atom {
        match self {
            Operator::Eq => atom!("eq"),
            Operator::NotEq => atom!("not_eq"),
            Operator::In => atom!("in"),
            Operator::IsNil => atom!("is_nil"),
            Operator::LessThan => atom!("less_than"),
            Operator::LessThanOrEqual => atom!("less_than_or_equal"),
            Operator::GreaterThan => atom!("greater_than"),
            Operator::GreaterThanOrEqual => atom!("greater_than_or_equal"),
            Operator::Plus => atom!("plus"),
            Operator::Minus => atom!("minus"),
            Operator::Times => atom!("times"),
            Operator::Div => atom!("div"),
            Operator::Concat => atom!("concat"),
            Operator::AndThen => atom!("and"),
            Operator::OrElse => atom!("or"),
        }
    }
    /// Whether the operator returns a boolean and can stand on its own in a filter.
    pub fn is_predicate(&self) -> bool {
        !matches!(
            self,
            Operator::Plus
                | Operator::Minus
                | Operator::Times
                | Operator::Div
                | Operator::Concat
                | Operator::AndThen
                | Operator::OrElse
        )
    }
    pub fn from_symbol(symbol: &str) -> Option<Operator> {
        Operator::ALL.into_iter().find(|op| op.symbol() == symbol)
    }
    /// Applies the operator to resolved operands: casts literals to the type of the ref on the
    /// other side, and evaluates it right away when both operands are literals that need no cast
    /// (`Ash.Query.Operator.new/3`).
    pub fn build(self, left: Expr, right: Expr) -> crate::Result<Expr> {
        if matches!(left, Expr::Ref(_)) || matches!(right, Expr::Ref(_)) {
            let (left, right) = self.cast_operands(left, right)?;
            return Ok(self.apply(left, right));
        }
        if left.is_expr() || right.is_expr() {
            return Ok(self.apply(left, right));
        }
        let (Some(left_value), Some(right_value)) = (left.to_value(), right.to_value()) else {
            return Ok(self.apply(left, right));
        };
        match self.evaluate(&left_value, &right_value)? {
            Evaluated::Known(value) => Ok(value.into()),
            Evaluated::Unknown => Ok(self.apply(left, right)),
        }
    }
    /// Casts the literal on one side to the type of the ref on the other side, with the first
    /// signature for which that is possible.
    fn cast_operands(self, left: Expr, right: Expr) -> crate::Result<(Expr, Expr)> {
        let is_computed = |e: &Expr| matches!(e, Expr::Op(_) | Expr::Function(_));
        if is_computed(&left) || is_computed(&right) {
            return Ok((left, right));
        }
        if self == Operator::Eq {
            return Ok(cast_equal(left, right));
        }
        let mut first_error = None;
        for signature in self.signatures() {
            match cast_to_signature(&signature.types, &left, &right) {
                Ok(Some(operands)) => return Ok(operands),
                Ok(None) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        Err(first_error.unwrap_or_else(|| {
            let types: Vec<String> =
                self.signatures().iter().map(|signature| signature.types.to_string()).collect();
            AshError::new(crate::ErrorKind::InvalidFilterValue)
                .value(Expr::operator(self, left, right))
                .message(format!("No matching types. Possible types: [{}]", types.join(", ")))
        }))
    }
}

/// What fields are equal to is compared as it is: numbers can be equal to numbers of other types,
/// and an instant is not equal to the second that it is in. Only the values that are not of the type
/// of the field because they come from JSON are cast: texts, lists and maps.
fn cast_equal(left: Expr, right: Expr) -> (Expr, Expr) {
    let cast = |literal: &Expr, field: &Expr| {
        let (type_, constraints) = ref_type(field)??;
        let Expr::Value(literal @ (Value::Str(_) | Value::List(_) | Value::Map(_))) = literal
        else {
            return None;
        };
        try_cast(literal, &type_, &constraints).filter(|value| !value.is_nil()).map(Expr::Value)
    };
    if let Some(right) = cast(&right, &left) {
        return (left, right);
    }
    match cast(&left, &right) {
        Some(left) => (left, right),
        None => (left, right),
    }
}

/// The type of the field that an operand refers to. The outer `None` means that the operand is not
/// a ref with a resolved name, the inner one that the field has no type.
fn ref_type(expr: &Expr) -> Option<Option<(TypeRef, Keyword)>> {
    match expr {
        Expr::Ref(reference) if !matches!(reference.field, RefField::Name(_)) => {
            Some(crate::types::resolver::determine_type(expr))
        }
        _ => None,
    }
}
/// Casts a literal to the type of a field. Expressions stay as they are.
fn cast_literal(value: &Expr, type_: Option<(TypeRef, Keyword)>) -> Option<Expr> {
    match type_ {
        Some((type_, constraints)) if !value.is_expr() => {
            try_cast(&value.to_value()?, &type_, &constraints).map(Expr::Value)
        }
        _ => Some(value.clone()),
    }
}
/// `None` when the operands do not fit the signature.
fn cast_to_signature(
    types: &OperandTypes,
    left: &Expr,
    right: &Expr,
) -> Result<Option<(Expr, Expr)>> {
    use ArgType::{Any, ArrayOfSame, Same};
    let array_of = |(type_, constraints): (TypeRef, Keyword)| {
        (TypeRef::array(type_), Keyword::new().with("items", constraints))
    };
    let unchanged = || Ok(Some((left.clone(), right.clone())));
    match types {
        OperandTypes::Any => unchanged(),
        OperandTypes::Same => Ok(match (ref_type(left), ref_type(right)) {
            (Some(type_), _) => cast_literal(right, type_).map(|right| (left.clone(), right)),
            (None, Some(type_)) => cast_literal(left, type_).map(|left| (left, right.clone())),
            (None, None) => None,
        }),
        OperandTypes::Pair(Any, ArrayOfSame) => {
            if let Some(type_) = ref_type(left) {
                let right = cast_literal(right, type_.map(array_of));
                return Ok(right.map(|right| (left.clone(), right)));
            }
            let item = ref_type(right).flatten().and_then(|(type_, constraints)| {
                let items = constraints.get_keyword("items").cloned().unwrap_or_default();
                Some((type_.array_inner()?.clone(), items))
            });
            Ok(cast_literal(left, item).map(|left| (left, right.clone())))
        }
        OperandTypes::Pair(Same | ArrayOfSame, Same | ArrayOfSame) => unchanged(),
        OperandTypes::Pair(left_type, right_type) => {
            let is_same = |type_: &ArgType| matches!(type_, Same | ArrayOfSame);
            // `same` takes the type of the other side.
            let left_type = if is_same(left_type) { right_type } else { left_type };
            let right_type = if is_same(right_type) { left_type } else { right_type };
            Ok(Some((cast_operand(left_type, left)?, cast_operand(right_type, right)?)))
        }
    }
}
fn cast_operand(type_: &ArgType, operand: &Expr) -> Result<Expr> {
    if operand.is_expr() {
        return Ok(operand.clone());
    }
    let Some(value) = operand.to_value() else { return Ok(operand.clone()) };
    match cast_value(type_, &value, false) {
        Some(value) => Ok(Expr::Value(value)),
        None => Err(AshError::unknown(format!("Could not cast {value:?} as {type_}"))),
    }
}

/// Evaluation.
impl Operator {
    /// When `false`, a `nil` operand makes the result `nil`.
    pub fn evaluate_nil_inputs(self) -> bool {
        matches!(self, Operator::IsNil | Operator::AndThen | Operator::OrElse)
    }
    pub fn can_return_nil(self, left: &Expr, right: &Expr) -> bool {
        match self {
            Operator::In => can_return_nil(left),
            Operator::IsNil | Operator::OrElse => can_return_nil(right),
            _ => can_return_nil(left) || can_return_nil(right),
        }
    }
    /// The expression for two operands that were cast already. A list on the right side of `in`
    /// becomes a set when the left side is a ref: sorted, and without duplicates.
    pub fn apply(self, left: Expr, right: Expr) -> Expr {
        let right = match (self, &left, right) {
            (Operator::IsNil, Expr::Value(Value::Nil), Expr::Value(Value::Bool(is_nil))) => {
                return Expr::Value(Value::Bool(is_nil));
            }
            (Operator::In, Expr::Ref(_), Expr::Value(Value::List(mut items))) => {
                if !items.is_sorted_by(|a, b| a < b) {
                    let items = Arc::make_mut(&mut items);
                    items.sort();
                    items.dedup();
                }
                Expr::Value(Value::List(items))
            }
            (Operator::In, Expr::Ref(_), Expr::List(items)) => {
                let mut set: Vec<Expr> = Vec::with_capacity(items.len());
                for item in items {
                    if !set.contains(&item) {
                        set.push(item);
                    }
                }
                Expr::List(set)
            }
            (_, _, right) => right,
        };
        Expr::operator(self, left, right)
    }
    /// Casts two values to the types that the operator needs, and evaluates it.
    pub fn cast_and_evaluate(self, left: &Value, right: &Value) -> Result<Evaluated> {
        let is_string = |value: &Value| matches!(value, Value::Str(_) | Value::CiString(_));
        let needs_cast = match self {
            Operator::IsNil => !matches!(right, Value::Nil | Value::Bool(_)),
            Operator::Div => !matches!(
                (left, right),
                (Value::Float(_), Value::Float(_)) | (Value::Decimal(_), Value::Decimal(_))
            ),
            Operator::Concat => !(is_string(left) && is_string(right)),
            _ => false,
        };
        if needs_cast {
            let (left, right) = self.cast_values(left, right)?;
            self.evaluate(&left, &right)
        } else {
            self.evaluate(left, right)
        }
    }
    /// Casts two values to the first signature that they fit.
    fn cast_values(self, left: &Value, right: &Value) -> Result<(Value, Value)> {
        let cast_one = |type_: &ArgType, value: &Value| {
            cast_value(type_, value, false)
                .ok_or_else(|| AshError::unknown(format!("Could not cast {value:?} as {type_}")))
        };
        let mut first_error = None;
        for signature in self.signatures() {
            let OperandTypes::Pair(left_type, right_type) = &signature.types else {
                return Ok((left.clone(), right.clone()));
            };
            let casted =
                cast_one(left_type, left).and_then(|left| Ok((left, cast_one(right_type, right)?)));
            match casted {
                Ok(casted) => return Ok(casted),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        Err(first_error.unwrap_or_else(|| AshError::framework("operators have signatures")))
    }
    /// Computes the result of the operator on two values.
    pub fn evaluate(self, left: &Value, right: &Value) -> Result<Evaluated> {
        if (left.is_nil() || right.is_nil()) && !self.evaluate_nil_inputs() {
            return Ok(Evaluated::Known(Value::Nil));
        }
        if crate::config::has_known_types()
            && let Some(result) = self.evaluate_overload(left, right)?
        {
            return Ok(Evaluated::Known(result));
        }
        let items = |value: &Value| match value {
            Value::List(items) => Ok(items.clone()),
            Value::Map(map) => {
                let entries = map.iter().map(|(k, v)| Value::tuple([k.clone(), v.clone()]));
                Ok(Arc::new(entries.collect()))
            }
            value => Err(AshError::unknown(format!(
                "`{}` expects a list, got: {value:?}",
                self.symbol()
            ))),
        };
        Ok(match self {
            Operator::Eq => comparable::try_equal(left, right)?.into(),
            Operator::NotEq => (!comparable::try_equal(left, right)?).into(),
            Operator::LessThan => comparable::try_compare(left, right)?.is_lt().into(),
            Operator::LessThanOrEqual => comparable::try_compare(left, right)?.is_le().into(),
            Operator::GreaterThan => comparable::try_compare(left, right)?.is_gt().into(),
            Operator::GreaterThanOrEqual => comparable::try_compare(left, right)?.is_ge().into(),
            Operator::IsNil if right.is_nil() => Evaluated::Known(Value::Nil),
            Operator::IsNil => (Value::Bool(left.is_nil()) == *right).into(),
            Operator::In => comparable::try_contains(&items(right)?, left)?.into(),
            Operator::AndThen if left.is_truthy() => right.into(),
            Operator::AndThen => left.into(),
            Operator::OrElse if left.is_truthy() => left.into(),
            Operator::OrElse => right.into(),
            Operator::Concat => arithmetic::concat(left, right)?,
            Operator::Plus | Operator::Minus | Operator::Times | Operator::Div => {
                arithmetic::evaluate(self, left, right)?
            }
        })
    }
    /// Lets the type whose overload fits the values evaluate the operator.
    fn evaluate_overload(self, left: &Value, right: &Value) -> Result<Option<Value>> {
        let call = OperatorExpr { op: self, left: left.into(), right: right.into() };
        let Some(type_) = crate::types::resolver::find_overload(&call) else { return Ok(None) };
        Ok(match type_.evaluate_operator(self, left, right)? {
            Evaluated::Known(value) => Some(value),
            Evaluated::Unknown => None,
        })
    }
}

/// An operator applied to two operands.
#[derive(Clone, PartialEq)]
pub struct OperatorExpr {
    pub op: Operator,
    pub left: Expr,
    pub right: Expr,
}

/// Long lists are cut off when an operator is shown.
const SHOWN_ITEMS: usize = 10;

impl fmt::Debug for OperatorExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let wrap = |e: &Expr| match e {
            Expr::Op(_) | Expr::Bool(..) => format!("({e:?})"),
            _ => format!("{e:?}"),
        };
        match self.op {
            Operator::IsNil => {
                if self.right.is_false() {
                    f.write_str("not ")?;
                }
                write!(f, "is_nil({:?})", self.left)?;
                match &self.right {
                    Expr::Value(Value::Bool(_)) => Ok(()),
                    right => write!(f, " == {right:?}"),
                }
            }
            op => {
                write!(f, "{} {} ", wrap(&self.left), op.symbol())?;
                match (op, &self.right) {
                    (Operator::In, Expr::Value(Value::List(items)))
                        if items.len() > SHOWN_ITEMS =>
                    {
                        let shown = items[..SHOWN_ITEMS].iter().map(|item| format!("{item:?}, "));
                        write!(f, "[{}...]", shown.collect::<String>())
                    }
                    (_, right) => f.write_str(&wrap(right)),
                }
            }
        }
    }
}
