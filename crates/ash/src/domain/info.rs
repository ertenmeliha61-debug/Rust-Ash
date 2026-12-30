//! Domain introspection (`Ash.Domain.Info`): methods on [`Domain`].

use super::*;
use crate::ErrorKind;
use crate::resource::Relationship;
use crate::resource::info::default_short_name;
use crate::types::TypeRef;

impl Domain {
    /// The resources of the domain, building them when necessary.
    pub fn resources(&self) -> &'static [Resource] {
        let def = self.def();
        def.resources
            .get_or_init(|| self.resource_references().iter().map(|r| r.resource.get()).collect())
    }
    /// The entries of the `resources` section. Several entries for a resource are merged.
    pub fn resource_references(&self) -> &'static [ResourceReference] {
        let def = self.def();
        def.references.get_or_init(|| {
            let mut references: IndexMap<Resource, ResourceReference> = IndexMap::new();
            for reference in &def.dsl.resources {
                let resource = reference.resource.get();
                match references.get_mut(&resource) {
                    None => _ = references.insert(resource, reference.clone()),
                    Some(existing) => {
                        existing.interfaces.extend(reference.interfaces.iter().cloned());
                        existing
                            .calculation_interfaces
                            .extend(reference.calculation_interfaces.iter().cloned());
                    }
                }
            }
            references.into_values().collect()
        })
    }
    /// Whether actions of a resource can be run through this domain.
    pub fn accepts(&self, resource: Resource) -> bool {
        self.dsl.allow_unregistered
            || resource.is_embedded()
            || self.resources().contains(&resource)
            || self.dsl.allow.as_ref().is_some_and(|allow| allow(resource))
    }
    /// The resource, or an error when the domain does not [accept](Domain::accepts) it.
    pub fn resource(&self, resource: Resource) -> Result<Resource> {
        if self.accepts(resource) {
            return Ok(resource);
        }
        Err(AshError::new(ErrorKind::ResourceNotAllowed).resource(resource).with("domain", *self))
    }

    pub fn description(&self) -> Option<&'static str> {
        self.def().dsl.description.as_deref()
    }
    /// Milliseconds. `None` waits forever.
    pub fn timeout(&self) -> Option<u64> {
        self.dsl.timeout
    }
    /// Whether an actor always has to be given, if only `nil`.
    pub fn require_actor(&self) -> bool {
        self.dsl.require_actor
    }
    pub fn authorize(&self) -> AuthorizeWhen {
        self.dsl.authorize
    }
    pub fn allow_unregistered(&self) -> bool {
        self.dsl.allow_unregistered
    }
    pub fn authorizers(&self) -> &'static [&'static dyn crate::authorizer::Authorizer] {
        &self.def().dsl.authorizers
    }
    /// The extensions of the domain, preceded by the ones of its resources when asked for. The ones
    /// of data layers, authorizers and notifiers are included.
    pub fn extensions(&self, include_resource_extensions: bool) -> Vec<&'static dyn Extension> {
        let resources = if include_resource_extensions { self.resources() } else { &[] };
        let of_domain = self.def().dsl.extensions.iter().copied();
        let of_authorizers = self.authorizers().iter().filter_map(|a| a.extension());
        unique_extensions(
            (resources.iter().flat_map(Resource::extensions))
                .chain(of_domain)
                .chain(of_authorizers),
        )
    }
    /// A section of an extension.
    pub fn section(&self, name: impl Into<Atom>) -> Option<&'static DslSection> {
        self.def().dsl.section(name)
    }
    /// An option of a section of an extension.
    pub fn section_option(
        &self,
        section: impl Into<Atom>,
        option: impl Into<Atom>,
    ) -> Option<&'static Value> {
        self.def().dsl.section_option(section, option)
    }
    /// Something that an extension put in `persisted`.
    pub fn persisted(&self, name: &str) -> Option<&'static Value> {
        self.def().dsl.persisted.get(name)
    }
    /// The configured short name, or the snake cased last segment of the name.
    pub fn short_name(&self) -> Atom {
        self.dsl.short_name.unwrap_or_else(|| default_short_name(self.name()))
    }
    pub fn trace_name(&self) -> String {
        self.dsl.trace_name.clone().unwrap_or_else(|| self.short_name().to_string())
    }
    /// The name of the span of an action: `domain:resource.action`.
    pub fn span_name(&self, resource: Resource, action: Atom) -> String {
        format!("{}:{}.{}", self.trace_name(), resource.trace_name(), action)
    }
    /// The name of a telemetry event: `[:ash, short_name, ..name]`.
    pub fn telemetry_event_name(&self, name: &[&str]) -> Vec<Atom> {
        let name = name.iter().map(|part| Atom::new(part));
        [Atom::new("ash"), self.short_name()].into_iter().chain(name).collect()
    }
}

/// The domain to use for the resource at the end of a path of relationships. `domain` is the one
/// of the request, and `default` is used when nothing else names one.
pub fn related_domain(
    resource: Resource,
    domain: Option<Domain>,
    path: &[Atom],
    default: Option<Domain>,
) -> Option<Domain> {
    let Some((first, rest)) = path.split_first() else {
        return resource.domain().or(default);
    };
    let relationship = resource.relationship(*first)?;
    if rest.is_empty() {
        return relationship_domain(relationship, domain).or(default);
    }
    let default =
        (resource.domain()).or_else(|| relationship.domain.map(|d| d.get())).or(domain).or(default);
    related_domain(relationship.destination(), None, rest, default)
}

/// The domain to use for the destination of a relationship: its own, the one configured on the
/// relationship, or the one of the request.
pub fn relationship_domain(relationship: &Relationship, domain: Option<Domain>) -> Option<Domain> {
    (relationship.destination().domain())
        .or_else(|| relationship.domain.map(|d| d.get()))
        .or(domain)
}

/// The [configured](crate::config::Config::domains) domains of the application.
pub fn configured_domains() -> Vec<Domain> {
    crate::config::get().domains.iter().map(|domain| domain.get()).collect()
}

/// The extensions of the configured domains and their resources.
pub fn extensions_in_use() -> Vec<&'static dyn Extension> {
    unique_extensions(configured_domains().iter().flat_map(|domain| domain.extensions(true)))
}
/// Without the ones that have the same name as an earlier one.
pub(crate) fn unique_extensions(
    extensions: impl IntoIterator<Item = &'static dyn Extension>,
) -> Vec<&'static dyn Extension> {
    let mut names = std::collections::HashSet::new();
    extensions.into_iter().filter(|extension| names.insert(extension.name())).collect()
}

/// Lists the actions of all [configured](crate::config::Config::domains) domains that manage a
/// relationship to a resource with identities, but take plain maps as input.
pub fn find_manage_relationships_with_identity_not_configured() -> String {
    let mut found: IndexMap<String, Vec<String>> = IndexMap::new();
    for resource in configured_domains().iter().flat_map(Domain::resources) {
        for action in resource.actions() {
            for change in resource.action_changes(action) {
                if change.change.name() != "Ash.Resource.Change.ManageRelationship" {
                    continue;
                }
                let opts = change.change.opts();
                let related = opts.get_atom("relationship").and_then(|r| resource.related(&[r]));
                let argument = opts.get_atom("argument").and_then(|a| action.argument(a));
                if let (Some(related), Some(argument)) = (related, argument)
                    && is_map(&argument.type_)
                    && !related.identities().is_empty()
                {
                    let action = format!("{resource:?}.{}", action.name);
                    found.entry(action).or_default().push(format!("* {}", argument.name));
                }
            }
        }
    }
    let sections =
        found.into_iter().map(|(action, args)| format!("{action}:\n{}", args.join("\n")));
    sections.collect::<Vec<_>>().join("\n\n")
}
fn is_map(type_: &TypeRef) -> bool {
    type_.array_inner().map_or_else(|| type_.is("Ash.Type.Map"), is_map)
}
