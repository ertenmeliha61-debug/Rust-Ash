//! Authorization of the related data that a filter uses (`Ash.Filter.relationship_filters/7`).

use super::{Filter, Step, expand_through_path, relationship_paths_with_refs, visit};
use crate::can::CanOutcome;
use crate::error::{AshError, ErrorKind};
use crate::expr::{Exists, RefField};
use crate::process::with_stack;
use crate::query::{Aggregate, Query};
use crate::resource::{ActionType, Relationship};
use crate::{Atom, Domain, Expr, Map, Opts, Resource, Result, Subject, Value};
use indexmap::IndexMap;
use std::sync::Arc;

/// What an authorization filter applies to: the related or unrelated resource that is read, and the
/// action it is read with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuthorizationKey {
    Relationship { source: Resource, name: Atom, action: Atom },
    UnrelatedAggregate { resource: Resource, action: Atom },
    UnrelatedExists { resource: Resource, action: Atom },
}
/// The filters that authorize reads of related data. `false` when the read is forbidden.
pub type RelationshipFilters = IndexMap<AuthorizationKey, Filter>;

/// Who related data is read for.
#[derive(Clone, Debug, Default)]
pub struct AuthorizationScope {
    pub domain: Option<Domain>,
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
}
/// Something that [`relationship_authorization_filters`] authorizes.
#[derive(Clone, Debug)]
pub enum AuthorizationItem {
    Relationship(Arc<Relationship>),
    UnrelatedExists(Exists),
}

fn read_action(relationship: &Relationship, aggregate_query: Option<&Query>) -> Result<Atom> {
    match aggregate_query.and_then(|query| query.action.as_ref()) {
        Some(action) => Ok(action.name),
        None => default_read_action(relationship),
    }
}
fn default_read_action(relationship: &Relationship) -> Result<Atom> {
    match relationship.read_action {
        Some(action) => Ok(action),
        None => Ok(relationship.destination().require_primary_action(ActionType::Read)?.name),
    }
}
/// The key of the authorization filter of a relationship. An aggregate reads the last relationship
/// of its path with the action of its query, so give that query for it. Other relationships are
/// read with their `read_action`, or the primary read action.
pub fn relationship_filter_key(
    relationship: &Relationship,
    aggregate_query: Option<&Query>,
) -> Result<AuthorizationKey> {
    Ok(AuthorizationKey::Relationship {
        source: relationship.source(),
        name: relationship.name,
        action: read_action(relationship, aggregate_query)?,
    })
}
/// The key of the authorization filter of an unrelated aggregate.
pub fn unrelated_aggregate_filter_key(aggregate_query: &Query) -> Result<AuthorizationKey> {
    let resource = aggregate_query.resource;
    let action = match &aggregate_query.action {
        Some(action) => action.name,
        None => resource.require_primary_action(ActionType::Read)?.name,
    };
    Ok(AuthorizationKey::UnrelatedAggregate { resource, action })
}

/// The filters that authorize the related data that the filter of `query`, and `aggregates`, refer
/// to with refs that come from user input. They are added to `filters`.
pub fn relationship_filters(
    query: &Query,
    aggregates: &[Aggregate],
    scope: &AuthorizationScope,
    filters: RelationshipFilters,
) -> Result<RelationshipFilters> {
    let shared = query.context.get_atom("shared").cloned();
    let mut collector = Collector { scope, shared, filters };
    collector.add_query(query, aggregates)?;
    Ok(collector.filters)
}
/// Adds the filters that authorize the given relationships and unrelated `exists`.
pub fn relationship_authorization_filters(
    items: &[AuthorizationItem],
    shared_context: Option<&Value>,
    scope: &AuthorizationScope,
    filters: RelationshipFilters,
) -> Result<RelationshipFilters> {
    let mut collector = Collector { scope, shared: shared_context.cloned(), filters };
    for item in items {
        match item {
            AuthorizationItem::Relationship(relationship) => {
                collector.add_relationship(relationship, None)?
            }
            AuthorizationItem::UnrelatedExists(exists) => {
                if let Some(resource) = &exists.resource {
                    collector.add_unrelated_exists(resource.get())?;
                }
            }
        }
    }
    Ok(collector.filters)
}

struct Collector<'a> {
    scope: &'a AuthorizationScope,
    /// The `shared` context of the query that uses the related data.
    shared: Option<Value>,
    filters: RelationshipFilters,
}
impl Collector<'_> {
    fn shared_context(&self) -> Map {
        match &self.shared {
            Some(shared) => Map::new().with("shared", shared.clone()),
            None => Map::new(),
        }
    }

    fn add_query(&mut self, query: &Query, aggregates: &[Aggregate]) -> Result<()> {
        let expression = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
        if let Some(expression) = expression {
            self.add_input(query.resource, expression)?;
        }
        for aggregate in aggregates.iter().filter(|aggregate| aggregate.authorize) {
            self.add_aggregate(aggregate)?;
        }
        if let Some(expression) = expression {
            self.add_unrelated_exists_in(expression)?;
        }
        Ok(())
    }
    /// Authorizes the relationships and aggregates that input uses in an expression.
    fn add_input(&mut self, resource: Resource, expression: &Expr) -> Result<()> {
        let mut aggregates: Vec<Arc<Aggregate>> = vec![];
        let mut paths = input_exists_paths(expression);
        for (path, refs) in relationship_paths_with_refs(expression, true, true) {
            let mut refs = refs.into_iter().filter(|r| r.input).peekable();
            if path.is_empty() || refs.peek().is_none() {
                continue;
            }
            for reference in refs {
                if let RefField::Aggregate(aggregate) = reference.field
                    && !aggregates.contains(&aggregate)
                {
                    aggregates.push(aggregate);
                }
            }
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        for path in paths {
            self.add_path(resource, &path)?;
        }
        for aggregate in aggregates.iter().filter(|aggregate| aggregate.authorize) {
            self.add_aggregate(aggregate)?;
        }
        Ok(())
    }

    /// Authorizes every relationship along a path.
    fn add_path(&mut self, resource: Resource, path: &[Atom]) -> Result<()> {
        let mut current = resource;
        for name in expand_through_path(Some(resource), path) {
            let relationship = current.relationship(name).ok_or_else(|| {
                AshError::new(ErrorKind::NoSuchQueryRelationship)
                    .resource(current)
                    .with("relationship", name)
            })?;
            self.add_relationship(relationship, None)?;
            current = relationship.destination();
        }
        Ok(())
    }
    fn add_relationship(
        &mut self,
        relationship: &Relationship,
        aggregate_query: Option<&Query>,
    ) -> Result<()> {
        let key = relationship_filter_key(relationship, aggregate_query)?;
        if self.filters.contains_key(&key) {
            return Ok(());
        }
        let mut query = self.relationship_query(relationship, aggregate_query)?;
        query.private.accessing_from = Some((relationship.source(), relationship.name));
        let filter = self.authorize(query.select(&[]))?;
        self.filters.insert(key, filter);
        Ok(())
    }
    fn relationship_query(
        &self,
        relationship: &Relationship,
        aggregate_query: Option<&Query>,
    ) -> Result<Query> {
        let action = read_action(relationship, aggregate_query)?;
        // The arguments of the aggregate and the ones of the relationship are each for their own
        // action, so they only apply when that is the action that is read.
        let mut arguments = Map::new();
        if let Some(query) = aggregate_query
            && query.action.as_ref().is_some_and(|a| a.name == action)
        {
            arguments = query.arguments.iter().map(|(name, value)| (*name, value)).collect();
        }
        if default_read_action(relationship).is_ok_and(|default| default == action) {
            arguments = arguments.merge(relationship.read_action_arguments.clone());
        }
        let query = Query::new(relationship.destination())
            .set_context(relationship.context.clone())
            .set_context(self.shared_context())
            .sort_first(relationship.sort.clone().unwrap_or_default());
        let domain = match relationship.domain {
            Some(domain) => Some(domain.get()),
            None => self.scope.domain,
        };
        self.read_query(query, action, arguments, domain)
    }
    fn read_query(
        &self,
        query: Query,
        action: Atom,
        arguments: Map,
        domain: Option<Domain>,
    ) -> Result<Query> {
        let opts = Opts {
            actor: self.scope.actor.clone(),
            tenant: self.scope.tenant.clone(),
            authorize: Some(true),
            domain,
            context: Some(self.shared_context()),
            ..Default::default()
        };
        let query = query.for_read(action, arguments, opts);
        match query.to_error() {
            None => Ok(query),
            Some(error) => Err(error),
        }
    }
    /// The filter that authorizers put on a read, regardless of what the read itself filters by.
    fn authorize(&self, mut query: Query) -> Result<Filter> {
        query.filter = None;
        let resource = query.resource;
        let opts = Opts {
            run_queries: Some(false),
            pre_flight: Some(false),
            alter_source: Some(true),
            no_check: Some(true),
            return_forbidden_error: Some(true),
            maybe_is: Some(false.into()),
            tenant: self.scope.tenant.clone(),
            ..Default::default()
        };
        let actor = self.scope.actor.clone().unwrap_or(Value::Nil);
        let constant = |allowed: bool| Filter { resource, expression: Some(Expr::from(allowed)) };
        Ok(match crate::can::can_outcome(query.into(), actor, opts)? {
            CanOutcome::Yes(None) => constant(true),
            CanOutcome::Yes(Some(subject)) => match *subject {
                Subject::Query(query) => query.filter.unwrap_or_else(|| constant(true)),
                _ => constant(true),
            },
            CanOutcome::No(_) | CanOutcome::Maybe => constant(false),
        })
    }

    fn add_aggregate(&mut self, aggregate: &Aggregate) -> Result<()> {
        let query = match &aggregate.query {
            Some(query) => Query::clone(query),
            None => {
                let related = aggregate.resource.related(&aggregate.relationship_path);
                Query::new(related.unwrap_or(aggregate.resource))
            }
        };
        let query = query.set_context(self.shared_context());
        if aggregate.related {
            let Some((_, path)) = aggregate.relationship_path.split_last() else { return Ok(()) };
            // The path starts at the resource of the aggregate, which is another one than the
            // resource of the query for an aggregate that is used by an aggregate.
            for end in 1..=path.len() {
                let relationship = relationship_at(aggregate.resource, &path[..end])?;
                self.add_relationship(relationship, None)?;
            }
            self.add_query(&query, &[])?;
            let last = relationship_at(aggregate.resource, &aggregate.relationship_path)?;
            self.add_relationship(last, Some(&query))
        } else {
            let key = unrelated_aggregate_filter_key(&query)?;
            if !self.filters.contains_key(&key) {
                let filter = self.authorize(query.clone())?;
                self.filters.insert(key, filter);
            }
            self.add_query(&query, &[])
        }
    }

    /// Authorizes every `exists` on an unrelated resource, and what input uses inside of it.
    fn add_unrelated_exists_in(&mut self, expr: &Expr) -> Result<()> {
        let mut found: Vec<Arc<Exists>> = vec![];
        expr.walk(&mut |e| {
            if let Expr::Exists(exists) = e
                && !exists.related()
            {
                found.push(exists.clone());
            }
            true
        });
        for exists in found {
            if let Some(resource) = &exists.resource {
                self.add_unrelated_exists(resource.get())?;
                self.add_input(resource.get(), &exists.expr)?;
            }
        }
        Ok(())
    }
    fn add_unrelated_exists(&mut self, resource: Resource) -> Result<()> {
        let action = resource.require_primary_action(ActionType::Read)?.name;
        let key = AuthorizationKey::UnrelatedExists { resource, action };
        if !self.filters.contains_key(&key) {
            let query = self.read_query(Query::new(resource), action, Map::new(), None)?;
            let filter = self.authorize(query)?;
            self.filters.insert(key, filter);
        }
        Ok(())
    }
}

fn relationship_at(resource: Resource, path: &[Atom]) -> Result<&'static Arc<Relationship>> {
    resource.relationship_at(path).ok_or_else(|| {
        AshError::framework(format!(
            "Attempted to read relationship path that does not exist.\n\nResource: {resource:?}\nPath: {path:?}\n"
        ))
    })
}
/// The paths of `exists` that came from input are authorized even when the `exists` has no refs
/// inside of it, as in `exists(comments, true)`.
fn input_exists_paths(expr: &Expr) -> Vec<Vec<Atom>> {
    let mut paths = vec![];
    visit(expr, &mut |e| {
        if let Expr::Exists(exists) = e
            && exists.related()
        {
            let path = [&exists.at_path[..], &exists.path[..]].concat();
            let nested = with_stack(|| input_exists_paths(&exists.expr));
            paths.extend(exists.input.then(|| path.clone()));
            paths.extend(nested.into_iter().map(|nested| [&path[..], &nested].concat()));
        }
        Step::Continue
    });
    paths
}
