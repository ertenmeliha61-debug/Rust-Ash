//! Adds extensions to resources and domains: `cargo ash extend`.

use crate::definition::{Definition, Kind};
use crate::{Error, Item, Name, Project, Result, domain, resource};

/// What an extension is for a resource: the option of the header that it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Role {
    DataLayer,
    Authorizer,
    Notifier,
    Extension,
}
impl Role {
    fn option(self) -> &'static str {
        match self {
            Role::DataLayer => "data_layer",
            Role::Authorizer => "authorizers",
            Role::Notifier => "notifiers",
            Role::Extension => "extensions",
        }
    }
    fn of_trait(name: &str) -> Option<Role> {
        Some(match name {
            "DataLayer" => Role::DataLayer,
            "Authorizer" => Role::Authorizer,
            "Notifier" => Role::Notifier,
            "Extension" => Role::Extension,
            _ => return None,
        })
    }
}

/// The extensions that are part of Ash: short names, upstream name, role, and path.
const BUILT_IN: &[(&[&str], &str, Role, &str)] = &[
    (&["ets"], "Ash.DataLayer.Ets", Role::DataLayer, "ash::data_layer::ets::Ets"),
    (&["mnesia"], "Ash.DataLayer.Mnesia", Role::DataLayer, "ash::data_layer::mnesia::Mnesia"),
    (&["simple"], "Ash.DataLayer.Simple", Role::DataLayer, "ash::data_layer::simple::Simple"),
    (
        &["policies", "policy"],
        "Ash.Policy.Authorizer",
        Role::Authorizer,
        "ash::policy::PolicyAuthorizer",
    ),
    (&["pub_sub"], "Ash.Notifier.PubSub", Role::Notifier, "ash::notifier::pub_sub::PubSub"),
];

enum Extension {
    Embedded,
    BuiltIn(Role, &'static str),
    Other(Role, Item),
}

/// Adds extensions, given by short name or path, to resources and domains.
pub fn extend(
    project: &mut Project,
    subjects: &[Name],
    extensions: &[String],
    role: Option<Role>,
) -> Result<()> {
    for subject in subjects {
        let kinds = [Kind::Resource, Kind::Domain];
        let definition = project.definition(subject, &kinds)?.ok_or_else(|| {
            Error::new(format!("Could not find a resource or domain to extend: {subject}"))
        })?;
        let extensions: Vec<Extension> = extensions
            .iter()
            .map(|extension| find(project, definition.kind, extension, role))
            .collect::<Result<_>>()?;
        for extension in extensions {
            add(project, subject, &definition, extension)?;
        }
    }
    Ok(())
}

fn find(project: &Project, kind: Kind, given: &str, role: Option<Role>) -> Result<Extension> {
    let lowercase = given.to_lowercase();
    let short_name = lowercase.strip_prefix("ash_").unwrap_or(&lowercase);
    if short_name == "embedded" && kind == Kind::Resource {
        return Ok(Extension::Embedded);
    }
    let built_in = BUILT_IN.iter().find(|(short_names, upstream, _, path)| {
        short_names.contains(&short_name) || given == *upstream || given == *path
    });
    let found = match built_in {
        Some((_, _, role, path)) => Some(Extension::BuiltIn(*role, path)),
        None => find_item(project, given, role)?.map(|(role, item)| Extension::Other(role, item)),
    };
    match found {
        Some(Extension::BuiltIn(Role::DataLayer | Role::Notifier, _)) if kind == Kind::Domain => {
            Err(Error::new(format!("{given} is for resources, and can not extend a domain.")))
        }
        Some(extension) => Ok(extension),
        None => Err(Error::new(format!(
            "Could not find extension {given}.\n\n\
             Possible values for extensions\n\n{}\n\n\
             or the path of an extension in this package or in one of its dependencies.",
            possible_values(kind).join("\n")
        ))),
    }
}
fn possible_values(kind: Kind) -> Vec<String> {
    let built_in = BUILT_IN
        .iter()
        .filter(|(_, _, role, _)| kind == Kind::Resource || *role == Role::Authorizer)
        .map(|(short_names, ..)| short_names[0]);
    let embedded = (kind == Kind::Resource).then_some("embedded");
    built_in.chain(embedded).map(|name| format!(" * {name}")).collect()
}
/// An extension that is written in the package, whose role depends on the traits it implements, or
/// one of a dependency.
fn find_item(project: &Project, given: &str, role: Option<Role>) -> Result<Option<(Role, Item)>> {
    let item = match project.item(given) {
        Ok(Item::External(path)) => {
            return Ok(Some((role.unwrap_or(Role::Extension), Item::External(path))));
        }
        Ok(item) => item,
        Err(_) => return Ok(None),
    };
    let name = Name::parse(given, &project.crate_name)?;
    let modules = project.modules()?;
    let is_defined = modules.iter().any(|module| {
        module.items.contains(&name.name) && Name::defined_in(&module.path, &name.name) == name
    });
    if !is_defined {
        return Ok(None);
    }
    let implementations = modules.iter().flat_map(|module| &module.implementations);
    let found = implementations
        .filter(|(_, type_)| *type_ == name.name)
        .find_map(|(trait_, _)| Role::of_trait(trait_));
    Ok(Some((role.or(found).unwrap_or(Role::Extension), item)))
}

fn add(
    project: &mut Project,
    subject: &Name,
    definition: &Definition,
    extension: Extension,
) -> Result<()> {
    let (role, code) = match extension {
        Extension::Embedded => return embed(project, subject),
        Extension::BuiltIn(role, path) => (role, refer_built_in(project, definition, path)?),
        Extension::Other(role, item) => (role, project.refer(&definition.module, &item)?),
    };
    // Domains only distinguish authorizers
    let role = match (definition.kind, role) {
        (Kind::Domain, Role::Authorizer) | (Kind::Resource, _) => role,
        _ => Role::Extension,
    };
    project.edit(subject, &[definition.kind], |text, definition| match role {
        Role::DataLayer => definition.set_option(text, "data_layer", &code),
        role => definition.add_to_option(text, role.option(), &code),
    })?;
    if code.ends_with("PolicyAuthorizer") && definition.section("policies").is_none() {
        project.notice(format!(
            "Without `policies {{ .. }}`, nobody is allowed to do anything with {subject}."
        ));
    }
    Ok(())
}
/// The short name of something in Ash, if the prelude has it or if it can be imported.
fn refer_built_in(project: &mut Project, definition: &Definition, path: &str) -> Result<String> {
    let name = path.rsplit("::").next().unwrap_or(path);
    let Some(module) = project.module(&definition.module)? else { return Ok(path.to_owned()) };
    let in_prelude = ["Ets", "PolicyAuthorizer", "PubSub"].contains(&name);
    if module.has_import(path) || (in_prelude && module.has_import("ash::prelude::*")) {
        return Ok(name.to_owned());
    }
    if module.is_inline()
        || module.imports.contains_key(name)
        || module.items.iter().any(|i| i == name)
    {
        return Ok(path.to_owned());
    }
    let text = module.import(&project.read(&module.file)?, path, false);
    project.files.write(&module.file, text);
    Ok(name.to_owned())
}

/// Embedded resources are not in a domain, and have all default actions.
fn embed(project: &mut Project, name: &Name) -> Result<()> {
    let domain = resource::domain(project, name)?.or_else(|| name.parent());
    project.edit(name, &[Kind::Resource], |text, r| r.remove_option(text, "domain"))?;
    project.edit(name, &[Kind::Resource], |text, resource| {
        resource.set_option(text, "data_layer", ":embedded")
    })?;
    if let Some(domain) = domain {
        domain::remove_resource_reference(project, &domain, name)?;
    }
    project.edit(name, &[Kind::Resource], |text, resource| {
        if resource.entries("actions", &["defaults"]).is_empty() {
            let code = "defaults [:read, :destroy, create: :*, update: :*]";
            resource.add_to_section(text, "actions", code)
        } else {
            text.to_owned()
        }
    })
}
