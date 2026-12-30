//! Operations on filters.

use super::boolean::optimized;
use super::names::{Scope, no_such_field};
use super::refs::{is_predicate, list_refs, move_expr_to_relationship_path};
use super::unstable::unstable_storage_refs;
use super::{Filter, FilterInput, HydrateContext, RefTransformer};
use crate::error::{AshError, ErrorKind};
use crate::expr::{BoolOp, Operator, RefField};
use crate::process::with_stack;
use crate::resource::Filterable;
use crate::{Atom, Expr, Map, Resource, Result, Value};
use std::collections::HashMap;

impl Filter {
    /// A filter that matches everything.
    pub fn everything(resource: Resource) -> Filter {
        Filter { resource, expression: None }
    }
    /// Parses a filter written by the application.
    pub fn parse(resource: Resource, input: impl Into<FilterInput>) -> Result<Filter> {
        Filter::parse_with(resource, input, &HydrateContext::new(resource))
    }
    pub fn parse_with(
        resource: Resource,
        input: impl Into<FilterInput>,
        context: &HydrateContext,
    ) -> Result<Filter> {
        let input = input.into();
        if matches!(&input, FilterInput::Expr(expr) if expr.is_nil()) {
            return Ok(Filter::everything(resource));
        }
        if let FilterInput::Filter(Filter { expression: None, .. }) = input {
            return Ok(Filter::everything(resource));
        }
        let mut scope = Scope::new(context);
        scope.resource = scope.resource.or(Some(resource));
        scope.root = scope.root.or(Some(resource));
        // `nil == 1` is known not to match anything. It must not look like a missing filter.
        let expression = match scope.parse(&input)? {
            expression if expression.is_nil() => false.into(),
            expression => expression,
        };
        validate_references(&expression, resource)?;
        Ok(Filter { resource, expression: Some(expression) })
    }
    /// Parses untrusted input: only public fields and functions can be used. Statements that nest
    /// deeper than [`Config::max_input_depth`](crate::config::Config::max_input_depth) are refused.
    pub fn parse_input(resource: Resource, input: impl Into<FilterInput>) -> Result<Filter> {
        Filter::parse_public(resource, input.into(), None)
    }
    /// [`Filter::parse_input`] with a function that translates the names of fields.
    pub fn parse_input_with(
        resource: Resource,
        input: impl Into<FilterInput>,
        ref_transformer: RefTransformer,
    ) -> Result<Filter> {
        Filter::parse_public(resource, input.into(), Some(ref_transformer))
    }
    fn parse_public(
        resource: Resource,
        input: FilterInput,
        ref_transformer: Option<RefTransformer>,
    ) -> Result<Filter> {
        // Only the application can say that there is no filter.
        if matches!(&input, FilterInput::Expr(expr) if expr.is_nil()) {
            return Err(AshError::new(ErrorKind::InvalidFilterValue).value(Value::Nil));
        }
        if crate::nesting::is_statement_too_deep(&input) {
            return Err(AshError::new(ErrorKind::InvalidFilterValue)
                .message(crate::gettext::error_message("is nested too deeply")));
        }
        let context =
            HydrateContext { public: true, ref_transformer, ..HydrateContext::new(resource) };
        Filter::parse_with(resource, input, &context)
    }
    /// A filter for a primary key: a value for resources with a single primary key, or a map with
    /// all primary key fields or all fields of an identity.
    pub fn for_primary_key(resource: Resource, id: &Value) -> Result<Filter> {
        Filter::parse(resource, get_filter(resource, id)?)
    }

    pub fn is_empty(&self) -> bool {
        self.expression.is_none()
    }
    /// Matches nothing.
    pub fn is_false(&self) -> bool {
        self.expression.as_ref().is_some_and(Expr::is_false)
    }
    /// The filter with its expression replaced by `f` of it.
    pub fn map_expr(&self, f: impl FnOnce(&Expr) -> Expr) -> Filter {
        Filter { resource: self.resource, expression: self.expression.as_ref().map(f) }
    }

    /// Combines two filters, simplifying the result.
    pub fn add(&self, input: impl Into<FilterInput>, op: BoolOp) -> Result<Filter> {
        self.add_with(input, op, &HydrateContext::new(self.resource))
    }
    /// [`Filter::add`] with a context for resolving the names in the addition.
    pub fn add_with(
        &self,
        input: impl Into<FilterInput>,
        op: BoolOp,
        context: &HydrateContext,
    ) -> Result<Filter> {
        let addition = match input.into() {
            FilterInput::Filter(filter) => filter,
            input => Filter::parse_with(self.resource, input, context)?,
        };
        Ok(self.merge(addition, op))
    }
    /// Combines two parsed filters, simplifying the result.
    pub fn merge(&self, addition: Filter, op: BoolOp) -> Filter {
        let expression = match (&self.expression, addition.expression) {
            (Some(left), Some(right)) => Some(optimized(op, left.clone(), right)),
            (left, right) => right.or_else(|| left.clone()),
        };
        Filter { resource: self.resource, expression }
    }
    pub fn and(&self, input: impl Into<FilterInput>) -> Result<Filter> {
        self.add(input, BoolOp::And)
    }
    pub fn or(&self, input: impl Into<FilterInput>) -> Result<Filter> {
        self.add(input, BoolOp::Or)
    }

    /// Whether `candidate` can only match records that this filter matches.
    pub fn strict_subset_of(&self, candidate: &Filter) -> bool {
        self.strict_subset(candidate) == Some(true)
    }
    /// Whether `candidate` returns the same or less data than this filter. `Some(false)` when no
    /// record can match both, and `None` when it depends on the data.
    pub fn strict_subset(&self, candidate: &Filter) -> Option<bool> {
        if self.resource != candidate.resource {
            return Some(false);
        }
        let Some(filter) = &self.expression else { return Some(true) };
        let Some(candidate) = &candidate.expression else { return Some(false) };
        crate::expr::sat::includes(self.resource, filter, candidate)
    }

    /// Prefixes the relationship path of every ref.
    pub fn move_to_relationship_path(&self, path: &[Atom]) -> Filter {
        self.map_expr(|expr| move_expr_to_relationship_path(expr, path))
    }
    /// The conjunction of simple predicates that the filter consists of, the last one first. Fails
    /// for anything else.
    pub fn to_simple_filter(&self) -> Result<SimpleFilter> {
        let predicates = match &self.expression {
            Some(expression) => simple_predicates(expression, false)?,
            None => vec![],
        };
        Ok(SimpleFilter { resource: self.resource, predicates })
    }
    /// Like [`Filter::to_simple_filter`], ignoring everything that is not a simple predicate.
    pub fn to_simple_filter_lossy(&self) -> SimpleFilter {
        let predicates = self.expression.as_ref().map(|e| simple_predicates(e, true));
        let predicates = predicates.and_then(Result::ok).unwrap_or_default();
        SimpleFilter { resource: self.resource, predicates }
    }
}

/// `Ash.Filter.Simple`
#[derive(Clone, Debug, PartialEq)]
pub struct SimpleFilter {
    pub resource: Resource,
    /// Operators and functions. Negated predicates are wrapped in `Expr::Not`. A filter that
    /// matches nothing has the predicate `false`.
    pub predicates: Vec<Expr>,
}
fn simple_predicates(expr: &Expr, skip_invalid: bool) -> Result<Vec<Expr>> {
    match expr {
        Expr::Value(Value::Bool(true)) => Ok(vec![]),
        Expr::Value(Value::Bool(false)) => Ok(vec![false.into()]),
        Expr::Bool(BoolOp::And, ..) => {
            let mut predicates = vec![];
            for operand in expr.operands(BoolOp::And) {
                let mut added = simple_predicates(operand, skip_invalid)?;
                added.reverse();
                predicates.extend(added);
            }
            if predicates.iter().any(Expr::is_false) {
                return Ok(vec![false.into()]);
            }
            predicates.reverse();
            Ok(predicates)
        }
        // The negation of a conjunction is a disjunction, which is not simple.
        Expr::Not(inner) => match &**inner {
            Expr::Not(inner) => with_stack(|| simple_predicates(inner, skip_invalid)),
            inner if is_predicate(inner) => Ok(vec![expr.clone()]),
            _ if skip_invalid => Ok(vec![]),
            inner => Err(not_simple(inner)),
        },
        expr if is_predicate(expr) => Ok(vec![expr.clone()]),
        _ if skip_invalid => Ok(vec![]),
        _ => Err(not_simple(expr)),
    }
}
fn not_simple(expr: &Expr) -> AshError {
    AshError::framework(format!(
        "Invalid filter statement provided: {expr:?} while constructing a simple filter. To skip invalid statements, use `skip_invalid?: true`."
    ))
}

fn validate_references(expr: &Expr, resource: Resource) -> Result<()> {
    let refs = list_refs(expr, false, false);
    let mut errors: Vec<AshError> = vec![];
    let mut add = |error: AshError| {
        if !errors.contains(&error) {
            errors.push(error)
        }
    };
    let invalid = |name: Atom| AshError::new(ErrorKind::InvalidFilterReference).field(name);
    let mut simple_equality: HashMap<Atom, usize> = HashMap::new();
    for reference in &refs {
        let name = reference.name();
        let filterable = match &reference.field {
            RefField::Name(name) => {
                add(no_such_field(*name, resource.related(&reference.relationship_path)));
                continue;
            }
            RefField::Attribute(attribute) => attribute.filterable,
            RefField::Calculation(calculation) => calculation.filterable,
            RefField::Aggregate(aggregate) => aggregate.filterable,
        };
        match filterable {
            Filterable::Yes => {}
            Filterable::No => add(invalid(name)),
            Filterable::SimpleEquality => {
                *simple_equality.entry(name).or_default() += 1;
                if reference.simple_equality != Some(true) {
                    add(invalid(name).with("simple_equality?", true));
                }
            }
        }
    }
    for (name, count) in simple_equality {
        if count > 1 {
            add(invalid(name).with("simple_equality?", true));
        }
    }
    for reference in unstable_storage_refs(expr) {
        add(invalid(reference.name()).with("nil_check?", true));
    }
    match errors.len() {
        0 => Ok(()),
        1 => Err(errors.remove(0)),
        _ => Err(crate::error::to_error_class(errors)),
    }
}

/// The primary key filter `%{id: ..}` for a primary key value, or a map, keyword or record with the
/// primary key or the keys of an identity (`Ash.Filter.get_filter/2`).
pub fn get_filter(resource: Resource, id: &Value) -> Result<Map> {
    let invalid =
        || AshError::new(ErrorKind::InvalidPrimaryKey).resource(resource).value(id.clone());
    let has_fields = matches!(id, Value::Map(_) | Value::Keyword(_) | Value::Record(_));
    let key_filter = |field: Atom, value: &Value| {
        let value = cast_key(resource, field, value).ok_or_else(invalid)?;
        Ok(Map::new().with(field, value))
    };

    let key = resource.primary_key();
    match (key, id) {
        ([field], Value::Keyword(keyword)) if keyword.len() == 1 && keyword.0[0].0 == *field => {
            return key_filter(*field, &keyword.0[0].1);
        }
        ([field], id) if !has_fields => return key_filter(*field, id),
        _ => {}
    }
    // The tenant is not part of what identifies a record within the tenant.
    let tenant = resource.multitenancy_attribute();
    let fields: Vec<Atom> = key.iter().copied().filter(|f| Some(*f) != tenant).collect();
    if !has_fields {
        let [field] = fields[..] else { return Err(invalid()) };
        let value = cast_key(resource, field, id).filter(|v| !v.is_nil()).ok_or_else(invalid)?;
        return Ok(Map::new().with(field, value));
    }
    take_keys(resource, id, &fields, true)
        .or_else(|| {
            let mut identities = resource.identities().iter();
            identities.find_map(|i| take_keys(resource, id, &i.keys, i.nils_distinct))
        })
        .ok_or_else(invalid)
}
fn cast_key(resource: Resource, field: Atom, value: &Value) -> Option<Value> {
    let attribute = resource.attribute(field)?;
    crate::types::cast_input(&attribute.type_, value.clone(), &attribute.constraints).ok()
}
/// A filter on all of `fields`, if `values` has valid values for them. When `nil`s are distinct
/// they do not identify a record.
fn take_keys(
    resource: Resource,
    values: &Value,
    fields: &[Atom],
    nils_distinct: bool,
) -> Option<Map> {
    let mut filter = Map::new();
    for field in fields {
        let value = cast_key(resource, *field, values.get_field(*field)?)?;
        if value.is_nil() && nils_distinct {
            return None;
        }
        if value.is_nil() {
            filter.put(*field, Map::new().with("is_nil", true));
        } else {
            filter.put(*field, value);
        }
    }
    Some(filter)
}

/// The value that `attribute` must be equal to, when the expression requires that. Use it for
/// attributes that can only be filtered by simple equality, or to look up records by their key.
pub fn fetch_simple_equality_predicate(expr: &Expr, attribute: Atom) -> Option<Value> {
    let is_attribute = |e: &Expr| matches!(e, Expr::Ref(r) if r.relationship_path.is_empty() && r.name() == attribute);
    match expr {
        Expr::Bool(BoolOp::And, ..) => expr
            .operands(BoolOp::And)
            .into_iter()
            .find_map(|operand| fetch_simple_equality_predicate(operand, attribute)),
        Expr::Op(op) if op.op == Operator::Eq => match (&op.left, &op.right) {
            (left, right) if is_attribute(left) => right.to_value(),
            (left, right) if is_attribute(right) => left.to_value(),
            _ => None,
        },
        _ => None,
    }
}

/// Wraps a filter statement in a path of relationships: `%{author: %{name: ..}}`.
pub fn put_at_path(input: Map, path: &[Atom]) -> Map {
    path.iter().rev().fold(input, |inner, name| Map::new().with(*name, inner))
}
