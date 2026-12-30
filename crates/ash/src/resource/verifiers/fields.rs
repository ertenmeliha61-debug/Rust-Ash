//! Verifiers for attributes, calculations, aggregates and identities.

use super::Report;
use crate::data_layer::Feature;
use crate::resource::info::RESERVED_NAMES;
use crate::resource::transformers::auto_types;
use crate::resource::*;
use crate::types::{self, StorageStability};
use crate::{Atom, Keyword, TypeRef};

pub(super) fn has_stable_storage(attribute: &Attribute) -> bool {
    types::storage_stability(&attribute.type_, &attribute.constraints) == StorageStability::Stable
}

/// Fields can not use the names that records use otherwise.
pub(super) fn no_reserved_field_names(resource: Resource, report: &mut Report) {
    let names = (resource.attributes().iter().map(|a| ("attributes", "", a.name)))
        .chain(
            (resource.relationships().iter()).map(|r| ("relationships", r.type_.as_str(), r.name)),
        )
        .chain(resource.dsl.calculations.iter().map(|c| ("calculations", "", c.name)))
        .chain(resource.aggregates().iter().map(|a| ("aggregates", a.kind.as_str(), a.name)));
    for (section, kind, name) in names {
        if RESERVED_NAMES.contains(&name.as_str()) {
            let path: Vec<&str> =
                [section, kind, &name].into_iter().filter(|p| !p.is_empty()).collect();
            let reserved = RESERVED_NAMES.map(Atom::new);
            report.error(resource.error(
                &path,
                format!(
                    "Field {name} is using a reserved name.\n\n\
                     Reserved field names are: {reserved:?}\n"
                ),
            ));
        }
    }
}

pub(super) fn calculations(resource: Resource, report: &mut Report) {
    for calculation in &resource.def().dsl.calculations {
        let name = calculation.name;
        for argument in calculation.arguments.iter().filter(|a| a.name == "as") {
            report.error(resource.error(
                &["calculations", &name, "argument", &argument.name],
                format!(
                    "Argument {} is reserved and cannot be used in a calculation argument.",
                    argument.name
                ),
            ));
        }
        if let Err(reason) = resource.try_calculation(name) {
            report.error(resource.error(
                &["calculations", "calculate", &name],
                format!("Failed to resolve `:auto` type for calculation `{name}`: {reason}"),
            ));
        }
        if !calculation.load.is_empty() && auto_types::expression_of(calculation).is_some() {
            let warning = resource.error(
                &["calculations", &name],
                format!(
                    "The `load` option is used on expression calculation `{name}`, but `load` only \
                     works with Rust calculations (type-based or function-based).\n\n\
                     Expression calculations automatically determine their dependencies. If you \
                     need to use the `load` option, convert this to a type that implements \
                     `Calculation`.\n"
                ),
            );
            report.warn(warning.to_string());
        }
    }
}

pub(super) fn identities(resource: Resource, report: &mut Report) {
    for identity in resource.identities() {
        let path = ["identities", &identity.name];
        for key in &identity.keys {
            match resource.attribute(*key) {
                Some(attribute) if !has_stable_storage(attribute) => report.error(resource.error(
                    &path,
                    format!(
                        "Identity keys must have stable storage, but {key:?} does not. Use a key \
                         with stable storage instead, for example an HMAC of the value."
                    ),
                )),
                None if !resource.def().calculations_by_name.contains_key(key) => {
                    report.error(resource.error(
                        &path,
                        format!(
                            "All identity keys must be attributes or calculations. Got: {key:?}"
                        ),
                    ));
                }
                _ => {}
            }
        }
    }
    for attribute in resource.attributes().iter().filter(|a| a.primary_key) {
        if !has_stable_storage(attribute) {
            let key = attribute.name;
            report.error(resource.error(
                &["attributes", &key],
                format!(
                    "Primary keys must have stable storage, but {key:?} does not. Use a key with \
                     stable storage instead."
                ),
            ));
        }
    }
}

/// Identities can only be checked with a primary read action, and when their keys are attributes.
pub(super) fn checked_identities(resource: Resource, report: &mut Report) {
    let checked: Vec<&Identity> = (resource.identities().iter())
        .filter(|i| i.eager_check_with.is_some() || i.pre_check_with.is_some())
        .collect();
    let (identities, problem) = if resource.primary_action(ActionType::Read).is_none() {
        (checked, "but the resource has no primary read action.")
    } else {
        let is_attribute = |key: &Atom| resource.attribute(*key).is_some();
        let identities =
            checked.into_iter().filter(|identity| !identity.keys.iter().all(is_attribute));
        (identities.collect(), "but not all of the `keys` are attributes.")
    };
    match &identities[..] {
        [] => {}
        [identity] => report.error(resource.error(
            &["identities", &identity.name],
            format!(
                "Identity {} is declared with `eager_check_with` or `pre_check_with` {problem}",
                identity.name
            ),
        )),
        identities => {
            let names: Vec<&str> = identities.iter().map(|i| i.name.as_str()).collect();
            report.error(resource.error(
                &["identities"],
                format!(
                    "Identities {} are declared with `eager_check_with` or `pre_check_with` \
                     {problem}",
                    names.join(",")
                ),
            ));
        }
    }
}

/// Without looking at the types of calculations, which can fail.
fn has_no_fields(resource: Resource) -> bool {
    resource.attributes().is_empty()
        && resource.relationships().is_empty()
        && resource.aggregates().is_empty()
        && resource.dsl.calculations.is_empty()
}

pub(super) fn primary_key(resource: Resource, report: &mut Report) {
    let primary_key = resource.primary_key();
    if primary_key.is_empty() {
        let is_optional = resource.is_embedded()
            || !resource.dsl.require_primary_key
            || (has_no_fields(resource)
                && resource.actions().iter().all(|a| a.type_ == ActionType::Action));
        if !is_optional {
            report.error(resource.error(
                &["attributes"],
                "Resources that have at least one non-generic action must have a primary key.\n\n\
                 use the following to disable this requirement, but understand that various\n\
                 features may not work, and this should only be done if you know what you are \
                 doing.\n\nresource {\n  require_primary_key? false\n}\n",
            ));
        }
    }
    if let [_, second, ..] = primary_key
        && !resource.data_layer().can(resource, Feature::CompositePrimaryKey)
    {
        report.error(
            resource.error(
                &["attributes", second],
                "Data layer does not support composite primary keys",
            ),
        );
    }
}

pub(super) fn selected_by_default(resource: Resource, report: &mut Report) {
    let data_layer = resource.data_layer();
    if data_layer.can(resource, Feature::Select) {
        return;
    }
    for attribute in resource.attributes().iter().filter(|a| !a.select_by_default) {
        let name = attribute.name;
        report.error(resource.error(
            &["attributes", &name],
            format!(
                "Attribute {resource:?}.{name} was marked with `select_by_default: false`,\n\
                 but the data layer {} does not support selecting attributes.\n\n\
                 This means that all attributes will always be selected.\n",
                data_layer.name()
            ),
        ));
    }
}

pub(super) fn atomic_validation_default_target_attribute(resource: Resource, report: &mut Report) {
    if let Some(name) = resource.dsl.atomic_validation_default_target_attribute
        && resource.attribute(name).is_none()
    {
        report.error(resource.error(
            &["resource", "atomic_validation_default_target_attribute"],
            format!(
                "Attribute {name:?} used for `atomic_validation_default_target_attribute` does not \
                 exist."
            ),
        ));
    }
}

/// Attributes of the types `Encrypted` and `HMAC` should use the options that keep their values
/// safe.
pub(super) fn encrypted_attributes(resource: Resource, report: &mut Report) {
    for attribute in resource.attributes() {
        let (type_, constraints) = base_type(&attribute.type_, &attribute.constraints);
        let mut warn = |problem: &str| {
            report.warn(format!("{resource:?}.{}: {problem}", attribute.name));
        };
        if type_.is("Ash.Type.Encrypted") {
            if !attribute.sensitive {
                warn(
                    "set `sensitive? true`, so the decrypted value does not show up in logs and \
                     error reports.",
                );
            }
            if attribute.public && constraints.get_bool("decrypt?") == Some(false) {
                warn(
                    "do not make the attribute public. With `decrypt?: false`, it holds the \
                     ciphertext, and an API could expose it.",
                );
            }
        } else if type_.is("Ash.Type.HMAC") && !attribute.sensitive {
            warn(
                "set `sensitive? true`. The attribute holds the original value until the record \
                 is saved.",
            );
        }
    }
}

/// The type below arrays and new types.
fn base_type(type_: &TypeRef, constraints: &Keyword) -> (TypeRef, Keyword) {
    let (type_, constraints) = types::new_type::unwrap(type_, constraints);
    match type_.array_inner() {
        None => (type_, constraints),
        Some(inner) => {
            base_type(inner, &constraints.get_keyword("items").cloned().unwrap_or_default())
        }
    }
}

/// Aggregates run over fields that exist, along relationships that the data layer can aggregate.
pub(super) fn aggregates(resource: Resource, report: &mut Report) {
    for aggregate in resource.aggregates() {
        if let Err(message) = check_aggregate_support(resource, aggregate) {
            report.error(resource.error(&["aggregates", &aggregate.name], message));
        }
        let related = match &aggregate.target {
            AggregateTarget::Relationship(path) => resource.related(path),
            AggregateTarget::Resource(resource) => Some(resource.get()),
        };
        if let (Some(field), Some(related)) = (aggregate.field, related)
            && related.attribute(field).is_none()
            && related.aggregate(field).is_none()
            && !related.def().calculations_by_name.contains_key(&field)
        {
            report.error(resource.error(
                &["aggregates", &field],
                format!(
                    "Aggregate field must be an attribute, calculation, or aggregate. Got: \
                     {field:?}"
                ),
            ));
        }
    }
}

fn check_aggregate_support(resource: Resource, aggregate: &AggregateDef) -> Result<(), String> {
    let path = match &aggregate.target {
        AggregateTarget::Relationship(path) => path,
        AggregateTarget::Resource(_) => {
            let data_layer = resource.data_layer();
            let kind = &aggregate.kind;
            return if !data_layer.can(resource, Feature::Aggregate(kind)) {
                Err(format!("data layer does not support {} aggregates", kind.as_str()))
            } else if !data_layer.can(resource, Feature::AggregateUnrelated) {
                Err("data layer does not support unrelated aggregates".into())
            } else {
                Ok(())
            };
        }
    };
    let mut current = resource;
    for name in path {
        let relationship = current.relationship(*name).ok_or_else(|| {
            format!("relationship referenced in aggregate `{current:?}.{name}` does not exist")
        })?;
        if !current.data_layer().can(current, Feature::AggregateRelationship(relationship)) {
            return Err(format!("{current:?}.{name} is not aggregatable"));
        }
        // What is wrong with the relationship is reported for the resource that has it.
        let Some(destination) = relationship.try_destination() else { return Ok(()) };
        current = destination;
    }
    Ok(())
}
