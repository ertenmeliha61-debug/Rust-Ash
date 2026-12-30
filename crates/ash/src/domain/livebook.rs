//! Documentation of domains as Markdown, with diagrams.

use super::Domain;
use super::diagram::{
    DiagramOpts, action_inputs, camelize, mermaid_class_diagram, mermaid_er_diagram, short_module,
};
use crate::resource::{Action, Attribute};
use crate::{Resource, TypeRef};

fn resource_name(resource: Resource) -> String {
    camelize(&resource.short_name())
}
fn type_name(type_: &TypeRef) -> String {
    match type_.array_inner() {
        Some(inner) => format!("{}[]", short_module(inner.name())),
        None => short_module(type_.name()),
    }
}
fn format_description(description: Option<&str>) -> String {
    description.unwrap_or_default().trim().replace('\n', "<br />")
}
fn lines<T>(items: &[T], line: impl Fn(&T) -> String) -> String {
    items.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The documentation of several domains.
pub fn overview(domains: &[Domain]) -> String {
    let sections: String = domains.iter().map(|domain| domain_section(*domain)).collect();
    format!("# Domain Documentation\n\n{sections}\n")
}

pub fn domain_section(domain: Domain) -> String {
    let opts = DiagramOpts::default();
    let class_diagram = mermaid_class_diagram(domain, &opts);
    let er_diagram = mermaid_er_diagram(&[domain], &opts);
    let resources = domain.resources();
    let links: String = (resources.iter())
        .map(|resource| {
            let name = resource_name(*resource);
            format!("- [{name}](#{})\n", name.to_lowercase())
        })
        .collect();
    format!(
        "## Domain {domain:?}\n\n\
         ### Class Diagram\n\n```mermaid\n{}\n```\n\n\
         ### ER Diagram\n\n```mermaid\n{}\n```\n\n\
         ### Resources\n\n{links}\n{}\n",
        class_diagram.trim(),
        er_diagram.trim(),
        lines(resources, |resource| resource_section(*resource))
    )
}

pub fn resource_section(resource: Resource) -> String {
    format!(
        "### {}\n\n{}\n\n\
         #### Attributes\n\n\
         | Name | Type | Description |\n\
         | ---- | ---- | ----------- |\n{}\n\n\
         #### Actions\n\n\
         | Name | Type | Input | Description |\n\
         | ---- | ---- | ----- | ----------- |\n{}\n",
        resource_name(resource),
        resource.description().unwrap_or_default(),
        lines(resource.attributes(), attribute_row),
        lines(resource.actions(), |action| action_row(resource, action))
    )
}

fn attribute_row(attribute: &Attribute) -> String {
    format!(
        "| **{}** | {} | {} |",
        attribute.name,
        type_name(&attribute.type_),
        format_description(attribute.description.as_deref())
    )
}

fn action_row(resource: Resource, action: &Action) -> String {
    let inputs: String = (action_inputs(resource, action).iter())
        .map(|input| {
            format!(
                "<li><b>{}</b> <i>{}</i> {}</li>",
                input.name,
                type_name(&input.type_),
                format_description(input.description.as_deref())
            )
        })
        .collect();
    format!(
        "| **{}** | _{}_ | <ul>{inputs}</ul> | {} |",
        action.name,
        action.type_.as_str(),
        format_description(action.description.as_deref())
    )
}
