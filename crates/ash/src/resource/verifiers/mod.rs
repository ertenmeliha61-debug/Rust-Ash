//! Verifiers: checks that may look at other resources.
//!
//! They run on [`Resource::verify`] and [`Domain::verify`](crate::Domain::verify), which suit
//! tests, and once when a domain is first used by an action. Problems are then logged as warnings.

mod actions;
mod extensions;
mod fields;
pub(crate) mod interfaces;
pub(crate) mod names;
mod relationships;
mod signals;
mod tenancy;
mod validations;

use super::{AggregateTarget, Resource, ResourceRef};
use crate::config::{self, LogLevel};
use crate::{AshError, Atom, Domain, DomainRef, ErrorKind, Result};

/// Checks a finished definition.
pub trait Verifier: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    fn verify(&self, resource: Resource) -> Result<()>;
    /// Problems that should be fixed, but do not make the definition invalid.
    fn warnings(&self, _resource: Resource) -> Vec<String> {
        vec![]
    }
}

/// What the verifiers found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub errors: Vec<AshError>,
    pub warnings: Vec<String>,
}
impl Report {
    pub fn error(&mut self, error: AshError) {
        self.errors.push(error);
    }
    pub fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }
    /// The errors as a single one of kind [`InvalidDsl`](ErrorKind::InvalidDsl).
    pub(crate) fn into_result(self, module: Atom) -> Result<()> {
        let mut errors = self.errors;
        match errors.len() {
            0 => Ok(()),
            1 => Err(errors.remove(0)),
            _ => {
                let mut error = AshError::new(ErrorKind::InvalidDsl).with("module", module);
                error.data_mut().errors = errors;
                Err(error)
            }
        }
    }
    pub(crate) fn log(&self) {
        for error in &self.errors {
            config::log(LogLevel::Warn, &error.to_string());
        }
        for warning in &self.warnings {
            config::log(LogLevel::Warn, warning);
        }
    }
}

const BUILT_IN: &[fn(Resource, &mut Report)] = &[
    relationships::attributes_match,
    fields::encrypted_attributes,
    relationships::storage_stability,
    fields::calculations,
    fields::identities,
    actions::primary_read,
    fields::selected_by_default,
    actions::filter_expressions,
    fields::aggregates,
    relationships::attributes,
    relationships::through,
    fields::no_reserved_field_names,
    actions::accept,
    validations::attributes_and_arguments,
    actions::types_supported,
    fields::checked_identities,
    actions::managed_relationships,
    tenancy::multitenancy,
    tenancy::temporal,
    relationships::temporal_keys,
    fields::primary_key,
    fields::atomic_validation_default_target_attribute,
    tenancy::accepted_by_domain,
    actions::atomicity,
    extensions::implementation_inputs,
    interfaces::arguments,
    signals::listeners,
    signals::emits,
    extensions::policies,
    extensions::pub_sub,
    names::expressions,
    names::steps,
    names::policies,
];

/// The names of resources and domains the definition refers to that were not built yet.
fn unresolved_references(resource: Resource) -> Vec<Atom> {
    let resources = (resource.relationships().iter())
        .flat_map(|relationship| [relationship.destination, relationship.through])
        .flatten()
        .chain(resource.aggregates().iter().filter_map(|aggregate| match aggregate.target {
            AggregateTarget::Resource(target) => Some(target),
            AggregateTarget::Relationship(_) => None,
        }));
    let mut names: Vec<Atom> = resources
        .filter_map(|reference| match reference {
            ResourceRef::Named(name) if reference.try_get().is_none() => Some(name),
            _ => None,
        })
        .collect();
    if let Some(DomainRef::Named(name)) = resource.dsl.domain
        && Domain::lookup(name).is_none()
    {
        names.push(name);
    }
    names.sort();
    names.dedup();
    names
}

fn run(resource: Resource) -> Report {
    let mut report = Report::default();
    let unresolved = unresolved_references(resource);
    if !unresolved.is_empty() {
        let message = format!("refers to resources or domains that do not exist: {unresolved:?}");
        report.error(resource.error(&[], message));
        return report;
    }
    for verify in BUILT_IN {
        verify(resource, &mut report);
    }
    let data_layer = resource.data_layer().verifiers();
    let extensions = resource.dsl.extensions.iter().flat_map(|e| e.verifiers());
    for verifier in data_layer.into_iter().chain(extensions) {
        if let Err(error) = verifier.verify(resource) {
            report.error(error);
        }
        report.warnings.extend(verifier.warnings(resource));
    }
    report
}

impl Resource {
    /// What the verifiers have to say about this resource. They run once.
    pub fn verification(&self) -> &'static Report {
        let verified = &self.def().lazy.verified;
        if verified.get().is_none() {
            // Not inside of `get_or_init`, in case a verifier ends up here again.
            let _ = verified.set(run(*self));
        }
        verified.get().expect("it was just set")
    }
    /// Checks everything about the definition that depends on other resources.
    pub fn verify(&self) -> Result<()> {
        self.verification().clone().into_result(self.name())
    }
}
