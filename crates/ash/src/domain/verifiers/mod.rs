//! Domain verifiers.

mod resources;

use super::Domain;
use crate::resource::verifiers::Report;
use crate::{Resource, Result};
use std::sync::atomic::{AtomicBool, Ordering};

const BUILT_IN: &[fn(Domain, &mut Report)] = &[
    resources::no_embeds,
    resources::related_resources,
    resources::code_interfaces,
    resources::policies,
    resources::is_configured,
    crate::resource::verifiers::names::actions_of_domain,
];

fn run(domain: Domain) -> Report {
    let mut report = Report::default();
    for verify in BUILT_IN {
        verify(domain, &mut report);
    }
    for extension in &domain.dsl.extensions {
        if let Err(error) = extension.verify_domain(domain) {
            report.error(error);
        }
    }
    report
}

impl Domain {
    /// What the verifiers have to say about the domain itself. They run once.
    pub fn verification(&self) -> &'static Report {
        let verified = &self.def().verified;
        if verified.get().is_none() {
            let _ = verified.set(run(*self));
        }
        verified.get().expect("it was just set")
    }
    /// Checks the domain and all of its resources.
    pub fn verify(&self) -> Result<()> {
        let mut report = self.verification().clone();
        for resource in self.resources() {
            report.errors.extend(resource.verification().errors.iter().cloned());
        }
        report.into_result(self.name())
    }
}

/// Verifies a domain and its resources, or a resource without a domain, the first time that it is
/// used, and logs the problems as warnings. Called by every action.
pub(crate) fn verify_on_first_use(domain: Option<Domain>, resource: Resource) {
    if let Some(domain) = domain
        && is_first_use(&domain.def().used)
    {
        domain.verification().log();
        for resource in domain.resources() {
            verify_resource_on_first_use(*resource);
        }
    }
    verify_resource_on_first_use(resource);
}
fn verify_resource_on_first_use(resource: Resource) {
    if is_first_use(&resource.def().lazy.used) {
        resource.verification().log();
    }
}
fn is_first_use(used: &AtomicBool) -> bool {
    !used.load(Ordering::Relaxed) && !used.swap(true, Ordering::Relaxed)
}
