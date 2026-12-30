//! Relationships that refer to the source record with `parent(..)`.

use super::find_relationship;
use crate::actions::read::related_authorization::trusted_sort;
use crate::actions::read::scope::{CalcScope, add_calc_context_to_expr, is_internal, parent_stack};
use crate::expr::{EvalOpts, eval, function::Evaluated};
use crate::filter::{self, Filter};
use crate::resource::Relationship;
use crate::sort::{Sort, SortInput};
use crate::{AshError, Expr, Query, Record, Resource, Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Whether the filter or the sort of a relationship use `parent(..)`.
pub fn has_parent_expr(relationship: &Relationship) -> bool {
    sort_input_has_parent_expr(relationship.destination(), relationship.sort.as_ref())
        || relationship.filter.as_ref().is_some_and(filter::has_parent_expr)
}
/// [`has_parent_expr`] that also looks into the calculations that the filter uses.
pub(super) fn needs_parent(relationship: &Relationship, query: &Query) -> Result<bool> {
    if has_parent_expr(relationship) {
        return Ok(true);
    }
    let Some(filter) = &relationship.filter else { return Ok(false) };
    let mut stack = vec![relationship.source()];
    stack.extend(parent_stack(query));
    let scope = CalcScope {
        actor: query.private.actor.clone(),
        authorize: query.private.authorize == Some(true),
        tenant: query.tenant.clone(),
        tracer: query.private.tracer.clone(),
        domain: query.domain,
        expand: true,
        parent_stack: stack,
        source_context: query.context.clone(),
        internal: is_internal(query),
        ..Default::default()
    };
    let destination = relationship.destination();
    let filter = scope.hydrate(filter, destination)?;
    let filter = add_calc_context_to_expr(&filter, Some(destination), &scope)?;
    Ok(filter::has_parent_expr(&filter))
}
fn sort_input_has_parent_expr(resource: Resource, sort: Option<&SortInput>) -> bool {
    sort.is_some_and(|sort| {
        trusted_sort(resource, sort).is_ok_and(|sort| sort_has_parent_expr(&sort))
    })
}
pub(super) fn sort_has_parent_expr(sort: &Sort) -> bool {
    sort.iter().any(|item| item.expression().is_some_and(|expr| filter::has_parent_expr(&expr)))
}

/// Replaces `parent(..)` in a filter by values of the parent record. Fails when a field that it
/// needs is not loaded.
pub fn resolve_parent_in_filter(
    filter: &Filter,
    parent: &Record,
    source: Resource,
) -> Result<Filter> {
    let opts = EvalOpts {
        record: Some(parent.clone()),
        resource: Some(source),
        unknown_on_unknown_refs: true,
        ..Default::default()
    };
    let resolve = |expr: &Expr| {
        expr.try_map(&mut |node| {
            let Expr::Parent(inner) = node else { return Ok(None) };
            match eval(inner, &opts)? {
                Evaluated::Known(value) => Ok(Some(Expr::Value(value))),
                Evaluated::Unknown => Err(AshError::unknown(
                    "could not resolve a `parent/1` expression in a relationship filter; the \
                     referenced parent field(s) must be selected on the source query",
                )),
            }
        })
    };
    let expression = filter.expression.as_ref().map(resolve).transpose()?;
    Ok(Filter { resource: filter.resource, expression })
}

/// Restricts a query from [`related_query`](super::related_query) to what is related to any of the
/// records, with `parent(..)` resolved for each of them. Fails when that is not possible in a
/// single query.
pub fn filter_by_parents(
    mut query: Query,
    relationship: &Relationship,
    records: &[Record],
) -> Result<Query> {
    check_single_query(&query, relationship, records)?;
    let source = relationship.source();
    // Records with the same resolved filter share a condition.
    let mut groups: Vec<(Option<Expr>, Vec<&Record>)> = vec![];
    let mut positions: HashMap<String, usize> = HashMap::new();
    for record in records {
        let resolved = match &query.filter {
            Some(filter) => resolve_parent_in_filter(filter, record, source)?.expression,
            None => None,
        };
        if resolved.as_ref().is_some_and(filter::has_parent_expr) {
            return Err(AshError::unknown(
                "could not resolve a nested `parent/1` expression in a relationship filter",
            ));
        }
        let text = format!("{resolved:?}");
        match positions.get(&text).filter(|position| groups[**position].0 == resolved) {
            Some(position) => groups[*position].1.push(record),
            None => {
                positions.insert(text, groups.len());
                groups.push((resolved, vec![record]));
            }
        }
    }
    let conditions = groups.into_iter().map(|(resolved, group)| {
        let related = (!relationship.no_attributes).then(|| {
            let source = relationship.source_attribute();
            let values: Vec<Value> = group.iter().map(|record| record.value(source)).collect();
            Expr::field(relationship.destination_attribute()).is_in(Value::list(values))
        });
        match (related, resolved) {
            (Some(related), Some(resolved)) => related.and(resolved),
            (Some(expr), None) | (None, Some(expr)) => expr,
            (None, None) => Expr::Value(Value::Bool(true)),
        }
    });
    let condition = conditions.reduce(Expr::or).unwrap_or(Expr::Value(Value::Bool(false)));
    query.filter = None;
    // With the parents resolved, no lateral join is needed any more.
    query.private.read.lateral_join = None;
    let query = query.filter(condition);
    query.to_error().map_or(Ok(query), Err)
}
/// Only a lateral join applies a through path. A limit, offset and distinct apply to each source
/// record, so they need one too when there are several.
fn check_single_query(
    query: &Query,
    relationship: &Relationship,
    records: &[Record],
) -> Result<()> {
    let reason = if relationship.through_path.is_some() {
        "the relationship has a through path"
    } else if relationship.manual.is_some() {
        "the relationship is manual"
    } else if sort_has_parent_expr(&query.sort) {
        "the relationship sort references `parent/1`"
    } else if records.len() > 1
        && (query.limit.is_some() || query.offset != 0 || query.distinct.is_some())
    {
        "the relationship has a limit, offset or distinct, and there is more than one source record"
    } else {
        return Ok(());
    };
    Err(AshError::unknown(format!(
        "could not resolve the `parent/1` expressions of a relationship without a parent binding: \
         {reason}"
    )))
}

/// Finds the join relationship of a many to many relationship.
pub(super) fn join_relationship(relationship: &Relationship) -> Result<Arc<Relationship>> {
    find_relationship(relationship.source(), super::through::join_name(relationship)?)
}
