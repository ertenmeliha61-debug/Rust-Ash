//! Verifiers for actions.

use super::Report;
use crate::actions::managed_relationships::Instructions;
use crate::changeset::ManageOpts;
use crate::data_layer::Feature;
use crate::expr::Template;
use crate::resource::validation::Validation;
use crate::resource::*;
use crate::types;
use crate::{Atom, Expr, Keyword, Value};
use std::iter;
use std::sync::Arc;

fn is_mutation(action: &Action) -> bool {
    matches!(action.type_, ActionType::Create | ActionType::Update | ActionType::Destroy)
}

pub(super) fn accept(resource: Resource, report: &mut Report) {
    let mut invalid: Vec<(Atom, String)> = vec![];
    for action in resource.actions() {
        let (known, unknown): (Vec<Atom>, Vec<Atom>) =
            action.accepted().iter().partition(|name| resource.attribute(**name).is_some());
        let not_writable: Vec<Atom> = (known.into_iter())
            .filter(|name| resource.attribute(*name).is_some_and(|a| !a.writable))
            .collect();
        for (names, problem) in
            [(unknown, "are not attributes"), (not_writable, "are not writable")]
        {
            if !names.is_empty() {
                let message = format!(
                    "actions -> {} -> accept:\n  Cannot accept `{names:?}` because they {problem}",
                    action.name
                );
                invalid.push((action.name, message));
            }
        }
    }
    if let Some((first, _)) = invalid.first() {
        let messages: Vec<&str> = invalid.iter().map(|(_, message)| message.as_str()).collect();
        report.error(resource.error(&["actions", first, "accept"], messages.join("\n")));
    }
}

pub(super) fn types_supported(resource: Resource, report: &mut Report) {
    let data_layer = resource.data_layer();
    for action in resource.actions() {
        let feature = match action.type_ {
            _ if action.manual.is_some() => continue,
            ActionType::Read | ActionType::Action => continue,
            ActionType::Create => Feature::Create,
            ActionType::Update => Feature::Update,
            ActionType::Destroy => Feature::Destroy,
        };
        if !data_layer.can(resource, feature) {
            let type_ = action.type_.as_str();
            report.error(resource.error(
                &["actions", type_, &action.name],
                format!(
                    "`{}` does not support `{type_}` actions on this resource.\n\n\
                     This is either because of a limitation in the data layer, or specific \
                     configuration of the resource.\n",
                    data_layer.name()
                ),
            ));
        }
    }
}

/// Filters only refer to arguments that the action has.
pub(super) fn filter_expressions(resource: Resource, report: &mut Report) {
    for action in resource.actions() {
        let Some(filter) = &action.filter else { continue };
        let mut unknown: Vec<Atom> = vec![];
        filter.walk(&mut |node| {
            if let Expr::Template(Template::Arg(name)) = node
                && action.argument(*name).is_none()
                && !unknown.contains(name)
            {
                unknown.push(*name);
            }
            true
        });
        for name in unknown {
            let available: Vec<Atom> = action.arguments.iter().map(|a| a.name).collect();
            report.error(resource.error(
                &["actions", &action.name, "filter"],
                format!(
                    "Filter expression references undefined argument `{name}`. Available \
                     arguments: {available:?}"
                ),
            ));
        }
    }
}

pub(super) fn primary_read(resource: Resource, report: &mut Report) {
    if !resource.dsl.primary_read_warning {
        return;
    }
    let Some(action) = resource.primary_action(ActionType::Read) else { return };
    let mut warn = |things: &str| {
        let hint = if things == "arguments" {
            "It is okay to have optional arguments, but required arguments are almost never \
             desired.\n\n"
        } else {
            "\n"
        };
        report.warn(format!(
            "Primary read action `{resource:?}.{}` has {things}.\n\n\
             This is often done by mistake, but can also be done intentionally.\n\n\
             Primary read actions are used when loading relationships, checking policies and \
             more.\n{hint}\
             If you intended to have {things} on your primary read action, add \
             `primary_read_warning?: false`\nto the header of the resource.\n",
            action.name
        ));
    };
    if !action.arguments.is_empty() {
        warn("arguments");
    }
    if action.filter.is_some() {
        warn("filters");
    }
    if !action.steps.is_empty() && resource.data_layer().name() != "Ash.DataLayer.Simple" {
        warn("preparations");
    }
}

/// Changes with `manage_relationship` refer to an argument and a relationship that can be managed.
pub(super) fn managed_relationships(resource: Resource, report: &mut Report) {
    for action in resource.actions().iter().filter(|a| is_mutation(a)) {
        for change in action.changes() {
            if change.change.name() != "Ash.Resource.Change.ManageRelationship" {
                continue;
            }
            let opts = change.change.opts();
            let name = |option: &str| opts.get_atom(option).unwrap_or_else(|| Atom::new("nil"));
            let (argument, relationship) = (name("argument"), name("relationship"));
            let given = opts.get_keyword("opts");
            let Some(problem) =
                managed_relationship_problem(resource, action, argument, relationship, given)
            else {
                continue;
            };
            let mut path = vec![
                "actions",
                action.type_.as_str(),
                &action.name,
                "change",
                "manage_relationship",
            ];
            path.push(&argument);
            if relationship != argument {
                path.push(&relationship);
            }
            report.error(resource.error(&path, problem));
        }
    }
}

fn managed_relationship_problem(
    resource: Resource,
    action: &Action,
    argument: Atom,
    name: Atom,
    given: Option<&Keyword>,
) -> Option<String> {
    if action.argument(argument).is_none() {
        return Some(format!("Action {} has no argument `{argument:?}`.", action.name));
    }
    match resource.relationship(name) {
        None => Some(format!("No such relationship {name} exists.")),
        Some(relationship) if relationship.through_path.is_some() => Some(format!(
            "Cannot use manage_relationship on {name}, because it has a through path.\n\
             Relationships with through paths are read-only.\n"
        )),
        // The actions that are used by default exist.
        Some(relationship) => {
            let opts = ManageOpts::from_keyword(given.unwrap_or(&Keyword::new()));
            let error = opts.and_then(|opts| Instructions::new(relationship, &opts)).err()?;
            let error = error.message_text();
            Some(format!(
                "The following error was raised when validating options provided to \
                 manage_relationship.\n\n{error}\n"
            ))
        }
    }
}

/// Actions with `require_atomic? true` that are known not to be atomic would always fail.
pub(super) fn atomicity(resource: Resource, report: &mut Report) {
    for action in resource.actions() {
        let feature = match action.type_ {
            ActionType::Update => Feature::UpdateQuery,
            ActionType::Destroy => Feature::DestroyQuery,
            _ => continue,
        };
        if !action.require_atomic || !resource.data_layer().can(resource, feature) {
            continue;
        }
        for reason in non_atomic_reasons(resource, action) {
            let name = action.name;
            let warning = resource.error(
                &["actions", &name],
                format!(
                    "`{resource:?}.{name}` cannot be done atomically, because {reason}\n\n\
                     You must either address the issue or set `require_atomic? false` on \
                     `{resource:?}.{name}`.\n\n\
                     If this action is defined in defaults, i.e `defaults [update: [:accepted, \
                     :attr]]`, you must define it like so:\n\n    \
                     update :update {{\n      accept [:accepted, :attr]\n      \
                     require_atomic? false\n    }}\n"
                ),
            );
            report.warn(warning.to_string());
        }
    }
}

/// What runs for a changeset, in an action or globally.
enum Step<'a> {
    Change(&'a ChangeDef),
    Validation(&'a ValidationDef),
}

fn non_atomic_reasons(resource: Resource, action: &'static Action) -> Vec<String> {
    let mut reasons = vec![];
    if action.manual.is_some() {
        reasons.push("manual actions cannot be done atomically".to_string());
    }

    let mut non_atomic: Vec<Atom> = vec![];
    let mut check = |name: Atom, is_atomic: bool, where_: &[Arc<dyn Validation>]| {
        let conditions = where_.iter().map(|v| (v.name(), v.is_atomic()));
        for (name, is_atomic) in iter::once((name, is_atomic)).chain(conditions) {
            if !is_atomic && !non_atomic.contains(&name) {
                non_atomic.push(name);
            }
        }
    };
    let mut check_step = |step: Step| match step {
        Step::Change(def) => {
            let change = &def.change;
            let is_ignored = change.name() == "Ash.Resource.Change.ManageRelationship"
                && change.opts().get("ignore?").is_some_and(Value::is_truthy);
            if !is_ignored {
                check(change.name(), change.is_atomic(), &def.where_);
            }
        }
        Step::Validation(def) => {
            check(def.validation.name(), def.validation.is_atomic(), &def.where_);
        }
    };
    for step in &action.steps {
        match step {
            ActionStep::Change(change) => check_step(Step::Change(change)),
            ActionStep::Validation(validation) => check_step(Step::Validation(validation)),
            _ => {}
        }
    }
    resource.changes(action.type_).for_each(|change| check_step(Step::Change(change)));
    resource.validations(action.type_).for_each(|v| check_step(Step::Validation(v)));
    if !non_atomic.is_empty() {
        reasons.push(format!("the changes `{}` cannot be done atomically", list(&non_atomic)));
    }

    let notifiers: Vec<Atom> = (resource.notifiers().iter())
        .filter(|notifier| notifier.requires_original_data(resource, action))
        .map(|notifier| notifier.name())
        .collect();
    if !notifiers.is_empty() {
        reasons.push(format!("the notifiers `{}` cannot be done atomically", list(&notifiers)));
    }

    if action.is_update_like() {
        let attributes: Vec<&str> = (action.accepted().iter())
            .filter_map(|name| resource.attribute(*name))
            .filter(|attribute| {
                let is_nested = attribute.type_.array_inner().is_some_and(|t| t.is_array());
                is_nested
                    || !types::may_support_atomic_update(&attribute.type_, &attribute.constraints)
            })
            .map(|attribute| attribute.name.as_str())
            .collect();
        if !attributes.is_empty() {
            reasons.push(format!(
                "the attributes `{}` cannot be updated atomically",
                attributes.join(", ")
            ));
        }
    }
    reasons
}

/// `[First, Second]`, as Elixir shows a list of modules.
fn list(names: &[Atom]) -> String {
    let names: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
    format!("[{}]", names.join(", "))
}
