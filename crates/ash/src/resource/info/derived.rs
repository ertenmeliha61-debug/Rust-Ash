//! Facts about resources that depend on others, and are therefore derived on first use.

use super::super::*;
use super::{RESERVED_NAMES, auto_types};
use crate::types;
use crate::value::{NotLoaded, NotLoadedType};
use crate::{Result, TypeRef, Value};

pub(super) fn default_fields(resource: Resource) -> IndexMap<Atom, Value> {
    let not_loaded = |field: Atom, kind| {
        Value::NotLoaded(Arc::new(NotLoaded { field, kind, resource: Some(resource) }))
    };
    let attributes = resource.attributes().iter().map(|attribute| {
        let value = match &attribute.default {
            // Defaults of embedded types are not cast while the definition is built.
            Some(DefaultValue::Value(value)) if types::embedded(&attribute.type_) => {
                types::cast_input(&attribute.type_, value.clone(), &attribute.constraints)
                    .unwrap_or_else(|_| value.clone())
            }
            Some(DefaultValue::Value(value)) => value.clone(),
            _ => Value::Nil,
        };
        (attribute.name, value)
    });
    let relationships = (resource.relationships().iter())
        .map(|r| (r.name, not_loaded(r.name, NotLoadedType::Relationship)));
    let aggregates = (resource.aggregates().iter())
        .map(|a| (a.name, not_loaded(a.name, NotLoadedType::Aggregate)));
    let calculations = (resource.dsl.calculations.iter())
        .filter(|c| c.field)
        .map(|c| (c.name, not_loaded(c.name, NotLoadedType::Calculation)));
    attributes
        .chain(relationships)
        .chain(aggregates)
        .chain(calculations)
        .filter(|(name, _)| !RESERVED_NAMES.contains(&name.as_str()))
        .collect()
}

/// Resolves the types of `get_by` arguments that depend on other resources.
pub(super) fn resolve_arguments(resource: Resource, action: &Arc<Action>) -> Arc<Action> {
    if !action.arguments.iter().any(|a| auto_types::is_auto(&a.type_)) {
        return action.clone();
    }
    let mut action = Action::clone(action);
    for argument in action.arguments.iter_mut().filter(|a| auto_types::is_auto(&a.type_)) {
        let type_ = match resource.field(argument.name) {
            Some(Field::Calculation(calculation)) => Some(calculation.type_.clone()),
            Some(Field::Aggregate(aggregate)) => {
                resource.aggregate_type(&aggregate).ok().map(|(type_, _)| type_)
            }
            _ => None,
        };
        let type_ = type_.unwrap_or_else(|| TypeRef::from("term"));
        argument.constraints = types::init(&type_, Keyword::new()).unwrap_or_default();
        argument.type_ = type_;
    }
    Arc::new(action)
}

/// The resource an aggregate runs over.
pub(super) fn aggregate_resource(resource: Resource, aggregate: &AggregateDef) -> Option<Resource> {
    match &aggregate.target {
        AggregateTarget::Relationship(path) => resource.related(path),
        AggregateTarget::Resource(unrelated) => Some(unrelated.get()),
    }
}

pub(super) fn aggregate_type(
    resource: Resource,
    aggregate: &AggregateDef,
) -> Result<(TypeRef, Keyword)> {
    let kind = &aggregate.kind;
    match kind {
        AggregateKind::Custom(type_) => {
            return Ok((type_.clone(), aggregate.constraints.clone()));
        }
        AggregateKind::Count => return Ok((TypeRef::from("integer"), Keyword::new())),
        AggregateKind::Exists => return Ok((TypeRef::from("boolean"), Keyword::new())),
        _ => {}
    }
    let field = aggregate.field.and_then(|field| {
        let related = aggregate_resource(resource, aggregate)?;
        Some((related, related.field(field)?))
    });
    let (type_, constraints) = match field {
        Some((_, Field::Attribute(a))) => (a.type_.clone(), a.constraints.clone()),
        Some((_, Field::Calculation(c))) => (c.type_.clone(), c.constraints.clone()),
        Some((related, Field::Aggregate(nested))) => aggregate_type(related, &nested)?,
        _ => {
            return Err(crate::AshError::framework(format!(
                "Must provide field type for {}",
                kind.as_str()
            )));
        }
    };
    Ok(match kind {
        AggregateKind::Avg => (TypeRef::from("float"), Keyword::new()),
        AggregateKind::List => {
            let items = Keyword::new().with("items", Value::keyword(constraints));
            (TypeRef::array(type_), items)
        }
        _ => (type_, constraints),
    })
}
