//! Passing the actor, tenant and more to the calculations and aggregates in a query, and replacing
//! calculations by their expressions.

use super::calculations::dependencies::is_dependency;
use super::related_authorization::authorize_calculation;
use crate::domain::info::related_domain;
use crate::expr::{Exists, Ref, RefField, TemplateOpts, fill_template};
use crate::filter::{Filter, HydrateContext, hydrate_refs};
use crate::process::with_stack;
use crate::query::{Aggregate, AggregateOpts, Combination, FilterOptions, QueryCalculation};
use crate::resource::calculation::builtins::Expression;
use crate::resource::calculation::type_expr;
use crate::resource::info::Field;
use crate::resource::{ActionType, AggregateDef, AggregateTarget};
use crate::sort::{Sort, SortItem};
use crate::temporal::AsOf;
use crate::tracer::TracerRef;
use crate::{Domain, Expr, Map, Opts, Query, Resource, Result, Value, atom};
use chrono::{DateTime, Utc};
use std::borrow::Cow;
use std::sync::Arc;

/// Who the calculations and aggregates of a query run for.
#[derive(Clone, Default)]
pub struct CalcScope {
    pub actor: Option<Value>,
    pub authorize: bool,
    pub tenant: Option<Value>,
    pub tracer: Vec<TracerRef>,
    pub domain: Option<Domain>,
    /// Whether to replace calculations by their expression, all the way down.
    pub expand: bool,
    /// The resources that `parent(..)` refers to, innermost first.
    pub parent_stack: Vec<Resource>,
    pub first_combination: Option<Box<Combination>>,
    /// The context of the query.
    pub source_context: Map,
    /// The instant that `now()` and similar functions refer to.
    pub as_of: Option<DateTime<Utc>>,
    /// Whether this may skip authorization although the domain requires it, since Ash reads for
    /// itself, or only looks at the result and never runs it.
    pub internal: bool,
}
impl CalcScope {
    /// The scope of a query that runs with the given options.
    pub fn of(query: &Query, opts: &Opts) -> Self {
        CalcScope {
            actor: opts.actor.clone(),
            authorize: opts.authorize == Some(true),
            tenant: query.tenant.clone(),
            tracer: opts.tracer.clone(),
            domain: query.domain,
            expand: false,
            parent_stack: parent_stack(query),
            first_combination: query.combination_of.first().cloned().map(Box::new),
            source_context: query.context.clone(),
            as_of: None,
            internal: query.private.internal && opts.authorize == Some(false),
        }
    }
    pub fn expand(mut self) -> Self {
        self.expand = true;
        self
    }
    pub(super) fn with_parent(&self, resource: Resource) -> Self {
        let mut scope = self.clone();
        scope.parent_stack.insert(0, resource);
        scope
    }
    /// Fills in the templates of an expression.
    pub(super) fn fill(&self, expr: &Expr, args: &Map) -> Result<Expr> {
        fill_template(
            expr,
            &TemplateOpts {
                actor: Some(self.actor.as_ref().unwrap_or(&Value::Nil)),
                tenant: Some(self.tenant.as_ref().unwrap_or(&Value::Nil)),
                args: Some(args),
                context: Some(&self.source_context),
                private: None,
                changeset: None,
                as_of: self.as_of,
            },
        )
    }
    /// Resolves the names in an expression on a resource.
    pub(super) fn hydrate(&self, expr: &Expr, resource: Resource) -> Result<Expr> {
        let context = HydrateContext {
            parent_stack: self.parent_stack.clone(),
            first_combination: self.first_combination.clone(),
            ..HydrateContext::new(resource)
        };
        hydrate_refs(expr, &context)
    }
}

/// Whether the reads that are part of the read of `query` are internal, too, so that domains do not
/// ask for authorization or an actor. Reads that are authorized still have to hide fields.
pub(super) fn is_internal(query: &Query) -> bool {
    query.private.internal && query.private.authorize == Some(false)
}

/// The resources that `parent(..)` refers to in the expressions of a query, innermost first.
pub fn parent_stack(query: &Query) -> Vec<Resource> {
    let read = &query.private.read;
    let source = read.lateral_join.as_ref().and_then(|j| j.path.first()).map(|l| l.query.resource);
    source.into_iter().chain(read.parent_stack.iter().copied()).collect()
}

// -------------------------------------------------------------------------------------- Queries

/// Applies a scope to everything in a query.
pub fn add_calc_context_to_query(mut query: Query, scope: &CalcScope) -> Result<Query> {
    let mut scope = scope.clone();
    if scope.as_of.is_none() {
        scope.as_of = query.as_of.as_ref().map(|as_of| as_of.read_instant()).transpose()?;
    }
    scope.first_combination = query.combination_of.first().cloned().map(Box::new);

    add_calc_context_to_sorts(&mut query, &scope)?;
    for aggregate in query.aggregates.values_mut() {
        let mut scope = scope.clone();
        scope.authorize &= aggregate.authorize;
        *aggregate = add_aggregate_context(aggregate.clone(), Some(query.resource), &scope)?;
    }
    for calculation in query.calculations.values_mut() {
        *calculation = add_calc_context(calculation.clone(), &scope);
    }
    query.filter = query.filter.map(|f| add_calc_context_to_filter(&f, &scope)).transpose()?;
    Ok(query)
}
pub fn add_calc_context_to_filter(filter: &Filter, scope: &CalcScope) -> Result<Filter> {
    let expression = filter
        .expression
        .as_ref()
        .map(|e| add_calc_context_to_expr(e, Some(filter.resource), scope))
        .transpose()?;
    Ok(Filter { resource: filter.resource, expression })
}

/// Applies a scope to everything that decides about the order of the records of a query.
pub(super) fn add_calc_context_to_sorts(query: &mut Query, scope: &CalcScope) -> Result<()> {
    let sorts = [Some(&mut query.sort), query.distinct.as_mut(), Some(&mut query.distinct_sort)];
    for sort in sorts.into_iter().flatten() {
        *sort = add_calc_context_to_sort(sort, query.resource, scope)?;
    }
    Ok(())
}
/// Applies a scope to the calculations and aggregates of a sort. Calculations are replaced by their
/// expression when the scope says so.
pub fn add_calc_context_to_sort(
    sort: &Sort,
    resource: Resource,
    scope: &CalcScope,
) -> Result<Sort> {
    sort.iter()
        .map(|item| {
            let RefField::Calculation(calculation) = &item.field else { return Ok(item.clone()) };
            let mut calculation = add_calc_context((**calculation).clone(), scope);
            if scope.expand && calculation.module.has_expression() {
                let expr = scope.hydrate(&typed_expression(&calculation), resource)?;
                let (authorized, expr) = authorize_calculation(
                    calculation,
                    expr,
                    resource,
                    &scope.parent_stack,
                    scope.domain,
                )?;
                let expr = scope.fill(&expr, &authorized.context.arguments)?;
                let expr = add_calc_context_to_expr(&expr, Some(resource), scope)?;
                calculation = with_expression(authorized, expr);
            }
            Ok(SortItem { field: RefField::Calculation(Arc::new(calculation)), order: item.order })
        })
        .collect()
}

// ---------------------------------------------------------------------------------- Expressions

/// The expansions of the calculations that were already seen, as the same calculation is often
/// used in many places.
#[derive(Default)]
pub(super) struct ExpansionCache(Vec<Expansion>);
struct Expansion {
    resource: Resource,
    parent_stack: Vec<Resource>,
    calculation: QueryCalculation,
    expanded: Arc<QueryCalculation>,
}
impl ExpansionCache {
    fn find(
        &self,
        resource: Resource,
        parent_stack: &[Resource],
        calculation: &QueryCalculation,
    ) -> Option<Arc<QueryCalculation>> {
        self.0
            .iter()
            .find(|e| {
                e.resource == resource
                    && e.calculation.name == calculation.name
                    && e.calculation.authorize == calculation.authorize
                    && e.parent_stack == parent_stack
                    && same_calculation(&e.calculation, calculation)
            })
            .map(|e| e.expanded.clone())
    }
}

/// Whether two calculations have the same implementation and arguments, so that their values are
/// interchangeable.
pub(super) fn same_calculation(left: &QueryCalculation, right: &QueryCalculation) -> bool {
    left.context.arguments == right.context.arguments && same_module(left, right)
}
/// Whether two calculations have the same implementation with the same options.
pub(super) fn same_module(left: &QueryCalculation, right: &QueryCalculation) -> bool {
    if Arc::as_ptr(&left.module) as *const () == Arc::as_ptr(&right.module) as *const () {
        return true;
    }
    // Implementations that say nothing about their options may differ in them.
    let opts = left.module.opts();
    left.module.name() == right.module.name() && !opts.is_empty() && opts == right.module.opts()
}

/// Applies a scope to the calculations and aggregates in an expression on a resource.
pub fn add_calc_context_to_expr(
    expr: &Expr,
    resource: Option<Resource>,
    scope: &CalcScope,
) -> Result<Expr> {
    add_calc_context_cached(expr, resource, scope, &mut ExpansionCache::default())
}
/// [`add_calc_context_to_expr`] with a cache that can be shared by several expressions that are
/// evaluated in the same scope.
pub(super) fn add_calc_context_cached(
    expr: &Expr,
    resource: Option<Resource>,
    scope: &CalcScope,
    cache: &mut ExpansionCache,
) -> Result<Expr> {
    let expr = match scope.as_of {
        Some(_) => Cow::Owned(fill_template(
            expr,
            &TemplateOpts { as_of: scope.as_of, ..Default::default() },
        )?),
        None => Cow::Borrowed(expr),
    };
    add_context(&expr, resource, scope, cache)
}
fn add_context(
    expr: &Expr,
    resource: Option<Resource>,
    scope: &CalcScope,
    cache: &mut ExpansionCache,
) -> Result<Expr> {
    expr.try_map(&mut |node| {
        Ok(match node {
            Expr::Parent(inner) => {
                let Some((parent, rest)) = scope.parent_stack.split_first() else {
                    return Ok(Some(node.clone()));
                };
                let scope = CalcScope { parent_stack: rest.to_vec(), ..scope.clone() };
                let inner = add_context(inner, Some(*parent), &scope, cache)?;
                Some(Expr::Parent(Arc::new(inner)))
            }
            Expr::Exists(exists) => {
                let Some(resource) = resource else { return Ok(Some(node.clone())) };
                let destination = exists_destination(exists, resource);
                let scope = scope.with_parent(resource);
                let expr = with_stack(|| add_context(&exists.expr, destination, &scope, cache))?;
                Some(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
            }
            Expr::Ref(reference) => {
                let owner = reference
                    .resource
                    .or_else(|| resource.and_then(|r| r.related(&reference.relationship_path)));
                let field = match &reference.field {
                    RefField::Calculation(calculation) => {
                        let calculation = add_calc_context((**calculation).clone(), scope);
                        RefField::Calculation(match owner {
                            Some(owner) if scope.expand && calculation.module.has_expression() => {
                                expand_calculation(calculation, owner, scope, cache)?
                            }
                            _ => Arc::new(calculation),
                        })
                    }
                    RefField::Aggregate(aggregate) => {
                        let mut scope = Cow::Borrowed(scope);
                        if !aggregate.authorize && !scope.internal {
                            scope.to_mut().internal = true;
                        }
                        let aggregate =
                            add_aggregate_context((**aggregate).clone(), owner, &scope)?;
                        RefField::Aggregate(Arc::new(aggregate))
                    }
                    _ => return Ok(Some(node.clone())),
                };
                Some(Expr::reference(Ref { field, ..(**reference).clone() }))
            }
            _ => None,
        })
    })
}

/// The resource that the expression of an `exists` is evaluated on.
pub(super) fn exists_destination(exists: &Exists, resource: Resource) -> Option<Resource> {
    match &exists.resource {
        Some(unrelated) => Some(unrelated.get()),
        None => resource.related(&exists.at_path).and_then(|r| r.related(&exists.path)),
    }
}

fn expand_calculation(
    calculation: QueryCalculation,
    resource: Resource,
    scope: &CalcScope,
    cache: &mut ExpansionCache,
) -> Result<Arc<QueryCalculation>> {
    if let Some(expanded) = cache.find(resource, &scope.parent_stack, &calculation) {
        return Ok(expanded);
    }
    let expr = scope.hydrate(&typed_expression(&calculation), resource)?;
    let expr = scope.fill(&expr, &calculation.context.arguments)?;
    let (authorized, expr) = authorize_calculation(
        calculation.clone(),
        expr,
        resource,
        &scope.parent_stack,
        scope.domain,
    )?;
    let expr = add_context(&expr, Some(resource), scope, cache)?;
    let expanded = Arc::new(with_expression(authorized, expr));
    cache.0.push(Expansion {
        resource,
        parent_stack: scope.parent_stack.clone(),
        calculation,
        expanded: expanded.clone(),
    });
    Ok(expanded)
}

/// The expression of a calculation, cast to the type of the calculation.
pub(super) fn typed_expression(calculation: &QueryCalculation) -> Expr {
    let expr = calculation.module.expression(&calculation.context);
    match &calculation.type_ {
        Some(type_) if !is_type_call(&expr) => {
            type_expr(expr, type_, &calculation.constraints, false)
        }
        _ => expr,
    }
}
fn is_type_call(expr: &Expr) -> bool {
    match expr {
        Expr::Call(call) => call.name == "type",
        Expr::Function(function) => function.func.name() == "type",
        _ => false,
    }
}
/// Replaces the implementation of a calculation by an expression.
pub(super) fn with_expression(mut calculation: QueryCalculation, expr: Expr) -> QueryCalculation {
    calculation.module = Arc::new(Expression { expr });
    calculation
}

// ------------------------------------------------------------------- Calculations and aggregates

pub fn add_calc_context(mut calculation: QueryCalculation, scope: &CalcScope) -> QueryCalculation {
    let authorize = scope.authorize || is_dependency(&calculation.name);
    let context = &mut calculation.context.base;
    context.actor = scope.actor.clone();
    context.authorize = Some(authorize);
    context.tenant = scope.tenant.clone();
    context.tracer = scope.tracer.clone();
    context.source_context = scope.source_context.clone();
    context.as_of = scope.source_context.get_atom(atom!("as_of")).cloned().map(AsOf::from);
    calculation
}

/// Applies a scope to an aggregate of `resource`, and to everything in its query.
pub fn add_aggregate_context(
    mut aggregate: Aggregate,
    resource: Option<Resource>,
    scope: &CalcScope,
) -> Result<Aggregate> {
    let mut query = match aggregate.query.take() {
        Some(query) => *query,
        None => Query::new(aggregate_destination(&aggregate)?),
    };
    // The aggregate is read in its own tenant when it was given one, and so is everything inside
    // of it.
    let inner_tenant = query.tenant.clone().or_else(|| scope.tenant.clone());
    let authorize_query = aggregate.authorize && scope.authorize;
    let shared = scope.source_context.get_atom(atom!("shared")).cloned();
    let shared = shared.map(|shared| Map::new().with(atom!("shared"), shared)).unwrap_or_default();
    if query.validated_for_action.is_none() && !aggregate.relationship_path.is_empty() {
        let action = match aggregate.read_action {
            Some(action) => action,
            None => query.resource.require_primary_action(ActionType::Read)?.name,
        };
        let domain = query.domain.or_else(|| {
            related_domain(aggregate.resource, None, &aggregate.relationship_path, scope.domain)
        });
        query.private.skip_requiring_actor = true;
        // The definition of an aggregate may say that it is not authorized.
        let defined = aggregate.agg_name.is_some();
        query.private.internal |= scope.internal || defined && !aggregate.authorize;
        let mut opts = Opts::new();
        opts.domain = domain;
        opts.actor = scope.actor.clone();
        opts.tenant = inner_tenant.clone();
        opts.authorize = Some(authorize_query);
        query = query.set_context(shared).for_read(
            action,
            aggregate.read_action_arguments.clone(),
            opts,
        );
    } else {
        query.private.authorize = Some(authorize_query);
        query.private.actor = scope.actor.clone();
        query = query.set_context(shared);
    }
    if let Some(filter) = &mut query.filter
        && let Some(expr) = &filter.expression
    {
        filter.expression = Some(scope.fill(expr, &Map::new())?);
    }

    let mut inner = match resource {
        Some(resource) => scope.with_parent(resource),
        None => scope.clone(),
    };
    inner.authorize |= is_dependency(&aggregate.name);
    let outer = inner.clone();
    inner.tenant = inner_tenant;

    let field = match aggregate.field.take() {
        Some(RefField::Name(name)) => Some(match query.resource.field(name) {
            Some(Field::Calculation(calculation)) => {
                RefField::Calculation(Arc::new(QueryCalculation::from_resource_calculation(
                    query.resource,
                    &calculation,
                    &Map::new(),
                    Some(&scope.source_context),
                    false,
                )?))
            }
            Some(Field::Aggregate(nested)) => {
                RefField::Aggregate(Arc::new(query_aggregate(query.resource, &nested, &inner)?))
            }
            Some(Field::Attribute(attribute)) => RefField::Attribute(attribute),
            _ => RefField::Name(name),
        }),
        other => other,
    };
    aggregate.field = match field {
        Some(RefField::Calculation(calculation)) => Some(RefField::Calculation(Arc::new(
            add_calc_context(Arc::unwrap_or_clone(calculation), &inner),
        ))),
        Some(RefField::Aggregate(nested)) => Some(RefField::Aggregate(Arc::new(
            add_aggregate_context(Arc::unwrap_or_clone(nested), Some(query.resource), &inner)?,
        ))),
        other => other,
    };

    let mut context = Map::new()
        .with(atom!("actor"), scope.actor.clone())
        .with(atom!("authorize?"), inner.authorize)
        .with(atom!("tenant"), scope.tenant.clone());
    context = context.merge(std::mem::take(&mut aggregate.context));
    aggregate.context = context;
    for (path, filter) in &mut aggregate.join_filters {
        *filter = add_calc_context_to_expr(filter, aggregate.resource.related(path), &outer)?;
    }
    aggregate.query = Some(Box::new(add_calc_context_to_query(query, &inner)?));
    Ok(aggregate)
}

/// The resource whose records are aggregated.
pub(super) fn aggregate_destination(aggregate: &Aggregate) -> Result<Resource> {
    if let Some(query) = &aggregate.query {
        return Ok(query.resource);
    }
    aggregate.resource.related(&aggregate.relationship_path).ok_or_else(|| {
        crate::AshError::new(crate::ErrorKind::NoSuchQueryRelationship)
            .resource(aggregate.resource)
            .with("relationship", aggregate.relationship_path.clone())
    })
}

/// The aggregate of a resource as an aggregate of a query, read with the given scope.
pub(super) fn query_aggregate(
    resource: Resource,
    definition: &AggregateDef,
    scope: &CalcScope,
) -> Result<Aggregate> {
    let (destination, unrelated) = match &definition.target {
        AggregateTarget::Relationship(path) => (resource.related(path), None),
        AggregateTarget::Resource(unrelated) => (Some(unrelated.get()), Some(unrelated.get())),
    };
    let destination = destination.ok_or_else(|| {
        crate::AshError::new(crate::ErrorKind::NoSuchQueryRelationship)
            .resource(resource)
            .with("relationship", definition.relationship_path())
    })?;
    let read_action = match definition.read_action {
        Some(action) => action,
        None => destination.require_primary_action(ActionType::Read)?.name,
    };
    let mut query = Query::new(destination);
    query.private.internal = scope.internal;
    let mut opts = Opts::new();
    opts.domain = scope.domain;
    opts.actor = scope.actor.clone();
    opts.tenant = scope.tenant.clone();
    opts.authorize = Some(scope.authorize);
    opts.tracer = scope.tracer.clone();
    let mut query = query.for_read(read_action, Map::new(), opts);
    query.load.clear();
    query.limit = None;
    query.offset = 0;
    if let Some(sort) = &definition.sort {
        query = query.sort(sort.clone());
    }
    if let Some(filter) = &definition.filter {
        let options = FilterOptions { parent_stack: vec![resource], ..Default::default() };
        query = query.filter_with(filter.clone(), options);
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let options = AggregateOpts {
        query: Some(Box::new(query)),
        field: definition.field.map(RefField::Name),
        default: definition.default.as_ref().map(|d| d.resolve()),
        filterable: Some(definition.filterable.is_filterable()),
        sortable: Some(definition.sortable),
        type_: match &definition.kind {
            crate::resource::AggregateKind::Custom(type_) => Some(type_.clone()),
            _ => None,
        },
        constraints: definition.constraints.clone(),
        implementation: definition.implementation.clone(),
        uniq: definition.uniq,
        include_nil: definition.include_nil,
        join_filters: definition.join_filters.clone(),
        sensitive: definition.sensitive,
        authorize: Some(definition.authorize),
        read_action: Some(read_action),
        multitenancy: definition.multitenancy,
        agg_name: Some(definition.name),
        resource: unrelated,
        ..Default::default()
    };
    let path = definition.relationship_path().to_vec();
    let mut aggregate =
        Aggregate::new(resource, definition.name, definition.kind.clone(), path, options)?;
    aggregate.load = Some(definition.name);
    Ok(aggregate)
}
