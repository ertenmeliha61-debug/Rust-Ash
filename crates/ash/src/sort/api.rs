//! Resolving of sorts (`Ash.Sort`).

use super::{
    Sort, SortField, SortInput, SortInputItem, SortItem, SortOrder, UntrustedSort, parse_prefix,
};
use crate::data_layer::Feature;
use crate::error::{AshError, ErrorKind};
use crate::expr::{Ref, RefField};
use crate::filter::{HydrateContext, list_refs};
use crate::query::QueryCalculation;
use crate::resource::info::Field;
use crate::resource::{Cardinality, Relationship};
use crate::types::{self, StorageStability, TypeRef};
use crate::{Atom, Expr, Keyword, Map, Resource, Result, Value, atom};
use std::sync::Arc;

/// The name of calculations that are only used to sort by.
fn anonymous() -> Atom {
    atom!("__calc__")
}

/// Resolves a sort written by the application against a resource. Fields must be sortable, and
/// calculations get their arguments. Only public fields are allowed when `context.public` is set.
pub fn parse(
    resource: Resource,
    input: impl Into<SortInput>,
    context: &HydrateContext,
) -> Result<Sort> {
    let resolver = Resolver { handler: None, public: context.public, context };
    let items = input.into().0;
    items.into_iter().map(|item| resolver.resolve(resource, item)).collect()
}
/// Parses untrusted input: a comma separated list such as `-title,+author.name`, or a list of
/// fields. Only public sortable fields can be used.
pub fn parse_input(resource: Resource, input: impl Into<UntrustedSort>) -> Result<SortInput> {
    parse_input_with(resource, input.into().0, None)
}
/// Resolves how a field of a sort string is sorted by, without its direction prefix. Return `None`
/// for fields that need no special treatment.
pub type SortHandler<'a> = &'a dyn Fn(&str) -> Option<Result<SortField>>;
/// [`parse_input`] for any form of input, with a function that handles some of the string fields,
/// for example to set the arguments of a calculation.
pub fn parse_input_with(
    resource: Resource,
    input: impl Into<SortInput>,
    handler: Option<SortHandler<'_>>,
) -> Result<SortInput> {
    let context = HydrateContext { public: true, ..HydrateContext::new(resource) };
    let resolver = Resolver { handler, public: true, context: &context };
    let items = input.into().0.into_iter().map(|item| resolver.resolve_input(resource, item));
    items.collect::<Result<_>>().map(SortInput)
}
/// Flips the direction of every field.
pub fn reverse(sort: &Sort) -> Sort {
    sort.iter()
        .map(|item| SortItem { field: item.field.clone(), order: item.order.reverse() })
        .collect()
}

fn unsortable(field: Atom, resource: Resource) -> AshError {
    let alternatives = sortable_fields(resource).into_iter().filter(|name| *name != field);
    AshError::new(ErrorKind::UnsortableField)
        .field(field)
        .resource(resource)
        .with("sortable_fields", Value::list(alternatives))
}
fn no_such_field(name: &str, resource: Resource) -> AshError {
    AshError::new(ErrorKind::NoSuchField).with("field", name).resource(resource)
}

struct Resolver<'a> {
    handler: Option<SortHandler<'a>>,
    public: bool,
    context: &'a HydrateContext,
}
impl Resolver<'_> {
    fn resolve(&self, resource: Resource, item: SortInputItem) -> Result<SortItem> {
        let item = self.resolve_input(resource, item)?;
        let field = match item.field {
            SortField::Calculation(calculation) => RefField::Calculation(calculation),
            SortField::Aggregate(aggregate) => RefField::Aggregate(aggregate),
            SortField::Name { name, .. } => {
                crate::filter::field_ref(resource, &RefField::Name(name)).field
            }
            SortField::Expr(_) | SortField::Input(_) => {
                unreachable!("resolving input leaves names, calculations and aggregates")
            }
        };
        Ok(SortItem { field, order: item.order })
    }
    /// Checks a field. The result only has names, calculations and aggregates.
    fn resolve_input(&self, resource: Resource, item: SortInputItem) -> Result<SortInputItem> {
        let mut order = item.order;
        let field = match item.field {
            SortField::Input(text) => {
                let (name, prefix) = parse_prefix(&text);
                if name.len() < text.len() {
                    order = prefix;
                }
                match self.handler.and_then(|handler| handler(name)) {
                    Some(field) => field?,
                    None => {
                        let mut path: Vec<&str> =
                            name.split('.').filter(|part| !part.is_empty()).collect();
                        let name = path.pop().unwrap_or_default();
                        self.field(resource, &path, name, &Map::new())?
                    }
                }
            }
            SortField::Name { path, name, args } => {
                let path: Vec<&str> = path.iter().map(Atom::as_str).collect();
                let field = self.field(resource, &path, &name, &args.unwrap_or_default());
                // Only names that come from outside are reported as text.
                field.map_err(|error| match error.kind() {
                    ErrorKind::NoSuchField if path.is_empty() => error.field(name),
                    _ => error,
                })?
            }
            SortField::Expr(expr) => {
                let calculation =
                    QueryCalculation::from_expr(anonymous(), expr, None, Keyword::new())?;
                SortField::Calculation(Arc::new(calculation))
            }
            SortField::Calculation(calculation) if !calculation.sortable => {
                return Err(unsortable(calculation_name(&calculation), resource));
            }
            SortField::Calculation(calculation) => SortField::Calculation(calculation),
            SortField::Aggregate(aggregate) => {
                let type_ = aggregate.type_.as_ref();
                let sortable =
                    type_.is_none_or(|t| is_type_sortable(resource, t, &aggregate.constraints));
                if !aggregate.sortable || !sortable {
                    let name = RefField::Aggregate(aggregate).name();
                    return Err(unsortable(name, resource));
                }
                SortField::Aggregate(aggregate)
            }
        };
        Ok(SortInputItem { field, order })
    }

    fn field(
        &self,
        resource: Resource,
        path: &[&str],
        name: &str,
        args: &Map,
    ) -> Result<SortField> {
        if path.is_empty() {
            return Ok(match self.sortable_field(resource, name, args)?.0 {
                RefField::Calculation(calculation) => SortField::Calculation(calculation),
                field => SortField::name(field.name()),
            });
        }
        if self.public && path.len() > crate::config::max_input_depth() {
            let name = Atom::existing(path[0]).unwrap_or_else(anonymous);
            return Err(unsortable(name, resource).with("reason", atom!("too_deep")));
        }
        let mut related = resource;
        let mut relationship_path = vec![];
        for step in path {
            let relationship = self.relationship(related, step, name)?;
            relationship_path.push(relationship.name);
            related = relationship.destination();
        }
        let (field, (type_, constraints)) = self.sortable_field(related, name, args)?;
        let reference = Expr::reference(Ref {
            resource: Some(related),
            input: true,
            ..Ref::new(field, relationship_path)
        });
        let mut calculation =
            QueryCalculation::from_expr(anonymous(), reference, Some(type_), constraints)?;
        // The related data is only visible if the actor can read it.
        calculation.authorize = true;
        Ok(SortField::Calculation(Arc::new(calculation)))
    }
    fn relationship(
        &self,
        resource: Resource,
        name: &str,
        field: &str,
    ) -> Result<&'static Arc<Relationship>> {
        let relationship = Atom::existing(name)
            .and_then(|name| resource.relationship(name))
            .filter(|r| r.public || !self.public)
            .ok_or_else(|| no_such_field(field, resource))?;
        if !relationship.sortable {
            return Err(unsortable(relationship.name, resource));
        }
        // Sorting through a to many relationship would produce a row per related record.
        if relationship.cardinality() == Cardinality::Many {
            let error = unsortable(relationship.name, resource);
            return Err(error.with("reason", atom!("to_many")));
        }
        Ok(relationship)
    }
    /// A field that can be sorted on, and its type.
    fn sortable_field(
        &self,
        resource: Resource,
        name: &str,
        args: &Map,
    ) -> Result<(RefField, (TypeRef, Keyword))> {
        let field = Atom::existing(name)
            .and_then(|name| resource.field(name))
            .filter(|f| f.is_public() || !self.public)
            .ok_or_else(|| no_such_field(name, resource))?;
        let (type_, constraints) = match &field {
            Field::Attribute(a) if a.sortable => (a.type_.clone(), a.constraints.clone()),
            Field::Aggregate(a) if a.sortable => {
                resource.aggregate_type(a).map_err(|_| unsortable(a.name, resource))?
            }
            Field::Calculation(calculation) if calculation.sortable => {
                let mut query_calculation = QueryCalculation::from_resource_calculation(
                    resource,
                    calculation,
                    args,
                    self.context.source_context.as_ref(),
                    true,
                )?;
                query_calculation.name = anonymous().into();
                let type_ = (calculation.type_.clone(), calculation.constraints.clone());
                return Ok((RefField::Calculation(Arc::new(query_calculation)), type_));
            }
            // A relationship is not sortable on its own, only through a path or an aggregate.
            field => return Err(unsortable(field.name(), resource)),
        };
        if !is_type_sortable(resource, &type_, &constraints) {
            return Err(unsortable(field.name(), resource));
        }
        Ok((RefField::Name(field.name()), (type_, constraints)))
    }
}

fn is_type_sortable(resource: Resource, type_: &TypeRef, constraints: &Keyword) -> bool {
    !types::embedded(type_)
        && types::storage_stability(type_, constraints) == StorageStability::Stable
        && crate::data_layer::can(resource, Feature::SortType(type_))
}
fn calculation_name(calculation: &QueryCalculation) -> Atom {
    calculation.calc_name.or_else(|| calculation.name.as_atom()).unwrap_or_else(anonymous)
}

/// The public fields that can be sorted on.
pub fn sortable_fields(resource: Resource) -> Vec<Atom> {
    let is_sortable = |field: &Field| match field {
        Field::Attribute(a) => is_type_sortable(resource, &a.type_, &a.constraints),
        Field::Calculation(c) => is_type_sortable(resource, &c.type_, &c.constraints),
        Field::Aggregate(a) => resource
            .aggregate_type(a)
            .is_ok_and(|(type_, constraints)| is_type_sortable(resource, &type_, &constraints)),
        Field::Relationship(_) => false,
    };
    resource
        .public_fields()
        .into_iter()
        .filter(|field| resource.sortable(field.name(), true) && is_sortable(field))
        .map(|field| field.name())
        .collect()
}

/// Refuses to sort on an expression with resolved names that uses a field or relationship that can
/// not be sorted on. `calculation` is the name of the calculation that has this expression; the
/// error is about that calculation, since what it uses may be private.
pub fn validate_expression_refs(
    resource: Resource,
    expr: &Expr,
    calculation: Option<Atom>,
) -> Result<()> {
    let expr = crate::filter::unstable::resolve_get_path_types(expr);
    let result = list_refs(&expr, false, false)
        .iter()
        .try_for_each(|reference| validate_expression_ref(resource, reference));
    name_calculation(result, calculation, resource)
}
fn validate_expression_ref(resource: Resource, reference: &Ref) -> Result<()> {
    validate_ref(resource, reference)?;
    let RefField::Calculation(calculation) = &reference.field else { return Ok(()) };
    let result = list_refs(&Expr::reference(reference.clone()), true, false)
        .iter()
        .try_for_each(|inner| validate_ref(resource, inner));
    let related = resource.related(&reference.relationship_path).unwrap_or(resource);
    name_calculation(result, calculation.calc_name, related)
}
fn validate_ref(resource: Resource, reference: &Ref) -> Result<()> {
    let mut related = resource;
    for name in &reference.relationship_path {
        let relationship =
            related.relationship(*name).ok_or_else(|| no_such_field(name, related))?;
        if !relationship.sortable {
            return Err(unsortable(*name, related));
        }
        related = relationship.destination();
    }
    let name = match &reference.field {
        RefField::Attribute(attribute) if !attribute.sortable => attribute.name,
        RefField::Calculation(calculation) if !calculation.sortable => {
            calculation_name(calculation)
        }
        RefField::Aggregate(aggregate) if !aggregate.sortable => reference.name(),
        _ => return Ok(()),
    };
    Err(unsortable(name, related))
}
fn name_calculation(result: Result<()>, name: Option<Atom>, resource: Resource) -> Result<()> {
    match (result, name) {
        (Err(error), Some(name)) if error.kind() == ErrorKind::UnsortableField => {
            Err(unsortable(name, resource).with("reason", atom!("reference")))
        }
        (result, _) => result,
    }
}

impl SortInput {
    /// A sort given as an option: a name, or a list of names, or pairs of a name or expression
    /// with a direction. The direction of a calculation can come with arguments:
    /// `full_name: {%{separator: " "}, :desc}`.
    pub fn from_value(value: &Value) -> Result<SortInput> {
        let items = match value {
            Value::Nil => vec![],
            Value::Keyword(keyword) => {
                keyword.iter().map(|(k, v)| pair(&Value::Atom(*k), v)).collect::<Result<_>>()?
            }
            Value::List(items) => items.iter().map(item).collect::<Result<_>>()?,
            Value::Str(text) => return Ok(SortInput::from(&**text)),
            value => vec![item(value)?],
        };
        Ok(SortInput(items))
    }
    /// [`SortInput::from_value`] for values that contain expressions.
    pub fn from_expr(expr: &Expr) -> Result<SortInput> {
        match expr {
            Expr::Value(value) => SortInput::from_value(value),
            Expr::List(items) => {
                let items = items.iter().map(|e| SortInput::from_expr(e).map(|sort| sort.0));
                Ok(SortInput(items.collect::<Result<Vec<_>>>()?.concat()))
            }
            Expr::Tuple(parts) if parts.len() == 2 => {
                let parts: Vec<Value> = parts.iter().map(|e| Value::expr(e.clone())).collect();
                Ok(SortInput(vec![pair(&parts[0], &parts[1])?]))
            }
            Expr::Ref(reference) => {
                let mut path = reference.relationship_path.clone();
                path.push(reference.name());
                let path: Vec<&str> = path.iter().map(Atom::as_str).collect();
                Ok(SortInput(vec![SortInputItem::from(path.join(".").as_str())]))
            }
            expr => Ok(SortInput(vec![(expr.clone(), SortOrder::Asc).into()])),
        }
    }
}
fn invalid_sort(sort: &Value) -> AshError {
    AshError::new(ErrorKind::InvalidSort).with("sort", sort)
}
fn item(value: &Value) -> Result<SortInputItem> {
    match value {
        Value::Atom(path) => {
            Ok(SortInputItem { field: SortField::at_path(path), order: SortOrder::Asc })
        }
        Value::Str(name) => Ok(SortInputItem::from(&**name)),
        Value::Tuple(parts) if parts.len() == 2 => pair(&parts[0], &parts[1]),
        Value::Expr(expr) => {
            SortInput::from_expr(expr)?.0.into_iter().next().ok_or_else(|| invalid_sort(value))
        }
        value => Err(invalid_sort(value)),
    }
}
fn pair(field: &Value, direction: &Value) -> Result<SortInputItem> {
    let order = |value: &Value| value.as_atom().and_then(|text| SortOrder::parse(&text));
    let (args, order) = match (direction, order(direction)) {
        (_, Some(order)) => (None, order),
        (Value::Atom(_), None) => {
            return Err(AshError::new(ErrorKind::InvalidSortOrder).with("order", direction));
        }
        (Value::Tuple(parts), None) if parts.len() == 2 => match order(&parts[1]) {
            Some(order) => (Some(&parts[0]), order),
            None => (Some(direction), SortOrder::Asc),
        },
        (args, None) => (Some(args), SortOrder::Asc),
    };
    let mut item = item(field)?;
    item.order = order;
    if let Some(value) = args {
        let map = match value {
            Value::Nil => Map::new(),
            Value::Map(map) => (**map).clone(),
            Value::Keyword(keyword) => Map::from(&**keyword),
            Value::List(items) if items.is_empty() => Map::new(),
            value => {
                let name = match &item.field {
                    SortField::Name { name, .. } => (*name).into(),
                    _ => field.clone(),
                };
                return Err(invalid_sort(&Value::tuple([name, value.clone()])));
            }
        };
        if let SortField::Name { args, .. } = &mut item.field {
            *args = Some(map);
        }
    }
    Ok(item)
}
