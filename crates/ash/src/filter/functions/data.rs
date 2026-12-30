//! Types, paths into data, and code that runs elsewhere.

use super::first_can_return_nil;
use crate::error::TypeError;
use crate::expr::function::{Evaluated, FunctionArgs, ReturnType};
use crate::expr::{Function, FunctionExpr, FunctionRef};
use crate::types::resolver::determine_type;
use crate::{AshError, Atom, Expr, Keyword, Result, TypeRef, Value, atom, signatures};
use std::sync::Arc;

/// The type that a value names: a type, or its short or full name, or `{:array, type}`.
pub fn resolve_type(value: &Value) -> Option<TypeRef> {
    match value {
        Value::Type(type_) => Some(type_.clone()),
        Value::Atom(name) => crate::types::get_type(name.as_str()),
        Value::Str(name) => crate::types::get_type(name),
        Value::Resource(resource) if resource.is_embedded() => {
            Some(crate::types::embedded::type_for(resource.name(), (*resource).into()))
        }
        Value::Tuple(pair) => match &pair[..] {
            [Value::Atom(array), inner] if *array == "array" => {
                resolve_type(inner).map(TypeRef::array)
            }
            _ => None,
        },
        _ => None,
    }
}
/// The arguments `[value, type, constraints]` of a call.
fn typed_args(args: Vec<Expr>) -> Vec<Expr> {
    let mut args = args;
    if let Some(Expr::Value(type_)) = args.get(1)
        && let Some(resolved) = resolve_type(type_)
    {
        args[1] = Expr::Value(Value::Type(resolved));
    }
    if args.len() == 2 {
        args.push(Keyword::new().into());
    }
    args
}
fn type_and_constraints(args: &[Value]) -> Result<(TypeRef, Keyword)> {
    let type_ = args.get(1).unwrap_or(&Value::Nil);
    let type_ref = resolve_type(type_)
        .ok_or_else(|| AshError::framework(format!("{type_:?} is not a valid type")))?;
    let constraints = match args.get(2) {
        Some(Value::Keyword(constraints)) => (**constraints).clone(),
        Some(Value::Map(constraints)) => constraints
            .iter()
            .filter_map(|(key, value)| Some((Atom::new(key.as_text()?), value.clone())))
            .collect(),
        _ => Keyword::new(),
    };
    Ok((type_ref, constraints))
}

/// The errors of casts are plain messages here, because there is no field that they are about.
fn cast_error(error: TypeError) -> AshError {
    let errors = error.into_details().into_iter().map(|detail| match detail {
        Ok(detail) if detail.vars.is_empty() => AshError::from(detail.message),
        Ok(detail) => detail.vars.with("message", detail.message).into(),
        Err(error) => error,
    });
    let mut errors: Vec<AshError> = errors.collect();
    if errors.len() == 1 { errors.remove(0) } else { crate::error::to_error_class(errors) }
}

/// `type(value, type)` or `type(value, type, constraints)`: casts a value, and tells the data layer
/// about its type.
pub struct Type;
impl Function for Type {
    signatures! {
        ["any", "any"] => "unknown",
        ["any", "any", "any"] => "unknown",
    }
    fn name(&self) -> Atom {
        atom!("type")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        Ok(Expr::function(this, typed_args(args)))
    }
    fn evaluate(&self, args: &[Value], call: &FunctionExpr) -> Result<Evaluated> {
        let Some(value) = args.first() else { return Ok(Evaluated::Unknown) };
        // Validated literals keep their type for data layers, but are not cast again.
        if call.extra.get_atom("casted?").is_some_and(Value::is_truthy) {
            return Ok(value.into());
        }
        let (type_, constraints) = type_and_constraints(args)?;
        let casted = crate::types::coerce(&type_, value.clone(), &constraints);
        Ok(casted.map_err(cast_error)?.into())
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `composite_type(value, type)` or `composite_type(value, type, constraints)`: a value of a
/// composite type, usually given as a tuple, in a form that the data layer understands.
pub struct CompositeType;
impl Function for CompositeType {
    signatures! {
        ["any", "any"] => "any",
        ["any", "any", "any"] => "unknown",
    }
    fn name(&self) -> Atom {
        atom!("composite_type")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        Ok(Expr::function(this, typed_args(args)))
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let Some(value) = args.first() else { return Ok(Evaluated::Unknown) };
        let (type_, constraints) = type_and_constraints(args)?;
        let casted = crate::types::cast_input(&type_, value.clone(), &constraints);
        Ok(casted.map_err(cast_error)?.into())
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `value[:key][0]`, or `get_path(value, [:key, 0])`: follows a path into a map, struct, record or
/// list. Atom keys match string keys as well, and string keys match atom keys. Dates, times, durations
/// and decimals have the fields that they have in Elixir, as in `date[:year]`.
pub struct GetPath;
impl GetPath {
    /// The segments of a path that is a list, or the expression itself as a single segment.
    fn segments(path: Expr) -> Vec<Expr> {
        match path {
            Expr::List(segments) => segments,
            Expr::Value(Value::List(segments)) => {
                Arc::unwrap_or_clone(segments).into_iter().map(Expr::value).collect()
            }
            segment => vec![segment],
        }
    }
    /// Follows one segment. `None` when the value has nothing to look into.
    fn step(value: &Value, key: &Value) -> Option<Value> {
        let is_name = key.as_text().is_some();
        match value {
            Value::Map(map) => Some(match (map.get(key), key) {
                (Some(value), _) => value.clone(),
                (None, Value::Atom(name)) => map.get_name(*name).cloned().unwrap_or(Value::Nil),
                (None, Value::Str(name)) => map.get_str(name).cloned().unwrap_or(Value::Nil),
                _ => Value::Nil,
            }),
            Value::Record(_) | Value::Struct(_) | Value::Keyword(_) => {
                Some(value.get_path(std::slice::from_ref(key)))
            }
            Value::List(_) if !is_name => Some(value.get_path(std::slice::from_ref(key))),
            // Structs in Elixir
            Value::CiString(_)
            | Value::Decimal(_)
            | Value::Date(_)
            | Value::Time(_)
            | Value::NaiveDateTime(_)
            | Value::DateTime(_)
            | Value::Duration(_)
            | Value::Range(_)
            | Value::Union(_) => {
                Some(key.as_text().map_or(Value::Nil, |name| value.struct_field(name)))
            }
            _ => None,
        }
    }
}
impl Function for GetPath {
    signatures! {
        ["map", "[any]"] => "any",
        ["map", "any"] => "any",
    }
    fn name(&self) -> Atom {
        atom!("get_path")
    }
    /// Paths can go into lists, like `%{a: [1, 2]}[:a][1]`.
    fn accepts(&self, args: &[Expr]) -> bool {
        matches!(args[0], Expr::List(_) | Expr::Value(Value::List(_) | Value::Keyword(_)))
            || determine_type(&args[0]).is_some_and(|(type_, _)| type_.array_inner().is_some())
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        let [value, path] = <[Expr; 2]>::try_from(args)
            .map_err(|_| AshError::unknown("get_path expects (value, path)"))?;
        let is_key = match &path {
            Expr::List(_) => true,
            Expr::Value(key) => matches!(
                key,
                Value::List(_)
                    | Value::Keyword(_)
                    | Value::Atom(_)
                    | Value::Str(_)
                    | Value::Int(_)
                    | Value::Bool(_)
                    | Value::Nil
            ),
            _ => false,
        };
        if !is_key {
            return Err(AshError::unknown(format!("{path:?} is not a valid path to get")));
        }
        let mut path = GetPath::segments(path);
        let value = match &value {
            Expr::Function(inner) if inner.func.name() == self.name() => {
                let mut segments = GetPath::segments(inner.args[1].clone());
                segments.append(&mut path);
                path = segments;
                inner.args[0].clone()
            }
            _ => value,
        };
        let path = Expr::List(path);
        let path = path.to_value().map(Expr::Value).unwrap_or(path);
        Ok(Expr::function(this, vec![value, path]))
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let [value, Value::List(path)] = args else { return Ok(Evaluated::Unknown) };
        let mut current = value.clone();
        for key in path.iter() {
            match GetPath::step(&current, key) {
                None => return Ok(Evaluated::Unknown),
                Some(Value::Nil) => return Ok(Evaluated::Known(Value::Nil)),
                Some(value) => current = value,
            }
        }
        Ok(current.into())
    }
}

/// Part of a [`Fragment`].
#[derive(Clone, Debug, PartialEq)]
pub enum FragmentPart<'a> {
    /// Text for the data layer.
    Raw(String),
    Expr(&'a Expr),
}

/// `fragment("lower(?)", name)`: an expression in the language of the data layer. Question marks
/// are replaced by the other arguments; write `\\?` for a literal one.
///
/// With a [function](crate::value::FunctionValue) as the first argument, the function is called
/// with the other arguments when the expression is evaluated in memory.
pub struct Fragment;
impl Fragment {
    /// Splits a fragment into text, and the expressions between it.
    pub fn parts(call: &FunctionExpr) -> Vec<FragmentPart<'_>> {
        let Some((text, args)) = call.args.split_first() else { return vec![] };
        let text = text.as_value().and_then(Value::as_str).unwrap_or_default();
        let mut parts = vec![];
        let mut args = args.iter();
        for (index, text) in Fragment::split(&format!("({text})")).into_iter().enumerate() {
            if index > 0 {
                parts.extend(args.next().map(FragmentPart::Expr));
            }
            parts.push(FragmentPart::Raw(text));
        }
        parts
    }
    /// The text between the question marks.
    fn split(text: &str) -> Vec<String> {
        let mut parts = vec![String::new()];
        let mut chars = text.chars().peekable();
        while let Some(char) = chars.next() {
            match char {
                '?' => parts.push(String::new()),
                '\\' if chars.next_if_eq(&'?').is_some() => parts.last_mut().unwrap().push('?'),
                char => parts.last_mut().unwrap().push(char),
            }
        }
        parts
    }
}
impl Function for Fragment {
    fn name(&self) -> Atom {
        atom!("fragment")
    }
    fn args(&self) -> &'static FunctionArgs {
        &FunctionArgs::Variadic
    }
    fn returns(&self) -> &'static [ReturnType] {
        &[ReturnType::Any]
    }
    fn private(&self) -> bool {
        true
    }
    /// Only the data layer knows what a text makes out of `nil`.
    fn evaluate_nil_inputs(&self) -> bool {
        true
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        match args.first() {
            Some(Expr::Value(Value::Str(text))) => {
                let (slots, given) = (Fragment::split(text).len() - 1, args.len() - 1);
                if slots != given {
                    return Err(AshError::unknown(format!(
                        "fragment(...) expects extra arguments in the same amount of question marks in \
                         string. It received {slots} extra argument(s) but expected {given}"
                    )));
                }
                Ok(Expr::function(this, args))
            }
            Some(Expr::Value(Value::Function(_))) => Ok(Expr::function(this, args)),
            _ => Err(AshError::unknown(
                "First argument to `fragment` must be a string, a one argument function, or an MFA.",
            )),
        }
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args.split_first() {
            Some((Value::Function(_), args)) if args.iter().any(Value::is_nil) => {
                Ok(Value::Nil.into())
            }
            Some((Value::Function(function), args)) => Ok(function.call(args)?.into()),
            _ => Ok(Evaluated::Unknown),
        }
    }
}

/// `lazy(function)`: the result of a function without arguments, which is called right before the
/// query runs.
pub struct Lazy;
impl Function for Lazy {
    signatures! { ["any"] => "any" }
    fn name(&self) -> Atom {
        atom!("lazy")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn private(&self) -> bool {
        true
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            [Value::Function(function)] => Ok(function.call(&[])?.into()),
            _ => Ok(Evaluated::Unknown),
        }
    }
}
