//! Not loading what the actor can not see anyway.

use crate::actions::helpers::visibility_fields;
use crate::query::QueryCalculation;
use crate::resource::calculation::builtins::LoadAttribute;
use crate::resource::info::Field;
use crate::{Atom, Query, Value};

/// Deselects the fields that no record can have visible, unless calculations or relationships need
/// them. This is only an optimization: forbidden fields are removed from the result in any case.
pub(in crate::actions::read) fn deselect_forbidden_fields(
    mut query: Query,
    mut at_runtime: Vec<QueryCalculation>,
    mut in_query: Vec<QueryCalculation>,
    keep: &[Atom],
) -> (Query, Vec<QueryCalculation>, Vec<QueryCalculation>) {
    let mut forbidden: Vec<Atom> = vec![];
    for calculation in at_runtime.iter().chain(&in_query) {
        if let Some(fields) = visibility_fields(&calculation.name)
            && is_always_false(calculation)
        {
            forbidden.extend(fields);
        }
    }
    let needed = &query.private.read.depended_on_fields;
    forbidden.retain(|field| !needed.contains(field) && !keep.contains(field));
    forbidden.sort();
    forbidden.dedup();
    if forbidden.is_empty() {
        return (query, at_runtime, in_query);
    }

    let (mut attributes, mut aggregates, mut calculations) = (vec![], vec![], vec![]);
    for field in forbidden {
        match query.resource.field(field) {
            Some(Field::Attribute(_)) => attributes.push(field),
            Some(Field::Aggregate(_)) => aggregates.push(field),
            Some(Field::Calculation(_)) => calculations.push(field),
            _ => {}
        }
    }
    if !attributes.is_empty() {
        query = query.deselect_fields(&attributes);
        query.calculations.retain(|_, calculation| {
            let module =
                calculation.module.as_any().and_then(|m| m.downcast_ref::<LoadAttribute>());
            !module.is_some_and(|module| attributes.contains(&module.attribute))
        });
    }
    query
        .aggregates
        .retain(|_, aggregate| !aggregate.agg_name.is_some_and(|name| aggregates.contains(&name)));
    if !calculations.is_empty() {
        let is_forbidden = |calculation: &QueryCalculation| {
            calculation.calc_name.is_some_and(|name| calculations.contains(&name))
        };
        let dropped: Vec<Value> = query
            .calculations
            .iter()
            .filter(|(_, calculation)| is_forbidden(calculation))
            .map(|(name, _)| name.clone())
            .collect();
        query.calculations.retain(|name, _| !dropped.contains(name));
        let is_used = |name: &Value| {
            visibility_fields(name).is_some()
                || query.calculations.contains_key(name)
                || is_depended_on(&query, name)
        };
        at_runtime.retain(|calculation| is_used(&calculation.name));
        in_query.retain(|calculation| is_used(&calculation.name));
    }
    (query, at_runtime, in_query)
}
fn is_depended_on(query: &Query, name: &Value) -> bool {
    query.private.read.calculation_dependencies.values().any(|names| names.contains(name))
}
fn is_always_false(calculation: &QueryCalculation) -> bool {
    let opts = calculation.module.opts();
    let value = match calculation.module.name().as_str() {
        "Ash.Resource.Calculation.Expression" | "Ash.Resource.Calculation.RuntimeExpression" => {
            opts.get("expr")
        }
        "Ash.Resource.Calculation.Literal" => opts.get("value"),
        _ => None,
    };
    match value {
        Some(Value::Expr(expr)) => expr.is_false(),
        Some(value) => *value == Value::Bool(false),
        None => false,
    }
}
