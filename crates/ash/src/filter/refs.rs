//! What expressions refer to: refs, relationship paths, calculations and aggregates.

use super::boolean::{Step, visit};
use super::hydrate::resource_aggregate;
use super::{HydrateContext, hydrate_refs};
use crate::expr::{BoolOp, Exists, Operator, Ref, RefField};
use crate::process::with_stack;
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::info::Field;
use crate::{Atom, Expr, Map, Resource, Result, Value};
use indexmap::IndexMap;
use std::collections::HashMap;
use std::sync::Arc;

/// The expression of a calculation, with names resolved against its resource. `None` when the
/// calculation has no expression, or it refers to something that does not exist.
pub(crate) fn calculation_expr(
    calculation: &QueryCalculation,
    resource: Option<Resource>,
) -> Option<Expr> {
    if !calculation.module.has_expression() {
        return None;
    }
    let context = HydrateContext {
        resource,
        root_resource: resource,
        calculation_context: Some(calculation.context.base.clone()),
        ..Default::default()
    };
    hydrate_refs(&calculation.module.expression(&calculation.context), &context).ok()
}

/// Remembers a result for each calculation, because a calculation can be reached through many
/// others.
pub(super) struct CalculationCache<T>(HashMap<CacheKey, Vec<(Arc<QueryCalculation>, T)>>);
type CacheKey = (Option<Resource>, Value);
impl<T: Clone> CalculationCache<T> {
    pub fn new() -> Self {
        CalculationCache(HashMap::new())
    }
    pub fn get(
        &self,
        calculation: &Arc<QueryCalculation>,
        resource: Option<Resource>,
    ) -> Option<T> {
        let entries = self.0.get(&(resource, calculation.name.clone()))?;
        let same = |(other, _): &&(Arc<QueryCalculation>, T)| {
            Arc::ptr_eq(other, calculation) || other == calculation
        };
        entries.iter().find(same).map(|(_, result)| result.clone())
    }
    pub fn set(
        &mut self,
        calculation: &Arc<QueryCalculation>,
        resource: Option<Resource>,
        result: T,
    ) {
        let entries = self.0.entry((resource, calculation.name.clone())).or_default();
        match entries.iter_mut().find(|(other, _)| Arc::ptr_eq(other, calculation)) {
            Some(entry) => entry.1 = result,
            None => entries.push((calculation.clone(), result)),
        }
    }
}

fn push_unique<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if !items.contains(&item) {
        items.push(item);
    }
}
fn join_paths(paths: &[&[Atom]]) -> Vec<Atom> {
    paths.concat()
}

/// Every distinct reference, also inside of `exists` (with the full path). Those in the expressions
/// of calculations are included with `expand_calculations`. With `expand_get_path`,
/// `author[:address][:city]` is listed as a ref to `city` at `author.address`.
///
/// `simple_equality` of the refs says whether they are only compared with `==`, in a way that every
/// match has to satisfy.
pub fn list_refs(expr: &Expr, expand_calculations: bool, expand_get_path: bool) -> Vec<Ref> {
    let mut lister = RefLister {
        expand_calculations,
        expand_get_path,
        calculations: CalculationCache::new(),
        refs: vec![],
    };
    lister.list(expr, &[], true, false);
    lister.refs.retain(|r| !r.combinations);
    lister.refs
}
struct RefLister {
    expand_calculations: bool,
    expand_get_path: bool,
    calculations: CalculationCache<Vec<Ref>>,
    refs: Vec<Ref>,
}
impl RefLister {
    /// `simple` is false below `or`, `not` and everything else that makes an equality optional.
    fn list(&mut self, expr: &Expr, path: &[Atom], simple: bool, in_equality: bool) {
        match expr {
            Expr::Value(_) | Expr::Parent(_) => {}
            Expr::Ref(reference) => self.list_ref(reference, path, simple && in_equality),
            expr => with_stack(|| self.list_parts(expr, path, simple, in_equality)),
        }
    }
    fn list_parts(&mut self, expr: &Expr, path: &[Atom], simple: bool, in_equality: bool) {
        match expr {
            Expr::Function(call) if self.expand_get_path && call.func.name() == "get_path" => {
                self.list_get_path(expr, &call.args, path)
            }
            Expr::Call(call) if self.expand_get_path && call.name == "get_path" => {
                self.list_get_path(expr, &call.args, path)
            }
            Expr::Bool(op, ..) => {
                let simple = simple && *op == BoolOp::And;
                for operand in expr.operands(*op) {
                    self.list(operand, path, simple, false);
                }
            }
            Expr::Op(op) => {
                let in_equality = op.op == Operator::Eq;
                self.list(&op.left, path, simple, in_equality);
                self.list(&op.right, path, simple, in_equality);
            }
            Expr::List(items) => {
                items.iter().for_each(|item| self.list(item, path, simple, in_equality))
            }
            Expr::Custom(custom) => self.list(&custom.expression, path, simple, false),
            Expr::Exists(exists) if !exists.related() => {}
            Expr::Exists(exists) => {
                let inner = join_paths(&[path, &exists.at_path, &exists.path]);
                self.list(&exists.expr, &inner, false, false);
                let outer = join_paths(&[path, &exists.at_path]);
                for parent in direct_parents(&exists.expr) {
                    self.list(parent, &outer, false, false);
                }
            }
            Expr::Call(call) => {
                let path = join_paths(&[path, &call.relationship_path]);
                expr.children().into_iter().for_each(|arg| self.list(arg, &path, false, false));
            }
            _ => expr.children().into_iter().for_each(|child| self.list(child, path, false, false)),
        }
    }
    fn list_get_path(&mut self, expr: &Expr, args: &[Expr], path: &[Atom]) {
        let keys = |keys: &Expr| -> Option<Vec<Atom>> {
            let keys = keys.as_value()?.as_list()?;
            keys.iter().map(|key| key.as_text().map(Atom::new)).collect()
        };
        match args {
            [Expr::Ref(reference), at] => match keys(at) {
                Some(mut keys) if !keys.is_empty() => {
                    let field = keys.pop().expect("the path is not empty");
                    let mut expanded = Ref::clone(reference);
                    expanded.relationship_path = join_paths(&[
                        path,
                        &reference.relationship_path,
                        &[reference.name()],
                        &keys,
                    ]);
                    expanded.field = RefField::Name(field);
                    push_unique(&mut self.refs, expanded);
                }
                _ => self.list_ref(reference, path, false),
            },
            _ => expr.children().into_iter().for_each(|child| self.list(child, path, false, false)),
        }
    }
    fn list_ref(&mut self, reference: &Ref, path: &[Atom], simple_equality: bool) {
        let full_path = join_paths(&[path, &reference.relationship_path]);
        let listed = Ref {
            relationship_path: full_path.clone(),
            simple_equality: Some(simple_equality),
            ..reference.clone()
        };
        push_unique(&mut self.refs, listed);
        if let (RefField::Calculation(calculation), true) =
            (&reference.field, self.expand_calculations)
        {
            for mut nested in self.calculation_refs(calculation, reference.resource) {
                nested.relationship_path = join_paths(&[&full_path, &nested.relationship_path]);
                push_unique(&mut self.refs, nested);
            }
        }
    }
    /// The refs in the expression of a calculation, relative to the resource of the calculation.
    fn calculation_refs(
        &mut self,
        calculation: &Arc<QueryCalculation>,
        resource: Option<Resource>,
    ) -> Vec<Ref> {
        if let Some(refs) = self.calculations.get(calculation, resource) {
            return refs;
        }
        // Ends the recursion for calculations that use themselves.
        self.calculations.set(calculation, resource, vec![]);
        let outer = std::mem::take(&mut self.refs);
        if let Some(expr) = calculation_expr(calculation, resource) {
            self.list(&expr, &[], false, false);
        }
        let refs = std::mem::replace(&mut self.refs, outer);
        self.calculations.set(calculation, resource, refs.clone());
        refs
    }
}
/// The expressions inside of `parent(..)`, except for the ones in nested `exists`.
fn direct_parents(expr: &Expr) -> Vec<&Expr> {
    let mut parents = vec![];
    visit(expr, &mut |e| {
        if let Expr::Parent(inner) = e {
            parents.push(&**inner);
        }
        Step::Continue
    });
    parents
}

/// Every operator and function that returns a boolean, and every `exists`.
pub fn list_predicates(expr: &Expr) -> Vec<Expr> {
    fn list(expr: &Expr, out: &mut Vec<Expr>) {
        match expr {
            Expr::Bool(op, ..) => {
                with_stack(|| expr.operands(*op).into_iter().for_each(|e| list(e, out)))
            }
            Expr::Not(inner) => with_stack(|| list(inner, out)),
            Expr::Exists(_) => out.push(expr.clone()),
            expr if is_predicate(expr) => out.push(expr.clone()),
            _ => {}
        }
    }
    let mut out = vec![];
    list(expr, &mut out);
    out
}
pub(crate) fn is_predicate(expr: &Expr) -> bool {
    match expr {
        Expr::Op(op) => op.op.is_predicate(),
        Expr::Function(call) => call.func.predicate(),
        _ => false,
    }
}

/// The distinct relationship paths an expression refers to, also inside of calculations.
/// Includes the empty path for refs to the resource itself.
pub fn relationship_paths(expr: &Expr, include_exists: bool) -> Vec<Vec<Atom>> {
    let mut finder = PathFinder {
        include_exists,
        with_refs: false,
        expand_aggregates: false,
        calculations: CalculationCache::new(),
    };
    let mut paths = vec![];
    for (path, _) in finder.paths(expr) {
        push_unique(&mut paths, path);
    }
    paths
}
/// [`relationship_paths`] with the refs at each path. With `expand_aggregates`, also those used by
/// the queries and fields of aggregates, which are marked as input.
pub fn relationship_paths_with_refs(
    expr: &Expr,
    include_exists: bool,
    expand_aggregates: bool,
) -> IndexMap<Vec<Atom>, Vec<Ref>> {
    let mut finder = PathFinder {
        include_exists,
        with_refs: true,
        expand_aggregates,
        calculations: CalculationCache::new(),
    };
    let mut paths: IndexMap<Vec<Atom>, Vec<Ref>> = IndexMap::new();
    for (path, reference) in finder.paths(expr) {
        if let Some(reference) = reference {
            push_unique(paths.entry(path).or_default(), reference);
        }
    }
    paths
}
type PathRef = (Vec<Atom>, Option<Ref>);
struct PathFinder {
    include_exists: bool,
    with_refs: bool,
    expand_aggregates: bool,
    calculations: CalculationCache<Vec<PathRef>>,
}
impl PathFinder {
    fn paths(&mut self, expr: &Expr) -> Vec<PathRef> {
        let mut out = vec![];
        visit(expr, &mut |e| match e {
            Expr::Ref(reference) => {
                self.ref_paths(reference, &mut out);
                Step::Skip
            }
            Expr::Exists(exists) => {
                with_stack(|| self.exists_paths(exists, &mut out));
                Step::Skip
            }
            Expr::Call(_) => Step::Skip,
            _ => Step::Continue,
        });
        out
    }
    fn ref_paths(&mut self, reference: &Ref, out: &mut Vec<PathRef>) {
        let path = &reference.relationship_path;
        out.push((path.clone(), self.with_refs.then(|| reference.clone())));
        match &reference.field {
            RefField::Calculation(calculation) => {
                for (nested, r) in self.calculation_paths(calculation, reference.resource) {
                    out.push((join_paths(&[path, &nested]), r));
                }
            }
            RefField::Aggregate(aggregate) if self.expand_aggregates => {
                self.aggregate_paths(path, aggregate, out);
            }
            _ => {}
        }
    }
    fn calculation_paths(
        &mut self,
        calculation: &Arc<QueryCalculation>,
        resource: Option<Resource>,
    ) -> Vec<PathRef> {
        if let Some(paths) = self.calculations.get(calculation, resource) {
            return paths;
        }
        self.calculations.set(calculation, resource, vec![]);
        let mut paths = vec![];
        if let Some(expr) = calculation_expr(calculation, resource) {
            for path in self.paths(&expr) {
                push_unique(&mut paths, path);
            }
        }
        self.calculations.set(calculation, resource, paths.clone());
        paths
    }
    fn aggregate_paths(&mut self, path: &[Atom], aggregate: &Aggregate, out: &mut Vec<PathRef>) {
        let mut nested = vec![];
        let filter = aggregate.query.as_ref().and_then(|q| q.filter.as_ref()?.expression.as_ref());
        if let (Some(filter), true) = (filter, aggregate.related) {
            nested.extend(self.paths(filter));
        }
        if let (Some(field), Some(related)) =
            (&aggregate.field, aggregate.resource.related(&aggregate.relationship_path))
        {
            self.ref_paths(&field_ref(related, field), &mut nested);
        }
        for (nested, reference) in nested {
            let reference = reference.map(|r| Ref {
                relationship_path: join_paths(&[
                    path,
                    &aggregate.relationship_path,
                    &r.relationship_path,
                ]),
                input: true,
                ..r
            });
            out.push((join_paths(&[path, &aggregate.relationship_path, &nested]), reference));
        }
    }
    fn exists_paths(&mut self, exists: &Exists, out: &mut Vec<PathRef>) {
        if !self.include_exists {
            if exists.related() && !self.with_refs {
                out.push((exists.at_path.clone(), None));
            }
            return self.parent_paths(exists, out);
        }
        if !exists.related() {
            return self.parent_paths(exists, out);
        }
        if !self.with_refs {
            out.push((exists.at_path.clone(), None));
        }
        for (nested, reference) in self.paths(&exists.expr) {
            out.push((join_paths(&[&exists.at_path, &exists.path, &nested]), reference));
        }
        self.parent_paths(exists, out);
    }
    fn parent_paths(&mut self, exists: &Exists, out: &mut Vec<PathRef>) {
        for parent in direct_parents(&exists.expr) {
            for (nested, reference) in self.paths(parent) {
                out.push((join_paths(&[&exists.at_path, &nested]), reference));
            }
        }
    }
}
/// A ref to the field of an aggregate, with its name resolved.
pub(crate) fn field_ref(resource: Resource, field: &RefField) -> Ref {
    let resolved = match field {
        RefField::Name(name) => match resource.field(*name) {
            Some(Field::Attribute(attribute)) => Some(RefField::Attribute(attribute)),
            Some(Field::Calculation(calculation)) => QueryCalculation::from_resource_calculation(
                resource,
                &calculation,
                &Map::new(),
                None,
                true,
            )
            .ok()
            .map(|query_calculation| {
                let load = Some(calculation.name);
                RefField::Calculation(Arc::new(QueryCalculation { load, ..query_calculation }))
            }),
            Some(Field::Aggregate(aggregate)) => resource_aggregate(resource, &aggregate)
                .ok()
                .map(|aggregate| RefField::Aggregate(Arc::new(aggregate))),
            _ => None,
        },
        _ => None,
    };
    Ref { resource: Some(resource), ..Ref::new(resolved.unwrap_or_else(|| field.clone()), vec![]) }
}

/// The calculations at a relationship path that an expression uses, including the ones used by
/// other calculations.
pub fn used_calculations(expr: &Expr, path: &[Atom]) -> Vec<QueryCalculation> {
    used_calculation_refs(expr)
        .into_iter()
        .filter(|r| r.relationship_path == path)
        .filter_map(|r| match r.field {
            RefField::Calculation(calculation) => Some(Arc::unwrap_or_clone(calculation)),
            _ => None,
        })
        .collect()
}
/// The refs to calculations at any path, including the ones used by other calculations.
pub fn used_calculation_refs(expr: &Expr) -> Vec<Ref> {
    let mut refs = list_refs(expr, true, false);
    refs.retain(|r| matches!(r.field, RefField::Calculation(_)));
    refs
}
/// The aggregates at a relationship path that an expression uses, also through calculations.
pub fn used_aggregates(expr: &Expr, path: &[Atom]) -> Vec<Aggregate> {
    let mut aggregates = vec![];
    for reference in used_aggregate_refs(expr) {
        if let RefField::Aggregate(aggregate) = &reference.field
            && reference.relationship_path == path
        {
            push_unique(&mut aggregates, Aggregate::clone(aggregate));
        }
    }
    aggregates
}
/// The refs to aggregates at any path, also through calculations.
pub fn used_aggregate_refs(expr: &Expr) -> Vec<Ref> {
    let mut refs = list_refs(expr, true, false);
    refs.retain(|r| matches!(r.field, RefField::Aggregate(_)));
    refs
}

/// Gets an aggregate, its ref with the full path from the resource of the innermost scope, and the
/// resources of the enclosing scopes, innermost first.
pub type AggregateMapper<'a> =
    &'a mut dyn FnMut(&Aggregate, &Ref, &[Resource]) -> Result<Aggregate>;

/// Replaces every aggregate, also in calculations and inside of `exists`
/// (`Ash.Filter.update_aggregates/5`). `parent_stack` has the resources that `parent(..)` refers
/// to, innermost first.
pub fn update_aggregates(
    expr: &Expr,
    resource: Resource,
    parent_stack: &[Resource],
    mapper: AggregateMapper<'_>,
) -> Result<Expr> {
    let scope = AggregateScope {
        resource,
        path: vec![],
        parents: parent_stack.iter().map(|r| (*r, vec![])).collect(),
    };
    AggregateUpdater { mapper, calculations: vec![] }.update(expr, &scope)
}
#[derive(Clone, PartialEq)]
struct AggregateScope {
    /// The resource of this scope, and the path from it to the one that refs belong to.
    resource: Resource,
    path: Vec<Atom>,
    parents: Vec<(Resource, Vec<Atom>)>,
}
struct AggregateUpdater<'a> {
    mapper: AggregateMapper<'a>,
    calculations: Vec<(Arc<QueryCalculation>, AggregateScope, Arc<QueryCalculation>)>,
}
impl AggregateUpdater<'_> {
    fn update(&mut self, expr: &Expr, scope: &AggregateScope) -> Result<Expr> {
        match expr {
            Expr::Exists(exists) => {
                let inner = match &exists.resource {
                    Some(resource) => (resource.get(), vec![]),
                    None => {
                        let at = scope.resource.related(&scope.path).unwrap_or(scope.resource);
                        (at, join_paths(&[&exists.at_path, &exists.path]))
                    }
                };
                let outer = scope.resource.related(&scope.path).unwrap_or(scope.resource);
                let mut parents = vec![(outer, scope.path.clone())];
                parents.extend(scope.parents.iter().cloned());
                let inner = AggregateScope { resource: inner.0, path: inner.1, parents };
                let expr = with_stack(|| self.update(&exists.expr, &inner))?;
                Ok(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
            }
            Expr::Parent(inner) => {
                let Some(((resource, path), rest)) = scope.parents.split_first() else {
                    return Ok(expr.clone());
                };
                let outer = AggregateScope {
                    resource: *resource,
                    path: path.clone(),
                    parents: rest.to_vec(),
                };
                Ok(Expr::Parent(Arc::new(with_stack(|| self.update(inner, &outer))?)))
            }
            Expr::Ref(reference) => match &reference.field {
                RefField::Aggregate(aggregate) => {
                    let path = join_paths(&[&scope.path, &reference.relationship_path]);
                    let full = Ref { relationship_path: path, ..(**reference).clone() };
                    let parents: Vec<Resource> = scope.parents.iter().map(|(r, _)| *r).collect();
                    let aggregate = (self.mapper)(aggregate, &full, &parents)?;
                    let field = RefField::Aggregate(Arc::new(aggregate));
                    Ok(Expr::reference(Ref { field, ..(**reference).clone() }))
                }
                RefField::Calculation(calculation) if calculation.module.has_expression() => {
                    let mut scope = scope.clone();
                    scope.path.extend(&reference.relationship_path);
                    let calculation = self.update_calculation(calculation, reference, scope)?;
                    let field = RefField::Calculation(calculation);
                    Ok(Expr::reference(Ref { field, ..(**reference).clone() }))
                }
                _ => Ok(expr.clone()),
            },
            expr => expr.try_map_children(&mut |child| self.update(child, scope)),
        }
    }
    fn update_calculation(
        &mut self,
        calculation: &Arc<QueryCalculation>,
        reference: &Ref,
        scope: AggregateScope,
    ) -> Result<Arc<QueryCalculation>> {
        let known = self.calculations.iter().find(|(known, at, _)| {
            (Arc::ptr_eq(known, calculation) || known == calculation) && *at == scope
        });
        if let Some((.., updated)) = known {
            return Ok(updated.clone());
        }
        let context = &calculation.context;
        let expr = crate::expr::fill_template(
            &calculation.module.expression(context),
            &crate::expr::TemplateOpts {
                actor: context.actor.as_ref(),
                tenant: context.tenant.as_ref(),
                args: Some(&context.arguments),
                context: Some(&context.source_context),
                ..Default::default()
            },
        )?;
        let resource = reference.resource;
        let names = HydrateContext { resource, root_resource: resource, ..Default::default() };
        let updated = match hydrate_refs(&expr, &names) {
            Ok(expr) => {
                let expr = self.update(&expr, &scope)?;
                let module = crate::resource::calculation::builtins::Expression { expr };
                Arc::new(QueryCalculation { module: Arc::new(module), ..(**calculation).clone() })
            }
            Err(_) => calculation.clone(),
        };
        self.calculations.push((calculation.clone(), scope, updated.clone()));
        Ok(updated)
    }
}

/// Whether the expression refers to the scope outside of it with `parent(..)`. `exists` and
/// aggregates are scopes of their own, so a `parent` in them only counts when it is nested deep
/// enough to escape them. Looks into calculations and aggregates.
pub fn has_parent_expr(expr: &Expr) -> bool {
    expr_has_parent(expr, 0)
}
/// Whether the expression uses `parent(relationship.field)`.
pub(crate) fn uses_relationship_of_parent(expr: &Expr, relationship: Atom) -> bool {
    let starts_with_it = |expr: &Expr| {
        let path = expr.as_ref_expr().map(|reference| &reference.relationship_path);
        path.and_then(|path| path.first()) == Some(&relationship)
    };
    expr.any(&mut |node| match node {
        Expr::Parent(inner) => inner.any(&mut |node| starts_with_it(node)),
        _ => false,
    })
}
/// [`has_parent_expr`] for the field of a sort.
pub fn field_has_parent_expr(field: &RefField) -> bool {
    field_has_parent(field, 0)
}
/// `depth` is the number of scopes around the expression.
fn expr_has_parent(expr: &Expr, depth: usize) -> bool {
    with_stack(|| parts_have_parent(expr, depth))
}
fn parts_have_parent(expr: &Expr, depth: usize) -> bool {
    let mut found = false;
    let mut check = |has_parent: bool| {
        found = has_parent;
        if has_parent { Step::Halt } else { Step::Skip }
    };
    visit(expr, &mut |e| match e {
        Expr::Parent(inner) => check(depth == 0 || expr_has_parent(inner, depth - 1)),
        Expr::Call(call) if call.name == "parent" && call.args.len() == 1 => {
            check(depth == 0 || expr_has_parent(&call.args[0], depth - 1))
        }
        Expr::Exists(exists) => check(expr_has_parent(&exists.expr, depth + 1)),
        Expr::Ref(reference) => check(field_has_parent(&reference.field, depth)),
        _ => Step::Continue,
    });
    found
}
fn field_has_parent(field: &RefField, depth: usize) -> bool {
    match field {
        RefField::Name(_) | RefField::Attribute(_) => false,
        RefField::Aggregate(aggregate) => {
            let in_query = aggregate.query.as_ref().is_some_and(|query| {
                let filter = query.filter.as_ref().and_then(|f| f.expression.as_ref());
                filter.is_some_and(|f| expr_has_parent(f, depth + 1))
                    || query.sort.iter().any(|item| field_has_parent(&item.field, depth + 1))
            });
            in_query
                || aggregate.field.as_ref().is_some_and(|f| field_has_parent(f, depth + 1))
                || aggregate.join_filters.values().any(|f| expr_has_parent(f, depth + 1))
        }
        RefField::Calculation(calculation) => {
            calculation.module.has_expression()
                && expr_has_parent(&calculation.module.expression(&calculation.context), depth)
        }
    }
}

/// Prefixes the relationship path of every ref, `exists` and call.
pub fn move_expr_to_relationship_path(expr: &Expr, path: &[Atom]) -> Expr {
    if path.is_empty() {
        return expr.clone();
    }
    let prefixed = |inner: &[Atom]| join_paths(&[path, inner]);
    expr.map(&mut |e| match e {
        Expr::Ref(r) => Some(Expr::reference(Ref {
            relationship_path: prefixed(&r.relationship_path),
            ..(**r).clone()
        })),
        // Also when it searches an unrelated resource: `parent(..)` is about the record at the path.
        Expr::Exists(exists) => Some(Expr::Exists(Arc::new(Exists {
            at_path: prefixed(&exists.at_path),
            ..(**exists).clone()
        }))),
        Expr::Call(call) => Some(Expr::Call(Arc::new(crate::expr::Call {
            relationship_path: prefixed(&call.relationship_path),
            ..(**call).clone()
        }))),
        Expr::Parent(_) => Some(e.clone()),
        _ => None,
    })
}
