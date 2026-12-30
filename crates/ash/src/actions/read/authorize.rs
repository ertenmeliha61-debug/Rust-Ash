//! Authorization of a read, and of the related data and aggregates that its query uses.

use super::hydrate::{hydrate_combinations, hydrate_sorts, validate_sort_input};
use super::related_authorization::{
    authorize_calculation, authorize_exists_path, expression_of, relationship_condition,
};
use super::scope::{
    CalcScope, add_aggregate_context, add_calc_context, add_calc_context_to_expr,
    add_calc_context_to_filter, add_calc_context_to_sorts, typed_expression, with_expression,
};
use crate::actions::helpers::authorization_span;
use crate::can::{CanOutcome, ReadAuthorization, authorize_read, can_outcome};
use crate::expr::{BoolOp, Exists, RefField};
use crate::filter::authorization::{
    AuthorizationKey, AuthorizationScope, RelationshipFilters, relationship_filter_key,
    relationship_filters, unrelated_aggregate_filter_key,
};
use crate::filter::other_data_layers::run_other_data_layer_filters_as;
use crate::filter::unstable::unstable_storage_refs;
use crate::filter::{Filter, optimized, update_aggregates, used_aggregate_refs};
use crate::process::with_stack;
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::{ActionType, AuthorizeWith};
use crate::sort::{Sort, SortInput, SortItem};
use crate::{AshError, Atom, ErrorKind, Expr, Opts, Query, Resource, Result, Value};
use std::sync::Arc;

/// Calculations for the data layer with their expressions.
pub(super) type DataLayerCalculations = Vec<(QueryCalculation, Expr)>;

/// Options for checks that are part of an action.
pub(crate) fn check_opts() -> Opts {
    let mut opts = Opts::new();
    opts.return_forbidden_error = Some(true);
    opts.maybe_is = Some(Value::Bool(false));
    opts.pre_flight = Some(false);
    opts.run_queries = Some(false);
    opts.alter_source = Some(true);
    opts
}
/// Checks whether a query may run, and adds the filters and hooks of the authorizers to it.
pub(crate) fn check_query(query: Query, actor: Option<&Value>, opts: Opts) -> Result<Query> {
    let actor = actor.cloned().unwrap_or(Value::Nil);
    match can_outcome(query.clone().into(), actor, opts)? {
        CanOutcome::Yes(subject) => {
            Ok(subject.and_then(|subject| subject.into_query()).unwrap_or(query))
        }
        CanOutcome::No(Some(error)) => Err(error),
        CanOutcome::No(None) | CanOutcome::Maybe => Err(crate::authorizer::forbidden_error(vec![])),
    }
}
pub(super) fn authorize_query(query: Query, opts: &Opts) -> Result<Query> {
    if opts.authorize != Some(true) {
        return Ok(query);
    }
    let filter_with = Some(opts.authorize_with.unwrap_or(AuthorizeWith::Filter));
    let how = ReadAuthorization { filter_with, ..Default::default() };
    authorize_read(query, opts.actor.as_ref(), &how)?.into_result()
}

fn authorization_scope(scope: &CalcScope) -> AuthorizationScope {
    AuthorizationScope {
        domain: scope.domain,
        actor: scope.actor.clone(),
        tenant: scope.tenant.clone(),
    }
}

// --------------------------------------------------------------------------------- Whole queries

/// Authorizes the related data that a query uses. `original` is the query before it was authorized
/// itself, so that the conditions of its policies are not authorized. Also returns the filters that
/// authorize relationships, by relationship.
pub(super) fn authorize_related(
    mut query: Query,
    original: &Query,
    mut calculations: DataLayerCalculations,
    opts: &Opts,
) -> Result<(Query, DataLayerCalculations, RelationshipFilters)> {
    let scope = CalcScope::of(&query, opts).expand();
    let mut filters = RelationshipFilters::default();
    if scope.authorize {
        let expanded = expand_filter(&query, &scope)?;
        let aggregates = used_aggregates(&query, &calculations, expanded.as_ref(), &scope);
        authorization_span(&query.clone(), "authorize_related", opts, || {
            filters = relationship_filters(
                original,
                &aggregates,
                &authorization_scope(&scope),
                RelationshipFilters::default(),
            )?;
            authorize_calculations(&mut calculations, query.resource, &filters, &scope)?;
            for aggregate in query.aggregates.values_mut() {
                authorize_aggregate_on(aggregate, query.resource, &filters, &scope)?;
            }
            authorize_sorts(&mut query, &filters, &scope)?;
            authorize_combinations(&mut query, &filters, &scope)?;
            query.filter = filter_with_related(query.filter.take(), &filters)?;
            Ok::<_, AshError>(())
        })?;
    }
    if let Some(filter) = query.filter.take() {
        let (tenant, actor) = (query.tenant.as_ref(), scope.actor.as_ref());
        let filter = run_other_data_layer_filters_as(query.domain, &filter, tenant, actor)?;
        let mut filter = add_calc_context_to_filter(&filter, &scope)?;
        if scope.authorize
            && let Some(expression) = &filter.expression
        {
            filter.expression =
                Some(authorize_aggregates_in(expression, query.resource, &filters, &scope)?);
        }
        query.filter = Some(filter);
    }
    Ok((query, calculations, filters))
}

/// The same for a query that runs as part of an atomic update or destroy, without reading it first.
/// Its sort and combinations have not been resolved by a read.
pub fn authorize_related_for_bulk(query: Query, original: &Query, opts: &Opts) -> Result<Query> {
    let scope = CalcScope::of(&query, opts);
    let query = hydrate_combinations(hydrate_sorts(query, &scope)?, &scope)?;
    Ok(authorize_related(query, original, vec![], opts)?.0)
}

/// Prepares an authorized query to be aggregated.
pub(crate) fn prepare_for_aggregate(query: Query, original: &Query, opts: &Opts) -> Result<Query> {
    let mut scope = CalcScope::of(&query, opts);
    validate_sort_input(original, &scope)?;
    scope.as_of = query.as_of.as_ref().map(|as_of| as_of.read_instant()).transpose()?;
    let mut query = query;
    add_calc_context_to_sorts(&mut query, &scope.clone().expand())?;
    query.filter = query.filter.map(|f| add_calc_context_to_filter(&f, &scope)).transpose()?;
    let query = hydrate_sorts(query, &scope)?;
    Ok(authorize_related(query, original, vec![], opts)?.0)
}

fn expand_filter(query: &Query, scope: &CalcScope) -> Result<Option<Expr>> {
    let filter = query.filter.as_ref().map(|f| add_calc_context_to_filter(f, scope)).transpose()?;
    Ok(filter.and_then(|f| f.expression))
}

/// Every aggregate that a query uses, starting at its resource.
pub(super) fn used_aggregates(
    query: &Query,
    calculations: &DataLayerCalculations,
    filter: Option<&Expr>,
    scope: &CalcScope,
) -> Vec<Aggregate> {
    let mut found = vec![];
    let mut collect = |expr: &Expr| {
        for reference in used_aggregate_refs(expr) {
            if let RefField::Aggregate(aggregate) = reference.field {
                let mut aggregate = Arc::unwrap_or_clone(aggregate);
                let mut path = reference.relationship_path;
                path.append(&mut aggregate.relationship_path);
                aggregate.resource = query.resource;
                aggregate.relationship_path = path;
                found.push(aggregate);
            }
        }
    };
    calculations.iter().for_each(|(_, expr)| collect(expr));
    if let Some(filter) = filter {
        collect(filter);
    }
    for item in &query.sort {
        if let RefField::Calculation(calculation) = &item.field
            && calculation.module.has_expression()
            && let Ok(expr) =
                scope.hydrate(&calculation.module.expression(&calculation.context), query.resource)
        {
            collect(&expr);
        }
    }
    found.extend(query.sort.iter().filter_map(|item| match &item.field {
        RefField::Aggregate(aggregate) => Some((**aggregate).clone()),
        _ => None,
    }));
    found.extend(query.aggregates.values().cloned());
    found
}

pub(super) fn authorize_calculations(
    calculations: &mut DataLayerCalculations,
    resource: Resource,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<()> {
    for (_, expr) in calculations {
        *expr = authorize_aggregates_in(expr, resource, filters, scope)?;
    }
    Ok(())
}
fn authorize_sorts(
    query: &mut Query,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<()> {
    query.sort = authorize_sort(&query.sort, query.resource, filters, scope)?;
    if let Some(distinct) = &query.distinct {
        query.distinct = Some(authorize_sort(distinct, query.resource, filters, scope)?);
    }
    query.distinct_sort = authorize_sort(&query.distinct_sort, query.resource, filters, scope)?;
    Ok(())
}
fn authorize_sort(
    sort: &Sort,
    resource: Resource,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<Sort> {
    sort.iter()
        .map(|item| {
            let field = match &item.field {
                RefField::Aggregate(aggregate) => {
                    let mut aggregate = (**aggregate).clone();
                    authorize_aggregate_on(&mut aggregate, resource, filters, scope)?;
                    RefField::Aggregate(Arc::new(aggregate))
                }
                RefField::Calculation(calculation) => match expression_of(calculation) {
                    Some(expr) => {
                        let expr = authorize_aggregates_in(&expr, resource, filters, scope)?;
                        RefField::Calculation(Arc::new(with_expression(
                            (**calculation).clone(),
                            expr,
                        )))
                    }
                    None => item.field.clone(),
                },
                field => field.clone(),
            };
            Ok(SortItem { field, order: item.order })
        })
        .collect()
}
/// Each combination reads the resource of the query with its own filter, sort and calculations.
fn authorize_combinations(
    query: &mut Query,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<()> {
    let resource = query.resource;
    for combination in &mut query.combination_of {
        if let Some(filter) = &combination.filter {
            combination.filter = Some(authorize_aggregates_in(filter, resource, filters, scope)?);
        }
        if combination.sort.is_some() {
            let sort = super::hydrate::combination_sort(resource, combination)?;
            combination.sort =
                Some(SortInput::from(&authorize_sort(&sort, resource, filters, scope)?));
        }
        for calculation in combination.calculations.values_mut() {
            if let Some(expr) = expression_of(calculation) {
                let expr = authorize_aggregates_in(&expr, resource, filters, scope)?;
                *calculation = with_expression(calculation.clone(), expr);
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------------ Aggregates

/// Authorizes every aggregate that an expression on `resource` uses, unless the aggregate has
/// `authorize? false`.
pub(super) fn authorize_aggregates_in(
    expression: &Expr,
    resource: Resource,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<Expr> {
    update_aggregates(
        expression,
        resource,
        &scope.parent_stack,
        &mut |aggregate, reference, stack| {
            if !aggregate.authorize {
                return Ok(aggregate.clone());
            }
            let scope = CalcScope { parent_stack: stack.to_vec(), ..scope.clone() };
            let owner = reference.resource.unwrap_or(aggregate.resource);
            authorize_aggregate(aggregate.clone(), owner, filters, &scope)
        },
    )
}

/// Authorizes an aggregate on `resource` that is loaded or sorted on.
pub(super) fn authorize_aggregate_on(
    aggregate: &mut Aggregate,
    resource: Resource,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<()> {
    if scope.authorize && aggregate.authorize {
        *aggregate = authorize_aggregate(aggregate.clone(), resource, filters, scope)?;
    }
    Ok(())
}

/// Whether an aggregate runs over the rows of the query it was requested on, as the ones of
/// [`crate::aggregate`] do.
fn is_over_source(aggregate: &Aggregate) -> bool {
    aggregate.related && aggregate.relationship_path.is_empty()
}

/// The filters for what an aggregate reads are built here, where they are used, so that aggregates
/// are authorized in the same way wherever they are reached from.
fn authorize_aggregate(
    aggregate: Aggregate,
    resource: Resource,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<Aggregate> {
    let mut aggregate = add_aggregate_context(aggregate, Some(resource), scope)?;
    let over_source = is_over_source(&aggregate);
    // Calculations are expanded before the data layer decides what it needs to join, so that their
    // expressions are authorized. What is inside of the aggregate is read in its own tenant.
    let outer = if over_source { scope.clone() } else { scope.with_parent(resource) }.expand();
    let query = aggregate.query.take().expect("the context adds a query");
    let mut inner = outer.clone();
    inner.tenant = query.tenant.clone().or_else(|| scope.tenant.clone());

    aggregate.query = Some(query);
    let items = if over_source { vec![] } else { vec![aggregate.clone()] };
    let query = aggregate.query.as_deref().expect("the query was just set");
    let filters =
        &relationship_filters(query, &items, &authorization_scope(scope), filters.clone())?;
    let policy = policy_filter(&aggregate, query, filters)?;
    let mut query = authorize_input_refs(&aggregate, query.clone(), scope.actor.as_ref())?;

    if let Some(mut filter) = filter_with_related(query.filter.take(), filters)? {
        if let Some(expr) = &filter.expression {
            let expr = add_calc_context_to_expr(expr, Some(query.resource), &inner)?;
            filter.expression =
                Some(authorize_aggregates_in(&expr, query.resource, filters, &inner)?);
        }
        query.filter = Some(filter);
    }
    let mut query = hydrate_sorts(query, &CalcScope { expand: false, ..inner.clone() })?;
    query.sort = authorize_sort(&query.sort, query.resource, filters, &inner)?;
    if let Some(policy) = policy {
        query = query.filter(policy);
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }

    aggregate.field = authorize_field(&aggregate, query.resource, filters, &inner)?;
    for (path, filter) in &mut aggregate.join_filters {
        let Some(related) = aggregate.resource.related(path) else { continue };
        let expr = add_calc_context_to_expr(filter, Some(related), &outer)?;
        *filter = authorize_aggregates_in(&expr, related, filters, &outer)?;
    }
    add_join_policies(&mut aggregate, filters)?;
    aggregate.query = Some(Box::new(query));
    Ok(aggregate)
}

/// The read policy of the rows that an aggregate reads, as a filter on them. For an aggregate over
/// the rows of its query, that is already part of the query.
fn policy_filter(
    aggregate: &Aggregate,
    query: &Query,
    filters: &RelationshipFilters,
) -> Result<Option<Filter>> {
    if is_over_source(aggregate) {
        return Ok(None);
    }
    let key = if aggregate.related {
        let relationship = aggregate
            .resource
            .relationship_at(&aggregate.relationship_path)
            .ok_or_else(|| missing_policy_filter(query.resource))?;
        relationship_filter_key(relationship, Some(query))?
    } else {
        unrelated_aggregate_filter_key(query)?
    };
    match filters.get(&key) {
        Some(filter) => Ok(Some(filter.clone())),
        None => Err(missing_policy_filter(query.resource)),
    }
}
/// Every relationship that an authorized aggregate reads through has a filter by the time it is
/// looked up. If one is ever missing, the aggregate is refused rather than run without it.
fn missing_policy_filter(resource: Resource) -> AshError {
    AshError::framework(format!(
        "No authorization filter was built for an aggregate over {resource:?}."
    ))
}
/// Adds the policies of the resources on the way to the aggregated one.
fn add_join_policies(aggregate: &mut Aggregate, filters: &RelationshipFilters) -> Result<()> {
    for length in 1..aggregate.relationship_path.len() {
        let path = &aggregate.relationship_path[..length];
        let Some(relationship) = aggregate.resource.relationship_at(path) else { continue };
        let filter = filters
            .get(&relationship_filter_key(relationship, None)?)
            .ok_or_else(|| missing_policy_filter(relationship.destination()))?;
        let Some(policy) = filter.expression.clone() else { continue };
        let combined = match aggregate.join_filters.get(path) {
            Some(current) => current.clone().and(policy),
            None => policy,
        };
        aggregate.join_filters.insert(path.to_vec(), combined);
    }
    Ok(())
}

/// The filter of an aggregate may come from user input. Then authorizers get to rewrite it, for
/// example to respect field policies.
fn authorize_input_refs(
    aggregate: &Aggregate,
    mut query: Query,
    actor: Option<&Value>,
) -> Result<Query> {
    let has_input =
        query.filter.as_ref().and_then(|f| f.expression.as_ref()).is_some_and(has_input);
    if !has_input {
        return Ok(query);
    }
    let mut checked = query.clone();
    if aggregate.related
        && let Some(relationship) = aggregate.resource.relationship_at(&aggregate.relationship_path)
    {
        checked.private.accessing_from = Some((relationship.source(), relationship.name));
    }
    let mut opts = check_opts();
    opts.no_check = Some(true);
    let actor = actor.cloned().unwrap_or(Value::Nil);
    match can_outcome(checked.into(), actor, opts)? {
        CanOutcome::Yes(Some(subject)) => {
            if let Some(authorized) = subject.into_query() {
                query.filter = authorized.filter;
            }
        }
        CanOutcome::Yes(None) => {}
        CanOutcome::No(_) | CanOutcome::Maybe => {
            query.filter = Some(Filter {
                resource: query.resource,
                expression: Some(Expr::Value(Value::Bool(false))),
            });
        }
    }
    Ok(query)
}
fn has_input(expression: &Expr) -> bool {
    expression.any(&mut |node| matches!(node, Expr::Ref(reference) if reference.input))
}

/// Authorizes what the field of an aggregate refers to, when that is a calculation or another
/// aggregate. `scope` is the one of the rows that are aggregated.
fn authorize_field(
    aggregate: &Aggregate,
    resource: Resource,
    filters: &RelationshipFilters,
    scope: &CalcScope,
) -> Result<Option<RefField>> {
    Ok(match &aggregate.field {
        Some(RefField::Calculation(calculation)) => {
            let calculation = add_calc_context((**calculation).clone(), scope);
            if !calculation.module.has_expression() {
                return Ok(Some(RefField::Calculation(Arc::new(calculation))));
            }
            let expr =
                scope.fill(&typed_expression(&calculation), &calculation.context.arguments)?;
            let expr = scope.hydrate(&expr, resource)?;
            let (calculation, expr) = authorize_calculation(
                calculation,
                expr,
                resource,
                &scope.parent_stack,
                scope.domain,
            )?;
            let expr = add_calc_context_to_expr(&expr, Some(resource), scope)?;
            // The data layer evaluates the expression, so it can not use values with unstable
            // storage. The expression can depend on the actor, so this is only checked here.
            if let Some(reference) = unstable_storage_refs(&expr).first() {
                let name = &calculation.name;
                return Err(AshError::new(ErrorKind::InvalidQuery)
                    .with("field", name.clone())
                    .message(format!(
                        "aggregates cannot use {name}, because it references {}, whose storage is \
                         unstable",
                        reference.name()
                    )));
            }
            let expr = with_related(resource, &expr, filters)?;
            let expr = authorize_aggregates_in(&expr, resource, filters, scope)?;
            Some(RefField::Calculation(Arc::new(with_expression(calculation, expr))))
        }
        Some(RefField::Aggregate(field)) => {
            let mut field = (**field).clone();
            authorize_aggregate_on(&mut field, resource, filters, scope)?;
            Some(RefField::Aggregate(Arc::new(field)))
        }
        other => other.clone(),
    })
}

/// Authorizes an aggregate that was requested from [`crate::aggregate`] like one that is loaded.
/// Its filter is on the rows of `query`, so it is checked with the action, arguments and context
/// of that query.
pub(crate) fn authorize_requested_aggregate(
    mut aggregate: Aggregate,
    query: &Query,
    opts: &Opts,
) -> Result<Aggregate> {
    if opts.authorize != Some(true) || !aggregate.authorize {
        return Ok(aggregate);
    }
    let own = aggregate.query.take().map_or_else(|| Query::new(query.resource), |q| *q);
    let mut checked = own.clone();
    checked.domain = query.domain;
    checked.action = own.action.clone().or_else(|| query.action.clone());
    checked.arguments = query.arguments.clone();
    checked.arguments.extend(own.arguments.clone());
    checked.context = query.context.clone().deep_merge(own.context.clone());
    let tenant = own.tenant.clone().or_else(|| query.tenant.clone());
    aggregate.query = Some(Box::new(checked.set_tenant(tenant)));

    let scope = CalcScope::of(query, opts);
    let name = aggregate.name.clone();
    let authorized = authorize_aggregate(
        aggregate.clone(),
        query.resource,
        &RelationshipFilters::default(),
        &scope,
    )
    .map_err(|error| error.at_path(&[name]))?;
    let mut result = own;
    if let Some(query) = authorized.query {
        result.filter = query.filter;
        result.sort = query.sort;
    }
    aggregate.query = Some(Box::new(result));
    aggregate.field = authorized.field;
    Ok(aggregate)
}

// ------------------------------------------------------------------------ Input about other data

/// Adds the read policies of related resources to the parts of a filter from user input that refer
/// to them.
pub(super) fn filter_with_related(
    filter: Option<Filter>,
    filters: &RelationshipFilters,
) -> Result<Option<Filter>> {
    let Some(filter) = filter else { return Ok(None) };
    let expression =
        filter.expression.map(|e| with_related(filter.resource, &e, filters)).transpose()?;
    Ok(Some(Filter { resource: filter.resource, expression }))
}
/// The body of an `exists` is relative to its destination, so it is authorized on its own.
fn with_related(
    resource: Resource,
    expression: &Expr,
    filters: &RelationshipFilters,
) -> Result<Expr> {
    if let Expr::Bool(BoolOp::Or, left, right) = expression {
        let left = with_stack(|| with_related(resource, left, filters))?;
        let right = with_stack(|| with_related(resource, right, filters))?;
        return Ok(optimized(BoolOp::Or, left, right));
    }
    let mut paths = vec![];
    collect_input_paths(expression, &mut paths);
    let mut result = authorize_exists(resource, expression, filters)?;
    for (index, path) in paths.iter().enumerate() {
        if !path.is_empty() && !paths[..index].contains(path) {
            result =
                optimized(BoolOp::And, result, relationship_condition(resource, path, filters)?);
        }
    }
    Ok(result)
}
fn authorize_exists(
    resource: Resource,
    expression: &Expr,
    filters: &RelationshipFilters,
) -> Result<Expr> {
    expression.try_map(&mut |node| {
        let Expr::Exists(exists) = node else { return Ok(None) };
        let Some(destination) = super::scope::exists_destination(exists, resource) else {
            return Ok(None);
        };
        let expr = with_stack(|| with_related(destination, &exists.expr, filters))?;
        let exists = Exists { expr, ..(**exists).clone() };
        if exists.related() {
            let at_resource = resource.related(&exists.at_path).unwrap_or(resource);
            let exists = if exists.input {
                authorize_exists_path(&exists, at_resource, filters)?
            } else {
                exists
            };
            return Ok(Some(Expr::Exists(Arc::new(exists))));
        }
        let action = destination.require_primary_action(ActionType::Read)?.name;
        let key = AuthorizationKey::UnrelatedExists { resource: destination, action };
        let policy = filters.get(&key).and_then(|f| f.expression.clone());
        Ok(Some(match policy {
            Some(policy) if policy.is_false() => policy,
            Some(policy) => {
                let expr = optimized(BoolOp::And, exists.expr.clone(), policy);
                Expr::Exists(Arc::new(Exists { expr, ..exists }))
            }
            None => Expr::Exists(Arc::new(exists)),
        }))
    })
}
/// The paths of everything from user input that is relative to the resource of the expression. In
/// the body of an `exists`, that is only what is in `parent(..)`.
fn collect_input_paths(expression: &Expr, paths: &mut Vec<Vec<Atom>>) {
    expression.walk(&mut |node| match node {
        Expr::Ref(reference) => {
            if reference.input {
                paths.push(reference.relationship_path.clone());
            }
            false
        }
        Expr::Exists(exists) => {
            if exists.related() && exists.input {
                paths.push(exists.at_path.clone());
            }
            let mut from_parents = vec![];
            exists.expr.walk(&mut |inner| match inner {
                Expr::Parent(parent) => {
                    collect_input_paths(parent, &mut from_parents);
                    false
                }
                Expr::Exists(_) => false,
                _ => true,
            });
            paths.extend(from_parents.into_iter().map(|p| [&exists.at_path[..], &p[..]].concat()));
            false
        }
        _ => true,
    });
}
