//! Functions usable in expressions. The counterpart of `Ash.Query.Function`.

use super::Expr;
use super::debug::ShortType;
use crate::{Atom, Keyword, Map, TypeRef, Value, atom};
use std::sync::OnceLock;

pub type FunctionRef = &'static dyn Function;

/// The type of an argument of a function, or of an operand of an operator, for one of its
/// overloads.
#[derive(Clone, Debug, PartialEq)]
pub enum ArgType {
    Any,
    /// The same type as the other `Any` and `Same` arguments.
    Same,
    ArrayOfAny,
    ArrayOfSame,
    /// A range of any type.
    RangeOfAny,
    RangeOfSame,
    Type(TypeRef, Keyword),
}
impl ArgType {
    /// A type by name, without constraints.
    pub fn of(type_: impl Into<TypeRef>) -> Self {
        ArgType::Type(type_.into(), Keyword::new())
    }
    /// Whether this names a type, instead of accepting several.
    pub fn is_concrete(&self) -> bool {
        matches!(self, ArgType::Type(..))
    }
}
/// The return type of a function overload.
#[derive(Clone, Debug, PartialEq)]
pub enum ReturnType {
    Unknown,
    /// Never returns: `error/2`.
    NoReturn,
    Any,
    Same,
    ArrayOfSame,
    /// The type of the bounds of the range that is given as the argument.
    RangeBound,
    Type(TypeRef, Keyword),
}
impl ReturnType {
    /// A type by name, without constraints.
    pub fn of(type_: impl Into<TypeRef>) -> Self {
        ReturnType::Type(type_.into(), Keyword::new())
    }
}
/// The accepted arguments of a function.
#[derive(Debug)]
pub enum FunctionArgs {
    /// Any number of arguments of any type.
    Variadic,
    /// One entry per overload.
    Overloads(Overloads),
}
/// The overloads of a function, as a list of argument types each.
#[derive(Debug)]
pub struct Overloads {
    declared: Vec<Vec<ArgType>>,
    initialized: OnceLock<Vec<Vec<ArgType>>>,
}
impl Overloads {
    pub fn new(declared: Vec<Vec<ArgType>>) -> Self {
        Overloads { declared, initialized: OnceLock::new() }
    }
    /// The overloads that arguments are cast to: types come with initialized constraints, as if
    /// they were the types of an attribute.
    pub fn initialized(&self) -> &[Vec<ArgType>] {
        self.initialized.get_or_init(|| {
            let initialize = |arg: &ArgType| match arg {
                ArgType::Type(type_, constraints) => {
                    let constraints = crate::types::init(type_, constraints.clone())
                        .unwrap_or_else(|_| constraints.clone());
                    ArgType::Type(type_.clone(), constraints)
                }
                other => other.clone(),
            };
            self.declared.iter().map(|args| args.iter().map(initialize).collect()).collect()
        })
    }
}
impl std::ops::Deref for Overloads {
    type Target = [Vec<ArgType>];
    fn deref(&self) -> &Self::Target {
        &self.declared
    }
}

/// The result of evaluating (part of) an expression in memory.
#[derive(Clone, Debug, PartialEq)]
pub enum Evaluated {
    Known(Value),
    /// The value can not be determined in memory.
    Unknown,
}
impl<T: Into<Value>> From<T> for Evaluated {
    fn from(value: T) -> Self {
        Evaluated::Known(value.into())
    }
}

/// A function that can be called in expressions. Implement it on a unit struct. Data layers can add
/// their own functions with [`crate::data_layer::DataLayer::functions`].
pub trait Function: Send + Sync + 'static {
    fn name(&self) -> Atom;
    /// Identifies the function in a [manifest](crate::manifest), by default the path of its type.
    fn module(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// What the function does, for documentation.
    fn description(&self) -> Option<&'static str> {
        None
    }
    /// Usually written with [`signatures!`](crate::signatures!), together with
    /// [`Function::returns`].
    fn args(&self) -> &'static FunctionArgs;
    /// One entry per overload in [`Function::args`], or a single entry for all of them.
    fn returns(&self) -> &'static [ReturnType];
    /// Whether arguments that fit none of the overloads can be used the way they are.
    fn accepts(&self, _args: &[Expr]) -> bool {
        false
    }
    /// Validates and normalizes the arguments. The result does not have to be this function.
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> crate::Result<Expr> {
        Ok(Expr::function(this, args))
    }
    /// Computes the result. The arguments are fully evaluated and cast to one of the overloads.
    fn evaluate(&self, _args: &[Value], _call: &FunctionExpr) -> crate::Result<Evaluated> {
        Ok(Evaluated::Unknown)
    }
    /// Whether [`Function::partial_evaluate`] does anything.
    fn has_partial_evaluate(&self) -> bool {
        false
    }
    /// Simplifies a call whose arguments may still contain expressions, before those are evaluated.
    fn partial_evaluate(&self, call: &FunctionExpr) -> crate::Result<Expr> {
        Ok(Expr::Function(std::sync::Arc::new(call.clone())))
    }
    /// Whether a call with constant arguments may be evaluated when the expression is built.
    fn eager_evaluate(&self) -> bool {
        true
    }
    /// Whether the function returns a boolean and can stand on its own in a filter.
    fn predicate(&self) -> bool {
        false
    }
    /// Private functions can not be used in filter input.
    fn private(&self) -> bool {
        false
    }
    /// When `false`, a `nil` argument makes the result `nil` without calling `evaluate`.
    fn evaluate_nil_inputs(&self) -> bool {
        false
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        true
    }
}

/// Defines [`Function::args`] and [`Function::returns`] inside of an `impl Function`. Types are
/// given by name; `any`, `same`, `[any]`, `[same]`, `range(any)` and `range(same)` are the special
/// argument types. A result can also be `any`, `same`, `[same]`, `range_bound` or `unknown`.
///
/// ```
/// use ash::expr::function::{Evaluated, Function, FunctionExpr};
/// use ash::prelude::*;
/// use ash::signatures;
///
/// /// `vowels("text")`
/// struct Vowels;
/// impl Function for Vowels {
///     fn name(&self) -> Atom {
///         atom!("vowels")
///     }
///     signatures! {
///         ["string"] => "integer",
///         ["ci_string"] => "integer",
///     }
///     fn evaluate(&self, args: &[Value], _: &FunctionExpr) -> Result<Evaluated> {
///         let text = args[0].to_string().to_lowercase();
///         let vowels = text.chars().filter(|c| "aeiou".contains(*c)).count();
///         Ok(Evaluated::Known(vowels.into()))
///     }
/// }
/// ```
#[macro_export]
macro_rules! signatures {
    ($([$($arg:expr),* $(,)?] => $returns:expr),+ $(,)?) => {
        fn args(&self) -> &'static $crate::expr::function::FunctionArgs {
            static ARGS: ::std::sync::LazyLock<$crate::expr::function::FunctionArgs> =
                ::std::sync::LazyLock::new(|| {
                    $crate::expr::function::FunctionArgs::Overloads(
                        $crate::expr::function::Overloads::new(::std::vec![
                            $(::std::vec![$($crate::expr::function::ArgType::from($arg)),*]),+
                        ]),
                    )
                });
            &ARGS
        }
        fn returns(&self) -> &'static [$crate::expr::function::ReturnType] {
            static RETURNS: ::std::sync::LazyLock<
                ::std::vec::Vec<$crate::expr::function::ReturnType>,
            > = ::std::sync::LazyLock::new(|| {
                ::std::vec![$($crate::expr::function::ReturnType::from($returns)),+]
            });
            &RETURNS
        }
    };
}
impl From<&str> for ArgType {
    fn from(name: &str) -> Self {
        match name {
            "any" => ArgType::Any,
            "same" => ArgType::Same,
            "[any]" => ArgType::ArrayOfAny,
            "[same]" => ArgType::ArrayOfSame,
            "range(any)" => ArgType::RangeOfAny,
            "range(same)" => ArgType::RangeOfSame,
            name => match name.strip_prefix('[').and_then(|name| name.strip_suffix(']')) {
                Some(inner) => ArgType::of(TypeRef::array(inner)),
                None => ArgType::of(name),
            },
        }
    }
}
impl From<(&str, Keyword)> for ArgType {
    fn from((name, constraints): (&str, Keyword)) -> Self {
        ArgType::Type(name.into(), constraints)
    }
}
impl From<&str> for ReturnType {
    fn from(name: &str) -> Self {
        match name {
            "any" => ReturnType::Any,
            "same" => ReturnType::Same,
            "[same]" => ReturnType::ArrayOfSame,
            "range_bound" => ReturnType::RangeBound,
            "unknown" => ReturnType::Unknown,
            "no_return" => ReturnType::NoReturn,
            name => ReturnType::of(name),
        }
    }
}

/// A resolved function call.
#[derive(Clone)]
pub struct FunctionExpr {
    pub func: FunctionRef,
    pub args: Vec<Expr>,
    /// Data attached by the function or a data layer.
    pub extra: Map,
}
impl FunctionExpr {
    pub fn new(func: FunctionRef, args: Vec<Expr>) -> Self {
        FunctionExpr { func, args, extra: Map::new() }
    }
    /// Casts evaluated arguments to the first overload that fits, preferring one that they fit as
    /// they are, and computes the result.
    pub fn evaluate(&self, args: &[Value]) -> crate::Result<Evaluated> {
        let casted;
        let args = match self.func.args() {
            FunctionArgs::Variadic => args,
            FunctionArgs::Overloads(overloads) => {
                let unchanged = || {
                    let exprs: Vec<Expr> = args.iter().cloned().map(Expr::Value).collect();
                    self.func.accepts(&exprs).then(|| args.to_vec())
                };
                casted = cast_values(overloads, args).or_else(unchanged).ok_or_else(|| {
                    crate::AshError::unknown(format!(
                        "Could not cast function arguments for {}/{}",
                        self.func.name(),
                        args.len()
                    ))
                })?;
                &casted[..]
            }
        };
        if args.iter().any(Value::is_nil) && !self.func.evaluate_nil_inputs() {
            return Ok(Evaluated::Known(Value::Nil));
        }
        self.func.evaluate(args, self)
    }
}

fn cast_values(overloads: &Overloads, args: &[Value]) -> Option<Vec<Value>> {
    let candidates = || overloads.initialized().iter().filter(|types| types.len() == args.len());
    let cast = |types: &Vec<ArgType>, exact| {
        types.iter().zip(args).map(|(type_, arg)| cast_value(type_, arg, exact)).collect()
    };
    candidates()
        .find_map(|types| cast(types, true))
        .or_else(|| candidates().find_map(|types| cast(types, false)))
}
/// Casts a value to the type of an argument. With `exact`, the cast may not change it.
pub(crate) fn cast_value(type_: &ArgType, value: &Value, exact: bool) -> Option<Value> {
    match type_ {
        ArgType::Type(type_, constraints) if !value.is_nil() => {
            if is_trivially_of_type(type_, value) {
                return Some(value.clone());
            }
            let casted = try_cast(value, type_, constraints)?;
            (!exact || casted.loose_eq(value)).then_some(casted)
        }
        _ => Some(value.clone()),
    }
}
/// Avoids casting for types whose values never change when they are cast.
fn is_trivially_of_type(type_: &TypeRef, value: &Value) -> bool {
    let Some(name) = type_.module().map(|module| module.name()) else { return false };
    match value {
        Value::Str(_) | Value::CiString(_) => name == atom!("Ash.Type.String"),
        Value::Int(_) => name == atom!("Ash.Type.Integer"),
        Value::Float(_) => name == atom!("Ash.Type.Float"),
        Value::Decimal(_) => name == atom!("Ash.Type.Decimal"),
        Value::Bool(_) => name == atom!("Ash.Type.Boolean"),
        Value::Date(_) => name == atom!("Ash.Type.Date"),
        Value::Map(_) | Value::Record(_) | Value::Struct(_) | Value::Union(_) | Value::Range(_) => {
            name == atom!("Ash.Type.Map")
        }
        _ => false,
    }
}
/// Casts a value that comes from an expression (`Ash.Query.Type.try_cast/3`). Case insensitive
/// strings are strings already.
pub fn try_cast(value: &Value, type_: &TypeRef, constraints: &Keyword) -> Option<Value> {
    if let Some(inner) = type_.array_inner() {
        let items = match value {
            Value::Nil => return Some(Value::Nil),
            Value::List(items) => items.clone(),
            // Forms send lists as maps with indexes.
            Value::Map(_) => match crate::types::handle_indexed_maps(type_, value.clone()) {
                Value::List(items) => items,
                Value::Map(map) if map.is_empty() => Default::default(),
                _ => return None,
            },
            _ => return None,
        };
        let constraints = constraints.get_keyword("items").cloned().unwrap_or_default();
        let items = items.iter().map(|item| try_cast(item, inner, &constraints));
        return items.collect::<Option<Vec<_>>>().map(Value::from);
    }
    if is_trivially_of_type(type_, value) {
        return Some(value.clone());
    }
    crate::types::coerce(type_, value.clone(), constraints).ok()
}
impl PartialEq for FunctionExpr {
    fn eq(&self, other: &Self) -> bool {
        self.func.name() == other.func.name() && self.args == other.args
    }
}

/// Calls a function with resolved arguments: casts them to the first signature that fits, and
/// evaluates the call right away when all of them are literals (`Ash.Query.Function.new/2`).
pub fn build(func: FunctionRef, args: Vec<Expr>) -> crate::Result<Expr> {
    let FunctionArgs::Overloads(overloads) = func.args() else {
        return func.build(func, args);
    };
    let declared = overload_signatures(func);
    let signatures = || declared.iter().chain(overloads.initialized());
    if !signatures().any(|signature| signature.len() == args.len()) {
        let alternatives: Vec<String> = signatures()
            .map(|signature| format!(" . * {}/{}", func.name(), signature.len()))
            .collect();
        return Err(crate::AshError::unknown(format!(
            "  No such function {}/{}. Did you mean one of:\n\n  {}\n",
            func.name(),
            args.len(),
            alternatives.join("\n")
        )));
    }
    let fitting = || signatures().filter(|signature| signature.len() == args.len());
    // A signature that the values fit as they are is preferred over one they have to be cast to: a
    // naive datetime can be cast to a datetime, but there may be a signature meant for it.
    let args = fitting()
        .find_map(|signature| try_cast_arguments(signature, &args, true))
        .or_else(|| fitting().find_map(|signature| try_cast_arguments(signature, &args, false)))
        .or_else(|| func.accepts(&args).then(|| args.clone()))
        .ok_or_else(|| cast_error(func, &fitting().collect::<Vec<_>>(), &args))?;

    let values: Option<Vec<Value>> = match args.iter().any(Expr::is_expr) {
        true => None,
        false => args.iter().map(Expr::to_value).collect(),
    };
    let built = func.build(func, args)?;
    let Expr::Function(call) = &built else { return Ok(built) };
    if call.func.name() != func.name() {
        return Ok(built);
    }
    match values {
        None if func.has_partial_evaluate() => func.partial_evaluate(call),
        None => Ok(built),
        Some(_) if !func.eager_evaluate() => Ok(built),
        Some(values) => {
            // Building may have normalized the arguments.
            let normalized: Option<Vec<Value>> = call.args.iter().map(Expr::to_value).collect();
            let values = normalized.unwrap_or(values);
            if !func.evaluate_nil_inputs() && values.iter().any(Value::is_nil) {
                return Ok(Expr::Value(Value::Nil));
            }
            match func.evaluate(&values, call)? {
                Evaluated::Known(value) => Ok(value.into()),
                Evaluated::Unknown => Ok(built),
            }
        }
    }
}
/// The signatures that types declare for a function, which take priority over its own.
fn overload_signatures(func: FunctionRef) -> Vec<Vec<ArgType>> {
    if !crate::config::has_known_types() {
        return vec![];
    }
    let config = crate::config::get();
    let overloads = config
        .known_types
        .iter()
        .filter_map(TypeRef::module)
        .flat_map(|module| module.function_overloads())
        .filter(|(name, ..)| *name == func.name())
        .map(|(_, types, _)| types.into_iter().map(ArgType::of).collect())
        .collect();
    Overloads::new(overloads).initialized().to_vec()
}
/// Casts arguments to one signature, or returns `None` when they do not fit. With `exact`, casting
/// may not change a value.
///
/// Expressions fit when their type is the declared one, or can stand in for it. An expression
/// whose type can not be determined fits everything.
pub fn try_cast_arguments(signature: &[ArgType], args: &[Expr], exact: bool) -> Option<Vec<Expr>> {
    use crate::types::resolver::is_compatible;
    let cast = |(expected, arg): (&ArgType, &Expr)| {
        if arg.is_nil() {
            return Some(arg.clone());
        }
        let fits = match expected {
            ArgType::Any | ArgType::Same | ArgType::ArrayOfAny | ArgType::ArrayOfSame => true,
            ArgType::RangeOfAny | ArgType::RangeOfSame => {
                !arg.is_expr() || is_compatible(arg, &TypeRef::from("range"))
            }
            ArgType::Type(type_, constraints) => match arg.is_expr() {
                true => matches!(arg, Expr::Op(_) | Expr::Function(_)) || is_compatible(arg, type_),
                false => {
                    let value = arg.to_value()?;
                    let casted = try_cast(&value, type_, constraints)?;
                    return (!exact || casted.loose_eq(&value)).then_some(Expr::Value(casted));
                }
            },
        };
        fits.then(|| arg.clone())
    };
    signature.iter().zip(args).map(cast).collect()
}
fn cast_error(func: FunctionRef, signatures: &[&Vec<ArgType>], args: &[Expr]) -> crate::AshError {
    use crate::types::resolver::{determine_type, is_compatible};
    let short_name = |type_: &TypeRef| -> String {
        let short = type_.module().and_then(crate::types::registry::short_name);
        short.map_or_else(|| type_.to_string(), |name| format!("{name:?}"))
    };
    let accepts = |expected: &ArgType, arg: &Expr| match expected {
        ArgType::Type(type_, _) => is_compatible(arg, type_),
        ArgType::RangeOfAny | ArgType::RangeOfSame => is_compatible(arg, &TypeRef::from("range")),
        _ => true,
    };
    // If the type of a field is what ruled out every signature, say so.
    for (index, arg) in args.iter().enumerate() {
        let Expr::Ref(reference) = arg else { continue };
        let Some((type_, _)) = determine_type(arg) else { continue };
        if signatures.iter().any(|signature| accepts(&signature[index], arg)) {
            continue;
        }
        let mut accepted: Vec<String> = vec![];
        for signature in signatures {
            let name = match &signature[index] {
                ArgType::Type(type_, _) => ShortType(type_).to_string(),
                _ => ":range".to_owned(),
            };
            if !accepted.contains(&name) {
                accepted.push(name);
            }
        }
        let mut name: Vec<&str> = reference.relationship_path.iter().map(Atom::as_str).collect();
        let field = reference.name();
        name.push(field.as_str());
        let name = name.join(".");
        return crate::AshError::unknown(format!(
            "`{}` cannot be applied to `{name}`: {} argument must be one of {}, but `{name}` is of type {}",
            func.name(),
            ordinal(index + 1),
            accepted.join(", "),
            short_name(&type_),
        ));
    }
    crate::AshError::unknown(format!(
        "Could not cast function arguments for {}/{}",
        func.name(),
        args.len()
    ))
}
/// `1st`, `2nd`, `3rd`, `4th` and so on.
fn ordinal(number: usize) -> String {
    let suffix = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// All built in functions, in the order of `Ash.Filter`'s function list.
pub fn builtins() -> &'static [FunctionRef] {
    crate::filter::functions::BUILTINS
}
/// Finds a built in function by name, including `required!`, which is not in the list because it
/// can not be used in filter input.
pub fn builtin(name: &str) -> Option<FunctionRef> {
    let required: FunctionRef = &crate::filter::functions::RequiredError;
    builtins().iter().copied().chain([required]).find(|f| f.name().as_str() == name)
}
impl std::fmt::Debug for dyn Function {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name())
    }
}
