//! Authorization of related data inside of expressions.
//!
//! A calculation with the option `authorize?` only sees what the actor can see: in its expression,
//! every reference becomes `nil` unless the actor can read each related record on the way to it and
//! see the field, and `exists` only considers records that the actor can read.

use super::scope::{exists_destination, with_expression};
use crate::authorizer::FieldAccess;
use crate::can::{Checkable, FieldsSubject};
use crate::expr::{BoolOp, Exists, Ref, RefField};
use crate::filter::authorization::{
    AuthorizationItem, AuthorizationKey, AuthorizationScope, RelationshipFilters,
    relationship_authorization_filters, relationship_filter_key,
};
use crate::filter::{HydrateContext, hydrate_refs, move_expr_to_relationship_path, optimized};
use crate::process::with_stack;
use crate::query::QueryCalculation;
use crate::resource::{ActionType, Relationship};
use crate::sort::{Sort, SortInput, SortItem};
use crate::{Atom, Domain, Expr, Opts, Query, Resource, Result, Value, atom};
use indexmap::IndexMap;
use std::collections::HashMap;
use std::sync::Arc;

/// A resource that an expression is relative to, and the action that it is read with.
type Level = (Resource, Option<Atom>);
type FieldConditions = HashMap<(Resource, Option<Atom>, Atom), Expr>;

/// Applies the `authorize?` option of a calculation to its expression with resolved names. Use it
/// wherever the expression of a calculation is expanded. The returned calculation does not have to
/// be authorized any more. `parent_stack` are the resources that `parent(..)` refers to, innermost
/// first.
pub fn authorize_calculation(
    mut calculation: QueryCalculation,
    expression: Expr,
    resource: Resource,
    parent_stack: &[Resource],
    domain: Option<Domain>,
) -> Result<(QueryCalculation, Expr)> {
    let context = &calculation.context;
    if !calculation.authorize || context.authorize != Some(true) {
        return Ok((calculation, expression));
    }
    let domain = domain.or(context.base.domain).or_else(|| resource.domain());
    let stack: Vec<Level> = std::iter::once(&resource)
        .chain(parent_stack)
        .map(|resource| (*resource, primary_read(*resource)))
        .collect();

    let mut requirements = Requirements::default();
    requirements.collect(&expression, &stack)?;
    let scope = AuthorizationScope {
        domain,
        actor: context.base.actor.clone(),
        tenant: context.base.tenant.clone(),
    };
    let filters = relationship_authorization_filters(
        &requirements.items,
        context.source_context.get_atom(atom!("shared")),
        &scope,
        RelationshipFilters::default(),
    )?;
    let conditions = field_conditions(&requirements.fields, &scope)?;

    let expression =
        Rewriter { filters: &filters, conditions: &conditions }.rewrite(&expression, &stack)?;
    calculation.authorize = false;
    Ok((calculation, expression))
}

fn primary_read(resource: Resource) -> Option<Atom> {
    resource.primary_action(ActionType::Read).map(|a| a.name)
}

// --------------------------------------------------------------------------------- Requirements

/// What has to be authorized for an expression. Nested calculations are authorized according to
/// their own option when they are expanded, so they are not looked into.
#[derive(Default)]
struct Requirements {
    items: Vec<AuthorizationItem>,
    /// The fields that are used, by the resource and the action it is read with.
    fields: IndexMap<Level, Vec<Atom>>,
}
impl Requirements {
    fn collect(&mut self, expression: &Expr, stack: &[Level]) -> Result<()> {
        let mut result = Ok(());
        expression.walk(&mut |node| {
            if result.is_err() {
                return false;
            }
            match node {
                Expr::Ref(reference) => result = self.collect_ref(reference, stack[0]),
                Expr::Exists(exists) => {
                    result = with_stack(|| self.collect_exists(exists, stack));
                }
                Expr::Parent(inner) if stack.len() > 1 => {
                    result = self.collect(inner, &stack[1..]);
                }
                Expr::Parent(_) => {}
                _ => return true,
            }
            false
        });
        result
    }
    fn collect_ref(&mut self, reference: &Ref, (resource, action): Level) -> Result<()> {
        let destination = destination((resource, action), &reference.relationship_path);
        self.add_path(resource, &reference.relationship_path);
        if let Some(field) = field_name(destination.0, reference) {
            let fields = self.fields.entry(destination).or_default();
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
        Ok(())
    }
    fn collect_exists(&mut self, exists: &Exists, stack: &[Level]) -> Result<()> {
        if exists.resource.is_some() {
            self.items.push(AuthorizationItem::UnrelatedExists(exists.clone()));
        }
        self.add_path(stack[0].0, &[&exists.at_path[..], &exists.path[..]].concat());
        self.collect(&exists.expr, &levels_inside(exists, stack))
    }
    fn add_path(&mut self, resource: Resource, path: &[Atom]) {
        for (relationship, _) in expand_path_with_through(resource, path) {
            let known = self.items.iter().any(
                |item| matches!(item, AuthorizationItem::Relationship(r) if *r == relationship),
            );
            if !known {
                self.items.push(AuthorizationItem::Relationship(relationship));
            }
        }
    }
}

/// The levels of the expression of an `exists`. Its `parent(..)` is about the record at `at_path`.
fn levels_inside(exists: &Exists, stack: &[Level]) -> Vec<Level> {
    let parent = destination(stack[0], &exists.at_path);
    let level = match &exists.resource {
        Some(unrelated) => (unrelated.get(), primary_read(unrelated.get())),
        None => destination(parent, &exists.path),
    };
    [level, parent].into_iter().chain(stack[1..].iter().copied()).collect()
}
/// The resource at the end of a path, and the action that it is read with.
fn destination(level: Level, path: &[Atom]) -> Level {
    match expand_path_with_through(level.0, path).last() {
        Some((relationship, _)) => {
            let destination = relationship.destination();
            (destination, relationship.read_action.or_else(|| primary_read(destination)))
        }
        None => level,
    }
}

fn field_name(resource: Resource, reference: &Ref) -> Option<Atom> {
    let name = match &reference.field {
        RefField::Calculation(calculation) => calculation.calc_name?,
        RefField::Aggregate(aggregate) => aggregate.agg_name?,
        RefField::Attribute(attribute) => attribute.name,
        RefField::Name(name) => *name,
    };
    resource.field(name).map(|_| name)
}

/// The conditions for the actor being able to see fields.
fn field_conditions(
    fields: &IndexMap<Level, Vec<Atom>>,
    scope: &AuthorizationScope,
) -> Result<FieldConditions> {
    let mut conditions = FieldConditions::new();
    for ((resource, action), fields) in fields {
        if resource.authorizers().is_empty() {
            continue;
        }
        // Without an action nothing says who may see the fields, so that is an error.
        let action_name = match action {
            Some(action) => *action,
            None => resource.require_primary_action(ActionType::Read)?.name,
        };
        let subject = Checkable::Action {
            resource: *resource,
            action: action_name,
            input: crate::Map::new(),
        };
        let subject = FieldsSubject::Checkable(subject);
        let mut opts = Opts::new();
        opts.domain = resource.domain().or(scope.domain);
        opts.tenant = scope.tenant.clone();
        opts.run_queries = Some(false);
        let actor = scope.actor.clone().unwrap_or(Value::Nil);
        for (field, access) in crate::can::evaluate_field_policies(subject, fields, actor, opts)? {
            let condition = match access {
                FieldAccess::Allowed(allowed) => Expr::Value(Value::Bool(allowed)),
                FieldAccess::Filter(expr) => expr,
            };
            conditions.insert((*resource, *action, field), condition);
        }
    }
    Ok(conditions)
}

// ------------------------------------------------------------------------------------- Rewriting

struct Rewriter<'a> {
    filters: &'a RelationshipFilters,
    conditions: &'a FieldConditions,
}
impl Rewriter<'_> {
    fn rewrite(&self, expression: &Expr, stack: &[Level]) -> Result<Expr> {
        expression.try_map(&mut |node| {
            Ok(match node {
                Expr::Ref(reference) => Some(self.rewrite_ref(reference, stack[0])?),
                Expr::Exists(exists) => Some(self.rewrite_exists(exists, stack)?),
                Expr::Parent(inner) if stack.len() > 1 => {
                    Some(Expr::Parent(Arc::new(self.rewrite(inner, &stack[1..])?)))
                }
                Expr::Parent(_) => Some(node.clone()),
                _ => None,
            })
        })
    }
    fn rewrite_ref(&self, reference: &Ref, level: Level) -> Result<Expr> {
        let path = &reference.relationship_path;
        let (resource, action) = destination(level, path);
        let visible = field_name(resource, reference)
            .and_then(|field| self.conditions.get(&(resource, action, field)))
            .map(|condition| move_expr_to_relationship_path(condition, path));
        let mut condition = relationship_condition(level.0, path, self.filters)?;
        if let Some(visible) = visible {
            condition = optimized(BoolOp::And, condition, visible);
        }
        nil_unless(condition, Expr::reference(reference.clone()))
    }
    fn rewrite_exists(&self, exists: &Exists, stack: &[Level]) -> Result<Expr> {
        let levels = levels_inside(exists, stack);
        let ((resource, action), parent) = (levels[0], levels[1].0);
        let mut expr = with_stack(|| self.rewrite(&exists.expr, &levels))?;
        let exists = if exists.resource.is_some() {
            let filter = action.and_then(|action| {
                self.filters.get(&AuthorizationKey::UnrelatedExists { resource, action })
            });
            if let Some(condition) = filter.and_then(|f| f.expression.clone()) {
                expr = optimized(BoolOp::And, expr, condition);
            }
            Exists { expr, ..exists.clone() }
        } else {
            let exists = Exists { expr, ..exists.clone() };
            authorize_exists_path(&exists, parent, self.filters)?
        };
        let condition = relationship_condition(stack[0].0, &exists.at_path, self.filters)?;
        nil_unless(condition, Expr::Exists(Arc::new(exists)))
    }
}

/// `if(condition, value, nil)`
fn nil_unless(condition: Expr, value: Expr) -> Result<Expr> {
    if condition.is_true() {
        return Ok(value);
    }
    let args = vec![condition, value, Expr::Value(Value::Nil)];
    match crate::expr::function::builtin("if") {
        Some(function) => function.build(function, args),
        None => Ok(Expr::call(atom!("if"), args)),
    }
}

/// The filter that authorizes reading a relationship, if it has to be authorized.
fn relationship_filter(
    relationship: &Relationship,
    filters: &RelationshipFilters,
) -> Result<Option<Expr>> {
    let filter = filters.get(&relationship_filter_key(relationship, None)?);
    Ok(filter.and_then(|f| f.expression.clone()))
}

/// The condition for the actor being able to read each related record along a relationship path.
pub fn relationship_condition(
    resource: Resource,
    path: &[Atom],
    filters: &RelationshipFilters,
) -> Result<Expr> {
    let mut condition = Expr::Value(Value::Bool(true));
    for (relationship, path) in expand_path_with_through(resource, path) {
        if let Some(filter) = relationship_filter(&relationship, filters)? {
            let filter = move_expr_to_relationship_path(&filter, &path);
            condition = optimized(BoolOp::And, condition, filter);
        }
    }
    Ok(condition)
}

/// Filters each relationship in the path of a related `exists` by the read policies of its
/// destination, which needs one nested `exists` per relationship.
pub fn authorize_exists_path(
    exists: &Exists,
    resource: Resource,
    filters: &RelationshipFilters,
) -> Result<Exists> {
    let relationships = expand_path_with_through(resource, &exists.path);
    let mut expr = shift_parents(&exists.expr, relationships.len().saturating_sub(1));
    let mut result = exists.clone();
    for (relationship, _) in relationships.iter().rev() {
        if let Some(condition) = relationship_filter(relationship, filters)? {
            expr = optimized(BoolOp::And, condition, expr);
        }
        result = Exists {
            path: vec![relationship.name],
            at_path: vec![],
            expr,
            resource: exists.resource,
            input: exists.input,
        };
        expr = Expr::Exists(Arc::new(result.clone()));
    }
    result.at_path = exists.at_path.clone();
    Ok(result)
}

/// The relationships of a path with the path to each one. Relationships with `through` are replaced
/// by the ones that they go through.
pub fn expand_path_with_through(
    resource: Resource,
    path: &[Atom],
) -> Vec<(Arc<Relationship>, Vec<Atom>)> {
    let mut expanded = vec![];
    expand_path(resource, path, &mut vec![], &mut expanded);
    expanded
}
fn expand_path(
    mut resource: Resource,
    path: &[Atom],
    current: &mut Vec<Atom>,
    out: &mut Vec<(Arc<Relationship>, Vec<Atom>)>,
) {
    for name in path {
        let Some(relationship) = resource.relationship(*name) else { return };
        match &relationship.through_path {
            Some(through) => expand_path(resource, through, current, out),
            None => {
                current.push(*name);
                out.push((relationship.clone(), current.clone()));
            }
        }
        resource = relationship.destination();
    }
}

/// Nesting the body of an `exists` in `count` more of them puts it further away from what
/// `parent(..)` refers to.
fn shift_parents(expr: &Expr, count: usize) -> Expr {
    if count == 0 { expr.clone() } else { shift_parents_at(expr, 0, count) }
}
fn shift_parents_at(expr: &Expr, depth: usize, count: usize) -> Expr {
    expr.map(&mut |node| match node {
        Expr::Parent(_) if depth == 0 => {
            Some((0..count).fold(node.clone(), |inner, _| Expr::Parent(Arc::new(inner))))
        }
        Expr::Parent(inner) => {
            Some(Expr::Parent(Arc::new(shift_parents_at(inner, depth - 1, count))))
        }
        Expr::Exists(exists) => {
            let expr = with_stack(|| shift_parents_at(&exists.expr, depth + 1, count));
            Some(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
        }
        Expr::Ref(reference) => {
            let RefField::Calculation(calculation) = &reference.field else { return None };
            let expr = expression_of(calculation)?;
            let expr = shift_parents_at(&expr, depth, count);
            let calculation = with_expression((**calculation).clone(), expr);
            Some(Expr::reference(Ref {
                field: RefField::Calculation(Arc::new(calculation)),
                ..(**reference).clone()
            }))
        }
        _ => None,
    })
}
/// The expression of a calculation that consists of nothing else.
pub(super) fn expression_of(calculation: &QueryCalculation) -> Option<Expr> {
    let is_expression = calculation.module.name() == "Ash.Resource.Calculation.Expression";
    match calculation.module.opts().get("expr") {
        Some(Value::Expr(expr)) if is_expression => Some((**expr).clone()),
        Some(value) if is_expression => Some(Expr::Value(value.clone())),
        _ => None,
    }
}

// ------------------------------------------------------------------------- Trusted definitions

/// Prepares the filter of a relationship for a query on `resource`. The definition of a
/// relationship is trusted, so the calculations that the filter uses are not authorized. They are
/// expanded, so that nothing authorizes them later.
pub fn trusted_filter(resource: Resource, filter: &Expr, parent_stack: &[Resource]) -> Expr {
    let context = HydrateContext::new(resource).with_parent_stack(parent_stack.to_vec());
    match hydrate_refs(filter, &context) {
        Ok(filter) => {
            let stack: Vec<Resource> =
                std::iter::once(&resource).chain(parent_stack).copied().collect();
            trust(&filter, &stack)
        }
        // The query reports the error when the filter is added to it.
        Err(_) => filter.clone(),
    }
}
/// Prepares the sort of a relationship. See [`trusted_filter`].
pub fn trusted_sort(resource: Resource, sort: &SortInput) -> Result<Sort> {
    let query = Query::new(resource).sort(sort.clone());
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let trusted = query.sort.into_iter().map(|item| match item.field {
        RefField::Calculation(calculation) => {
            let calculation = trust_calculation(&calculation, &[resource]);
            SortItem { field: RefField::Calculation(Arc::new(calculation)), order: item.order }
        }
        field => SortItem { field, order: item.order },
    });
    Ok(trusted.collect())
}

fn trust(expression: &Expr, stack: &[Resource]) -> Expr {
    let (resource, parents) = stack.split_first().expect("the stack starts with the resource");
    expression.map(&mut |node| match node {
        Expr::Ref(reference) => {
            let RefField::Calculation(calculation) = &reference.field else { return None };
            let owner =
                reference.resource.or_else(|| resource.related(&reference.relationship_path))?;
            let stack: Vec<Resource> = std::iter::once(&owner).chain(parents).copied().collect();
            let calculation = trust_calculation(calculation, &stack);
            Some(Expr::reference(Ref {
                field: RefField::Calculation(Arc::new(calculation)),
                ..(**reference).clone()
            }))
        }
        Expr::Exists(exists) => {
            let destination = exists_destination(exists, *resource)?;
            let stack: Vec<Resource> =
                std::iter::once(&destination).chain(stack).copied().collect();
            let expr = with_stack(|| trust(&exists.expr, &stack));
            Some(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
        }
        Expr::Parent(inner) if !parents.is_empty() => {
            Some(Expr::Parent(Arc::new(trust(inner, parents))))
        }
        Expr::Parent(_) => Some(node.clone()),
        _ => None,
    })
}
fn trust_calculation(calculation: &QueryCalculation, stack: &[Resource]) -> QueryCalculation {
    let mut calculation = calculation.clone();
    calculation.authorize = false;
    if !calculation.module.has_expression() {
        return calculation;
    }
    let expression = calculation.module.expression(&calculation.context);
    let context = HydrateContext::new(stack[0]).with_parent_stack(stack[1..].to_vec());
    match hydrate_refs(&expression, &context) {
        Ok(expression) => with_expression(calculation, trust(&expression, stack)),
        Err(_) => calculation,
    }
}
