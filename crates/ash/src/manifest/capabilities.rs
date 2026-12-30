use crate::expr::function::{ArgType, ReturnType};
use crate::expr::signature::OperandTypes;
use crate::sort::SortOrder;
use crate::{Atom, Keyword, Map, TypeRef};

/// Everything that can be used in filters.
///
/// The `predicate_*` lists have the names of the entries that take a field and a value and return a
/// boolean, so that they can be offered as filters of a field.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterCapabilities {
    pub operators: Vec<Operator>,
    pub functions: Vec<Function>,
    pub custom_expressions: Vec<CustomExpression>,
    pub boolean_connectives: Vec<Atom>,
    pub predicate_operators: Vec<Atom>,
    pub predicate_functions: Vec<Atom>,
    pub predicate_custom_expressions: Vec<Atom>,
    pub custom: Map,
}
impl Default for FilterCapabilities {
    fn default() -> Self {
        FilterCapabilities {
            operators: vec![],
            functions: vec![],
            custom_expressions: vec![],
            boolean_connectives: ["and", "or", "not"].map(Atom::new).to_vec(),
            predicate_operators: vec![],
            predicate_functions: vec![],
            predicate_custom_expressions: vec![],
            custom: Map::new(),
        }
    }
}

/// How things can be sorted.
#[derive(Clone, Debug, PartialEq)]
pub struct SortCapabilities {
    pub directions: Vec<SortOrder>,
    pub custom: Map,
}
impl Default for SortCapabilities {
    fn default() -> Self {
        let directions = vec![
            SortOrder::Asc,
            SortOrder::Desc,
            SortOrder::AscNilsFirst,
            SortOrder::AscNilsLast,
            SortOrder::DescNilsFirst,
            SortOrder::DescNilsLast,
        ];
        SortCapabilities { directions, custom: Map::new() }
    }
}

/// An operator of expressions.
#[derive(Clone, Debug, PartialEq)]
pub struct Operator {
    /// The symbol, as it is written in expressions: `==`, `<`, `in`. Use it to identify operators.
    pub name: Atom,
    /// `Ash.Query.Operator.Eq`
    pub module: Atom,
    /// Names that are also accepted in filter input, such as `eq` and `less_than`.
    pub aliases: Vec<Atom>,
    pub predicate: bool,
    pub signatures: Vec<ArgumentSignature>,
    /// The result of the first signature, `None` when it is not known.
    pub returns: Option<ArgSpec>,
    pub description: Option<String>,
    pub custom: Map,
}

/// A function of expressions.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: Atom,
    /// `Ash.Query.Function.Contains`, or the [full name](crate::expr::Function::module) of a function
    /// of a data layer.
    pub module: Atom,
    pub predicate: bool,
    pub signatures: FunctionSignatures,
    /// The result of the first signature, `None` when it is not known.
    pub returns: Option<ArgSpec>,
    pub description: Option<String>,
    /// The data layer that the function belongs to. It can only be used with resources of this data
    /// layer.
    pub data_layer: Option<Atom>,
    pub custom: Map,
}
/// The arguments that a function accepts.
#[derive(Clone, Debug, PartialEq)]
pub enum FunctionSignatures {
    /// Any arguments, like `fragment`.
    VarArgs,
    Known(Vec<ArgumentSignature>),
}

/// A [custom expression](crate::expr::CustomExpression) of the application.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomExpression {
    pub name: Atom,
    pub module: Atom,
    pub predicate: bool,
    pub signatures: Vec<ArgumentSignature>,
    pub description: Option<String>,
    pub custom: Map,
}

/// Arguments that are accepted together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArgumentSignature {
    pub args: Vec<ArgSpec>,
    pub custom: Map,
}
impl ArgumentSignature {
    pub fn new(args: Vec<ArgSpec>) -> Self {
        ArgumentSignature { args, custom: Map::new() }
    }
}

/// The type of an argument or result.
#[derive(Clone, Debug, PartialEq)]
pub enum ArgSpec {
    Concrete {
        type_: TypeRef,
        constraints: Keyword,
    },
    /// The type of the field that is filtered.
    Same,
    Any,
    Array(Box<ArgSpec>),
    /// There is no result, because calling the function is an error.
    NoReturn,
    /// Something that is not described, like a range of any type.
    Ref,
}
impl ArgSpec {
    /// A type without constraints.
    pub fn of(type_: impl Into<TypeRef>) -> Self {
        ArgSpec::concrete(type_.into(), Keyword::new())
    }
    /// `None` when the result is not known.
    pub(super) fn of_result(type_: &ReturnType) -> Option<Self> {
        Some(match type_ {
            ReturnType::Unknown => return None,
            ReturnType::NoReturn => ArgSpec::NoReturn,
            ReturnType::Any => ArgSpec::Any,
            ReturnType::Same => ArgSpec::Same,
            ReturnType::ArrayOfSame => ArgSpec::Array(Box::new(ArgSpec::Same)),
            ReturnType::RangeBound => ArgSpec::Ref,
            ReturnType::Type(type_, constraints) => {
                ArgSpec::concrete(type_.clone(), constraints.clone())
            }
        })
    }
    fn concrete(type_: TypeRef, mut constraints: Keyword) -> Self {
        match type_ {
            TypeRef::Module(_) => ArgSpec::Concrete { type_, constraints },
            TypeRef::Array(inner) => {
                let items = constraints.delete("items").and_then(|items| items.to_keyword());
                let inner = ArgSpec::concrete((*inner).clone(), items.unwrap_or_default());
                ArgSpec::Array(Box::new(inner))
            }
        }
    }
}
impl From<&ArgType> for ArgSpec {
    fn from(type_: &ArgType) -> Self {
        match type_ {
            ArgType::Any => ArgSpec::Any,
            ArgType::Same => ArgSpec::Same,
            ArgType::ArrayOfAny => ArgSpec::Array(Box::new(ArgSpec::Any)),
            ArgType::ArrayOfSame => ArgSpec::Array(Box::new(ArgSpec::Same)),
            ArgType::RangeOfAny | ArgType::RangeOfSame => ArgSpec::Ref,
            ArgType::Type(type_, constraints) => {
                ArgSpec::concrete(type_.clone(), constraints.clone())
            }
        }
    }
}
impl From<&[ArgType]> for ArgumentSignature {
    fn from(types: &[ArgType]) -> Self {
        ArgumentSignature::new(types.iter().map(ArgSpec::from).collect())
    }
}
/// Two operands of any or of the same type have a single entry.
impl From<&OperandTypes> for ArgumentSignature {
    fn from(types: &OperandTypes) -> Self {
        ArgumentSignature::new(match types {
            OperandTypes::Any => vec![ArgSpec::Any],
            OperandTypes::Same => vec![ArgSpec::Same],
            OperandTypes::Pair(left, right) => vec![left.into(), right.into()],
        })
    }
}
impl From<&[(TypeRef, Keyword)]> for ArgumentSignature {
    fn from(types: &[(TypeRef, Keyword)]) -> Self {
        let arg = |(type_, constraints): &(TypeRef, Keyword)| {
            ArgSpec::concrete(type_.clone(), constraints.clone())
        };
        ArgumentSignature::new(types.iter().map(arg).collect())
    }
}

/// An operator, function or custom expression that a field can be filtered with.
#[derive(Clone, Debug, PartialEq)]
pub struct Applicable {
    pub name: Atom,
    /// The type of the value to filter with.
    pub rhs: Rhs,
    pub custom: Map,
}
impl Applicable {
    pub fn new(name: impl Into<Atom>, rhs: Rhs) -> Self {
        Applicable { name: name.into(), rhs, custom: Map::new() }
    }
}

/// The type of the right side of an operator, or of the second argument of a function.
#[derive(Clone, Debug, PartialEq)]
pub enum Rhs {
    /// The type of the field.
    Same,
    Any,
    Concrete(TypeRef),
    Array(Box<Rhs>),
}
impl From<&ArgSpec> for Rhs {
    fn from(spec: &ArgSpec) -> Self {
        match spec {
            ArgSpec::Same => Rhs::Same,
            ArgSpec::Any | ArgSpec::NoReturn | ArgSpec::Ref => Rhs::Any,
            ArgSpec::Concrete { type_, .. } => Rhs::Concrete(type_.clone()),
            ArgSpec::Array(inner) => Rhs::Array(Box::new(Rhs::from(&**inner))),
        }
    }
}
