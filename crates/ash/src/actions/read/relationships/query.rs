//! Building the queries for related records.

use super::lateral::add_lateral_join;
use super::through::last_relationship;
use super::{find_relationship, relationship_limit};
use crate::actions::read::pipeline::for_read;
use crate::actions::read::related_authorization::{trusted_filter, trusted_sort};
use crate::actions::read::scope::{CalcScope, is_internal, parent_stack};
use crate::domain::info::related_domain;
use crate::filter::has_parent_expr;
use crate::query::FilterOptions;
use crate::resource::{Action, ActionType, Relationship, Resource};
use crate::sort::SortInput;
use crate::{AshError, Atom, Domain, Expr, Map, Opts, Query, Record, Result, Value, atom};
use std::sync::Arc;

/// The query that reads the records related to `records` through a relationship of the resource of
/// `query`. `related_query` is what was asked for on the destination. Problems are errors of the
/// query. `records` are `None` when they are not known.
pub fn related_query(
    relationship: Atom,
    records: Option<&[Record]>,
    related_query: Option<Query>,
    query: &Query,
) -> Result<(Arc<Relationship>, Query)> {
    let relationship = find_relationship(query.resource, relationship)?;
    let related = build(&relationship, records, related_query, query)?;
    if related.private.read.lateral_join.is_none() && related.distinct.is_some() {
        return Err(AshError::framework("Cannot yet use `distinct` when loading related records"));
    }
    Ok((relationship, related))
}

fn build(
    relationship: &Arc<Relationship>,
    records: Option<&[Record]>,
    related: Option<Query>,
    query: &Query,
) -> Result<Query> {
    let destination = relationship.destination();
    let last = last_relationship(relationship)?;
    let reading =
        last.as_ref().filter(|_| relationship.read_action.is_none()).unwrap_or(relationship);
    let sorting = last
        .as_ref()
        .filter(|_| relationship.sort.is_none() && relationship.default_sort.is_none())
        .unwrap_or(relationship);

    let related = related.unwrap_or_else(|| Query::new(destination));
    let (action, arguments) = read_action(&related, reading, destination)?;
    let domain = domain_for(&related, relationship, query);
    let mut stack = vec![query.resource];
    stack.extend(parent_stack(query));

    let tenant = query.tenant.clone().or_else(|| related.tenant.clone());
    let mut related = related.set_tenant(tenant).set_context(shared_context(query));
    // Set before the preparations of the destination run, so that they can see it.
    related.private.accessing_from = Some((relationship.source(), relationship.name));
    related.private.internal |= is_internal(query);
    let mut related =
        for_read(related, &action, arguments, &options_of(query, domain, None), false);

    if let Some(mut limit) = relationship_limit(relationship) {
        if !relationship.is_many() {
            limit += page_offset(&related);
        }
        related.limit = Some(related.limit.map_or(limit, |given| given.min(limit)));
    }
    if let Some(offset) = relationship.offset {
        related = related.offset(offset);
    }
    let mut related = apply_sort(related, sorting)?;
    if let Some(filter) = &relationship.filter {
        related = add_filter(related, trusted_filter(destination, filter, &stack), stack.clone());
    }
    // `parent(..)` in this filter refers to the record that the destination is reached from, and not
    // to the source record, so then it gets a step of its own in the lateral join.
    if let Some(last) = &last
        && let Some(filter) = last.filter.as_ref().filter(|filter| !has_parent_expr(filter))
    {
        let source = vec![last.source()];
        related = add_filter(related, trusted_filter(last.destination(), filter, &source), source);
    }
    let related = related.set_context(relationship.context.clone());
    let related = resolve_filter(related, query, relationship.source())?;
    if related.to_error().is_some() {
        return Ok(related);
    }
    add_lateral_join(related, query, relationship, records)
}

/// How many records the page of a query skips.
fn page_offset(query: &Query) -> usize {
    let page = query.page.as_ref().filter(|page| !page.disabled);
    page.and_then(|page| page.offset).unwrap_or(0)
}

/// The action that reads the destination, and its arguments. The ones of the relationship only
/// apply to the action that the relationship uses.
pub(super) fn read_action(
    related: &Query,
    relationship: &Relationship,
    destination: Resource,
) -> Result<(Arc<Action>, Map)> {
    let own = action_name(relationship)?;
    let given = Map::from(&related.arguments);
    let action = match &related.action {
        Some(action) => action.clone(),
        None => destination
            .action(own)
            .ok_or_else(|| {
                AshError::new(crate::ErrorKind::NoSuchAction)
                    .resource(destination)
                    .with("action", own)
                    .with("type", atom!("read"))
            })?
            .clone(),
    };
    let arguments = if action.name == own {
        relationship.read_action_arguments.clone().merge(given)
    } else {
        given
    };
    Ok((action, arguments))
}
pub(super) fn action_name(relationship: &Relationship) -> Result<Atom> {
    match relationship.read_action {
        Some(action) => Ok(action),
        None => Ok(relationship.destination().require_primary_action(ActionType::Read)?.name),
    }
}
pub(super) fn domain_for(
    related: &Query,
    relationship: &Relationship,
    query: &Query,
) -> Option<Domain> {
    let default = related.domain.or(query.domain);
    related_domain(relationship.source(), None, &[relationship.name], default)
}
/// What nested reads share.
pub(super) fn shared_context(query: &Query) -> Map {
    match query.context.get_atom(atom!("shared")) {
        Some(shared) => Map::new().with(atom!("shared"), shared.clone()),
        None => Map::new(),
    }
}
/// The options for a read that is part of the read of `query`.
pub(super) fn options_of(query: &Query, domain: Option<Domain>, tenant: Option<Value>) -> Opts {
    let mut opts = Opts::new();
    opts.domain = domain;
    opts.actor = query.private.actor.clone();
    opts.authorize = query.private.authorize;
    opts.tracer = query.private.tracer.clone();
    opts.tenant = tenant;
    opts
}
pub(super) fn add_filter(query: Query, filter: Expr, parent_stack: Vec<Resource>) -> Query {
    query.filter_with(filter, FilterOptions { parent_stack, ..Default::default() })
}
/// Sorts the way the relationship does, after what was asked for.
pub(super) fn apply_sort(mut query: Query, relationship: &Relationship) -> Result<Query> {
    let destination = relationship.destination();
    if let Some(sort) = &relationship.sort {
        query = query.sort(SortInput::from(&trusted_sort(destination, sort)?));
    }
    if let Some(sort) = &relationship.default_sort {
        query = query.default_sort(SortInput::from(&trusted_sort(destination, sort)?));
    }
    Ok(query)
}
/// Fills in the templates in the filter of a related query, and resolves names in it. Arguments
/// are the ones of the source query.
pub(super) fn resolve_filter(mut query: Query, source: &Query, parent: Resource) -> Result<Query> {
    let Some(filter) = &mut query.filter else { return Ok(query) };
    let Some(expression) = &filter.expression else { return Ok(query) };
    let scope = CalcScope {
        actor: source.private.actor.clone(),
        tenant: query.to_tenant.clone(),
        source_context: query.context.clone(),
        parent_stack: vec![parent],
        ..Default::default()
    };
    let arguments = Map::from(&source.arguments);
    let expression = scope.fill(expression, &arguments)?;
    filter.expression = Some(scope.hydrate(&expression, filter.resource)?);
    Ok(query)
}
