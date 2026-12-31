//! Verifies that built in validations like `attribute_equals` and `argument_equals` refer to an
//! attribute or argument that exists.

use super::Report;
use super::names::StepRef;
use crate::resource::validation::Validation;
use crate::resource::*;
use crate::{Atom, Keyword};

struct Named {
    /// The function that makes the validation.
    name: &'static str,
    /// The counterpart for the other kind of input.
    suggest: Option<&'static str>,
}

fn attribute_validation(name: &str) -> Option<Named> {
    let (name, suggest) = match name.strip_prefix("Ash.Resource.Validation.")? {
        "AttributeEquals" => ("attribute_equals", Some("argument_equals")),
        "AttributeDoesNotEqual" => ("attribute_does_not_equal", Some("argument_does_not_equal")),
        "AttributeIn" => ("attribute_in", Some("argument_in")),
        "DataOneOf" => ("data_one_of", None),
        _ => return None,
    };
    Some(Named { name, suggest })
}

fn argument_validation(name: &str) -> Option<Named> {
    let (name, suggest) = match name.strip_prefix("Ash.Resource.Validation.")? {
        "ArgumentEquals" => ("argument_equals", "attribute_equals"),
        "ArgumentDoesNotEqual" => ("argument_does_not_equal", "attribute_does_not_equal"),
        "ArgumentIn" => ("argument_in", "one_of"),
        _ => return None,
    };
    Some(Named { name, suggest: Some(suggest) })
}

/// Where validations are used, and the arguments they can refer to there.
struct Place<'a> {
    path: Vec<&'a str>,
    arguments: Vec<Atom>,
}

pub(super) fn attributes_and_arguments(resource: Resource, report: &mut Report) {
    let dsl = &resource.def().dsl;
    let of_types = |on: &[ActionType]| argument_names(resource, |a| on.contains(&a.type_));

    for validation in &dsl.validations {
        let place = Place { path: vec!["validations"], arguments: of_types(&validation.on) };
        check(resource, &place, Some(&validation.validation), &validation.where_, report);
    }
    for change in &dsl.changes {
        let place = Place { path: vec!["changes"], arguments: of_types(&change.on) };
        check(resource, &place, None, &change.where_, report);
    }
    for preparation in &dsl.preparations {
        let place = Place { path: vec!["preparations"], arguments: of_types(&preparation.on) };
        check(resource, &place, None, &preparation.where_, report);
    }
    for action in resource.actions() {
        let place = Place {
            path: vec!["actions", action.name.as_str()],
            arguments: action.arguments.iter().map(|a| a.name).collect(),
        };
        check_steps(resource, &place, &action.steps, report);
        for emit in &action.emits {
            check(resource, &place, None, &emit.where_, report);
        }
    }
    for pipeline in &dsl.pipelines {
        let place = Place {
            path: vec!["pipelines", pipeline.name.as_str()],
            arguments: argument_names(resource, |_| true),
        };
        check_steps(resource, &place, &pipeline.steps, report);
    }
}

fn argument_names(resource: Resource, applies: impl Fn(&Action) -> bool) -> Vec<Atom> {
    let actions = resource.actions().iter().filter(|action| applies(action));
    actions.flat_map(|action| action.arguments.iter().map(|a| a.name)).collect()
}

fn check_steps(resource: Resource, place: &Place, steps: &[ActionStep], report: &mut Report) {
    for step in steps {
        let (validation, where_) = match step {
            ActionStep::Validation(def) => (Some(&def.validation), &def.where_),
            ActionStep::Change(def) => (None, &def.where_),
            ActionStep::Preparation(def) => (None, &def.where_),
            ActionStep::PipeThrough(_) | ActionStep::Emit(_) => continue,
        };
        check(resource, place, validation, where_, report);
    }
}

fn check(
    resource: Resource,
    place: &Place,
    validation: Option<&Arc<dyn Validation>>,
    where_: &[Arc<dyn Validation>],
    report: &mut Report,
) {
    for validation in validation.into_iter().chain(where_) {
        for_each_leaf(&**validation, &mut |name, opts| {
            let message = if let Some(validation) = attribute_validation(&name) {
                (opts.get_atom("attribute"))
                    .filter(|name| resource.attribute(*name).is_none())
                    .map(|name| attribute_message(resource, place, &validation, name))
            } else if let Some(validation) = argument_validation(&name) {
                (opts.get_atom("argument"))
                    .filter(|name| !place.arguments.contains(name))
                    .map(|name| argument_message(resource, place, &validation, name))
            } else {
                None
            };
            if let Some(message) = message {
                let error = resource.error(&place.path, message);
                // Emits are checked on their own, and as a step.
                if !report.errors.contains(&error) {
                    report.error(error);
                }
            }
        });
    }
}

/// Visits the validations that `any`, `all` and `negate` consist of.
pub(super) fn for_each_leaf(validation: &dyn Validation, f: &mut dyn FnMut(Atom, &Keyword)) {
    let nested = validation.nested();
    if nested.is_empty() {
        f(validation.name(), &validation.opts());
    } else {
        nested.iter().for_each(|validation| for_each_leaf(&**validation, f));
    }
}

fn attribute_message(resource: Resource, place: &Place, validation: &Named, name: Atom) -> String {
    let function = validation.name;
    let base = format!(
        "`{function}` refers to `{name:?}`, but `{name:?}` is not an attribute on `{resource:?}`."
    );
    match (place.arguments.contains(&name), validation.suggest) {
        (true, Some(suggest)) => {
            format!("{base}\n\n`{name:?}` is an argument. Did you mean `{suggest}`?")
        }
        (true, None) => format!(
            "{base}\n\n`{name:?}` is an argument, and `{function}` only validates attributes."
        ),
        (false, suggest) => match actions_with_argument(resource, name) {
            None => base,
            Some(actions) => format!(
                "{base}\n\n`{name:?}` is an argument on {actions}. Did you mean `{}`?",
                suggest.unwrap_or("an argument validation")
            ),
        },
    }
}

fn argument_message(resource: Resource, place: &Place, validation: &Named, name: Atom) -> String {
    let scope = match &place.path[..] {
        ["actions", action, ..] => format!(" on the `{:?}` action", Atom::new(action)),
        _ => " on this resource".into(),
    };
    let base = format!(
        "`{}` refers to `{name:?}`, but `{name:?}` is not an argument{scope}.",
        validation.name
    );
    if resource.attribute(name).is_some() {
        let suggestion =
            validation.suggest.map(|s| format!(" Did you mean `{s}`?")).unwrap_or_default();
        return format!("{base}\n\n`{name:?}` is an attribute.{suggestion}");
    }
    match actions_with_argument(resource, name) {
        None => format!("{base} It is not an attribute either."),
        Some(actions) => format!("{base}\n\n`{name:?}` is an argument on {actions}."),
    }
}

/// Describes the actions that have an argument.
fn actions_with_argument(resource: Resource, name: Atom) -> Option<String> {
    let names: Vec<String> = (resource.actions().iter())
        .filter(|action| action.argument(name).is_some())
        .map(|action| format!("`{:?}`", action.name))
        .collect();
    match &names[..] {
        [] => None,
        [name] => Some(format!("the {name} action")),
        names => Some(format!("the {} actions", names.join(", "))),
    }
}

/// Visits every validation, change and preparation of the resource, also the conditions of others, with where it
/// is and the arguments that there are.
pub(super) fn for_each_place(resource: Resource, f: &mut dyn FnMut(&[&str], &[Atom], StepRef<'_>)) {
    let dsl = &resource.def().dsl;
    let of_types = |on: &[ActionType]| argument_names(resource, |a| on.contains(&a.type_));
    let mut visit = |path: &[&str], arguments: &[Atom], step: &ActionStep| {
        let (where_, location) = match step {
            ActionStep::Change(def) => {
                f(path, arguments, StepRef::Change(def));
                (&def.where_, def.location)
            }
            ActionStep::Validation(def) => {
                f(path, arguments, StepRef::Validation(&*def.validation, def.location));
                (&def.where_, def.location)
            }
            ActionStep::Preparation(def) => {
                f(path, arguments, StepRef::Preparation(def));
                (&def.where_, def.location)
            }
            ActionStep::PipeThrough(_) | ActionStep::Emit(_) => return,
        };
        for condition in where_ {
            f(path, arguments, StepRef::Validation(&**condition, location));
        }
    };
    for def in &dsl.validations {
        visit(&["validations"], &of_types(&def.on), &ActionStep::Validation(def.clone()));
    }
    for def in &dsl.changes {
        visit(&["changes"], &of_types(&def.on), &ActionStep::Change(def.clone()));
    }
    for def in &dsl.preparations {
        visit(&["preparations"], &of_types(&def.on), &ActionStep::Preparation(def.clone()));
    }
    // The steps of pipelines are in the actions that use them.
    for action in resource.actions() {
        let arguments: Vec<Atom> = action.arguments.iter().map(|a| a.name).collect();
        for step in &action.steps {
            visit(&["actions", action.name.as_str()], &arguments, step);
        }
    }
}
