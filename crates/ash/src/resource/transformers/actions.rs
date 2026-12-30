//! Transformers for actions.

use super::super::*;
use super::auto_types;
use crate::config::{self, LogLevel};
use crate::data_layer::Feature;
use crate::{Expr, Result, TypeRef};
use std::collections::HashSet;

/// Adds the actions of `defaults [..]`, in front of the other actions. Embedded resources have all
/// default actions unless they say otherwise.
pub(super) fn add_default_actions(dsl: &mut ResourceDsl) -> Result<()> {
    let has_action = |name: &str| dsl.actions.iter().any(|a| a.name == name);
    let defaults: Vec<DefaultAction> = if !dsl.default_actions.is_empty() {
        dsl.default_actions.iter().rev().cloned().collect()
    } else if dsl.embedded && !dsl.no_default_actions {
        [
            (ActionType::Create, Some(Accept::All)),
            (ActionType::Read, None),
            (ActionType::Update, Some(Accept::All)),
            (ActionType::Destroy, None),
        ]
        .into_iter()
        .filter(|(type_, _)| !has_action(type_.as_str()))
        .map(|(type_, accept)| DefaultAction { type_, accept })
        .collect()
    } else {
        return Ok(());
    };

    let config = config::get();
    let (transacts, countable) = {
        let resource = super::finish::provisional(dsl);
        let data_layer = resource.data_layer();
        (
            data_layer.can(resource, Feature::Transact),
            data_layer.can(resource, Feature::QueryAggregate(&AggregateKind::Count)),
        )
    };
    let mut actions = vec![];
    for DefaultAction { type_, accept } in defaults {
        if accept.is_some() && matches!(type_, ActionType::Read | ActionType::Destroy) {
            return Err(dsl.error(
                &["actions", "default_accept"],
                "Do not specify an accept for the default actions of type `:read` and `:destroy`.\
                 \n\nPlace them at the beginning of the list if you need to avoid specifying a \
                 value for them:\n\n    defaults [:read, :destroy, create: [...], update: \
                 [...]]\n",
            ));
        }
        let primary = !dsl.actions.iter().any(|a| a.type_ == type_ && a.primary);
        let action = Action { primary, ..Action::new(type_, type_.as_atom()) };
        actions.push(match type_ {
            ActionType::Action => {
                return Err(dsl.error(
                    &["actions", "defaults"],
                    format!("{} is not a valid action type", type_.as_str()),
                ));
            }
            ActionType::Read => Action {
                transaction: Some(false),
                pagination: Some(Pagination {
                    required: false,
                    offset: true,
                    keyset: true,
                    countable: if countable { Countable::Yes } else { Countable::No },
                    ..Pagination::default()
                }),
                ..action
            },
            ActionType::Create | ActionType::Update | ActionType::Destroy => Action {
                transaction: Some(transacts),
                accept: Some(
                    accept
                        .or_else(|| dsl.default_accept.clone())
                        .unwrap_or_else(|| Accept::Names(vec![])),
                ),
                require_atomic: match type_ {
                    ActionType::Create => action.require_atomic,
                    _ => config.default_actions_require_atomic,
                },
                ..action
            },
        });
    }
    dsl.actions.splice(0..0, actions);
    Ok(())
}

pub(super) fn check_primary_actions(dsl: &mut ResourceDsl) -> Result<()> {
    for type_ in [
        ActionType::Create,
        ActionType::Read,
        ActionType::Update,
        ActionType::Destroy,
        ActionType::Action,
    ] {
        if dsl.actions.iter().filter(|a| a.type_ == type_ && a.primary).count() > 1 {
            let type_ = type_.as_str();
            return Err(dsl.error(
                &["actions", type_],
                format!(
                    "Multiple actions of type {type_} configured as `primary?: true`, but only \
                     one action per type can be the primary"
                ),
            ));
        }
    }
    Ok(())
}

/// Resolves `accept` of every action to a list of names, and checks it.
pub(super) fn set_accepts(dsl: &mut ResourceDsl) -> Result<()> {
    let default_accept = dsl.default_accept.clone().unwrap_or(if dsl.embedded {
        Accept::All
    } else {
        Accept::Names(vec![])
    });
    dsl.default_accept = Some(default_accept.clone());

    let public: Vec<Atom> =
        (dsl.attributes.iter()).filter(|a| a.public && a.writable).map(|a| a.name).collect();
    let attributes: HashSet<Atom> = dsl.attributes.iter().map(|a| a.name).collect();
    let mut accepts = vec![];
    for action in &dsl.actions {
        accepts.push(match action.type_ {
            ActionType::Action | ActionType::Read => action.accept.clone(),
            ActionType::Destroy if !action.soft => Some(Accept::Names(vec![])),
            _ => {
                let accept = match action.accept.as_ref().unwrap_or(&default_accept) {
                    Accept::All => public.clone(),
                    Accept::Names(names) => (names.iter())
                        .flat_map(|name| if *name == "*" { public.clone() } else { vec![*name] })
                        .collect(),
                };
                check_accept(dsl, action, &accept, &attributes)?;
                let accept = accept.into_iter().filter(|name| action.argument(name).is_none());
                Some(Accept::Names(accept.collect()))
            }
        });
    }
    for (action, accept) in dsl.actions.iter_mut().zip(accepts) {
        action.accept = accept;
    }
    Ok(())
}

fn check_accept(
    dsl: &ResourceDsl,
    action: &Action,
    accept: &[Atom],
    attributes: &HashSet<Atom>,
) -> Result<()> {
    let not_accepted = |names: &[Atom]| -> Vec<Atom> {
        names.iter().filter(|name| !accept.contains(name)).copied().collect()
    };
    let path = |option| ["actions", action.name.as_str(), option];

    let invalid: Vec<Atom> =
        accept.iter().filter(|name| !attributes.contains(*name)).copied().collect();
    if !invalid.is_empty() {
        return Err(dsl.error(
            &path("accept"),
            format!("Cannot accept {invalid:?}, because they are not attributes.\n"),
        ));
    }
    let invalid = not_accepted(&action.require_attributes);
    if !invalid.is_empty() {
        return Err(dsl.error(
            &path("require_attributes"),
            format!(
                "Cannot require {invalid:?}, because they are not accepted. You must accept in \
                 addition to requiring.\"\n"
            ),
        ));
    }
    let invalid = not_accepted(&action.allow_nil_input);
    if !invalid.is_empty() {
        let warning = dsl.error(
            &path("allow_nil_input"),
            format!(
                "It is not necessary to allow nil inputs that are not accepted, got: {invalid:?}\n"
            ),
        );
        config::log(LogLevel::Warn, &warning.to_string());
    }
    Ok(())
}

pub(super) fn require_unique_action_names(dsl: &mut ResourceDsl) -> Result<()> {
    let mut seen = HashSet::new();
    let Some(duplicate) = dsl.actions.iter().find(|a| !seen.insert(a.name)) else {
        return Ok(());
    };
    let name = duplicate.name;
    let count = dsl.actions.iter().filter(|a| a.name == name).count();
    Err(dsl.error(
        &["actions", &name],
        format!(
            "Multiple actions ({count}) with the name `{name}` defined.\n\n\
             In the past, the pattern of having multiple actions called `:default`\n\
             was promoted in the documentation, but that is no longer valid. All\n\
             actions must have unique names.\n"
        ),
    ))
}

/// Adds arguments and a filter for the fields in `get_by` of read actions.
pub(super) fn complete_get_by_actions(dsl: &mut ResourceDsl) -> Result<()> {
    for index in 0..dsl.actions.len() {
        if dsl.actions[index].type_ != ActionType::Read || dsl.actions[index].get_by.is_empty() {
            continue;
        }
        let action = &dsl.actions[index];
        let mut arguments = action.arguments.clone();
        let mut filter = action.filter.clone();
        for field in &action.get_by {
            let type_ = get_by_type(dsl, action, *field)?;
            if action.argument(*field).is_none() {
                arguments.insert(0, Argument { allow_nil: false, ..Argument::new(*field, type_) });
            }
            let equals = Expr::field(*field).eq(Expr::arg(*field));
            filter = Some(match filter {
                None => equals,
                Some(filter) => filter.and(equals),
            });
        }
        let action = &mut dsl.actions[index];
        action.get = true;
        action.arguments = arguments;
        action.filter = filter;
    }
    Ok(())
}

fn get_by_type(dsl: &ResourceDsl, action: &Action, field: Atom) -> Result<TypeRef> {
    let path = ["actions", "read", &action.name, "get_by"];
    let attribute = (dsl.attributes.iter().find(|a| a.name == field))
        .map(|a| ("attribute", a.type_.clone(), a.filterable));
    let calculation = || {
        (dsl.calculations.iter().find(|c| c.name == field))
            .map(|c| ("calculation", c.type_.clone(), c.filterable))
    };
    let aggregate = || {
        (dsl.aggregates.iter().find(|a| a.name == field))
            .map(|a| ("aggregate", auto_types::local_aggregate_type(a), a.filterable))
    };
    match attribute.or_else(calculation).or_else(aggregate) {
        None => Err(dsl.error(
            &path,
            format!("`{field:?}` is not a valid attribute, calculation or aggregate"),
        )),
        Some((kind, _, Filterable::No)) => Err(dsl.error(
            &path,
            format!(
                "The {kind} `{field:?}` is not filterable, so cannot be used in a `get_by` action"
            ),
        )),
        Some((_, type_, _)) => Ok(type_),
    }
}

/// Resolves `transaction?`: mutations use transactions by default, when the data layer has them.
pub(super) fn set_transactions(dsl: &mut ResourceDsl) -> Result<()> {
    let is_mutation = |action: &Action| {
        matches!(action.type_, ActionType::Create | ActionType::Update | ActionType::Destroy)
    };
    let transacts = dsl.actions.iter().any(is_mutation) && {
        let resource = super::finish::provisional(dsl);
        resource.data_layer().can(resource, Feature::Transact)
    };
    for action in &mut dsl.actions {
        action.transaction = Some(if is_mutation(action) {
            transacts && action.transaction.unwrap_or(true)
        } else {
            action.transaction.unwrap_or(false)
        });
    }
    Ok(())
}
