//! Building of domains.

use super::entities::Completed;
use super::interfaces;
use crate::domain::{Domain, DomainDsl};
use crate::resource::sections;
use crate::{AshError, Atom, Result};

/// Validates and registers a domain, without touching its resources.
pub(crate) fn build(mut dsl: DomainDsl) -> Result<Domain> {
    sections::complete(&mut dsl.sections, None, &dsl.extensions).map_err(|(path, message)| {
        AshError::dsl(dsl.name, &path.iter().map(Atom::as_str).collect::<Vec<_>>(), message)
    })?;
    for extension in dsl.extensions.clone() {
        extension.transform_domain(&mut dsl)?;
        if let Some(authorizer) = extension.authorizer()
            && !dsl.authorizers.iter().any(|a| a.name() == authorizer.name())
        {
            dsl.authorizers.push(authorizer);
        }
    }
    let module = dsl.name;
    for reference in &mut dsl.resources {
        // Interfaces of different resources may have equal names.
        let mut completed = Completed::default();
        for interface in &mut reference.interfaces {
            completed.complete_interface(module, "resources", interface)?;
            interfaces::exclude_transformed_inputs(interface);
        }
        for interface in &mut reference.calculation_interfaces {
            completed.complete_calculation_interface(module, "resources", interface)?;
            interfaces::exclude_transformed_calculation_inputs(interface);
        }
    }
    if let Some((path, problem)) = dsl.policies.problems().into_iter().next() {
        return Err(AshError::dsl(dsl.name, path, problem));
    }
    Ok(Domain::register(dsl))
}
