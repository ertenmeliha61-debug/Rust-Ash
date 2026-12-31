//! Adds extensions to resources and domains: `cargo ash extend`.

use crate::definition::{Definition, Kind};
use crate::{Error, Item, Name, Project, Result, dependencies, domain, resource};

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

/// An extension with a short name.
struct Known {
    short_names: &'static [&'static str],
    /// The name in Elixir.
    upstream: Option<&'static str>,
    role: Role,
    path: &'static str,
    /// The name of the section that it can not do without, and an example of it.
    section: Option<(&'static str, &'static str)>,
}
impl Known {
    const fn new(
        short_names: &'static [&'static str],
        upstream: &'static str,
        role: Role,
        path: &'static str,
    ) -> Known {
        Known { short_names, upstream: Some(upstream), role, path, section: None }
    }
    /// One that has a crate of its own.
    const fn of_crate(short_names: &'static [&'static str], path: &'static str) -> Known {
        Known { short_names, upstream: None, role: Role::Extension, path, section: None }
    }
    const fn needs(self, section: &'static str, example: &'static str) -> Known {
        Known { section: Some((section, example)), ..self }
    }
    /// The crate that has to be a dependency: `ash-jobs`.
    fn package(&self) -> Option<String> {
        let first = self.path.split("::").next().filter(|first| *first != "ash");
        first.map(|first| first.replace('_', "-"))
    }
}
const KNOWN: &[Known] = &[
    Known::new(&["ets"], "Ash.DataLayer.Ets", Role::DataLayer, "ash::data_layer::ets::Ets"),
    Known::new(
        &["mnesia"],
        "Ash.DataLayer.Mnesia",
        Role::DataLayer,
        "ash::data_layer::mnesia::Mnesia",
    ),
    Known::new(
        &["simple"],
        "Ash.DataLayer.Simple",
        Role::DataLayer,
        "ash::data_layer::simple::Simple",
    ),
    Known::new(
        &["policies", "policy"],
        "Ash.Policy.Authorizer",
        Role::Authorizer,
        "ash::policy::PolicyAuthorizer",
    ),
    Known::new(
        &["pub_sub"],
        "Ash.Notifier.PubSub",
        Role::Notifier,
        "ash::notifier::pub_sub::PubSub",
    ),
    Known::of_crate(&["api", "expose"], "ash_api::Expose").needs("api", "api { actions [:read] }"),
    Known::of_crate(&["jobs"], "ash_jobs::Jobs"),
    Known::of_crate(&["cache", "cached"], "ash_cache::Cached"),
    Known::of_crate(&["limits", "limited"], "ash_limits::Limited"),
    Known::of_crate(&["history"], "ash_data::History"),
    Known::of_crate(&["archive"], "ash_data::Archive"),
    Known::of_crate(&["states"], "ash_data::States").needs(
        "states",
        "states { field :status  initial :open  transition :close, from: :open, to: :closed }",
    ),
    Known::of_crate(&["search"], "ash_data::Search").needs("search", "search { fields [:name] }"),
    Known::of_crate(&["auth"], "ash_auth::Auth")
        .needs("auth", "auth { password identity: :email }"),
    Known::of_crate(&["mails"], "ash_messages::Mails"),
    Known::of_crate(&["webhooks"], "ash_messages::Webhooks"),
];

enum Extension {
    Embedded,
    Known(&'static Known),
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
    let known = KNOWN.iter().find(|known| {
        known.short_names.contains(&short_name)
            || known.upstream == Some(given)
            || given == known.path
    });
    let found = match known {
        Some(known) => Some(Extension::Known(known)),
        None => find_item(project, given, role)?.map(|(role, item)| Extension::Other(role, item)),
    };
    match found {
        Some(Extension::Known(known)) if kind == Kind::Domain && known.role != Role::Authorizer => {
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
    let known = KNOWN
        .iter()
        .filter(|known| kind == Kind::Resource || known.role == Role::Authorizer)
        .map(|known| known.short_names[0]);
    let embedded = (kind == Kind::Resource).then_some("embedded");
    known.chain(embedded).map(|name| format!(" * {name}")).collect()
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
    let mut section = None;
    let (role, code) = match extension {
        Extension::Embedded => return embed(project, subject),
        Extension::Known(known) => {
            if let Some(package) = known.package() {
                dependencies::add_crate(project, &package)?;
            }
            section = known.section;
            (known.role, refer_known(project, definition, known.path)?)
        }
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
    if let Some((section, example)) = section
        && definition.section(section).is_none()
    {
        project.notice(format!("{subject} needs a section for that, such as `{example}`."));
    }
    Ok(())
}
/// The short name of an extension, if the prelude has it or if it can be imported.
fn refer_known(project: &mut Project, definition: &Definition, path: &str) -> Result<String> {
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
