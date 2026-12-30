//! Restricting reads, and everything they use, to a tenant.

use super::hydrate::{combination_filter, combination_sort};
use super::scope::{CalcScope, add_calc_context_to_expr, parent_stack, query_aggregate};
use crate::actions::helpers::shared_multitenancy;
use crate::expr::{Ref, RefField};
use crate::filter::used_aggregate_refs;
use crate::query::{Aggregate, Combination, QueryCalculation};
use crate::resource::info::Field;
use crate::resource::{ActionType, MultitenancyMode, MultitenancyStrategy};
use crate::{AshError, ErrorKind, Expr, Map, Query, Resource, Result, Value, atom};
use std::sync::Arc;

/// Restricts a query, and the aggregates it uses, to its tenant. Fails when the tenant is missing,
/// and when the query is invalid.
pub fn handle_multitenancy(query: Query) -> Result<Query> {
    check_valid(restrict_to_tenant(query)?)
}
/// [`handle_multitenancy`] for queries whose validity is checked later.
pub(crate) fn restrict_to_tenant(query: Query) -> Result<Query> {
    handle(query, None)
}
fn check_valid(query: Query) -> Result<Query> {
    match query.to_error() {
        Some(error) => Err(error),
        None => Ok(query),
    }
}

/// `source` is the query that is being read, when `query` is one that is handled on the way to it,
/// such as the one of an aggregate. When the read bypasses multitenancy for everything, that
/// includes what the query uses.
fn handle(query: Query, source: Option<&Query>) -> Result<Query> {
    let mode = match (shared_multitenancy(&query), &query.action) {
        (Some(mode), _) => mode,
        (None, Some(action)) => action.multitenancy,
        (None, None) => query.resource.require_primary_action(ActionType::Read)?.multitenancy,
    };
    let query = match mode {
        MultitenancyMode::Enforce => {
            let query = filter_by_tenant(query);
            require_tenant(&query)?;
            query
        }
        MultitenancyMode::AllowGlobal => filter_by_tenant(query),
        MultitenancyMode::Bypass => query,
        MultitenancyMode::BypassAll => {
            let shared = Map::new().with(atom!("multitenancy"), atom!("bypass_all"));
            query.set_context(Map::new().with(atom!("shared"), shared))
        }
    };
    handle_aggregates(query, source)
}

fn filter_by_tenant(query: Query) -> Query {
    let resource = query.resource;
    if resource.multitenancy_strategy() != Some(MultitenancyStrategy::Attribute) {
        return query;
    }
    match (&query.to_tenant, resource.multitenancy_attribute()) {
        (Some(tenant), Some(attribute)) => {
            let value = resource.parse_tenant_attribute(tenant);
            query.filter(Expr::field(attribute).eq(value))
        }
        _ => query,
    }
}
fn require_tenant(query: &Query) -> Result<()> {
    let resource = query.resource;
    if resource.multitenancy_strategy().is_none()
        || resource.multitenancy_global()
        || query.tenant.is_some()
    {
        return Ok(());
    }
    Err(AshError::new(ErrorKind::TenantRequired).resource(resource))
}

fn handle_aggregates(mut query: Query, source: Option<&Query>) -> Result<Query> {
    let source_or_self = source.unwrap_or(&query);
    let mut aggregates = query.aggregates.clone();
    for aggregate in aggregates.values_mut() {
        let restricted = restrict_aggregate(aggregate, query.tenant.as_ref(), source_or_self)
            .map_err(|error| error.at_path(std::slice::from_ref(&aggregate.name)))?;
        aggregate.query = Some(Box::new(restricted));
    }
    require_tenants_of_references(&query, source_or_self)?;
    query.aggregates = aggregates;
    for calculation in query.calculations.values_mut() {
        apply_calculation_mode(calculation);
    }
    Ok(query)
}

/// The query of an aggregate, restricted to its tenant. Every aggregate needs the tenant of what it
/// reads, however the query reaches it: loaded, filtered or sorted on, or as the field of another
/// aggregate.
fn restrict_aggregate(
    aggregate: &Aggregate,
    tenant: Option<&Value>,
    source: &Query,
) -> Result<Query> {
    let query = apply_aggregate_tenant(aggregate, tenant)?;
    validate_bypass(aggregate)?;
    let query = check_valid(handle(query, Some(source))?)?;
    require_field_tenant(aggregate, &query, source)?;
    Ok(query)
}
fn apply_aggregate_tenant(aggregate: &Aggregate, fallback: Option<&Value>) -> Result<Query> {
    let query = match &aggregate.query {
        Some(query) => (**query).clone(),
        None => Query::new(super::scope::aggregate_destination(aggregate)?),
    };
    let tenant = query.tenant.as_ref().or(fallback).cloned();
    let query = query.set_tenant(tenant);
    Ok(match aggregate.multitenancy {
        Some(MultitenancyMode::Bypass) => {
            let private = Map::new().with(atom!("multitenancy"), atom!("bypass_all"));
            let shared = Map::new().with(atom!("private"), private);
            query.set_context(Map::new().with(atom!("shared"), shared))
        }
        _ => query,
    })
}

/// The aggregates that a query filters or sorts on, and those in its calculations, are not among
/// its loaded aggregates.
fn require_tenants_of_references(query: &Query, source: &Query) -> Result<()> {
    if bypasses_all(query) || bypasses_all(source) {
        return Ok(());
    }
    require_tenants(referenced_aggregates(query, source), query.tenant.as_ref(), source)
}

/// An aggregate with the path to it, for errors.
type Referenced = (Vec<Value>, Result<Aggregate>);

fn require_tenants(
    aggregates: Vec<Referenced>,
    tenant: Option<&Value>,
    source: &Query,
) -> Result<()> {
    for (path, aggregate) in aggregates {
        restrict_aggregate(&aggregate?, tenant, source).map_err(|error| error.at_path(&path))?;
    }
    Ok(())
}

fn referenced_aggregates(query: &Query, source: &Query) -> Vec<Referenced> {
    let mut found = vec![];
    if let Some(expression) = query.filter.as_ref().and_then(|f| f.expression.as_ref()) {
        found.extend(aggregates_in(expression).map(|a| (vec![a.name.clone()], Ok(a))));
    }
    let sorts =
        query.sort.iter().chain(query.distinct.iter().flatten()).chain(&query.distinct_sort);
    for item in sorts {
        found.extend(field_aggregates(query, &item.field, source));
    }
    for calculation in query.calculations.values() {
        found.extend(calculation_aggregates(query, calculation, source));
    }
    for combination in &query.combination_of {
        found.extend(referenced_aggregates(&combination_query(query, combination), source));
    }
    found
}
fn aggregates_in(expression: &Expr) -> impl Iterator<Item = Aggregate> + use<> {
    used_aggregate_refs(expression).into_iter().filter_map(|reference| match reference.field {
        RefField::Aggregate(aggregate) => Some(Arc::unwrap_or_clone(aggregate)),
        _ => None,
    })
}

/// A combination as the query that it is. Problems with its filter or sort are reported when the
/// combinations are hydrated.
fn combination_query(query: &Query, combination: &Combination) -> Query {
    let mut result = query.clone();
    result.filter = combination_filter(query.resource, combination).unwrap_or_default();
    result.sort = combination_sort(query.resource, combination).unwrap_or_default();
    result.distinct = None;
    result.distinct_sort = vec![];
    result.calculations = combination
        .calculations
        .iter()
        .map(|(name, calculation)| (Value::Atom(*name), calculation.clone()))
        .collect();
    result.combination_of = vec![];
    result
}

/// An aggregate that is requested from [`crate::aggregate`] is not one of the aggregates of its
/// query. Only what it uses is checked: the query it is requested on has its tenant already.
pub(crate) fn require_requested_aggregate_tenants(
    aggregate: &Aggregate,
    query: &Query,
) -> Result<()> {
    let aggregate_query = apply_aggregate_tenant(aggregate, query.tenant.as_ref())?;
    require_field_tenant(aggregate, &aggregate_query, query)
        .and_then(|()| require_tenants_of_references(&aggregate_query, query))
        .map_err(|error| error.at_path(std::slice::from_ref(&aggregate.name)))
}

/// An aggregate whose field is an aggregate, or a calculation that uses one, needs the tenant of
/// that aggregate too.
fn require_field_tenant(aggregate: &Aggregate, query: &Query, source: &Query) -> Result<()> {
    if bypasses_all(source) || bypasses_all(query) {
        return Ok(());
    }
    let Some(field) = &aggregate.field else { return Ok(()) };
    let fields = field_aggregates(query, field, source);
    let fields = fields.into_iter().map(|(_, aggregate)| (vec![], aggregate)).collect();
    require_tenants(fields, query.tenant.as_ref(), source)
}

/// Whether multitenancy is bypassed for everything that a query reads.
fn bypasses_all(query: &Query) -> bool {
    shared_multitenancy(query) == Some(MultitenancyMode::BypassAll)
}

/// The aggregates that a field of the resource of `query` uses.
fn field_aggregates(query: &Query, field: &RefField, source: &Query) -> Vec<Referenced> {
    match field {
        RefField::Aggregate(aggregate) => {
            vec![(vec![aggregate.name.clone()], Ok((**aggregate).clone()))]
        }
        RefField::Calculation(calculation) => calculation_aggregates(query, calculation, source),
        RefField::Attribute(_) => vec![],
        RefField::Name(name) => match query.resource.field(*name) {
            Some(Field::Aggregate(definition)) => {
                // Only built to see which tenant it needs, and never run.
                let scope = CalcScope {
                    actor: Some(source.private.actor.clone().unwrap_or(Value::Nil)),
                    tenant: query.tenant.clone(),
                    internal: true,
                    ..Default::default()
                };
                vec![(
                    vec![Value::Atom(*name)],
                    query_aggregate(query.resource, &definition, &scope),
                )]
            }
            Some(Field::Calculation(definition)) => {
                let calculation = QueryCalculation::from_resource_calculation(
                    query.resource,
                    &definition,
                    &Map::new(),
                    None,
                    false,
                );
                match calculation {
                    Ok(calculation) => calculation_aggregates(query, &calculation, source),
                    Err(error) => vec![(vec![Value::Atom(*name)], Err(error))],
                }
            }
            _ => vec![],
        },
    }
}

/// The aggregates in the expression of a calculation, and in the calculations that it uses.
/// Nothing is authorized, since the expression is only built to look at it.
fn calculation_aggregates(
    query: &Query,
    calculation: &QueryCalculation,
    source: &Query,
) -> Vec<Referenced> {
    if !calculation.module.has_expression() {
        return vec![];
    }
    let name = calculation.calc_name.map_or_else(|| calculation.name.clone(), Value::Atom);
    let scope = CalcScope {
        actor: source.private.actor.clone(),
        tenant: query.tenant.clone(),
        tracer: source.private.tracer.clone(),
        domain: query.domain.or(source.domain),
        expand: true,
        internal: true,
        parent_stack: parent_stack(query),
        source_context: query.context.clone(),
        ..Default::default()
    };
    let mut reference = Ref::new(RefField::Calculation(Arc::new(calculation.clone())), vec![]);
    reference.resource = Some(query.resource);
    match add_calc_context_to_expr(&Expr::reference(reference), Some(query.resource), &scope) {
        Ok(expression) => aggregates_in(&expression)
            .map(|aggregate| (vec![name.clone(), aggregate.name.clone()], Ok(aggregate)))
            .collect(),
        Err(error) => vec![(vec![name], Err(error))],
    }
}

/// `multitenancy: :bypass` is only possible when tenants are told apart by an attribute.
fn validate_bypass(aggregate: &Aggregate) -> Result<()> {
    if aggregate.multitenancy != Some(MultitenancyMode::Bypass) {
        return Ok(());
    }
    let check = |resource: Resource, relationship: Option<crate::Atom>| {
        if resource.multitenancy_strategy() != Some(MultitenancyStrategy::Context) {
            return Ok(());
        }
        let location =
            relationship.map(|name| format!(" in relationship `{name}`")).unwrap_or_default();
        let name = &aggregate.name;
        Err(AshError::new(ErrorKind::InvalidQuery).with("field", name.clone()).message(format!(
            "Aggregate `{name}` uses `multitenancy: :bypass` but resource `{resource:?}`{location} \
             uses `:context` multitenancy strategy. Multitenancy bypass only supports `:attribute` \
             strategy.\n"
        )))
    };
    check(aggregate.resource, None)?;
    let mut resource = aggregate.resource;
    for name in &aggregate.relationship_path {
        let Some(relationship) = resource.relationship(*name) else { break };
        resource = relationship.destination();
        check(resource, Some(*name))?;
    }
    Ok(())
}

fn apply_calculation_mode(calculation: &mut QueryCalculation) {
    let mode = match calculation.multitenancy {
        Some(MultitenancyMode::Bypass | MultitenancyMode::BypassAll) => MultitenancyMode::BypassAll,
        Some(MultitenancyMode::AllowGlobal) => MultitenancyMode::AllowGlobal,
        _ => return,
    };
    let private = Map::new().with(atom!("multitenancy"), crate::Atom::new(mode.as_str()));
    let context = std::mem::take(&mut calculation.context.base.source_context);
    calculation.context.base.source_context =
        context.deep_merge(Map::new().with(atom!("private"), private));
}
