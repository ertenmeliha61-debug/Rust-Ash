//! The interpreter for expressions.

use super::loading::runtime_calculation_name;
use super::scenarios::{Binding, Bindings, RelationshipTree, related_records};
use crate::expr::function::Evaluated;
use crate::expr::{
    BoolOp, EvalOpts, Exists, FunctionExpr, Operator, OperatorExpr, Ref, RefField, TemplateOpts,
    fill_template,
};
use crate::filter::{Filter, HydrateContext, hydrate_refs};
use crate::process::with_stack;
use crate::query::{Aggregate, QueryCalculation};
use crate::temporal::AsOf;
use crate::{
    AshError, Atom, Expr, Map, Opts, Query, Record, Resource, Result, Value, atom, comparable,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::mem::Discriminant;
use std::rc::Rc;
use std::sync::Arc;

/// The value of an expression.
pub(super) enum Resolved<'a> {
    Known(Cow<'a, Value>),
    Unknown,
}
impl Resolved<'_> {
    const NIL: Resolved<'static> = Resolved::Known(Cow::Owned(Value::Nil));

    fn into_owned<'b>(self) -> Resolved<'b> {
        match self {
            Resolved::Known(value) => Resolved::Known(Cow::Owned(value.into_owned())),
            Resolved::Unknown => Resolved::Unknown,
        }
    }
}
impl<T: Into<Value>> From<T> for Resolved<'_> {
    fn from(value: T) -> Self {
        Resolved::Known(Cow::Owned(value.into()))
    }
}
impl From<Evaluated> for Resolved<'_> {
    fn from(value: Evaluated) -> Self {
        match value {
            Evaluated::Known(value) => Resolved::Known(Cow::Owned(value)),
            Evaluated::Unknown => Resolved::Unknown,
        }
    }
}

/// What refs are looked up in.
#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    pub record: Option<&'a Record>,
    /// The related records of the current scenario.
    pub bindings: Option<Bindings<'a>>,
    pub parent: Parents<'a>,
}
/// What `parent(..)` refers to.
#[derive(Clone, Copy)]
pub(super) enum Parents<'a> {
    Scope(&'a Scope<'a>),
    /// Innermost first.
    Records(&'a [Record]),
}
impl<'a> Parents<'a> {
    fn next(self) -> Option<Scope<'a>> {
        match self {
            Parents::Scope(scope) => Some(*scope),
            Parents::Records(records) => records.split_first().map(|(record, rest)| Scope {
                record: Some(record),
                bindings: None,
                parent: Parents::Records(rest),
            }),
        }
    }
    fn resources(self) -> Vec<Resource> {
        let mut resources = vec![];
        let mut parents = self;
        while let Some(scope) = parents.next() {
            resources.extend(scope.record.map(|record| record.resource));
            parents = scope.parent;
        }
        resources
    }
}

/// A related record.
enum Related<'a> {
    Found(&'a Record),
    None,
    Unknown,
}

/// A list on the right side of `in`, indexed for membership tests.
struct ValueSet {
    values: HashSet<Value>,
    /// Set when all values are of the same kind, and equality is strict for that kind. Then a value
    /// of this kind that is not in the set is not equal to any of its members.
    kind: Option<Discriminant<Value>>,
}
impl ValueSet {
    /// Lists that are shorter than this are not worth being indexed.
    const MIN_LEN: usize = 8;

    fn new(items: &[Value]) -> Self {
        let kind = |value: &Value| {
            matches!(
                value,
                Value::Str(_)
                    | Value::Int(_)
                    | Value::Atom(_)
                    | Value::Date(_)
                    | Value::DateTime(_)
                    | Value::NaiveDateTime(_)
            )
            .then(|| std::mem::discriminant(value))
        };
        let first = items.first().and_then(kind);
        ValueSet {
            values: items.iter().cloned().collect(),
            kind: first.filter(|_| items.iter().all(|item| kind(item) == first)),
        }
    }
    fn contains(&self, value: &Value) -> bool {
        self.values.contains(value)
            || (self.kind != Some(std::mem::discriminant(value))
                && self.values.iter().any(|item| comparable::equal(item, value)))
    }
}

/// Something about parts of expressions, by their address. The parts are kept alive, so that no
/// other one can get the same address.
type ByAddress<K, V> = HashMap<*const K, (Arc<K>, V)>;

/// What `parent(..)` in the expression of an unrelated `exists` was.
#[derive(Default)]
struct ParentsFound {
    any: bool,
    unknown: bool,
}

pub(super) struct Evaluator<'a> {
    unknown_on_unknown_refs: bool,
    actor: Option<&'a Value>,
    tenant: Option<&'a Value>,
    as_of: Option<&'a AsOf>,
    conflicting_upsert_values: Option<&'a Record>,
    /// Indexed lists, by the address of the operator. The operators outlive the evaluator.
    lists: HashMap<*const OperatorExpr, ValueSet>,
    /// Expressions of calculations, by the address of the calculation.
    calculations: RefCell<ByAddress<QueryCalculation, Rc<Expr>>>,
    /// Results of `exists` on unrelated resources that do not depend on the record.
    unrelated: RefCell<ByAddress<Exists, bool>>,
    /// See [`Evaluator::relationships_in`].
    trees: RefCell<ByAddress<Exists, Rc<RelationshipTree>>>,
}

impl<'a> Evaluator<'a> {
    pub(super) fn new(opts: &'a EvalOpts) -> Self {
        Evaluator {
            unknown_on_unknown_refs: opts.unknown_on_unknown_refs,
            actor: opts.actor.as_ref(),
            tenant: opts.tenant.as_ref(),
            as_of: opts.as_of.as_ref(),
            conflicting_upsert_values: opts.conflicting_upsert_values.as_ref(),
            lists: HashMap::new(),
            calculations: Default::default(),
            unrelated: Default::default(),
            trees: Default::default(),
        }
    }
    /// Prepares the long lists in an expression that is going to be evaluated for many records.
    pub(super) fn index_lists(&mut self, expr: &'a Expr) {
        expr.walk(&mut |node| {
            if let Expr::Op(op) = node
                && op.op == Operator::In
                && let Expr::Value(Value::List(items)) = &op.right
                && items.len() >= ValueSet::MIN_LEN
            {
                self.lists.insert(Arc::as_ptr(op), ValueSet::new(items));
            }
            true
        });
    }

    /// The result for something that is not loaded.
    fn missing(&self) -> Resolved<'static> {
        if self.unknown_on_unknown_refs { Resolved::Unknown } else { Resolved::NIL }
    }

    pub(super) fn resolve<'v>(&self, expr: &'v Expr, scope: &Scope<'v>) -> Result<Resolved<'v>> {
        match expr {
            Expr::Value(Value::Expr(expr)) => self.resolve(expr, scope),
            Expr::Value(value) => Ok(Resolved::Known(Cow::Borrowed(value))),
            Expr::Ref(reference) => self.resolve_ref(reference, scope),
            Expr::Op(op) => with_stack(|| self.resolve_operator(op, scope)),
            Expr::Bool(op, left, right) => {
                with_stack(|| self.resolve_combination(*op, left, right, scope))
            }
            Expr::Function(call) => with_stack(|| self.resolve_function(call, scope)),
            expr => with_stack(|| self.resolve_parts(expr, scope)),
        }
    }
    fn resolve_combination<'v>(
        &self,
        op: BoolOp,
        left: &'v Expr,
        right: &'v Expr,
        scope: &Scope<'v>,
    ) -> Result<Resolved<'v>> {
        let left = self.resolve(left, scope)?;
        match &left {
            Resolved::Known(value) if value.is_truthy() == (op == BoolOp::And) => {}
            _ => return Ok(left),
        }
        Ok(match self.resolve(right, scope)? {
            Resolved::Known(value) if !value.is_nil() => value.is_truthy().into(),
            other => other,
        })
    }
    fn resolve_parts<'v>(&self, expr: &'v Expr, scope: &Scope<'v>) -> Result<Resolved<'v>> {
        match expr {
            Expr::Not(expr) => Ok(match self.resolve(expr, scope)? {
                Resolved::Known(value) if !value.is_nil() => (!value.is_truthy()).into(),
                other => other,
            }),
            Expr::Exists(exists) => self.resolve_exists(exists, scope),
            Expr::Parent(expr) => match scope.parent.next() {
                Some(parent) => self.resolve(expr, &parent),
                None => Ok(self.missing()),
            },
            Expr::UpsertConflict(field) => match self.conflicting_upsert_values {
                Some(values) => Ok(values.value(field.name()).into()),
                None => Err(AshError::unknown(format!("{expr:?} not implemented for data source"))),
            },
            Expr::Custom(custom) => {
                self.resolve(custom.simple_expression.as_ref().unwrap_or(&custom.expression), scope)
            }
            Expr::List(items) => Ok(match self.resolve_all(items, scope)? {
                Some(items) => Value::List(items.into()).into(),
                None => Resolved::Unknown,
            }),
            Expr::Tuple(items) => Ok(match self.resolve_all(items, scope)? {
                Some(items) => Value::Tuple(items.into()).into(),
                None => Resolved::Unknown,
            }),
            Expr::Map(items) => {
                let mut map = Map::new();
                for (key, value) in items {
                    let Resolved::Known(key) = self.resolve(key, scope)? else {
                        return Ok(Resolved::Unknown);
                    };
                    let Resolved::Known(value) = self.resolve(value, scope)? else {
                        return Ok(Resolved::Unknown);
                    };
                    map.insert(key.into_owned(), value.into_owned());
                }
                Ok(map.into())
            }
            Expr::Template(_) => Ok(Resolved::Unknown),
            Expr::Call(call) => {
                Err(AshError::framework(format!("`{call:?}` was not resolved before evaluation")))
            }
            expr => self.resolve(expr, scope),
        }
    }
    /// The values of several expressions, or `None` when one is unknown.
    fn resolve_all<'v>(&self, exprs: &'v [Expr], scope: &Scope<'v>) -> Result<Option<Vec<Value>>> {
        let mut values = Vec::with_capacity(exprs.len());
        for expr in exprs {
            match self.resolve(expr, scope)? {
                Resolved::Known(value) => values.push(value.into_owned()),
                Resolved::Unknown => return Ok(None),
            }
        }
        Ok(Some(values))
    }

    fn resolve_operator<'v>(
        &self,
        op: &'v Arc<OperatorExpr>,
        scope: &Scope<'v>,
    ) -> Result<Resolved<'v>> {
        let Resolved::Known(left) = self.resolve(&op.left, scope)? else {
            return Ok(Resolved::Unknown);
        };
        if let Some(list) = self.lists.get(&Arc::as_ptr(op))
            && !crate::config::has_known_types()
        {
            return Ok(if left.is_nil() { Resolved::NIL } else { list.contains(&left).into() });
        }
        let Resolved::Known(right) = self.resolve(&op.right, scope)? else {
            return Ok(Resolved::Unknown);
        };
        Ok(op.op.cast_and_evaluate(&left, &right)?.into())
    }

    fn resolve_function<'v>(
        &self,
        call: &'v FunctionExpr,
        scope: &Scope<'v>,
    ) -> Result<Resolved<'v>> {
        if call.func.name() == atom!("if")
            && let [condition, when_true, rest @ ..] = &call.args[..]
        {
            let Resolved::Known(condition) = self.resolve(condition, scope)? else {
                return Ok(Resolved::Unknown);
            };
            return match rest.first() {
                _ if condition.is_truthy() => self.resolve(when_true, scope),
                Some(when_false) => self.resolve(when_false, scope),
                None => Ok(Resolved::NIL),
            };
        }
        if call.func.has_partial_evaluate() {
            return self.resolve_step_by_step(call.clone(), scope);
        }
        Ok(match self.resolve_all(&call.args, scope)? {
            Some(args) => call.evaluate(&args)?.into(),
            None => Resolved::Unknown,
        })
    }
    /// Resolves one argument after the other, and gives the function the chance to finish without
    /// the rest of them.
    fn resolve_step_by_step<'v>(
        &self,
        mut call: FunctionExpr,
        scope: &Scope<'_>,
    ) -> Result<Resolved<'v>> {
        loop {
            match call.func.partial_evaluate(&call)? {
                Expr::Function(next) if *next == call => call = Arc::unwrap_or_clone(next),
                other => return self.resolve_temporary(&other, scope),
            }
            let Some(index) = call.args.iter().position(Expr::is_expr) else {
                let args: Vec<Value> = call.args.iter().filter_map(Expr::to_value).collect();
                return Ok(call.evaluate(&args)?.into());
            };
            match self.resolve_temporary(&call.args[index], scope)? {
                Resolved::Known(value) => call.args[index] = Expr::Value(value.into_owned()),
                Resolved::Unknown => return Ok(Resolved::Unknown),
            }
        }
    }
    /// Resolves an expression that does not live as long as the scope.
    fn resolve_temporary<'v>(&self, expr: &Expr, scope: &Scope<'_>) -> Result<Resolved<'v>> {
        let scope: Scope<'_> = *scope;
        Ok(self.resolve(expr, &scope)?.into_owned())
    }

    fn resolve_exists<'v>(
        &self,
        exists: &'v Arc<Exists>,
        scope: &Scope<'v>,
    ) -> Result<Resolved<'v>> {
        let Some(record) = scope.record else { return Ok(self.missing()) };
        if exists.at_path.is_empty() {
            return self.exists_from(exists, record, scope);
        }
        let sources = match scope.bindings.and_then(|bindings| bindings.get(&exists.at_path)) {
            Some(Binding::Record(record)) => Some(vec![record]),
            Some(Binding::Empty) => Some(vec![]),
            Some(Binding::Nil | Binding::Unknown) if self.unknown_on_unknown_refs => None,
            Some(Binding::Nil | Binding::Unknown) => Some(vec![]),
            None => related_records(record, &exists.at_path, self.unknown_on_unknown_refs),
        };
        let Some(sources) = sources else { return Ok(Resolved::Unknown) };
        for source in sources {
            let scope = Scope { record: Some(source), bindings: None, parent: scope.parent };
            match self.exists_from(exists, source, &scope)?.into_owned() {
                Resolved::Known(found) if !found.is_truthy() => {}
                result => return Ok(result),
            }
        }
        Ok(false.into())
    }
    /// Whether anything at the path from `record` matches.
    fn exists_from<'v>(
        &self,
        exists: &'v Arc<Exists>,
        record: &'v Record,
        scope: &Scope<'v>,
    ) -> Result<Resolved<'v>> {
        if let Some(resource) = &exists.resource {
            return self.unrelated_exists(exists, resource.get(), scope);
        }
        let Some(related) = related_records(record, &exists.path, self.unknown_on_unknown_refs)
        else {
            return Ok(Resolved::Unknown);
        };
        let tree = self.relationships_in(exists);
        for related in related {
            let mut unknown = false;
            let found = if tree.is_empty() {
                let answer = self.matches_in(exists, related, None, scope)?;
                unknown = answer.is_none();
                answer.unwrap_or(false)
            } else {
                // Any of the records that the expression refers to can match, like in a filter.
                tree.any_scenario(related, &mut |bindings| {
                    let answer = self.matches_in(exists, related, Some(bindings), scope)?;
                    unknown = answer.is_none();
                    Ok(answer.map_or(Some(false), |matches| matches.then_some(true)))
                })?
            };
            if unknown {
                return Ok(Resolved::Unknown);
            }
            if found {
                return Ok(true.into());
            }
        }
        Ok(false.into())
    }
    /// Whether the expression of an `exists` is true for a related record, `None` when it is unknown.
    fn matches_in(
        &self,
        exists: &Exists,
        related: &Record,
        bindings: Option<Bindings<'_>>,
        parent: &Scope<'_>,
    ) -> Result<Option<bool>> {
        let scope = Scope { record: Some(related), bindings, parent: Parents::Scope(parent) };
        Ok(match self.resolve(&exists.expr, &scope)? {
            Resolved::Known(value) => Some(value.is_truthy()),
            Resolved::Unknown => None,
        })
    }
    /// The relationships that the expression of an `exists` refers to.
    fn relationships_in(&self, exists: &Arc<Exists>) -> Rc<RelationshipTree> {
        let mut trees = self.trees.borrow_mut();
        let (_, tree) = trees
            .entry(Arc::as_ptr(exists))
            .or_insert_with(|| (exists.clone(), Rc::new(RelationshipTree::of(&exists.expr))));
        tree.clone()
    }
    fn unrelated_exists<'v>(
        &self,
        exists: &Arc<Exists>,
        resource: Resource,
        scope: &Scope<'_>,
    ) -> Result<Resolved<'v>> {
        if let Some((_, found)) = self.unrelated.borrow().get(&Arc::as_ptr(exists)) {
            return Ok((*found).into());
        }
        let mut parents = ParentsFound::default();
        let expr = self.replace_parents(&exists.expr, scope, 0, &mut parents)?;
        if parents.unknown && self.unknown_on_unknown_refs {
            return Ok(Resolved::Unknown);
        }
        let mut depends_on_scope = parents.any;
        if let Expr::Value(value) = &expr
            && !value.is_truthy()
        {
            // A query without a filter would find everything.
            return Ok(false.into());
        }
        // Everything else counts as true, as in `exists` on related records.
        let expression = if matches!(expr, Expr::Value(_)) { true.into() } else { expr };
        // Its names are resolved. As a statement it would mean something else: a `nil` in it is unknown,
        // and not a condition that nobody has given.
        let filter = Filter { resource, expression: Some(expression) };
        let mut query = Query::new(resource).filter(filter);
        query.private.internal = true;
        let mut opts = Opts::new().authorize(false);
        opts.tenant = self.tenant.cloned();
        // Without another time, it is the one that the record was read at.
        opts.as_of = self.as_of.cloned();
        if opts.as_of.is_none()
            && let Some(read_at) = scope.record.and_then(|r| r.get_metadata(atom!("as_of")))
        {
            opts.as_of = Some(read_at.clone().into());
            depends_on_scope = true;
        }
        opts.actor = self.actor.cloned();
        let found = crate::exists(query, opts)?;
        if !depends_on_scope {
            self.unrelated.borrow_mut().insert(Arc::as_ptr(exists), (exists.clone(), found));
        }
        Ok(found.into())
    }
    /// Replaces every `parent(..)` that refers to `scope` by its value. `depth` is the number of
    /// `exists` around the expression, not counting the outermost one.
    fn replace_parents(
        &self,
        expr: &Expr,
        scope: &Scope<'_>,
        depth: usize,
        found: &mut ParentsFound,
    ) -> Result<Expr> {
        match expr {
            Expr::Parent(inner) if depth > 0 => {
                self.replace_parents(inner, scope, depth - 1, found).map(Expr::parent)
            }
            Expr::Parent(inner) => {
                found.any = true;
                Ok(match self.resolve_temporary(inner, scope)? {
                    Resolved::Known(value) => Expr::Value(value.into_owned()),
                    Resolved::Unknown => {
                        found.unknown = true;
                        Expr::Value(Value::Nil)
                    }
                })
            }
            Expr::Exists(exists) => {
                let expr = self.replace_parents(&exists.expr, scope, depth + 1, found)?;
                Ok(Expr::Exists(Arc::new(Exists { expr, ..(**exists).clone() })))
            }
            expr => {
                expr.try_map_children(&mut |child| self.replace_parents(child, scope, depth, found))
            }
        }
    }

    /// The first related record at the end of a path.
    fn related<'v>(&self, scope: &Scope<'v>, path: &[Atom]) -> Related<'v> {
        let Some(record) = scope.record else {
            return if self.unknown_on_unknown_refs { Related::Unknown } else { Related::None };
        };
        if path.is_empty() {
            return Related::Found(record);
        }
        match scope.bindings.and_then(|bindings| bindings.get(path)) {
            Some(Binding::Record(record)) => Related::Found(record),
            Some(Binding::Nil | Binding::Unknown) if self.unknown_on_unknown_refs => {
                Related::Unknown
            }
            Some(_) => Related::None,
            None => match related_records(record, path, self.unknown_on_unknown_refs) {
                Some(records) => records.first().map_or(Related::None, |r| Related::Found(r)),
                None => Related::Unknown,
            },
        }
    }
    fn resolve_ref<'v>(&self, reference: &'v Ref, scope: &Scope<'v>) -> Result<Resolved<'v>> {
        if reference.combinations {
            let value = scope.record.and_then(|record| {
                record.calculations.get_atom(reference.name()).or(record.get(reference.name()))
            });
            return Ok(value.map_or(self.missing(), |v| Resolved::Known(Cow::Borrowed(v))));
        }
        let related = self.related(scope, &reference.relationship_path);
        match &reference.field {
            RefField::Calculation(calculation) => {
                self.resolve_calculation(calculation, reference, related, scope)
            }
            RefField::Aggregate(aggregate) => {
                let is_related = !reference.relationship_path.is_empty();
                Ok(self.resolve_aggregate(aggregate, is_related, related))
            }
            field => Ok(match related {
                Related::Found(record) => match record.get(field.name()) {
                    Some(value) => self.present(value),
                    None => Resolved::NIL,
                },
                Related::None => Resolved::NIL,
                Related::Unknown => self.missing(),
            }),
        }
    }
    /// The value of a field, unless it is not loaded or hidden.
    fn present<'v>(&self, value: &'v Value) -> Resolved<'v> {
        match value {
            Value::NotLoaded(_) | Value::ForbiddenField(_) => self.missing(),
            value => Resolved::Known(Cow::Borrowed(value)),
        }
    }
    fn resolve_aggregate<'v>(
        &self,
        aggregate: &'v Aggregate,
        is_related: bool,
        related: Related<'v>,
    ) -> Resolved<'v> {
        let value = match related {
            Related::Found(record) => {
                let value = match aggregate.load {
                    Some(field) => record.get(field),
                    None => record.aggregates.get(&aggregate.name),
                };
                value.map_or(self.missing(), |value| self.present(value))
            }
            Related::None => Resolved::NIL,
            Related::Unknown => self.missing(),
        };
        // Without a related record, there is nothing that could have applied the default.
        match value {
            Resolved::Known(value) if value.is_nil() && is_related => {
                Resolved::Known(Cow::Borrowed(&aggregate.default_value))
            }
            value => value,
        }
    }

    fn resolve_calculation<'v>(
        &self,
        calculation: &'v Arc<QueryCalculation>,
        reference: &Ref,
        related: Related<'v>,
        scope: &Scope<'v>,
    ) -> Result<Resolved<'v>> {
        let record = match related {
            Related::Found(record) => Some(record),
            Related::None => return Ok(Resolved::NIL),
            // The calculation may not need the record.
            Related::Unknown => None,
        };
        if let Some(record) = record {
            let loaded = (!record.calculations.is_empty())
                .then(|| record.calculations.get(&runtime_calculation_name(calculation)))
                .flatten()
                .or_else(|| match calculation.load {
                    Some(field) => record.get(field),
                    None => record.calculations.get(&calculation.name),
                });
            if let Some(value) = loaded
                && !value.is_not_loaded()
                && !value.is_forbidden_field()
            {
                return Ok(Resolved::Known(Cow::Borrowed(value)));
            }
        }
        if calculation.module.has_expression() {
            let resource = reference.resource.or(record.map(|record| record.resource));
            let expr = self.calculation_expression(calculation, resource, scope.parent)?;
            let bindings = scope.bindings.filter(|_| reference.relationship_path.is_empty());
            let scope = Scope { record, bindings, parent: scope.parent };
            return self.resolve_temporary(&expr, &scope);
        }
        match record {
            Some(record) if !self.unknown_on_unknown_refs => {
                let values = calculation
                    .module
                    .calculate(std::slice::from_ref(record), &calculation.context)?;
                let value = values.and_then(|values| values.into_iter().next());
                Ok(value.unwrap_or(Value::Nil).into())
            }
            _ => Ok(self.missing()),
        }
    }
    /// The expression of a calculation, with its arguments filled in and its names resolved.
    fn calculation_expression(
        &self,
        calculation: &Arc<QueryCalculation>,
        resource: Option<Resource>,
        parents: Parents<'_>,
    ) -> Result<Rc<Expr>> {
        let key = Arc::as_ptr(calculation);
        if let Some((_, expr)) = self.calculations.borrow().get(&key) {
            return Ok(expr.clone());
        }
        let context = &calculation.context;
        let (actor, tenant) = (context.actor(), context.tenant());
        let expr = fill_template(
            &calculation.module.expression(context),
            &TemplateOpts {
                actor: Some(&actor),
                tenant: Some(&tenant),
                args: Some(&context.arguments),
                context: Some(&context.source_context),
                ..Default::default()
            },
        )?;
        let parent_stack = parents.resources();
        let expr = hydrate_refs(
            &expr,
            &HydrateContext {
                resource,
                root_resource: resource,
                parent_stack: parent_stack.clone(),
                source_context: Some(context.source_context.clone()),
                ..Default::default()
            },
        )?;
        let expr = match resource {
            Some(resource) if calculation.authorize => {
                crate::actions::read::related_authorization::authorize_calculation(
                    (**calculation).clone(),
                    expr,
                    resource,
                    &parent_stack,
                    None,
                )?
                .1
            }
            _ => expr,
        };
        let expr = Rc::new(expr);
        self.calculations.borrow_mut().insert(key, (calculation.clone(), expr.clone()));
        Ok(expr)
    }
}
