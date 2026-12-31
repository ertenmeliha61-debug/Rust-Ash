//! Changes of resources (`Ash.Resource.Igniter`).
//!
//! These functions look at *the source code* of a resource, and not at the finished definition. So
//! [`defines_attribute`] does not know about attributes that are added by an extension, only about
//! the ones that are written in the resource or in one of its fragments.

use crate::definition::{Definition, Entry, Kind};
use crate::{Name, Project, Result};

pub const ATTRIBUTES: &[&str] = &[
    "attribute",
    "uuid_primary_key",
    "integer_primary_key",
    "uuid_v7_primary_key",
    "create_timestamp",
    "update_timestamp",
];
pub const RELATIONSHIPS: &[&str] = &["has_one", "has_many", "belongs_to", "many_to_many"];
pub const ACTIONS: &[&str] = &["create", "update", "read", "destroy", "action"];

/// All resources of the project.
pub fn list_resources(project: &Project) -> Result<Vec<Name>> {
    Ok(project.definitions(&[Kind::Resource])?.iter().map(Definition::full_name).collect())
}
/// The domain in the header of a resource.
pub fn domain(project: &Project, resource: &Name) -> Result<Option<Name>> {
    let Some(definition) = project.definition(resource, &[Kind::Resource])? else {
        return Ok(None);
    };
    let path = definition.option("domain").and_then(|option| option.items().into_iter().next());
    Ok(path.and_then(|path| project.resolve(&definition.module, &path)))
}

/// Adds code to a section of a resource, which is created when it does not exist.
pub fn add_block(project: &mut Project, resource: &Name, section: &str, code: &str) -> Result<()> {
    project.edit(resource, &[Kind::Resource], |text, resource| {
        resource.add_to_section(text, section, code)
    })
}
/// Adds a bypass in front of the other policies.
pub fn add_bypass(
    project: &mut Project,
    resource: &Name,
    condition: &str,
    body: &str,
) -> Result<()> {
    let code = policy("bypass", condition, body);
    project.edit(resource, &[Kind::Resource], |text, resource| {
        match resource.entries("policies", &["policy", "bypass", "policy_group"]).first() {
            Some(first) => first.insert_before(text, &code),
            None => resource.add_to_section(text, "policies", &code),
        }
    })
}
/// Adds a policy after the other ones.
pub fn add_policy(
    project: &mut Project,
    resource: &Name,
    condition: &str,
    body: &str,
) -> Result<()> {
    add_block(project, resource, "policies", &policy("policy", condition, body))
}
fn policy(kind: &str, condition: &str, body: &str) -> String {
    format!("{kind} {condition} {{\n{}\n}}", crate::text::indented(body, "    "))
}

/// The entries of a section, also the ones in fragments.
fn entries(
    project: &Project,
    resource: &Name,
    section: &str,
    keywords: &[&str],
) -> Result<Vec<Entry>> {
    let Some(definition) = project.definition(resource, &[Kind::Resource])? else {
        return Ok(vec![]);
    };
    let mut entries = definition.entries(section, keywords);
    for path in definition.option("fragments").iter().flat_map(|option| option.items()) {
        if let Some(name) = project.resolve(&definition.module, &path)
            && let Some(fragment) = project.definition(&name, &[Kind::ResourceFragment])?
        {
            entries.extend(fragment.entries(section, keywords));
        }
    }
    Ok(entries)
}
fn defines(
    project: &Project,
    resource: &Name,
    section: &str,
    keywords: &[&str],
    name: &str,
) -> Result<bool> {
    let entries = entries(project, resource, section, keywords)?;
    Ok(entries.iter().any(|entry| entry.name().as_deref() == Some(name)))
}
pub fn defines_attribute(project: &Project, resource: &Name, name: &str) -> Result<bool> {
    if ["inserted_at", "updated_at"].contains(&name)
        && !entries(project, resource, "attributes", &["timestamps"])?.is_empty()
    {
        return Ok(true);
    }
    defines(project, resource, "attributes", ATTRIBUTES, name)
}
pub fn defines_calculation(project: &Project, resource: &Name, name: &str) -> Result<bool> {
    defines(project, resource, "calculations", &["calculate"], name)
}
pub fn defines_identity(project: &Project, resource: &Name, name: &str) -> Result<bool> {
    defines(project, resource, "identities", &["identity"], name)
}
pub fn defines_relationship(project: &Project, resource: &Name, name: &str) -> Result<bool> {
    defines(project, resource, "relationships", RELATIONSHIPS, name)
}
pub fn defines_action(project: &Project, resource: &Name, name: &str) -> Result<bool> {
    Ok(has_default_action(project, resource, name)?
        || defines(project, resource, "actions", ACTIONS, name)?)
}
/// `create`, `read`, `update`, `destroy`, or `action` for a generic one. `None` when the resource does
/// not define it.
pub fn type_of_action(project: &Project, resource: &Name, name: &str) -> Result<Option<String>> {
    if has_default_action(project, resource, name)? {
        return Ok(Some(name.to_owned()));
    }
    let actions = entries(project, resource, "actions", ACTIONS)?;
    let action = actions.into_iter().find(|action| action.name().as_deref() == Some(name));
    Ok(action.map(|action| action.keyword))
}
fn has_default_action(project: &Project, resource: &Name, type_: &str) -> Result<bool> {
    let defaults = entries(project, resource, "actions", &["defaults"])?;
    Ok(defaults.iter().any(|entry| entry.listed_names().iter().any(|name| name == type_)))
}
/// Whether there is an action of a type (`create`, `read`, ..) with `primary? true`.
pub fn has_action_with_primary(project: &Project, resource: &Name, type_: &str) -> Result<bool> {
    let actions = entries(project, resource, "actions", ACTIONS)?;
    Ok(actions.iter().any(|a| a.keyword == type_ && a.has_option("primary?", "true")))
}
/// Adds a default action of a type (`create`, `read`, ..), unless there is a primary one.
pub fn ensure_primary_action(project: &mut Project, resource: &Name, type_: &str) -> Result<()> {
    if has_default_action(project, resource, type_)?
        || has_action_with_primary(project, resource, type_)?
    {
        return Ok(());
    }
    let item = match type_ {
        "create" | "update" => format!("{type_}: :*"),
        _ => format!(":{type_}"),
    };
    project.edit(resource, &[Kind::Resource], |text, resource| {
        match resource.entries("actions", &["defaults"]).first() {
            Some(defaults) => defaults.add_to_list(text, &item),
            None => resource.add_to_section(text, "actions", &format!("defaults [{item}]")),
        }
    })
}

macro_rules! add_new {
    ($($(#[$doc:meta])* $add:ident, $defines:ident, $section:literal;)*) => {$(
        $(#[$doc])*
        pub fn $add(project: &mut Project, resource: &Name, name: &str, code: &str) -> Result<()> {
            if $defines(project, resource, name)? {
                return Ok(());
            }
            add_block(project, resource, $section, code)
        }
    )*};
}
add_new! {
    /// Adds the code to the attributes, unless there is one with this name.
    add_new_attribute, defines_attribute, "attributes";
    /// Adds the code to the calculations, unless there is one with this name.
    add_new_calculation, defines_calculation, "calculations";
    /// Adds the code to the identities, unless there is one with this name.
    add_new_identity, defines_identity, "identities";
    /// Adds the code to the actions, unless there is one with this name.
    add_new_action, defines_action, "actions";
    /// Adds the code to the relationships, unless there is one with this name.
    add_new_relationship, defines_relationship, "relationships";
}
/// Adds `created_at` and `updated_at`, unless there are timestamps.
pub fn ensure_timestamps(project: &mut Project, resource: &Name) -> Result<()> {
    let has_created_at = defines_attribute(project, resource, "inserted_at")?
        || defines_attribute(project, resource, "created_at")?;
    let has_updated_at = defines_attribute(project, resource, "updated_at")?;
    if !has_created_at {
        add_block(project, resource, "attributes", "create_timestamp :created_at")?;
    }
    if !has_updated_at {
        add_block(project, resource, "attributes", "update_timestamp :updated_at")?;
    }
    Ok(())
}
