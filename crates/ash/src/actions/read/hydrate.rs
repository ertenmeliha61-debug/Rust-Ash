//! Resolving everything in a query that a data layer needs to be resolved: the expressions of
//! calculations, the fields of sorts, and the parts of combinations.

use super::related_authorization::authorize_calculation;
use super::scope::{
    CalcScope, ExpansionCache, add_calc_context, add_calc_context_cached,
    add_calc_context_to_filter, add_calc_context_to_sort, query_aggregate, with_expression,
};
use crate::data_layer::{self, Feature};
use crate::expr::RefField;
use crate::filter::Filter;
use crate::filter::unstable::unstable_storage_refs;
use crate::query::{Combination, QueryCalculation};
use crate::resource::info::Field;
use crate::sort::{Sort, SortInput, SortItem};
use crate::{AshError, ErrorKind, Expr, Map, Query, Resource, Result};
use std::sync::Arc;

/// The authorized expressions of calculations that run in the data layer, with everything in them
/// resolved.
pub(super) fn hydrate_calculations(
    query: &Query,
    calculations: &[QueryCalculation],
    scope: &CalcScope,
) -> Result<Vec<(QueryCalculation, Expr)>> {
    let resource = query.resource;
    if calculations.is_empty() {
        return Ok(vec![]);
    }
    if !data_layer::can(resource, Feature::ExpressionCalculation) {
        return Err(AshError::unknown(format!(
            "Expression calculations are not supported by {}",
            resource.data_layer().name()
        )));
    }
    let mut cache = ExpansionCache::default();
    let as_of = query.as_of.as_ref().map(|as_of| as_of.read_instant()).transpose()?;
    calculations
        .iter()
        .map(|calculation| {
            let context = &calculation.context;
            let filling = CalcScope {
                actor: context.actor.clone(),
                tenant: query.to_tenant.clone(),
                source_context: context.source_context.clone(),
                ..Default::default()
            };
            let expr = calculation.module.expression(context);
            let expr = scope.hydrate(&filling.fill(&expr, &context.arguments)?, resource)?;
            let (calculation, expr) = authorize_calculation(
                calculation.clone(),
                expr,
                resource,
                &scope.parent_stack,
                scope.domain,
            )?;
            let context = &calculation.context;
            let scope = CalcScope {
                actor: context.actor.clone(),
                authorize: context.authorize == Some(true),
                tenant: context.tenant.clone(),
                tracer: context.tracer.clone(),
                expand: true,
                as_of,
                ..scope.clone()
            };
            let expr = add_calc_context_cached(&expr, Some(resource), &scope, &mut cache)?;
            Ok((calculation, expr))
        })
        .collect()
}

/// Resolves the fields of the sort and the distinct of a query.
pub(super) fn hydrate_sorts(mut query: Query, scope: &CalcScope) -> Result<Query> {
    query.sort = hydrate_sort(&query, &query.sort, scope)?;
    if let Some(distinct) = &query.distinct {
        query.distinct = Some(hydrate_sort(&query, distinct, scope)?);
    }
    query.distinct_sort = hydrate_sort(&query, &query.distinct_sort, scope)?;
    Ok(query)
}
fn hydrate_sort(query: &Query, sort: &Sort, scope: &CalcScope) -> Result<Sort> {
    sort.iter()
        .map(|item| {
            let field = match &item.field {
                RefField::Name(name) => match query.resource.field(*name) {
                    Some(Field::Calculation(definition)) => {
                        let calculation = QueryCalculation::from_resource_calculation(
                            query.resource,
                            &definition,
                            &Map::new(),
                            Some(&query.context),
                            false,
                        )?;
                        hydrate_sort_calculation(query, calculation, scope)?
                    }
                    Some(Field::Aggregate(definition)) => {
                        let mut scope = scope.clone();
                        scope.actor = query.private.actor.clone();
                        scope.tenant = query.tenant.clone();
                        scope.authorize = query.private.authorize == Some(true);
                        RefField::Aggregate(Arc::new(query_aggregate(
                            query.resource,
                            &definition,
                            &scope,
                        )?))
                    }
                    _ => item.field.clone(),
                },
                RefField::Calculation(calculation) => {
                    hydrate_sort_calculation(query, (**calculation).clone(), scope)?
                }
                field => field.clone(),
            };
            Ok(SortItem { field, order: item.order })
        })
        .collect()
}
fn hydrate_sort_calculation(
    query: &Query,
    calculation: QueryCalculation,
    scope: &CalcScope,
) -> Result<RefField> {
    let hydrated = hydrate_calculations(query, &[calculation], scope)?.pop();
    let (calculation, expr) = hydrated.expect("there is one result per calculation");
    // The data layer can not sort on values whose storage is unstable.
    if let Some(reference) = unstable_storage_refs(&expr).first() {
        return Err(AshError::new(ErrorKind::UnsortableField)
            .field(calculation.calc_name.unwrap_or_else(|| reference.name()))
            .with("resource", query.resource)
            .with("reason", crate::atom!("unstable_storage")));
    }
    let calculation = add_calc_context(with_expression(calculation, expr), scope);
    Ok(RefField::Calculation(Arc::new(calculation)))
}

/// Refuses sorts given as input that refer to a field or relationship that can not be sorted on,
/// even through a calculation. This runs before authorization, so the conditions that policies add
/// do not count.
pub(super) fn validate_sort_input(query: &Query, scope: &CalcScope) -> Result<()> {
    for index in &query.sort_input_indices {
        let Some(item) = query.sort.get(*index) else { continue };
        let mut calculation = match &item.field {
            RefField::Calculation(calculation) => (**calculation).clone(),
            RefField::Name(name) => match query.resource.field(*name) {
                Some(Field::Calculation(definition)) => {
                    QueryCalculation::from_resource_calculation(
                        query.resource,
                        &definition,
                        &Map::new(),
                        Some(&query.context),
                        false,
                    )?
                }
                _ => continue,
            },
            _ => continue,
        };
        calculation.authorize = false;
        let scope = CalcScope { authorize: false, internal: true, ..scope.clone() };
        let calculation = add_calc_context(calculation, &scope);
        let name = calculation.calc_name;
        for (_, expr) in hydrate_calculations(query, &[calculation], &scope)? {
            crate::sort::validate_expression_refs(query.resource, &expr, name)?;
        }
    }
    Ok(())
}

/// Resolves the filters, sorts and calculations of the parts of a combination query, so that they
/// can be authorized.
pub(super) fn hydrate_combinations(mut query: Query, scope: &CalcScope) -> Result<Query> {
    let scope = &scope.clone().expand();
    let combinations = std::mem::take(&mut query.combination_of);
    let hydrated = combinations
        .iter()
        .map(|combination| {
            let sort = combination_sort(query.resource, combination)?;
            let sort = add_calc_context_to_sort(&sort, query.resource, scope)?;
            let sort = hydrate_sort(&query, &sort, scope)?;
            let filter = combination_filter(query.resource, combination)?
                .map(|filter| add_calc_context_to_filter(&filter, scope))
                .transpose()?;
            let mut combination = combination.clone();
            for calculation in combination.calculations.values_mut() {
                let hydrated =
                    hydrate_calculations(&query, std::slice::from_ref(calculation), scope)?.pop();
                let (hydrated, expr) = hydrated.expect("there is one result per calculation");
                *calculation = add_calc_context(with_expression(hydrated, expr), scope);
            }
            combination.sort = Some(SortInput::from(&sort));
            combination.filter = filter.and_then(|f| f.expression);
            Ok(combination)
        })
        .collect::<Result<Vec<_>>>();
    query.combination_of = hydrated?;
    Ok(query)
}
pub(super) fn combination_filter(
    resource: Resource,
    combination: &Combination,
) -> Result<Option<Filter>> {
    match &combination.filter {
        Some(filter) => {
            let query = Query::new(resource).filter(filter.clone());
            query.to_error().map_or(Ok(query.filter), Err)
        }
        None => Ok(None),
    }
}
pub(super) fn combination_sort(resource: Resource, combination: &Combination) -> Result<Sort> {
    match &combination.sort {
        Some(sort) => {
            let query = Query::new(resource).sort(sort.clone());
            query.to_error().map_or(Ok(query.sort), Err)
        }
        None => Ok(vec![]),
    }
}
