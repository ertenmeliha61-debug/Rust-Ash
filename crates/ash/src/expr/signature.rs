//! The operands that operators accept, and what they return.

use super::function::{ArgType, ReturnType};
use super::operator::Operator;
use std::sync::LazyLock;

/// The operands of one overload of an operator.
#[derive(Clone, Debug, PartialEq)]
pub enum OperandTypes {
    /// Any two operands.
    Any,
    /// Two operands of the same type.
    Same,
    Pair(ArgType, ArgType),
}
/// Types are shown like in the signatures of Elixir: `[:any, {:array, :same}]`.
impl std::fmt::Display for OperandTypes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OperandTypes::Any => f.write_str(":any"),
            OperandTypes::Same => f.write_str(":same"),
            OperandTypes::Pair(left, right) => write!(f, "[{left}, {right}]"),
        }
    }
}
impl std::fmt::Display for ArgType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArgType::Any => f.write_str(":any"),
            ArgType::Same => f.write_str(":same"),
            ArgType::ArrayOfAny => f.write_str("{:array, :any}"),
            ArgType::ArrayOfSame => f.write_str("{:array, :same}"),
            ArgType::RangeOfAny => f.write_str("{:range, :any}"),
            ArgType::RangeOfSame => f.write_str("{:range, :same}"),
            ArgType::Type(type_, _) => {
                match type_.module().and_then(crate::types::registry::short_name) {
                    Some(name) => write!(f, "{name:?}"),
                    None => write!(f, "{type_}"),
                }
            }
        }
    }
}
/// An overload of an operator.
#[derive(Clone, Debug, PartialEq)]
pub struct OperatorSignature {
    pub types: OperandTypes,
    pub returns: ReturnType,
}

type Table = LazyLock<Vec<OperatorSignature>>;

fn predicate(types: Vec<OperandTypes>) -> Vec<OperatorSignature> {
    let signature = |types| OperatorSignature { types, returns: ReturnType::of("boolean") };
    types.into_iter().map(signature).collect()
}
fn pairs(pairs: &[(&str, &str, &str)]) -> Vec<OperatorSignature> {
    pairs
        .iter()
        .map(|(left, right, returns)| OperatorSignature {
            types: OperandTypes::Pair(ArgType::from(*left), ArgType::from(*right)),
            returns: ReturnType::from(*returns),
        })
        .collect()
}

static EQ: Table = Table::new(|| predicate(vec![OperandTypes::Any, OperandTypes::Same]));
static COMPARISON: Table = Table::new(|| predicate(vec![OperandTypes::Same, OperandTypes::Any]));
static IN: Table =
    Table::new(|| predicate(vec![OperandTypes::Pair(ArgType::Any, ArgType::ArrayOfSame)]));
static IS_NIL: Table =
    Table::new(|| predicate(vec![OperandTypes::Pair(ArgType::Any, ArgType::of("boolean"))]));
static LOGICAL: Table = Table::new(|| pairs(&[("same", "any", "same")]));

/// The types that a duration can be added to and subtracted from.
const TEMPORAL: [&str; 7] = [
    "date",
    "datetime",
    "utc_datetime",
    "utc_datetime_usec",
    "naive_datetime",
    "time",
    "time_usec",
];
static PLUS: Table = Table::new(|| {
    let mut table = vec![("same", "any", "same"), ("duration", "duration", "duration")];
    for type_ in TEMPORAL {
        table.push((type_, "duration", type_));
        table.push(("duration", type_, type_));
    }
    pairs(&table)
});
static MINUS: Table = Table::new(|| {
    let mut table = vec![("same", "any", "same"), ("duration", "duration", "duration")];
    for type_ in TEMPORAL {
        table.push((type_, "duration", type_));
        table.push((type_, type_, "integer"));
    }
    pairs(&table)
});
static TIMES: Table = Table::new(|| {
    pairs(&[
        ("same", "any", "same"),
        ("duration", "integer", "duration"),
        ("integer", "duration", "duration"),
    ])
});
static DIV: Table = Table::new(|| {
    pairs(&[
        ("float", "float", "float"),
        ("decimal", "decimal", "decimal"),
        ("float", "decimal", "decimal"),
        ("decimal", "float", "decimal"),
        ("integer", "integer", "float"),
        ("integer", "float", "float"),
        ("integer", "decimal", "decimal"),
        ("float", "integer", "float"),
        ("decimal", "integer", "decimal"),
    ])
});
static CONCAT: Table = Table::new(|| {
    pairs(&[
        ("string", "string", "string"),
        ("ci_string", "ci_string", "ci_string"),
        ("string", "ci_string", "ci_string"),
        ("ci_string", "string", "ci_string"),
    ])
});

impl Operator {
    /// The overloads of the operator itself. Types can add more with
    /// [`Type::operator_overloads`](crate::Type::operator_overloads).
    pub fn signatures(self) -> &'static [OperatorSignature] {
        match self {
            Operator::Eq => &EQ,
            Operator::NotEq
            | Operator::LessThan
            | Operator::LessThanOrEqual
            | Operator::GreaterThan
            | Operator::GreaterThanOrEqual => &COMPARISON,
            Operator::In => &IN,
            Operator::IsNil => &IS_NIL,
            Operator::Plus => &PLUS,
            Operator::Minus => &MINUS,
            Operator::Times => &TIMES,
            Operator::Div => &DIV,
            Operator::Concat => &CONCAT,
            Operator::AndThen | Operator::OrElse => &LOGICAL,
        }
    }
}
