//! Builds a [`Manifest`]. Extensions can also use the parts of it, for example to
//! describe a single resource.

mod actions;
mod builtins;
mod capabilities;
mod operators;
mod reachability;
mod resources;
mod types;

pub use actions::build_action;
pub use capabilities::build_capabilities;
pub use operators::{resolve_custom_expressions, resolve_operators};
pub use reachability::{Reachable, Root, find_reachable};
pub use resources::{aggregate_allows_nil, build_resource};
pub use types::{is_named_type, resolve_definition, resolve_type, unwrap_new_type};

use super::{ActionEntrypoint, Entrypoint, Manifest, ManifestOpts, Type, TypeKind, name_segments};
use crate::domain::info::configured_domains;
use crate::{Atom, Map, Resource, TypeRef};
use indexmap::{IndexMap, IndexSet};

pub(super) fn generate(opts: &ManifestOpts) -> Manifest {
    let visibility = opts.visibility;
    let (entrypoints, mut roots) = match &opts.action_entrypoints {
        Some(entrypoints) => {
            let mut actions: IndexMap<Resource, Vec<Atom>> = IndexMap::new();
            for entry in entrypoints {
                actions.entry(entry.resource).or_default().push(entry.action);
            }
            let roots = actions.into_iter().map(|(r, names)| Root::with_actions(r, names));
            (entrypoints.clone(), roots.collect::<Vec<_>>())
        }
        None => {
            let domains = opts.domains.clone().unwrap_or_else(configured_domains);
            let resources: IndexSet<Resource> =
                domains.iter().flat_map(|domain| domain.resources()).copied().collect();
            let actions = resources.iter().flat_map(|resource| {
                resource.actions().iter().map(|a| ActionEntrypoint::new(*resource, a.name))
            });
            (actions.collect(), resources.iter().map(|r| Root::from(*r)).collect())
        }
    };
    roots.extend(opts.always_resources.iter().map(|r| Root::with_actions(*r, vec![])));

    let mut reachable = find_reachable(roots, visibility);
    for type_ in &opts.always_types {
        if !reachable.types.contains(type_) {
            reachable.types.push(type_.clone());
        }
    }
    reachable.resources.sort_by_key(|resource| name_segments(resource.name()));
    reachable.types.sort_by_key(|type_| name_segments(type_.name()));
    let (embedded, resources): (Vec<Resource>, Vec<Resource>) =
        reachable.resources.into_iter().partition(Resource::is_embedded);

    let (filter_capabilities, sort_capabilities) = build_capabilities(&resources);
    let build =
        |resource: &Resource| build_resource(*resource, visibility, Some(&filter_capabilities));
    let embedded_types = embedded.iter().map(|resource| {
        let definition = build(resource);
        let module = TypeRef::from(*resource);
        Type {
            resource_module: Some(*resource),
            resource: Some(Box::new(definition.clone())),
            ..Type::new(TypeKind::EmbeddedResource, definition.name, Some(module))
        }
    });

    let entrypoints = entrypoints.into_iter().filter_map(|entry| {
        let action = entry.resource.action(entry.action)?;
        (action.public || visibility.private_actions).then(|| Entrypoint {
            resource: entry.resource,
            action: build_action(entry.resource, action, visibility),
            config: entry.config,
            custom: Map::new(),
        })
    });
    let mut entrypoints: Vec<Entrypoint> = entrypoints.collect();
    entrypoints.sort_by_key(|e| (name_segments(e.resource.name()), e.action.name));

    Manifest {
        resources: resources.iter().map(build).collect(),
        types: reachable.types.iter().map(resolve_definition).chain(embedded_types).collect(),
        entrypoints,
        filter_capabilities: Some(filter_capabilities),
        sort_capabilities: Some(sort_capabilities),
        custom: Map::new(),
    }
}
