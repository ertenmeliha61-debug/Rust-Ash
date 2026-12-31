//! Transformers for attributes.

use super::super::*;
use crate::types;
use crate::{Result, TypeRef, Value, kw};
use std::collections::HashSet;

/// Adds or checks the period attribute of a temporal resource, and adds its `recorded_at`
/// attribute when it names one that is not declared.
pub(super) fn add_period_attribute(dsl: &mut ResourceDsl) -> Result<()> {
    let Some(temporal) = dsl.temporal.clone() else { return Ok(()) };
    let name = temporal.attribute;
    match dsl.attributes.iter().position(|a| a.name == name) {
        None => dsl.attributes.push(Attribute {
            allow_nil: false,
            generated: true,
            always_select: true,
            constraints: kw! {
                inner_type: Value::Type(TypeRef::from("utc_datetime_usec")),
                lower: kw! { "inclusive?": true },
                upper: kw! { "inclusive?": false }
            },
            ..Attribute::new(name, "range")
        }),
        Some(index) => {
            if let Err(message) = check_period(&dsl.attributes[index]) {
                return Err(dsl.error(&["attributes", &name], message));
            }
            // The period is part of the identity of a version, so it is always selected.
            let attribute = &mut dsl.attributes[index];
            attribute.generated = true;
            attribute.always_select = true;
        }
    }
    if let Some(name) = temporal.recorded_at
        && !dsl.attributes.iter().any(|a| a.name == name)
    {
        dsl.attributes.push(Attribute {
            allow_nil: false,
            writable: false,
            default: Some(DefaultValue::utc_now()),
            update_default: Some(DefaultValue::utc_now()),
            ..Attribute::new(name, "utc_datetime_usec")
        });
    }
    Ok(())
}

fn check_period(attribute: &Attribute) -> Result<(), String> {
    let name = attribute.name;
    let constraints = &attribute.constraints;
    if !attribute.type_.is("Ash.Type.Range") {
        return Err(format!(
            "Expected the attribute {name} to be an `Ash.Type.Range`, since it is this \
             resource's period. Got {:?}.\n",
            attribute.type_
        ));
    }
    if !has_datetime_bounds(attribute) {
        return Err(format!(
            "Expected the attribute {name} to be a range over datetimes, i.e \
             `inner_type: :utc_datetime_usec`, `:utc_datetime` or `:datetime`, since it is this \
             resource's period. Got {:?}.\n",
            constraints.fetch("inner_type")
        ));
    }
    let bound = |side: &str, option: &str| match constraints.get(side) {
        Some(bound) => bound.field(option),
        None => Value::Nil,
    };
    let (lower, upper) = (bound("lower", "inclusive?"), bound("upper", "inclusive?"));
    if (&lower, &upper) != (&Value::Bool(true), &Value::Bool(false)) {
        let got = if lower.is_nil() && upper.is_nil() {
            "It constrains neither bound".to_string()
        } else {
            format!("Got lower inclusive? {lower:?}, upper {upper:?}")
        };
        return Err(format!(
            "Expected the attribute {name} to constrain its bounds to \
             `lower: [inclusive?: true], upper: [inclusive?: false]`. Periods must all take one \
             form for adjacent ones to meet without overlapping or leaving a gap. {got}.\n"
        ));
    }
    if attribute.allow_nil {
        return Err(format!(
            "Expected the attribute {name} not to be `allow_nil? true`. A record of a \
             temporal resource is valid over some period, and one valid over no period cannot be \
             read at any point in time.\n"
        ));
    }
    if !bound("lower", "limit").is_nil() || !bound("upper", "limit").is_nil() {
        return Err(format!(
            "Expected the attribute {name} not to declare a `limit:` on its bounds, since \
             it is this resource's period.\n"
        ));
    }
    if !constraints.fetch("resolution").is_nil() {
        return Err(format!(
            "Expected the attribute {name} not to declare a `resolution:`, since it is \
             this resource's period.\n"
        ));
    }
    Ok(())
}

fn has_datetime_bounds(attribute: &Attribute) -> bool {
    let inner = match attribute.constraints.get("inner_type") {
        Some(Value::Type(inner)) => Some(inner.clone()),
        Some(other) => other.as_text().and_then(types::get_type),
        None => None,
    };
    let Some(mut inner) = inner else { return false };
    while let Some(new_type) = inner.module().and_then(|m| m.new_type()) {
        inner = new_type.subtype_of();
    }
    ["Ash.Type.DateTime", "Ash.Type.UtcDatetime", "Ash.Type.UtcDatetimeUsec"]
        .iter()
        .any(|name| inner.is(name))
}

/// Creates the attributes of `belongs_to` relationships with `define_attribute? true`.
pub(super) fn add_belongs_to_attributes(dsl: &mut ResourceDsl) -> Result<()> {
    let mut names: HashSet<Atom> = dsl.attributes.iter().map(|a| a.name).collect();
    for relationship in &dsl.relationships {
        if relationship.type_ != RelationshipType::BelongsTo || !relationship.define_attribute {
            continue;
        }
        let source = relationship.source_attribute();
        if !names.insert(source) {
            continue;
        }
        if relationship.primary_key && relationship.allow_nil {
            let name = relationship.name;
            return Err(dsl.error(
                &["relationships", &name],
                format!(
                    "Could not create attribute for belongs_to {name}: \"Relationship cannot be a \
                     primary key unless it is also marked as `allow_nil? false`\""
                ),
            ));
        }
        dsl.attributes.push(Attribute {
            allow_nil: relationship.allow_nil,
            writable: relationship.attribute_writable.unwrap_or(relationship.writable),
            public: relationship.attribute_public.unwrap_or(relationship.public),
            always_select: relationship.attribute_always_select,
            primary_key: relationship.primary_key,
            labels: relationship.labels.of_key(),
            ..Attribute::new(source, relationship.attribute_type.clone())
        });
    }
    Ok(())
}

pub(super) fn check_primary_key(dsl: &mut ResourceDsl) -> Result<()> {
    match dsl.attributes.iter().find(|a| a.primary_key && a.allow_nil) {
        None => Ok(()),
        Some(attribute) => Err(dsl.error(
            &["attributes"],
            format!(
                "Primary keys must not be allowed to be nil.\n\n\
                 The attribute `{}` is set as a primary key and allows nil values.\n",
                attribute.name
            ),
        )),
    }
}

pub(super) fn require_unique_field_names(dsl: &mut ResourceDsl) -> Result<()> {
    let names: Vec<Atom> = (dsl.attributes.iter().map(|f| f.name))
        .chain(dsl.relationships.iter().map(|f| f.name))
        .chain(dsl.calculations.iter().map(|f| f.name))
        .chain(dsl.aggregates.iter().map(|f| f.name))
        .collect();
    let mut seen = HashSet::new();
    match names.iter().find(|name| !seen.insert(**name)) {
        None => Ok(()),
        Some(duplicate) => {
            let count = names.iter().filter(|name| *name == duplicate).count();
            Err(dsl.error(
                &[],
                format!(
                    "There are {count} fields(attributes, calculations, aggregates, and \
                     relationships) that share the name `{duplicate}`\n"
                ),
            ))
        }
    }
}
