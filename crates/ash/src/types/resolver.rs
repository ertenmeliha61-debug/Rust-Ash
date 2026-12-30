//! Finds out the types of expressions (`Ash.Expr.determine_types/4` and friends).
//!
//! The type of an operator or function call is derived from the types of its operands: every
//! signature it has is compared with what is known about them, and the best match wins. Data
//! layers use this to add type hints, and calculations with the type `:auto` to find their type.

use super::{Type, TypeRef, api as types, new_type};
use crate::expr::function::{ArgType, FunctionArgs, ReturnType};
use crate::expr::signature::OperandTypes;
use crate::expr::{FunctionRef, Operator, OperatorExpr, RefField};
use crate::filter::{as_type, is_predicate};
use crate::process::with_stack;
use crate::resource::AggregateKind;
use crate::{Expr, Keyword, Value, atom};

/// A type with its constraints.
pub type TypeInfo = (TypeRef, Keyword);

/// Something with typed operands: the operators and functions of expressions.
#[derive(Clone, Copy)]
pub enum Callable {
    Operator(Operator),
    Function(FunctionRef),
}

/// An expression with its type, and the operands the type was derived from.
#[derive(Clone, Debug)]
pub struct TypeTree {
    pub expr: Expr,
    /// `None` when the type can not be determined.
    pub type_: Option<TypeInfo>,
    /// For operators and functions whose type is derived from their operands.
    pub operands: Option<Vec<TypeTree>>,
}

/// The type of an expression with resolved names, or `None` when it can not be determined. Walks
/// the whole expression.
pub fn determine_type(expr: &Expr) -> Option<TypeInfo> {
    match typed_operands(expr) {
        Some((callable, operands)) => with_stack(|| {
            let types = || operands.iter().map(determine_type).collect();
            resolve(callable, &operands, types, None, false).1
        }),
        None => leaf_type(expr),
    }
}
/// The type of an expression and of every operand below it. To type a whole expression, use this
/// once along with [`determine_types_with_operand_types`], instead of [`determine_types`] for every
/// node.
pub fn determine_type_tree(expr: &Expr) -> TypeTree {
    let Some((callable, operands)) = typed_operands(expr) else {
        return TypeTree { expr: expr.clone(), type_: leaf_type(expr), operands: None };
    };
    let mut trees = None;
    let types = || {
        let operands: Vec<TypeTree> =
            with_stack(|| operands.iter().map(determine_type_tree).collect());
        let types = operands.iter().map(|tree| tree.type_.clone()).collect();
        trees = Some(operands);
        types
    };
    let (_, type_) = resolve(callable, &operands, types, None, false);
    TypeTree { expr: expr.clone(), type_, operands: trees }
}
/// The types an operator or function takes its arguments as, and the type of its result. `known`
/// is the type that the result has to have, if that is known.
pub fn determine_types(
    callable: Callable,
    args: &[Expr],
    known: Option<&TypeInfo>,
) -> (Vec<Option<TypeInfo>>, Option<TypeInfo>) {
    let types: Vec<_> = args.iter().map(determine_type).collect();
    determine_types_with_operand_types(callable, args, &types, known)
}
/// [`determine_types`] for arguments whose types have been determined already.
pub fn determine_types_with_operand_types(
    callable: Callable,
    args: &[Expr],
    operand_types: &[Option<TypeInfo>],
    known: Option<&TypeInfo>,
) -> (Vec<Option<TypeInfo>>, Option<TypeInfo>) {
    if let Callable::Function(func) = callable
        && func.name() == atom!("type")
    {
        return (vec![None; args.len()], cast_target(args));
    }
    let result = resolve(callable, args, || operand_types.to_vec(), known, false);
    let (types, returns) = &result;
    if returns.is_some() && types.iter().all(Option::is_some) {
        return result;
    }
    // Literals have no type of their own, because they can stand for values of many types. Their
    // most obvious type is only used where it adds to what is known.
    let guess = resolve(callable, args, || operand_types.to_vec(), known, true);
    let consistent = guess.0.len() == types.len()
        && types.iter().zip(&guess.0).all(|(type_, guess)| type_.is_none() || type_ == guess)
        && (returns.is_none() || *returns == guess.1);
    if consistent { guess } else { result }
}

/// Whether an expression can be used where a type is expected: it has that type, or one that can
/// stand in for it, like a new type for its subtype. True when the type of the expression can not
/// be determined, as there is no evidence against it.
pub fn is_compatible(expr: &Expr, expected: &TypeRef) -> bool {
    match determine_type(expr) {
        Some((actual, constraints)) => can_act_as(&actual, &constraints, expected, &mut vec![]),
        None => true,
    }
}
fn can_act_as(
    actual: &TypeRef,
    constraints: &Keyword,
    expected: &TypeRef,
    visited: &mut Vec<TypeRef>,
) -> bool {
    if actual == expected {
        return true;
    }
    if visited.contains(actual) {
        return false;
    }
    visited.push(actual.clone());
    let subtype = actual.module().and_then(|module| module.new_type()).map(|new_type| {
        let subtype_constraints = new_type.subtype_constraints();
        (new_type.subtype_of(), new_type.type_constraints(constraints, &subtype_constraints))
    });
    if subtype.is_some_and(|(type_, c)| can_act_as(&type_, &c, expected, visited)) {
        return true;
    }
    if let (Some(actual), Some(expected)) = (actual.array_inner(), expected.array_inner()) {
        let items = constraints.get_keyword("items").cloned().unwrap_or_default();
        return can_act_as(actual, &items, expected, &mut vec![]);
    }
    types::acts_as(actual, constraints)
        .is_some_and(|other| can_act_as(&other, &Keyword::new(), expected, visited))
}

/// The operands that the type of an expression is derived from, if it is.
fn typed_operands(expr: &Expr) -> Option<(Callable, Vec<Expr>)> {
    match expr {
        expr if is_predicate(expr) => None,
        Expr::Op(op) => Some((Callable::Operator(op.op), vec![op.left.clone(), op.right.clone()])),
        Expr::Function(call) if matches!(call.func.name().as_str(), "type" | "get_path") => None,
        Expr::Function(call) => Some((Callable::Function(call.func), call.args.clone())),
        _ => None,
    }
}
/// The type that `type(value, type, constraints)` casts to.
fn cast_target(args: &[Expr]) -> Option<TypeInfo> {
    let type_ = as_type(args.get(1)?.as_value()?)?;
    let constraints = args.get(2).and_then(Expr::as_value).and_then(Value::as_keyword);
    Some((type_, constraints.cloned().unwrap_or_default()))
}
fn boolean() -> TypeInfo {
    (TypeRef::from("boolean"), Keyword::new())
}
fn leaf_type(expr: &Expr) -> Option<TypeInfo> {
    match expr {
        expr if is_predicate(expr) => Some(boolean()),
        Expr::Bool(..) | Expr::Exists(_) => Some(boolean()),
        Expr::Function(call) if call.func.name() == atom!("type") => cast_target(&call.args),
        Expr::Function(call) => match &call.args[..] {
            [value, path] => {
                let path = path.to_value()?.wrap_list();
                type_at_path(determine_type(value)?, &path)
            }
            _ => None,
        },
        // An inline aggregate whose names are not resolved.
        Expr::Call(call) if !call.operator => match call.name.as_str() {
            "count" => Some((TypeRef::from("integer"), Keyword::new())),
            "avg" => Some((TypeRef::from("float"), Keyword::new())),
            "exists" => Some(boolean()),
            _ => None,
        },
        Expr::Ref(reference) => field_type(&reference.field),
        Expr::UpsertConflict(field) => field_type(field),
        Expr::Parent(inner) => determine_type(inner),
        // The data layer knows the type of these.
        Expr::Custom(_) => None,
        Expr::Map(items) => map_type(items),
        Expr::Value(Value::Record(record)) if record.resource.is_embedded() => {
            Some((types_by_name(record.resource.name().as_str())?, Keyword::new()))
        }
        Expr::Value(Value::Struct(value)) => {
            Some((types_by_name(value.name.as_str())?, Keyword::new()))
        }
        _ => None,
    }
}
fn types_by_name(name: &str) -> Option<TypeRef> {
    super::registry::get_type(name)
}
fn field_type(field: &RefField) -> Option<TypeInfo> {
    match field {
        RefField::Name(_) => None,
        RefField::Attribute(attribute) => {
            Some((attribute.type_.clone(), attribute.constraints.clone()))
        }
        RefField::Calculation(calculation) => {
            Some((calculation.type_.clone()?, calculation.constraints.clone()))
        }
        RefField::Aggregate(aggregate) => match (&aggregate.type_, &aggregate.kind) {
            (Some(type_), _) => Some((type_.clone(), aggregate.constraints.clone())),
            (None, AggregateKind::Count) => Some((TypeRef::from("integer"), Keyword::new())),
            (None, AggregateKind::Exists) => Some(boolean()),
            (None, AggregateKind::Avg) => Some((TypeRef::from("float"), Keyword::new())),
            (None, AggregateKind::Custom(type_)) => Some((type_.clone(), Keyword::new())),
            (None, kind) => {
                let (type_, constraints) = field_type(aggregate.field.as_ref()?)?;
                Some(match kind {
                    AggregateKind::List => {
                        (TypeRef::array(type_), Keyword::new().with("items", constraints))
                    }
                    _ => (type_, constraints),
                })
            }
        },
    }
}
/// A map with atoms as keys has the type of its fields.
fn map_type(items: &[(Expr, Expr)]) -> Option<TypeInfo> {
    let mut fields = Keyword::new();
    for (key, value) in items {
        let name = key.as_value()?.as_atom()?;
        let (type_, constraints) = determine_type(value)?;
        let config = Keyword::new()
            .with("type", type_)
            .with("constraints", constraints)
            .with("allow_nil?", crate::expr::template::can_return_nil(value));
        fields.put(name, config);
    }
    fields.0.sort_by_key(|(name, _)| name.as_str());
    let constraints = Keyword::new().with("fields", fields);
    (!items.is_empty()).then(|| (TypeRef::from("map"), constraints))
}
fn type_at_path(type_: TypeInfo, path: &[Value]) -> Option<TypeInfo> {
    let Some((segment, rest)) = path.split_first() else { return Some(type_) };
    let (type_, constraints) = type_;
    let next = if segment.as_int().is_some() {
        items_of(&type_, &constraints)?
    } else {
        let name = segment.as_text()?;
        let (base, base_constraints) = new_type::unwrap(&type_, &constraints);
        if let Some(resource) = base.module()?.embedded_resource() {
            let attribute = resource.attribute(crate::Atom::existing(name)?)?;
            (attribute.type_.clone(), attribute.constraints.clone())
        } else {
            let members = types::composite_types(&base, &base_constraints);
            let is_member = |key: crate::Atom| key.as_str() == name;
            let member = members
                .into_iter()
                .find(|m| is_member(m.name) || m.storage_key.is_some_and(is_member))?;
            (member.type_, member.constraints)
        }
    };
    type_at_path(next, rest)
}
fn items_of(type_: &TypeRef, constraints: &Keyword) -> Option<TypeInfo> {
    let (base, constraints) = new_type::unwrap(type_, constraints);
    let items = constraints.get_keyword("items").cloned().unwrap_or_default();
    Some((base.array_inner()?.clone(), items))
}
fn array_of((type_, constraints): TypeInfo) -> TypeInfo {
    (TypeRef::array(type_), Keyword::new().with("items", constraints))
}

// Overloads

/// An overload of an operator or function that a type declares.
struct Overload {
    types: Vec<TypeRef>,
    /// The types that the operands are converted to.
    cast_as: Option<Vec<TypeRef>>,
    returns: TypeRef,
    declarer: TypeRef,
}
fn overloads(callable: Callable) -> Vec<Overload> {
    if !crate::config::has_known_types() {
        return vec![];
    }
    let config = crate::config::get();
    let mut overloads = vec![];
    let mut seen: Vec<&TypeRef> = vec![];
    for declarer in &config.known_types {
        let Some(module) = declarer.module().filter(|_| !seen.contains(&declarer)) else {
            continue;
        };
        seen.push(declarer);
        let mut add = |types, cast_as, returns| {
            overloads.push(Overload { types, cast_as, returns, declarer: declarer.clone() })
        };
        match callable {
            Callable::Operator(op) => {
                for (operator, types, returns) in module.operator_overloads() {
                    if operator == op {
                        add(types.to_vec(), None, returns);
                    }
                }
                for (operator, types, cast_as, returns) in module.converting_operator_overloads() {
                    if operator == op {
                        add(types.to_vec(), Some(cast_as.to_vec()), returns);
                    }
                }
            }
            Callable::Function(func) => {
                for (name, types, returns) in module.function_overloads() {
                    if name == func.name() {
                        add(types, None, returns);
                    }
                }
            }
        }
    }
    overloads
}
/// The type whose overload of the operator applies to its operands.
pub fn find_overload(operator: &OperatorExpr) -> Option<&'static dyn Type> {
    let callable = Callable::Operator(operator.op);
    let overloads = overloads(callable);
    if overloads.is_empty() {
        return None;
    }
    let operands = [operator.left.clone(), operator.right.clone()];
    let (types, _) = determine_types(callable, &operands, None);
    let applies =
        |overload: &&Overload| {
            overload.types.len() == types.len()
                && overload.types.iter().zip(&types).all(|(declared, found)| {
                    found.as_ref().is_some_and(|(type_, _)| type_ == declared)
                })
        };
    overloads.iter().find(applies)?.declarer.module()
}
/// The expression that a type which overloads the operator replaces it with, if any.
pub fn operator_expression(operator: &OperatorExpr) -> Option<Expr> {
    find_overload(operator)?.operator_expression(operator)
}

// Matching of signatures

struct Signature {
    /// `None` accepts any number of operands of the same type.
    types: Option<Vec<ArgType>>,
    returns: ReturnType,
    cast_as: Option<Vec<TypeRef>>,
    declarer: Option<TypeRef>,
}
/// The signatures to consider, those of overloads first, and whether the ones of the operator or
/// function itself are generic.
fn signatures(callable: Callable) -> (Vec<Signature>, bool) {
    let own = |types, returns: &ReturnType| Signature {
        types,
        returns: returns.clone(),
        cast_as: None,
        declarer: None,
    };
    let own: Vec<Signature> = match callable {
        Callable::Operator(op) => op
            .signatures()
            .iter()
            .filter_map(|signature| match &signature.types {
                OperandTypes::Any => None,
                OperandTypes::Same => Some(own(None, &signature.returns)),
                OperandTypes::Pair(left, right) => {
                    Some(own(Some(vec![left.clone(), right.clone()]), &signature.returns))
                }
            })
            .collect(),
        Callable::Function(func) => {
            let returns = func.returns();
            let is_known =
                |r: &ReturnType| !matches!(r, ReturnType::Unknown | ReturnType::NoReturn);
            match func.args() {
                FunctionArgs::Overloads(overloads) if returns.iter().any(is_known) => overloads
                    .iter()
                    .enumerate()
                    .filter_map(|(index, types)| {
                        let returns = match returns {
                            [single] => single,
                            all => all.get(index)?,
                        };
                        is_known(returns).then(|| own(Some(types.clone()), returns))
                    })
                    .collect(),
                _ => return (vec![], false),
            }
        }
    };
    let is_generic = own.iter().any(|signature| match &signature.types {
        None => true,
        Some(types) => !types.iter().any(ArgType::is_concrete),
    });
    let mut all: Vec<Signature> = overloads(callable)
        .into_iter()
        .map(|overload| Signature {
            types: Some(overload.types.into_iter().map(ArgType::of).collect()),
            returns: ReturnType::of(overload.returns),
            cast_as: overload.cast_as,
            declarer: Some(overload.declarer),
        })
        .collect();
    all.extend(own);
    (all, is_generic)
}

/// How an operand gets its type from the one that the vague operands have in common.
#[derive(Clone, Copy)]
enum Adopt {
    Same,
    Array,
    Range,
}
impl Adopt {
    fn apply(self, basis: &TypeInfo) -> TypeInfo {
        match self {
            Adopt::Same => basis.clone(),
            Adopt::Array => array_of(basis.clone()),
            Adopt::Range => {
                types::with_type_parameter(&TypeRef::from("range"), Keyword::new(), basis.clone())
            }
        }
    }
}
struct Match {
    types: Vec<TypeInfo>,
    returns: Option<TypeInfo>,
    /// How many operands have the type that the others have, without evidence of their own.
    adopted: usize,
    last_resort: bool,
}
type Resolved = (Vec<Option<TypeInfo>>, Option<TypeInfo>);

fn resolve(
    callable: Callable,
    args: &[Expr],
    operand_types: impl FnOnce() -> Vec<Option<TypeInfo>>,
    known: Option<&TypeInfo>,
    guess_literals: bool,
) -> Resolved {
    let (signatures, is_generic) = signatures(callable);
    if signatures.is_empty() {
        return (vec![None; args.len()], None);
    }
    let mut types = operand_types();
    if guess_literals {
        for (type_, arg) in types.iter_mut().zip(args) {
            if type_.is_none() {
                *type_ = literal_type(arg);
            }
        }
    }
    let operands = Operands { args, types: &types };
    let mut matches: Vec<Match> = signatures
        .iter()
        .filter_map(|signature| operands.try_match(signature, known, is_generic))
        .collect();
    if let Some((known, _)) = known {
        let returns_known = |m: &Match| m.returns.as_ref().is_some_and(|(type_, _)| type_ == known);
        if matches.iter().any(returns_known) {
            matches.retain(returns_known);
        }
    }
    if matches.len() == 1 {
        let only = matches.remove(0);
        return (only.types.into_iter().map(Some).collect(), only.returns);
    }
    matches.retain(|m| !m.last_resort);
    operands.select(matches)
}

/// The most obvious type of a literal.
fn literal_type(expr: &Expr) -> Option<TypeInfo> {
    let name = match expr {
        Expr::Value(value) => match value {
            Value::Bool(_) => "boolean",
            Value::Int(_) => "integer",
            Value::Float(_) => "float",
            Value::Decimal(_) => "decimal",
            Value::Date(_) => "date",
            Value::Time(_) => "time",
            Value::NaiveDateTime(_) => "naive_datetime",
            Value::DateTime(_) => "utc_datetime_usec",
            Value::Duration(_) => "duration",
            Value::Str(_) => "string",
            _ => return None,
        },
        expr => {
            let (callable, operands) = typed_operands(expr)?;
            let types = || operands.iter().map(determine_type).collect();
            return resolve(callable, &operands, types, None, true).1;
        }
    };
    Some((TypeRef::from(name), Keyword::new()))
}
fn accepts_literal(type_: &TypeRef, value: &Value, constraints: &Keyword) -> bool {
    types::matches_type(type_, value, constraints)
        || types::coerce(type_, value.clone(), constraints).is_ok()
}

struct Operands<'a> {
    args: &'a [Expr],
    types: &'a [Option<TypeInfo>],
}
impl Operands<'_> {
    fn literal(&self, index: usize) -> Option<Value> {
        self.args[index].to_value()
    }

    fn try_match(
        &self,
        signature: &Signature,
        known: Option<&TypeInfo>,
        is_generic: bool,
    ) -> Option<Match> {
        let same;
        let expected = match &signature.types {
            Some(types) if types.len() == self.args.len() => types,
            Some(_) => return None,
            None => {
                same = vec![ArgType::Same; self.args.len()];
                &same
            }
        };
        if !self.is_grounded(signature) {
            return None;
        }
        let is_overload = signature.declarer.is_some();
        // An overload that converts its operands to other types only applies when nothing else does.
        let converts = signature.cast_as.is_some();

        let mut last_resort =
            is_generic && signature.types.is_some() && self.is_unsupported(expected);
        // The type that the vague operands have in common.
        let mut basis: Option<TypeInfo> = match (&signature.returns, known) {
            (ReturnType::Same, Some(known)) => Some(known.clone()),
            (ReturnType::ArrayOfSame, Some((type_, constraints))) => items_of(type_, constraints),
            _ => None,
        };
        let mut fallback: Option<TypeInfo> = None;
        let mut resolved: Vec<Option<TypeInfo>> = Vec::with_capacity(self.args.len());
        let mut adopters: Vec<(usize, Adopt)> = vec![];

        for (index, expected) in expected.iter().enumerate() {
            let actual = self.types[index].as_ref();
            // The part of the type that has to be the same for every vague operand.
            let (inner, adopt, is_any) = match expected {
                ArgType::Any | ArgType::Same => {
                    (actual.cloned(), Adopt::Same, *expected == ArgType::Any)
                }
                ArgType::ArrayOfAny | ArgType::ArrayOfSame => {
                    let inner = actual.and_then(|(type_, constraints)| {
                        let items = constraints.get_keyword("items").cloned().unwrap_or_default();
                        Some((type_.array_inner()?.clone(), items))
                    });
                    (inner, Adopt::Array, *expected == ArgType::ArrayOfAny)
                }
                ArgType::RangeOfAny | ArgType::RangeOfSame => {
                    let inner = match actual {
                        None => None,
                        Some((type_, constraints)) => {
                            let (base, constraints) = new_type::unwrap(type_, constraints);
                            if !base.is("range") {
                                return None;
                            }
                            types::type_parameter(&base, &constraints)
                        }
                    };
                    (inner, Adopt::Range, *expected == ArgType::RangeOfAny)
                }
                ArgType::Type(type_, constraints) => {
                    let literal = self.literal(index);
                    let casts = literal
                        .as_ref()
                        .is_some_and(|value| !types::matches_type(type_, value, constraints));
                    if casts {
                        // A literal of another type has to be castable.
                        types::coerce(type_, literal?, constraints).ok()?;
                        last_resort |= converts;
                        resolved.push(Some((type_.clone(), constraints.clone())));
                    } else if let Some(actual) = actual {
                        if actual.0 != *type_ {
                            return None;
                        }
                        resolved.push(Some(actual.clone()));
                    } else if literal.is_some() {
                        last_resort |= converts;
                        resolved.push(Some((type_.clone(), constraints.clone())));
                    } else {
                        // An expression of unknown type is no evidence for an overload.
                        last_resort |= is_overload;
                        resolved.push(Some((type_.clone(), Keyword::new())));
                    }
                    continue;
                }
            };
            match (inner, &basis) {
                (Some(inner), None) if is_any => {
                    resolved.push(actual.cloned());
                    basis = Some(inner);
                }
                (Some(inner), Some(basis)) if inner.0 == basis.0 => {
                    resolved.push(Some(adopt.apply(basis)));
                }
                (Some(_), Some(_)) => return None,
                (inner, _) => {
                    if inner.is_some() {
                        fallback = inner;
                    }
                    resolved.push(None);
                    adopters.push((index, adopt));
                }
            }
        }

        let basis = basis.or(fallback);
        let returns = match (&signature.returns, &basis) {
            (ReturnType::Type(type_, constraints), _) => Some((type_.clone(), constraints.clone())),
            (ReturnType::Same | ReturnType::Any, Some(basis)) => Some(basis.clone()),
            (ReturnType::ArrayOfSame, Some(basis)) => Some(array_of(basis.clone())),
            (ReturnType::RangeBound, Some((type_, constraints))) => {
                let (base, constraints) = new_type::unwrap(type_, constraints);
                types::type_parameter(&base, &constraints)
            }
            _ => return None,
        };
        let adopted = adopters.len();
        for (index, adopt) in adopters {
            resolved[index] = Some(adopt.apply(basis.as_ref()?));
        }
        let types = match &signature.cast_as {
            Some(types) => types.iter().map(|t| (t.clone(), Keyword::new())).collect(),
            None => resolved.into_iter().collect::<Option<Vec<_>>>()?,
        };
        Some(Match { types, returns, adopted, last_resort })
    }

    /// An overload belongs to the type that declares it, and only applies when an operand is known
    /// to be of that type. Otherwise it would claim operands of unknown type.
    fn is_grounded(&self, signature: &Signature) -> bool {
        let (Some(declarer), Some(types)) = (&signature.declarer, &signature.types) else {
            return true;
        };
        let mut own = types.iter().enumerate().filter_map(|(index, type_)| match type_ {
            ArgType::Type(type_, constraints) if type_ == declarer => Some((index, constraints)),
            _ => None,
        });
        let mut has_own = false;
        own.any(|(index, constraints)| {
            has_own = true;
            match &self.types[index] {
                Some((type_, _)) => type_ == declarer,
                None => self
                    .literal(index)
                    .is_some_and(|value| types::matches_type(declarer, &value, constraints)),
            }
        }) || !has_own
    }
    /// Whether nothing at all is known about the operands, while the signature names a type for an
    /// expression.
    fn is_unsupported(&self, expected: &[ArgType]) -> bool {
        let is_evidence = |(arg, type_): (&Expr, &Option<TypeInfo>)| {
            type_.is_some() || arg.to_value().is_some_and(|value| !value.is_nil())
        };
        !self.args.iter().zip(self.types).any(is_evidence)
            && expected
                .iter()
                .zip(self.args)
                .any(|(expected, arg)| expected.is_concrete() && arg.is_expr())
    }

    /// Picks the match that needs the fewest assumptions, or what all matches agree on.
    fn select(&self, matches: Vec<Match>) -> Resolved {
        if let Some(exact) = matches.iter().find(|m| m.adopted == 0) {
            return (exact.types.iter().cloned().map(Some).collect(), exact.returns.clone());
        }
        let literals: Vec<Option<Value>> = (0..self.args.len()).map(|i| self.literal(i)).collect();
        let fits = |m: &Match| {
            m.returns.is_some()
                && m.types.iter().zip(&literals).all(|((type_, constraints), literal)| {
                    let Some(value) = literal else { return true };
                    accepts_literal(type_, value, constraints)
                })
        };
        let matches: Vec<Match> = matches.into_iter().filter(fits).collect();
        if matches.is_empty() {
            return (vec![None; self.args.len()], None);
        }
        let args: Vec<Option<TypeInfo>> = (0..self.args.len())
            .map(|index| {
                let possible: Vec<&TypeInfo> = matches.iter().map(|m| &m.types[index]).collect();
                let of_literal = literals[index].as_ref().and_then(|value| {
                    possible.iter().find(|(type_, c)| types::matches_type(type_, value, c))
                });
                of_literal.copied().cloned().or_else(|| agreed(&possible))
            })
            .collect();
        let same_types =
            |m: &&Match| m.types.iter().zip(&args).all(|(type_, arg)| arg.as_ref() == Some(type_));
        let returns = match matches.iter().find(same_types) {
            Some(exact) => exact.returns.clone(),
            None => agreed(&matches.iter().filter_map(|m| m.returns.as_ref()).collect::<Vec<_>>()),
        };
        (args, returns)
    }
}
/// The type, if they are all the same, preferring one that has constraints.
fn agreed(types: &[&TypeInfo]) -> Option<TypeInfo> {
    let (first, rest) = types.split_first()?;
    if rest.iter().any(|(type_, _)| *type_ != first.0) {
        return None;
    }
    let constrained = types.iter().find(|(_, constraints)| !constraints.is_empty());
    Some((*constrained.unwrap_or(first)).clone())
}
