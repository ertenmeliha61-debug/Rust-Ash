//! Mermaid diagrams of domains.
//!
//! Relationships only go one way and can be asymmetric, which Mermaid does not support. The
//! diagrams only show which resources are related, since anything else gets hard to read quickly.

use super::Domain;
use crate::resource::{Action, ActionType, Relationship};
use crate::{Atom, Resource, TypeRef};
use std::fmt::Write;

/// How a diagram looks.
#[derive(Clone, Debug)]
pub struct DiagramOpts {
    pub indent: String,
    pub show_private: bool,
    /// Show full names instead of short ones.
    pub full_names: bool,
}
impl Default for DiagramOpts {
    fn default() -> Self {
        DiagramOpts { indent: "    ".into(), show_private: false, full_names: false }
    }
}

/// Actions with more inputs than this are abbreviated.
const ARGUMENT_PRINT_LIMIT: usize = 4;

impl DiagramOpts {
    fn name(&self, name: Atom, short_name: Atom) -> String {
        if self.full_names { name.to_string() } else { camelize(&short_name) }
    }
    fn resource_name(&self, resource: Resource) -> String {
        self.name(resource.name(), resource.short_name())
    }
    fn domain_name(&self, domain: Domain) -> String {
        self.name(domain.name(), domain.short_name())
    }
    fn type_name(&self, type_: &TypeRef) -> String {
        if self.full_names { type_.name().to_string() } else { short_module(type_.name()) }
    }
    /// `String[]` for arrays.
    fn class_type(&self, type_: &TypeRef) -> String {
        match type_.array_inner() {
            Some(inner) => format!("{}[]", self.type_name(inner)),
            None => self.type_name(type_),
        }
    }
    fn is_shown(&self, public: bool) -> bool {
        public || self.show_private
    }
    /// The name and type of every attribute and calculation.
    fn fields(&self, resource: Resource) -> Vec<(Atom, &'static TypeRef)> {
        let attributes = resource.attributes().iter().filter(|a| self.is_shown(a.public));
        let calculations = resource.calculations().iter().filter(|c| self.is_shown(c.public));
        (attributes.map(|a| (a.name, &a.type_)))
            .chain(calculations.map(|c| (c.name, &c.type_)))
            .collect()
    }
    /// The name and type of every aggregate, in the form that suits both kinds of diagrams.
    fn aggregates(&self, resource: Resource) -> Vec<String> {
        let aggregates = resource.aggregates().iter().filter(|a| self.is_shown(a.public));
        aggregates
            .filter_map(|aggregate| {
                let (type_, _) = resource.aggregate_type(aggregate).ok()?;
                Some(format!("{} {}", er_type(self, &type_), aggregate.name))
            })
            .collect()
    }
    fn relationships(&self, resource: Resource) -> impl Iterator<Item = &'static Relationship> {
        resource.relationships().iter().filter(|r| r.public || self.show_private)
    }
}

/// `user_profile` becomes `UserProfile`.
pub(crate) fn camelize(name: &str) -> String {
    name.split('_')
        .flat_map(|part| {
            let mut chars = part.chars();
            chars.next().into_iter().flat_map(char::to_uppercase).chain(chars)
        })
        .collect()
}
/// The last segment of the name of a module.
pub(super) fn short_module(name: Atom) -> String {
    name.as_str().rsplit(['.', ':']).next().unwrap_or_default().to_string()
}

/// The pairs of related resources.
fn connections(domain: Domain) -> Vec<(Resource, Resource)> {
    let mut pairs: Vec<(Resource, Resource)> = (domain.resources().iter())
        .flat_map(|resource| {
            resource.relationships().iter().map(|relationship| {
                let destination = relationship.destination();
                (*resource.min(&destination), *resource.max(&destination))
            })
        })
        .collect();
    pairs.sort();
    pairs.dedup();
    pairs
}

/// An entity relationship diagram. Shows public attributes, calculations and aggregates, unless
/// told otherwise.
pub fn mermaid_er_diagram(domains: &[Domain], opts: &DiagramOpts) -> String {
    let indent = &opts.indent;
    let short = DiagramOpts { full_names: false, ..opts.clone() };
    let mut out = String::from("erDiagram\n");
    for domain in domains {
        for resource in domain.resources() {
            let fields = opts.fields(*resource);
            let fields =
                fields.iter().map(|(name, type_)| format!("{} {name}", er_type(&short, type_)));
            let lines: Vec<String> = fields
                .chain(short.aggregates(*resource))
                .map(|line| format!("{indent}{indent}{line}"))
                .collect();
            _ = writeln!(out, "{indent}{:?} {{", opts.resource_name(*resource));
            _ = writeln!(out, "{}\n{indent}}}", lines.join("\n"));
        }
        let lines: Vec<String> = (connections(*domain).into_iter())
            .map(|(from, to)| {
                let (from, to) = (opts.resource_name(from), opts.resource_name(to));
                format!("{indent}{from:?} ||--|| {to:?} : \"\"")
            })
            .collect();
        _ = write!(out, "\n{}\n", lines.join("\n"));
    }
    out
}

/// `ArrayOfString` for arrays, since brackets are not allowed.
fn er_type(opts: &DiagramOpts, type_: &TypeRef) -> String {
    match type_.array_inner() {
        Some(inner) => format!("ArrayOf{}", er_type(opts, inner)),
        None => opts.type_name(type_),
    }
}

/// A class diagram of a domain. Shows actions, and public attributes, calculations, aggregates and
/// relationships, unless told otherwise.
pub fn mermaid_class_diagram(domain: Domain, opts: &DiagramOpts) -> String {
    let classes: String = domain.resources().iter().map(|r| class(*r, None, opts)).collect();
    format!("classDiagram\n{classes}\n{}\n", class_connections(domain, opts).join("\n"))
}

/// A class diagram of several domains. Classes say which domain they belong to.
pub fn mermaid_class_diagram_of(domains: &[Domain], opts: &DiagramOpts) -> String {
    let names: Vec<String> =
        domains.iter().map(|d| format!("{}{}", opts.indent, opts.domain_name(*d))).collect();
    let classes: String = (domains.iter())
        .flat_map(|domain| domain.resources().iter().map(|r| class(*r, Some(*domain), opts)))
        .collect();
    let connections: Vec<String> =
        domains.iter().flat_map(|domain| class_connections(*domain, opts)).collect();
    format!("classDiagram\n{}\n{classes}\n{}\n", names.join("\n"), connections.join("\n"))
}

fn class_connections(domain: Domain, opts: &DiagramOpts) -> Vec<String> {
    (connections(domain).into_iter())
        .map(|(from, to)| {
            let (from, to) = (opts.resource_name(from), opts.resource_name(to));
            format!("{}{from} -- {to}", opts.indent)
        })
        .collect()
}

fn class(resource: Resource, domain: Option<Domain>, opts: &DiagramOpts) -> String {
    let mut lines: Vec<String> = vec![];
    lines.extend(domain.map(|domain| format!("Domain: {}", opts.domain_name(domain))));
    let fields = opts.fields(resource);
    lines.extend(fields.iter().map(|(name, type_)| format!("{} {name}", opts.class_type(type_))));
    lines.extend(opts.aggregates(resource));
    lines.extend(opts.relationships(resource).map(|relationship| {
        let destination = opts.resource_name(relationship.destination());
        let brackets = if relationship.is_many() { "[]" } else { "" };
        format!("{destination}{brackets} {}", relationship.name)
    }));
    lines
        .extend((resource.actions().iter()).map(|action| {
            format!("{}({})", action.name, action_signature(resource, action, opts))
        }));

    let indent = &opts.indent;
    let mut out = format!("{indent}class {} {{\n", opts.resource_name(resource));
    for line in lines {
        _ = writeln!(out, "{indent}{indent}{line}");
    }
    _ = writeln!(out, "{indent}}}");
    out
}

fn action_signature(resource: Resource, action: &Action, opts: &DiagramOpts) -> String {
    let inputs = action_inputs(resource, action);
    let mut shown: Vec<String> = (inputs.iter().take(ARGUMENT_PRINT_LIMIT))
        .map(|input| format!("{} {}", opts.class_type(&input.type_), input.name))
        .collect();
    if inputs.len() > ARGUMENT_PRINT_LIMIT {
        shown.push("...".into());
    }
    shown.join(", ")
}

pub(super) struct ActionInputInfo {
    pub name: Atom,
    pub type_: TypeRef,
    pub description: Option<String>,
}
/// The arguments and accepted attributes of an action.
pub(super) fn action_inputs(resource: Resource, action: &Action) -> Vec<ActionInputInfo> {
    let mut inputs: Vec<ActionInputInfo> = (action.arguments.iter())
        .map(|argument| ActionInputInfo {
            name: argument.name,
            type_: argument.type_.clone(),
            description: argument.description.clone(),
        })
        .collect();
    let has_accept = match action.type_ {
        ActionType::Create | ActionType::Update => true,
        ActionType::Destroy => action.soft,
        ActionType::Read | ActionType::Action => false,
    };
    let accepted = if has_accept { action.accepted() } else { &[] };
    for attribute in accepted.iter().filter_map(|name| resource.attribute(*name)) {
        if !inputs.iter().any(|input| input.name == attribute.name) {
            inputs.push(ActionInputInfo {
                name: attribute.name,
                type_: attribute.type_.clone(),
                description: Some("attribute".into()),
            });
        }
    }
    inputs
}

/// The kinds of [`mermaid_overview`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiagramType {
    #[default]
    Class,
    EntityRelationship,
}
/// A diagram of all [configured](crate::config::Config::domains) domains, with everything in them.
pub fn mermaid_overview(type_: DiagramType) -> String {
    let domains = super::info::configured_domains();
    let opts = DiagramOpts { show_private: true, full_names: true, ..Default::default() };
    match type_ {
        DiagramType::Class => mermaid_class_diagram_of(&domains, &opts),
        DiagramType::EntityRelationship => mermaid_er_diagram(&domains, &opts),
    }
}
