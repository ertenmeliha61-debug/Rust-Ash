//! Verifiers for relationships.

use super::Report;
use super::fields::has_stable_storage;
use crate::data_layer::Feature;
use crate::resource::*;
use crate::{Atom, config, types};

/// Source and destination attributes should have compatible types.
pub(super) fn attributes_match(resource: Resource, report: &mut Report) {
    for relationship in resource.relationships() {
        if relationship.type_ == RelationshipType::ManyToMany
            || !relationship.validate_destination_attribute
            || relationship.through_path.is_some()
        {
            continue;
        }
        let destination = relationship.destination();
        if let Some(source) = resource.attribute(relationship.source_attribute())
            && let Some(target) = destination.attribute(relationship.destination_attribute())
            && !are_compatible(source, target)
        {
            report.warn(format!(
                "Source attribute may not be compatible with destination attribute for \
                 {resource:?}.{} to {destination:?}\n\n\
                 `source_attribute` type: `{source_type:?}`\n\
                 `destination_attribute` type: `{target_type:?}`\n\n\
                 Types are considered compatible if:\n\n\
                 1. They are exactly the same\n\
                 2. Their `storage_type` returns the same value\n\
                 3. The storage types are `:text` and `:string`\n\
                 4. The relationship has `validate_destination_attribute?` set to `false`.\n\
                 5. They are explicitly configured as compatible. To do so in this instance, add \
                 `{source_type:?}` and `{target_type:?}` to `compatible_foreign_key_types` in the \
                 configuration.\n",
                relationship.name,
                source_type = source.type_,
                target_type = target.type_,
            ));
        }
    }
}

fn are_compatible(source: &Attribute, target: &Attribute) -> bool {
    source.type_ == target.type_
        || types::storage_type(&source.type_, &source.constraints)
            == types::storage_type(&target.type_, &target.constraints)
        || config::get().compatible_foreign_key_types.iter().any(|(left, right)| {
            (source.type_ == *left && target.type_ == *right)
                || (source.type_ == *right && target.type_ == *left)
        })
}

/// Data layers join relationships by comparing stored values, which has to be possible.
pub(super) fn storage_stability(resource: Resource, report: &mut Report) {
    for relationship in resource.relationships().iter().filter(|r| !r.no_attributes) {
        let mut attributes = vec![(resource, relationship.source_attribute())];
        if relationship.type_ == RelationshipType::ManyToMany {
            let through = relationship.through();
            attributes.push((through, relationship.source_attribute_on_join_resource()));
            attributes.push((through, relationship.destination_attribute_on_join_resource()));
        }
        attributes.push((relationship.destination(), relationship.destination_attribute()));
        let unstable = attributes.into_iter().find(|(resource, name)| {
            resource.attribute(*name).is_some_and(|attribute| !has_stable_storage(attribute))
        });
        if let Some((owner, attribute)) = unstable {
            let name = relationship.name;
            report.error(resource.error(
                &["relationships", &name],
                format!(
                    "Relationship {name:?} joins on {owner:?}.{attribute}, whose storage is \
                     unstable. Join on an attribute with stable storage instead."
                ),
            ));
        }
    }
}

/// Relationships refer to attributes that exist.
pub(super) fn attributes(resource: Resource, report: &mut Report) {
    for relationship in resource.relationships() {
        if relationship.no_attributes || !relationship.validate_destination_attribute {
            continue;
        }
        if let Some(problem) = missing_attribute(resource, relationship) {
            let name = relationship.name;
            report.error(resource.error(
                &["relationships", &name],
                format!("Relationship `{name}` expects {problem}"),
            ));
        }
    }
}

fn missing_attribute(resource: Resource, relationship: &Relationship) -> Option<String> {
    let source = relationship.source_attribute();
    if resource.attribute(source).is_none() {
        return Some(format!("source attribute `{source}` to be defined"));
    }
    if relationship.type_ == RelationshipType::ManyToMany {
        let through = relationship.through();
        let source = relationship.source_attribute_on_join_resource();
        if through.attribute(source).is_none() {
            return Some(format!(
                "source attribute on resource `{source}` to be defined on {through:?}"
            ));
        }
        let destination = relationship.destination_attribute_on_join_resource();
        if through.attribute(destination).is_none() {
            return Some(format!(
                "destination attribute on join resource `{destination}` to be defined on \
                 {through:?}"
            ));
        }
    }
    let destination = relationship.destination();
    let attribute = relationship.destination_attribute();
    destination
        .attribute(attribute)
        .is_none()
        .then(|| format!("destination field `{attribute}` to be defined on {destination:?}"))
}

/// Relationships that involve temporal resources say which periods they match.
pub(super) fn temporal_keys(resource: Resource, report: &mut Report) {
    for relationship in resource.relationships() {
        if relationship.type_ == RelationshipType::ManyToMany {
            continue;
        }
        let Some(destination) = relationship.try_destination() else { continue };
        let expected = (resource.temporal_attribute(), destination.temporal_attribute());
        if expected == (None, None) || relationship.temporal_keys == Some(expected) {
            continue;
        }
        let show = |keys: (Option<Atom>, Option<Atom>)| {
            let show = |key: Option<Atom>| key.map_or("nil".into(), |key| format!("{key:?}"));
            format!("{{{}, {}}}", show(keys.0), show(keys.1))
        };
        let name = relationship.name;
        report.error(resource.error(
            &["relationships", &name],
            format!(
                "Relationship `{name}` involves a temporal resource and must set `temporal_keys \
                 {}` (got {})",
                show(expected),
                relationship.temporal_keys.map_or("nil".into(), show)
            ),
        ));
    }
}

/// `through` paths consist of relationships that exist, and lead to the declared destination.
pub(super) fn through(resource: Resource, report: &mut Report) {
    let through: Vec<(&Relationship, &[Atom])> = (resource.relationships().iter())
        .filter_map(|r| Some((r, r.through_path.as_deref().filter(|path| !path.is_empty())?)))
        .collect();
    if through.is_empty() {
        return;
    }
    if !resource.data_layer().can(resource, Feature::ThroughRelationship) {
        report.error(resource.error(
            &["relationships"],
            format!(
                "The data layer for `{resource:?}` does not support `through` relationships.\n\n\
                 Through relationships require data layer support.\n"
            ),
        ));
        return;
    }
    for (relationship, path) in through {
        if let Some(problem) = check_through(resource, relationship, path) {
            let name = relationship.name;
            report.error(resource.error(
                &["relationships", &name],
                format!("Relationship `{name}` has through path {path:?}{problem}"),
            ));
        }
    }
}

fn check_through(resource: Resource, relationship: &Relationship, path: &[Atom]) -> Option<String> {
    let mut current = resource;
    for step in path {
        let Some(step_relationship) = current.relationship(*step) else {
            return Some(format!(", but relationship `{step}` does not exist on {current:?}"));
        };
        current = step_relationship.try_destination()?;
    }
    let declared = relationship.destination.as_ref()?.get();
    (declared != current).then(|| {
        format!(" which resolves to {current:?}, but the declared destination is {declared:?}")
    })
}
