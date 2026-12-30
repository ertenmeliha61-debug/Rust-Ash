//! Transformers: complete and check definitions while they are built.
//!
//! Building a definition goes through these steps:
//!
//! 1. The [sections](super::SectionSpec) of the data layer and extensions are checked.
//! 2. [Early](Transformer::early) transformers of the data layer and extensions.
//! 3. Every entity is completed: defaults that depend on other options, constraints of types.
//! 4. The built in transformers, for example for `belongs_to` attributes and default actions.
//! 5. The other transformers of the data layer and extensions. Entities they add are completed too.
//! 6. Lookup tables are created, and the resource is registered.

mod actions;
mod attributes;
pub(crate) mod auto_types;
mod domain;
mod entities;
mod finish;
mod identities;
mod init;
mod interfaces;
mod pipelines;
mod policies;
mod relationships;
mod signals;
mod type_cycles;

pub use auto_types::AutoType;
pub(crate) use domain::build as build_domain;

use super::{Resource, ResourceDsl, sections};
use crate::{AshError, Atom, Result};
use entities::Completed;

/// Changes a definition before it is finished. Must not resolve other resources.
pub trait Transformer: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()>;
    /// Run before the built in transformers, so that they see what this one adds, for example new
    /// relationships or actions.
    fn early(&self) -> bool {
        false
    }
}

/// In the order of upstream, which decides what is reported first.
const BUILT_IN: &[fn(&mut ResourceDsl) -> Result<()>] = &[
    relationships::set_source_attributes_on_join_resources,
    pipelines::resolve_pipelines,
    identities::set_pre_check_with,
    relationships::set_destination_attributes,
    interfaces::set_code_interface_domain,
    attributes::add_belongs_to_attributes,
    actions::complete_get_by_actions,
    attributes::check_primary_key,
    attributes::require_unique_field_names,
    identities::set_eager_check_with,
    attributes::add_period_attribute,
    relationships::create_join_relationships,
    relationships::set_sources,
    interfaces::set_exclude_inputs,
    actions::add_default_actions,
    // After that, because default actions can emit signals, too.
    pipelines::resolve_emits,
    actions::check_primary_actions,
    actions::set_accepts,
    actions::require_unique_action_names,
    relationships::add_temporal_filters,
];

/// Run after the transformers of extensions.
const FINAL: &[fn(&mut ResourceDsl) -> Result<()>] = &[
    entities::check_action_types,
    attributes::require_unique_field_names,
    actions::require_unique_action_names,
    relationships::set_sources,
    actions::set_transactions,
    signals::resolve_listeners,
    auto_types::check_auto_calculations,
    policies::add_missing_field_policies,
    crate::notifier::pub_sub::complete,
    init::check_options,
];

pub(super) fn build(mut dsl: ResourceDsl) -> Result<Resource> {
    add_extension_parts(&mut dsl);
    complete_sections(&mut dsl)?;

    let (early, late): (Vec<_>, Vec<_>) =
        extension_transformers(&dsl).into_iter().partition(|t| t.early());
    for transformer in early {
        transformer.transform(&mut dsl)?;
    }
    let mut completed = Completed::default();
    completed.complete(&mut dsl)?;
    for transform in BUILT_IN {
        transform(&mut dsl)?;
        completed.complete(&mut dsl)?;
    }
    for transformer in late {
        transformer.transform(&mut dsl)?;
        completed.complete(&mut dsl)?;
    }
    for transform in FINAL {
        transform(&mut dsl)?;
    }
    Ok(Resource::register(finish::finish(dsl)))
}

fn extension_transformers(dsl: &ResourceDsl) -> Vec<&'static dyn Transformer> {
    let data_layer = dsl.data_layer.map(|d| d.transformers()).unwrap_or_default();
    let extensions = dsl.extensions.iter().flat_map(|e| e.transformers());
    data_layer.into_iter().chain(extensions).collect()
}

/// Extensions can come with an authorizer and a notifier.
fn add_extension_parts(dsl: &mut ResourceDsl) {
    for extension in dsl.extensions.clone() {
        if let Some(authorizer) = extension.authorizer()
            && !dsl.authorizers.iter().any(|a| a.name() == authorizer.name())
        {
            dsl.authorizers.push(authorizer);
        }
        if let Some(notifier) = extension.notifier()
            && !dsl.notifiers.iter().any(|n| n.name() == notifier.name())
        {
            dsl.notifiers.push(notifier);
        }
    }
}

fn complete_sections(dsl: &mut ResourceDsl) -> Result<()> {
    let result = sections::complete(&mut dsl.sections, dsl.data_layer, &dsl.extensions);
    result.map_err(|(path, message)| {
        dsl.error(&path.iter().map(Atom::as_str).collect::<Vec<_>>(), message)
    })
}

impl ResourceDsl {
    /// An [`InvalidDsl`](crate::ErrorKind::InvalidDsl) error for this definition.
    pub fn error(&self, path: &[&str], message: impl Into<String>) -> AshError {
        AshError::dsl(self.name, path, message)
    }
}
