//! Verifiers for multitenancy, temporal resources, and the domain of a resource.

use super::Report;
use super::fields::has_stable_storage;
use crate::Domain;
use crate::config;
use crate::data_layer::Feature;
use crate::resource::*;

pub(super) fn multitenancy(resource: Resource, report: &mut Report) {
    let Some(multitenancy) = resource.multitenancy() else { return };
    match (multitenancy.strategy, multitenancy.attribute) {
        (MultitenancyStrategy::Context, _) => {
            if !resource.data_layer().can(resource, Feature::Multitenancy) {
                report.error(resource.error(
                    &["multitenancy", "strategy"],
                    "Data layer does not support multitenancy",
                ));
            }
        }
        (MultitenancyStrategy::Attribute, None) => report.error(resource.error(
            &["multitenancy", "attribute"],
            "Multitenancy strategy is `:attribute`, but no `attribute` is configured. You must set \
             the `attribute` option to the name of an attribute to use for multitenancy.",
        )),
        (MultitenancyStrategy::Attribute, Some(name)) => {
            let problem = match resource.attribute(name) {
                None => "does not exist",
                Some(attribute) if !has_stable_storage(attribute) => {
                    "has unstable storage, so the data layer cannot filter on it. Use an attribute \
                     with stable storage instead."
                }
                Some(_) => return,
            };
            report.error(resource.error(
                &["multitenancy", "attribute"],
                format!("Attribute {name} used in multitenancy configuration {problem}"),
            ));
        }
    }
}

pub(super) fn temporal(resource: Resource, report: &mut Report) {
    if resource.is_temporal() && !resource.data_layer().can(resource, Feature::Temporal) {
        report.error(
            resource
                .error(&["temporal", "strategy"], "Data layer does not support temporal resources"),
        );
    }
}

/// The domain of a resource has to accept it, and should list it.
pub(super) fn accepted_by_domain(resource: Resource, report: &mut Report) {
    let Some(domain) = resource.domain() else { return };
    if !domain.accepts(resource) {
        report.error(resource.error(
            &[],
            format!(
                "Resource {resource:?} declared that its domain is {domain:?}, but that\n\
                 domain does not accept this resource.\n\n\
                 The most likely cause for this is missing a call to `resource {resource:?}`\n\
                 in the `resources` block of {domain:?}.\n"
            ),
        ));
    }
    let config = config::get();
    if !config.validate_domain_resource_inclusion
        || !resource.dsl.validate_domain_inclusion
        || resource.is_embedded()
        || domain.allow_unregistered()
    {
        return;
    }
    let domains: Vec<Domain> =
        std::iter::once(domain).chain(config.domains.iter().map(|d| d.get())).collect();
    if !domains.iter().any(|domain| domain.resources().contains(&resource)) {
        report.warn(format!(
            "Resource {resource:?} is not present in any known domain.\n\n\
             Domains checked: {domains:?}\n\n\
             To resolve this warning, do one of the following.\n\n\
             1. Add the resource to one of your configured domains.\n\
             2. Add the option `validate_domain_inclusion?: false` to the header of the resource\n\
             3. Configure all resources not to warn, with `validate_domain_resource_inclusion`\n"
        ));
    }
}
