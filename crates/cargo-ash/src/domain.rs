//! Changes of domains (`Ash.Domain.Igniter`).

use crate::definition::{Definition, Entry, Kind};
use crate::{Name, Project, Result, config};

/// All domains of the project.
pub fn list_domains(project: &Project) -> Result<Vec<Name>> {
    Ok(project.definitions(&[Kind::Domain])?.iter().map(Definition::full_name).collect())
}
/// Creates a domain, unless it exists, and adds it to the settings.
pub fn ensure_domain(project: &mut Project, domain: &Name) -> Result<()> {
    if project.definition(domain, &[Kind::Domain])?.is_some() {
        return Ok(());
    }
    let code = format!("domain! {{\n    pub {};\n\n    resources {{\n    }}\n}}", domain.name);
    project.add_item(&domain.module(), &["ash::prelude::*"], &code)?;
    config::add_domain(project, domain)
}

/// The entry of a resource in the `resources` section.
fn reference(project: &Project, domain: &Definition, resource: &Name) -> Option<Entry> {
    let entries = domain.entries("resources", &["resource"]);
    entries.into_iter().find(|entry| {
        let name = project.resolve(&domain.module, &entry.path());
        name.map_or_else(|| entry.path() == resource.name, |name| name == *resource)
    })
}
/// Adds a resource to the `resources` section of a domain, unless it is there.
pub fn add_resource_reference(project: &mut Project, domain: &Name, resource: &Name) -> Result<()> {
    let Some(definition) = project.definition(domain, &[Kind::Domain])? else {
        project.notice(format!(
            "Domain {domain} does not exist, so could not add `{resource}` to its resource list."
        ));
        return Ok(());
    };
    if reference(project, &definition, resource).is_some() {
        return Ok(());
    }
    let item = project.local_item(resource)?;
    let path = project.refer(&definition.module, &item)?;
    project.edit(domain, &[Kind::Domain], |text, domain| {
        domain.add_to_section(text, "resources", &format!("resource {path}"))
    })
}
/// Adds a function to the code interface of a resource in a domain, unless it is there.
pub fn add_new_code_interface(
    project: &mut Project,
    domain: &Name,
    resource: &Name,
    name: &str,
    code: &str,
) -> Result<()> {
    add_resource_reference(project, domain, resource)?;
    let Some(definition) = project.definition(domain, &[Kind::Domain])? else { return Ok(()) };
    let Some(entry) = reference(project, &definition, resource) else { return Ok(()) };
    if entry.interfaces().iter().any(|function| function.name().as_deref() == Some(name)) {
        return Ok(());
    }
    project.edit(domain, &[Kind::Domain], |text, _| entry.add_to_block(text, code))
}
/// Removes a resource from the `resources` section of a domain.
pub fn remove_resource_reference(
    project: &mut Project,
    domain: &Name,
    resource: &Name,
) -> Result<()> {
    let Some(definition) = project.definition(domain, &[Kind::Domain])? else { return Ok(()) };
    let Some(entry) = reference(project, &definition, resource) else { return Ok(()) };
    project.edit(domain, &[Kind::Domain], |text, _| entry.remove(text))
}
