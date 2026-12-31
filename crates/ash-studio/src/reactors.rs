//! Reactors: what generic actions run, with the ones inside of them.

use crate::blueprint::{Branch, Link, LinkKind, ReactorArgument, ReactorInput, ReactorStep};
use crate::known::Known;
use crate::phrases::{Phrase, Text};
use crate::{blueprint, logic, phrases, text};
use ash::Resource;
use ash::reactor::{Reactor, Step, StepUses};
use ash::resource::ActionType;
use ash::resource::info::underscore;
use reactor::{Argument, Name, Source, StepImpl};
use std::sync::Arc;

type Value = ash::Value;

/// The resources that the steps use, also those inside of other steps and reactors.
pub(crate) fn resources(reactor: &Reactor) -> Vec<Resource> {
    fn collect(step: &Step<Value>, found: &mut Vec<Resource>) {
        found.extend(StepUses::of(step).resources);
        for inner in step.implementation.nested_steps() {
            collect(&inner, found);
        }
        if let Some(inner) = step.implementation.inner_reactor() {
            inner.steps().iter().for_each(|step| collect(step, found));
        }
    }
    let mut found = vec![];
    reactor.steps().iter().for_each(|step| collect(step, &mut found));
    found
}

/// Adds the reactor to the document, unless it is there already.
pub(crate) fn link(known: &Known, reactor: &Reactor, label: &'static str) -> Link {
    let id = reactor.name().to_string();
    let is_new = !known.reactors.borrow().contains_key(&id);
    if is_new {
        // A reactor can run itself.
        known.reactors.borrow_mut().insert(id.clone(), None);
        let described = describe(known, reactor, &id);
        known.reactors.borrow_mut().insert(id.clone(), Some(described));
    }
    Link { kind: LinkKind::Reactor, id, label: label.into() }
}
fn describe(known: &Known, reactor: &Reactor, id: &str) -> blueprint::Reactor {
    let input = |input: &reactor::Input<Value>| ReactorInput {
        name: input.name.to_string(),
        default: input.default.as_ref().map(short),
        description: input.description.clone(),
    };
    blueprint::Reactor {
        id: id.to_owned(),
        name: text::last_segment(id).to_owned(),
        description: reactor.description().map(str::to_owned),
        inputs: reactor.inputs().iter().map(input).collect(),
        steps: steps(known, reactor.steps(), id),
        returns: reactor.returns().map(|name| format!("{id}/{name}")),
    }
}
/// The steps next to each other. Those that only collect the input of another one are left out: that one
/// shows where its input comes from.
fn steps(known: &Known, steps: &[Arc<Step<Value>>], parent: &str) -> Vec<ReactorStep> {
    let shown = steps.iter().filter(|step| !step.name.is_composite());
    shown.map(|own| step(known, own, steps, parent)).collect()
}
fn step(
    known: &Known,
    step: &Step<Value>,
    siblings: &[Arc<Step<Value>>],
    parent: &str,
) -> ReactorStep {
    let implementation = &*step.implementation;
    let (kind, uses) = (kind(implementation), StepUses::of(step));
    let id = format!("{parent}/{}", step.name);
    let sources = sources(step, siblings);

    let mut needed: Vec<Name> = vec![];
    needs(step, siblings, &mut needed);
    let is_sibling = |name: &Name| siblings.iter().any(|sibling| sibling.name == *name);
    let after: Vec<String> = siblings
        .iter()
        .filter(|sibling| needed.contains(&sibling.name) && !sibling.name.is_composite())
        .filter(|sibling| is_sibling(&sibling.name) && sibling.name != step.name)
        .map(|sibling| format!("{parent}/{}", sibling.name))
        .collect();

    let mut links = vec![];
    if let (Some(action), [resource]) = (uses.action, uses.resources.as_slice()) {
        links.extend(known.action_link(*resource, action, "calls"));
        let undo =
            uses.undo_action.and_then(|undo| known.action_link(*resource, undo, "undoes_with"));
        links.extend(undo);
    } else {
        links.extend(uses.resources.iter().filter_map(|r| known.resource_link(*r, "locks")));
    }
    if let Some(inner) = implementation.inner_reactor() {
        links.push(link(known, inner, "runs"));
    }

    let branches = implementation.nested_branches();
    let has_branches = branches.iter().any(|branch| !branch.is_empty());
    let several = branches.len() > 1 || kind == "switch";
    let branch = |(index, steps): (usize, &Vec<Arc<Step<Value>>>)| Branch {
        label: several.then(|| match implementation.describe_branch(index).as_str() {
            "default" => phrases::OTHERWISE.into(),
            _ => phrases::WHEN_IT_MATCHES.into(),
        }),
        steps: self::steps(known, steps, &format!("{id}/{index}")),
    };
    let branches = branches.iter().enumerate().filter(|_| has_branches).map(branch).collect();
    // What the developer says is better than what is the same for all steps of a kind.
    let (title, description) = match (title(step, &kind, &uses), step.description.clone()) {
        (Some(title), description) => (title, description),
        (None, Some(description)) => (Text::Own(description), None),
        (None, None) => (Text::Own(text::sentence(&step.name.to_string().replace('_', " "))), None),
    };
    ReactorStep {
        name: step.name.to_string(),
        title,
        description,
        after,
        arguments: sources.into_iter().map(argument).collect(),
        max_retries: step.max_retries,
        undo: step.is_undone() || uses.undo_action.is_some(),
        compensate: step.can_compensate(),
        conditional: !step.guards.is_empty(),
        links,
        logic: logic::of_code(known, step.location.map(Into::into).as_ref(), &id),
        source: step.location.map(Into::into),
        branches,
        kind,
        id,
    }
}

/// The arguments of a step, with those of the steps that only collect them.
fn sources<'a>(
    step: &'a Step<Value>,
    siblings: &'a [Arc<Step<Value>>],
) -> Vec<&'a Argument<Value>> {
    let mut all = vec![];
    for argument in &step.arguments {
        match helper(argument, siblings) {
            Some(helper) => all.extend(sources(helper, siblings)),
            None if is_empty(argument) => {}
            None => all.push(argument),
        }
    }
    all
}
fn helper<'a>(
    argument: &Argument<Value>,
    siblings: &'a [Arc<Step<Value>>],
) -> Option<&'a Step<Value>> {
    let Source::Result(name) = &argument.template.source else { return None };
    let step = siblings.iter().find(|step| step.name == *name && name.is_composite())?;
    Some(step)
}
/// What is made for a step that was given nothing.
fn is_empty(argument: &Argument<Value>) -> bool {
    matches!(&argument.template.source, Source::Value(Value::Map(map)) if map.is_empty())
}
/// The steps that a step waits for, also because of the steps inside of it.
fn needs(step: &Step<Value>, siblings: &[Arc<Step<Value>>], needed: &mut Vec<Name>) {
    let results = sources(step, siblings).into_iter().filter_map(|argument| {
        match &argument.template.source {
            Source::Result(name) => Some(name.clone()),
            _ => None,
        }
    });
    needed.extend(results);
    needed.extend(step.wait_for.iter().cloned());
    for branch in step.implementation.nested_branches() {
        for inner in &branch {
            needs(inner, &branch, needed);
        }
    }
}
fn argument(argument: &Argument<Value>) -> ReactorArgument {
    let path: String = argument.template.path.iter().map(|key| format!(".{key}")).collect();
    let (from, text) = match &argument.template.source {
        Source::Input(name) => ("input", name.to_string()),
        Source::Result(name) => ("step", name.to_string()),
        Source::Element(name) => ("element", name.to_string()),
        Source::Value(value) => ("value", short(value)),
    };
    ReactorArgument { name: argument.name.to_string(), from, text: format!("{text}{path}") }
}
fn short(value: &Value) -> String {
    let text = text::value(value);
    match text.chars().count() > 80 {
        true => format!("{}…", text.chars().take(80).collect::<String>()),
        false => text,
    }
}

/// `create`, `step`, `map` and so on, as in `reactor!`.
fn kind(implementation: &dyn StepImpl<Value>) -> String {
    let name = implementation.describe();
    match name.as_str() {
        "Reactor.Step.ReturnAllArguments" => return "collect".to_owned(),
        "Reactor.Step.Fail" => return "flunk".to_owned(),
        "Reactor.Step.AnonFn" => return "step".to_owned(),
        _ => {}
    }
    let own = name.strip_prefix("Ash.Reactor.").or_else(|| name.strip_prefix("Reactor.Step."));
    match own {
        Some(own) => underscore(own.strip_suffix("Step").unwrap_or(own)),
        None => "step".to_owned(),
    }
}
/// Nothing when only the kind of the step is known.
fn title(step: &Step<Value>, kind: &str, uses: &StepUses) -> Option<Text> {
    let implementation = &*step.implementation;
    if let (Some(name), [resource]) = (uses.action, uses.resources.as_slice()) {
        let action = resource.action(name);
        let resource = resource.name();
        let of = || text::last_segment(resource.as_str()).into();
        let phrase = match kind {
            "bulk_create" => phrases::CREATE_MANY,
            "bulk_update" => phrases::UPDATE_MANY,
            "bulk_destroy" => phrases::DESTROY_MANY,
            "read" => phrases::READ_MANY,
            "action" => {
                let values = [("action", name.to_string().into()), ("resource", of())];
                return Some(phrases::RUN_ACTION.with(values));
            }
            "create" => phrases::CREATE_RECORD,
            "update" => phrases::UPDATE_RECORD,
            "destroy" => phrases::DESTROY_RECORD,
            _ => phrases::GET_RECORD,
        };
        let what = phrase.with([("resource", of())]);
        let is_usual = action.is_some_and(|action| {
            action.primary
                && (action.type_ == ActionType::Read || action.type_.as_str() == name.as_str())
        });
        return Some(match is_usual {
            true => what,
            false => phrases::WITH_ACTION
                .with([("what", what.into()), ("action", name.to_string().into())]),
        });
    }
    let of_reactor = |phrase: Phrase| {
        let inner = implementation.inner_reactor().map(|inner| inner.name().to_string());
        let inner = inner.as_deref().map(text::last_segment).unwrap_or_default();
        Some(phrase.with([("name", inner.into())]))
    };
    match kind {
        "compose" => of_reactor(phrases::RUN_REACTOR),
        "recurse" => of_reactor(phrases::REPEAT_REACTOR),
        "step" => {
            let name = implementation.describe();
            let words = (name != "Reactor.Step.AnonFn").then(|| text::words(&name)).flatten();
            words.map(Text::Own)
        }
        _ => None,
    }
}
