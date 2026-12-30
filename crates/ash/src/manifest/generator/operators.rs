use super::{resolve_type, unwrap_new_type};
use crate::expr::Operator;
use crate::manifest::{
    Applicable, ArgSpec, ArgumentSignature, FilterCapabilities, FunctionSignatures, Rhs, Type,
    TypeKind,
};
use crate::{Atom, Keyword, TypeRef};

/// Finds the operators and functions that a field of some type can be filtered with, together with
/// the type of the value to compare it with.
///
/// The field is the first argument, so the first signature counts that accepts it there. Fields
/// with a new type are also accepted where its subtype is. Operators that the type overloads are
/// always accepted. Arrays and booleans can not be ordered.
///
/// Functions of data layers are only included for `data_layer`.
pub fn resolve_operators(
    type_: &Type,
    capabilities: &FilterCapabilities,
    data_layer: Option<Atom>,
) -> (Vec<Applicable>, Vec<Applicable>) {
    let candidates = candidates(type_);
    let overloaded = overloaded_operators(type_);
    let is_ordered = !matches!(type_.kind, TypeKind::Array | TypeKind::Boolean);
    let operators = (capabilities.operators.iter())
        .filter(|operator| capabilities.predicate_operators.contains(&operator.name))
        .filter(|operator| is_ordered || !["<", ">", "<=", ">="].contains(&operator.name.as_str()))
        .filter_map(|operator| {
            let is_overloaded = overloaded.contains(&operator.name);
            let rhs = matching_rhs(&operator.signatures, &candidates)
                .or(is_overloaded.then_some(Rhs::Same))?;
            Some(Applicable::new(operator.name, rhs))
        });
    let functions = (capabilities.functions.iter())
        .filter(|function| capabilities.predicate_functions.contains(&function.name))
        .filter(|function| function.data_layer.is_none() || function.data_layer == data_layer)
        .filter_map(|function| match &function.signatures {
            FunctionSignatures::VarArgs => None,
            FunctionSignatures::Known(signatures) => {
                Some(Applicable::new(function.name, matching_rhs(signatures, &candidates)?))
            }
        });
    (unique(operators), unique(functions))
}

/// Finds the custom expressions that a field of some type can be filtered with, like
/// [`resolve_operators`].
pub fn resolve_custom_expressions(
    type_: &Type,
    capabilities: &FilterCapabilities,
) -> Vec<Applicable> {
    let candidates = candidates(type_);
    let expressions = (capabilities.custom_expressions.iter())
        .filter(|e| capabilities.predicate_custom_expressions.contains(&e.name))
        .filter_map(|e| Some(Applicable::new(e.name, matching_rhs(&e.signatures, &candidates)?)));
    unique(expressions)
}

fn unique(found: impl Iterator<Item = Applicable>) -> Vec<Applicable> {
    let mut unique: Vec<Applicable> = vec![];
    for applicable in found {
        if !unique.iter().any(|other| other.name == applicable.name) {
            unique.push(applicable);
        }
    }
    unique
}

fn matching_rhs(signatures: &[ArgumentSignature], candidates: &[Type]) -> Option<Rhs> {
    let accepts = |signature: &&ArgumentSignature| {
        let first = signature.args.first();
        first.is_some_and(|first| candidates.iter().any(|type_| accepts(first, type_)))
    };
    let signature = signatures.iter().find(accepts)?;
    // A single argument stands for two of the same type.
    Some(signature.args.get(1).map_or(Rhs::Same, Rhs::from))
}
fn accepts(spec: &ArgSpec, type_: &Type) -> bool {
    match spec {
        ArgSpec::Any | ArgSpec::Same => true,
        ArgSpec::Array(inner) => {
            type_.kind == TypeKind::Array
                && type_.item_type.as_ref().is_some_and(|item| accepts(inner, item))
        }
        ArgSpec::Concrete { type_: expected, .. } => type_.module.as_ref() == Some(expected),
        ArgSpec::NoReturn | ArgSpec::Ref => false,
    }
}

/// The type itself, and what it is based on if it is a new type.
fn candidates(type_: &Type) -> Vec<Type> {
    let mut candidates = vec![type_.clone()];
    if let Some(module) = &type_.module {
        let (base, _) = unwrap_new_type(module, &Keyword::new());
        if base != *module {
            candidates.push(resolve_type(&base, &Keyword::new()));
        }
    }
    candidates
}

fn overloaded_operators(type_: &Type) -> Vec<Atom> {
    let Some(module) = type_.module.as_ref().and_then(TypeRef::module) else { return vec![] };
    let overloads = module.operator_overloads().into_iter().map(|(operator, ..)| operator);
    let converting = module.converting_operator_overloads().into_iter().map(|(op, ..)| op);
    overloads.chain(converting).map(|operator: Operator| operator.symbol().into()).collect()
}
