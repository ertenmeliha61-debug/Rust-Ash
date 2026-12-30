//! Creates the lookup tables of a finished definition.

use super::super::info::{UniqueKey, UniqueKeyType};
use super::super::*;
use super::auto_types;

/// A handle to a definition that is still being built, to ask the data layer what it supports. It
/// is only seen by [`DataLayer::can`](crate::data_layer::DataLayer::can).
pub(super) fn provisional(dsl: &ResourceDsl) -> Resource {
    Resource::unregistered(finish(ResourceDsl { actions: vec![], ..dsl.clone() }))
}

fn by_name<T: Clone>(items: &[T], name: impl Fn(&T) -> Atom) -> HashMap<Atom, Arc<T>> {
    items.iter().map(|item| (name(item), Arc::new(item.clone()))).collect()
}

pub(super) fn finish(dsl: ResourceDsl) -> ResourceDef {
    let attributes: Vec<Arc<Attribute>> = dsl.attributes.iter().cloned().map(Arc::new).collect();
    let actions: Vec<Arc<Action>> = dsl.actions.iter().cloned().map(Arc::new).collect();
    let primary_key: Vec<Atom> =
        attributes.iter().filter(|a| a.primary_key).map(|a| a.name).collect();
    let is_required = |a: &Arc<Attribute>| !(a.allow_nil || a.generated);
    let auto = dsl.calculations.iter().filter(|c| auto_types::is_auto(&c.type_));
    let lazy = LazyDef {
        auto_calculations: auto.map(|c| (c.name, OnceLock::new())).collect(),
        has_auto_arguments: (actions.iter().flat_map(|action| &action.arguments))
            .any(|argument| auto_types::is_auto(&argument.type_)),
        ..Default::default()
    };

    ResourceDef {
        attributes_by_name: attributes.iter().map(|a| (a.name, a.clone())).collect(),
        relationships_by_name: by_name(&dsl.relationships, |r| r.name),
        calculations_by_name: by_name(&dsl.calculations, |c| c.name),
        aggregates_by_name: by_name(&dsl.aggregates, |a| a.name),
        actions_by_name: actions.iter().map(|a| (a.name, a.clone())).collect(),
        unique_keys: unique_keys(&dsl, &attributes, &primary_key),
        attributes_to_require: attributes.iter().filter(|a| is_required(a)).cloned().collect(),
        action_infos: (actions.iter())
            .map(|action| (action.name, action_info(&dsl, action, &attributes, &primary_key)))
            .collect(),
        create_defaults: default_attributes(&attributes, |a| a.default.as_ref()),
        update_defaults: default_attributes(&attributes, |a| a.update_default.as_ref()),
        sensitive_fields: sensitive_fields(&dsl),
        actions,
        primary_key,
        lazy,
        dsl,
    }
}

fn unique_keys(
    dsl: &ResourceDsl,
    attributes: &[Arc<Attribute>],
    primary_key: &[Atom],
) -> Vec<UniqueKey> {
    let mut keys = vec![];
    if !primary_key.is_empty() && attributes.iter().all(|a| a.public || !a.primary_key) {
        keys.push(UniqueKey {
            type_: UniqueKeyType::PrimaryKey,
            keys: primary_key.to_vec(),
            nils_distinct: false,
        });
    }
    keys.extend(dsl.identities.iter().map(|identity| UniqueKey {
        type_: UniqueKeyType::Identity,
        keys: identity.keys.clone(),
        nils_distinct: identity.nils_distinct,
    }));
    keys
}

fn action_info(
    dsl: &ResourceDsl,
    action: &Action,
    attributes: &[Arc<Attribute>],
    primary_key: &[Atom],
) -> ActionInfo {
    let inputs =
        action.arguments.iter().map(|a| a.name).chain(action.accepted().iter().copied()).collect();
    if matches!(action.type_, ActionType::Read | ActionType::Action) {
        return ActionInfo { inputs, ..Default::default() };
    }
    let is_required = |attribute: &Attribute| {
        let name = attribute.name;
        let is_in = |names: &[Atom]| usize::from(names.contains(&name));
        let explicit = action.require_attributes.contains(&name);
        // What is both accepted and required has to be excluded twice.
        let excluded =
            is_in(&action.allow_nil_input) + usize::from(action.argument(name).is_some());
        is_in(action.accepted()) + usize::from(explicit) > excluded
            && attribute.writable
            && !attribute.generated
            && (!attribute.allow_nil || explicit)
    };
    ActionInfo {
        inputs,
        attributes_to_require: attributes.iter().filter(|a| is_required(a)).cloned().collect(),
        select: Some(action_select(dsl, action, attributes, primary_key)),
    }
}

/// What a write has to return: everything as soon as there is code that could look at it.
fn action_select(
    dsl: &ResourceDsl,
    action: &Action,
    attributes: &[Arc<Attribute>],
    primary_key: &[Atom],
) -> Vec<Atom> {
    if let Some(select) = &action.action_select {
        let mut names: Vec<Atom> = Vec::with_capacity(select.len() + primary_key.len());
        for name in select.iter().chain(primary_key) {
            if !names.contains(name) {
                names.push(*name);
            }
        }
        return names;
    }
    let has_changes = dsl.changes.iter().any(|c| c.on.contains(&action.type_))
        || action
            .steps
            .iter()
            .any(|step| matches!(step, ActionStep::Change(_) | ActionStep::Validation(_)));
    let has_notifiers = !dsl.notifiers.is_empty()
        || !dsl.simple_notifiers.is_empty()
        || !action.notifiers.is_empty();
    if !has_changes && !has_notifiers {
        return primary_key.to_vec();
    }
    let select: Vec<Atom> = (attributes.iter())
        .filter(|a| a.select_by_default || a.primary_key)
        .map(|a| a.name)
        .collect();
    if select.is_empty() { attributes.iter().take(1).map(|a| a.name).collect() } else { select }
}

fn default_attributes(
    attributes: &[Arc<Attribute>],
    default: impl Fn(&Attribute) -> Option<&DefaultValue>,
) -> DefaultAttributes {
    let mut out = DefaultAttributes::default();
    for attribute in attributes {
        let list = match default(attribute) {
            None => continue,
            Some(DefaultValue::Value(_)) => &mut out.fixed,
            Some(DefaultValue::Lazy(_)) if attribute.match_other_defaults => &mut out.matching,
            Some(DefaultValue::Lazy(_)) => &mut out.lazy,
        };
        list.push(attribute.clone());
    }
    out
}

fn sensitive_fields(dsl: &ResourceDsl) -> Vec<Atom> {
    (dsl.attributes.iter().filter(|a| a.sensitive).map(|a| a.name))
        .chain(dsl.calculations.iter().filter(|c| c.sensitive).map(|c| c.name))
        .chain(dsl.aggregates.iter().filter(|a| a.sensitive).map(|a| a.name))
        .collect()
}
