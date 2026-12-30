//! Types that are derived: calculations of type `:auto`, and arguments of `get_by` actions for
//! aggregates. They can depend on other resources, so they are resolved on first use.

use super::super::*;
use crate::expr::RefField;
use crate::filter::{HydrateContext, hydrate_refs};
use crate::types::{self, StorageType, Type, TypeResult};
use crate::{Expr, Keyword, Result, TypeRef, Value};
use std::cell::RefCell;

/// The type `:auto` of a calculation: the type of its expression. [`Resource::calculation`] and
/// [`Resource::calculations`] replace it, so it is only seen in definitions.
pub struct AutoType;

impl Type for AutoType {
    fn name(&self) -> Atom {
        Atom::new("auto")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Custom(self.name())
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}
impl From<AutoType> for TypeRef {
    fn from(_: AutoType) -> Self {
        TypeRef::Module(&AutoType)
    }
}
impl types::AsType for AutoType {
    fn type_ref() -> TypeRef {
        AutoType.into()
    }
}

pub(crate) fn is_auto(type_: &TypeRef) -> bool {
    matches!(type_, TypeRef::Module(module) if module.name() == "auto")
}

/// The type of an aggregate, or `auto` when it depends on another resource.
pub(super) fn local_aggregate_type(aggregate: &AggregateDef) -> TypeRef {
    match &aggregate.kind {
        AggregateKind::Count => TypeRef::from("integer"),
        AggregateKind::Exists => TypeRef::from("boolean"),
        AggregateKind::Avg => TypeRef::from("float"),
        AggregateKind::Custom(type_) => type_.clone(),
        _ => AutoType.into(),
    }
}

/// The expression of a calculation, if it is one.
pub(crate) fn expression_of(calculation: &CalculationDef) -> Option<Expr> {
    if calculation.calculation.name() != "Ash.Resource.Calculation.Expression" {
        return None;
    }
    calculation.calculation.opts().get("expr").map(Expr::from)
}

/// Only expressions can have the type `:auto`.
pub(super) fn check_auto_calculations(dsl: &mut ResourceDsl) -> Result<()> {
    for calculation in &dsl.calculations {
        if is_auto(&calculation.type_) && expression_of(calculation).is_none() {
            let name = calculation.name;
            return Err(dsl.error(
                &["calculations", "calculate", &name],
                format!(
                    "`:auto` type is only supported for expression calculations (`expr(...)`), but \
                     calculation `{name}` uses `{{{:?}, {:?}}}`. Please specify an explicit type.",
                    calculation.calculation.name(),
                    calculation.calculation.opts()
                ),
            ));
        }
    }
    Ok(())
}

thread_local! {
    /// The calculations being resolved, to detect cycles.
    static RESOLVING: RefCell<Vec<(Atom, Atom)>> = const { RefCell::new(vec![]) };
}

/// Whether this thread is in the middle of resolving a calculation.
pub(crate) fn is_resolving() -> bool {
    RESOLVING.with_borrow(|resolving| !resolving.is_empty())
}

/// The calculation with the type and constraints of its expression.
pub(crate) fn resolve_calculation(
    resource: Resource,
    calculation: &CalculationDef,
) -> Result<Arc<CalculationDef>, String> {
    let key = (resource.name(), calculation.name);
    let cycle = RESOLVING.with_borrow(|resolving| {
        let start = resolving.iter().position(|k| *k == key)?;
        let path: Vec<String> = (resolving[start..].iter().chain([&key]))
            .map(|(resource, name)| format!("{resource}.{name}"))
            .collect();
        Some(path.join(" -> "))
    });
    if let Some(cycle) = cycle {
        return Err(format!(
            "Circular dependency detected between `:auto` calculations: {cycle}. At least one \
             calculation in the cycle must have an explicit type."
        ));
    }
    RESOLVING.with_borrow_mut(|resolving| resolving.push(key));
    let result = resolve_expression(resource, calculation);
    RESOLVING.with_borrow_mut(|resolving| resolving.pop());
    let (type_, constraints) = result?;
    Ok(Arc::new(CalculationDef { type_, constraints, ..calculation.clone() }))
}

fn resolve_expression(
    resource: Resource,
    calculation: &CalculationDef,
) -> Result<(TypeRef, Keyword), String> {
    let expr = expression_of(calculation).unwrap_or(Expr::Value(Value::Nil));
    resolve_dependencies(resource, &expr)?;
    let hydrated = hydrate_refs(&expr, &HydrateContext::new(resource))
        .map_err(|error| error.message_text())?;
    types::resolver::determine_type(&hydrated).ok_or_else(|| {
        format!(
            "Cannot automatically determine the type of expression: `{expr:?}`. Either set an \
             explicit type on the calculation (e.g., `calculate :name, :string, expr(...)`) add \
             `type(...)` around the part of the expression that cannot be resolved, or define \
             separately typed calculations for complex sub-expressions."
        )
    })
}

/// Resolves the `:auto` calculations that the expression uses first, which reports problems with
/// them, such as cycles, as errors.
fn resolve_dependencies(resource: Resource, expr: &Expr) -> Result<(), String> {
    let mut result = Ok(());
    expr.walk(&mut |node| {
        if let Expr::Ref(reference) = node
            && let RefField::Name(name) = &reference.field
            && let Some(related) = resource.related(&reference.relationship_path)
            && result.is_ok()
        {
            result = related.try_calculation(*name).map(|_| ());
        }
        // Names inside of these belong to other resources.
        result.is_ok() && !matches!(node, Expr::Exists(_) | Expr::Parent(_))
    });
    result
}
