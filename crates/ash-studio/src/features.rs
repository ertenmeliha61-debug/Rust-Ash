//! What extensions say about themselves, see [`ash::describe`]. The studio knows none of them.

use crate::blueprint::{
    Case, Failure, Labels, Link, LinkLabel, Origin, Source, State, StateMachine, Step, StepKind,
    Transition, Trigger,
};
use crate::known::{Known, action_id};
use crate::phrases::Text;
use ash::describe::{self, Place, Said};
use ash::resource::ChangeDef;
use ash::{Action, Location, Resource};
use std::sync::Arc;

/// What one extension says about an action. It can also say nothing about it.
pub(crate) struct Voice {
    /// Its name as in [`crate_of`].
    name: String,
    pub features: Vec<(Place, Step)>,
    /// Where the steps were written that it describes, and when these run.
    written: Vec<(Source, Vec<Text>)>,
}
impl Voice {
    /// Whether it says what something from a crate does. For what is written in the action, it has to say
    /// something about this action.
    fn speaks_for(&self, crate_name: &str, is_written: bool) -> bool {
        self.name.starts_with(crate_name) && (!is_written || !self.features.is_empty())
    }
    /// Its features. When there is one for each step that somebody has written, they belong together.
    pub fn into_features(self) -> Vec<(Place, Step)> {
        let is_same = self.written.len() == self.features.len();
        let mut written = self.written.into_iter().filter(|_| is_same);
        let with_source = |(place, mut step): (Place, Step)| {
            if let Some((source, conditions)) = written.next() {
                step.source = Some(source);
                step.conditions = conditions;
            }
            (place, step)
        };
        self.features.into_iter().map(with_source).collect()
    }
}

pub(crate) fn of_action(
    known: &Known,
    resource: Resource,
    action: &Action,
) -> (Vec<Voice>, Vec<Trigger>) {
    let (mut voices, mut triggers) = (vec![], vec![]);
    for extension in resource.extensions() {
        let described = extension.describe_action(resource, action);
        triggers.extend(described.triggers.iter().map(trigger));
        let name = plain(&extension.name());
        // One of another crate knows what it says about the other actions, and what is not worth a word here.
        let is_foreign = !name.starts_with(&crate_of(&resource.name()));
        let mut others = resource.actions().iter().filter(|_| is_foreign);
        let speaks =
            |action: &Arc<Action>| !extension.describe_action(resource, action).features.is_empty();
        if !described.features.is_empty() || others.any(speaks) {
            let features = described.features.iter();
            voices.push(Voice {
                name,
                features: features.map(|one| (one.place, feature(known, one))).collect(),
                written: vec![],
            });
        }
    }
    (voices, triggers)
}
/// What a change, validation or preparation says about itself, with where it was written.
pub(crate) fn own(
    known: &Known,
    features: Vec<describe::Feature>,
    location: Option<Location>,
    conditions: impl FnOnce() -> Vec<Text>,
) -> Vec<(Place, Step)> {
    if features.is_empty() {
        return vec![];
    }
    let (source, conditions) = (location.map(Source::from), conditions());
    let step = |one: &describe::Feature| Step {
        source: source.clone(),
        conditions: conditions.clone(),
        ..feature(known, one)
    };
    features.iter().map(|one| (one.place, step(one))).collect()
}
fn feature(known: &Known, feature: &describe::Feature) -> Step {
    let refusal = feature.refusal.as_ref();
    Step {
        detail: feature.code.clone(),
        notes: texts(&feature.notes),
        cases: feature
            .cases
            .iter()
            .map(|(when, then)| Case { when: when.into(), then: then.into() })
            .collect(),
        links: feature.links.iter().filter_map(|one| link(known, one)).collect(),
        failure: refusal.map(|refusal| Failure {
            status: refusal.status,
            code: refusal.code,
            message: Some(refusal.message.clone()).filter(|message| !message.is_empty()),
        }),
        origin: Origin::Extension,
        ..Step::new(StepKind::Feature(feature.kind.as_str()), &feature.title)
    }
}
fn link(known: &Known, link: &describe::FeatureLink) -> Option<Link> {
    let label = || LinkLabel::Said((&link.label).into());
    match link.action {
        Some(action) => known.action_link(link.resource, action, label()),
        None => known.resource_link(link.resource, label()),
    }
}
fn trigger(trigger: &describe::Trigger) -> Trigger {
    Trigger {
        kind: trigger.kind.as_str(),
        name: trigger.name.to_string(),
        title: (&trigger.title).into(),
        code: trigger.code.clone(),
        timezone: trigger.timezone.clone(),
        condition: trigger.condition.clone(),
        notes: texts(&trigger.notes),
    }
}
fn texts(all: &[Said]) -> Vec<Text> {
    all.iter().map(Text::from).collect()
}

pub(crate) fn of_resource(resource: Resource) -> (Vec<StateMachine>, Vec<Text>) {
    let (mut machines, mut notes) = (vec![], vec![]);
    for extension in resource.extensions() {
        let described = extension.describe_resource(resource);
        machines.extend(described.states.iter().map(|machine| states(resource, machine)));
        notes.extend(texts(&described.notes));
    }
    (machines, notes)
}
fn states(resource: Resource, machine: &describe::StateMachine) -> StateMachine {
    let names = |names: &[ash::Atom]| names.iter().map(ToString::to_string).collect();
    let state = |(name, labels): &(ash::Atom, ash::Labels)| State {
        name: name.to_string(),
        labels: Labels::of(name, labels),
        initial: machine.initial.contains(name),
    };
    let transitions =
        machine.transitions.iter().filter(|one| resource.action(one.action).is_some());
    let transition = |one: &describe::Transition| Transition {
        action: action_id(resource, one.action),
        from: names(&one.from),
        to: names(&one.to),
    };
    StateMachine {
        field: machine.field.to_string(),
        states: machine.states.iter().map(state).collect(),
        transitions: transitions.map(transition).collect(),
    }
}

/// Whether an extension says itself what a change, validation or preparation does, so that it is not shown twice.
///
/// That is true for types from the crate of an extension that describes the action. In the crate of the
/// application, it is only true for what a transformer has added, which nobody has written in a resource. When an extension
/// of another crate describes other actions but not this one, what it has added here does nothing worth a word.
pub(crate) fn describes(
    voices: &mut [Voice],
    resource: Resource,
    type_name: &str,
    location: Option<Location>,
    conditions: impl FnOnce() -> Vec<Text>,
) -> bool {
    let of = crate_of(type_name);
    if location.is_some() && of == crate_of(&resource.name()) {
        return false;
    }
    let is_written = location.is_some();
    let Some(voice) = voices.iter_mut().find(|voice| voice.speaks_for(&of, is_written)) else {
        return false;
    };
    voice.written.extend(location.map(|location| (location.into(), conditions())));
    true
}
/// Whether a change is from an extension that says what it does. One that changes other fields would say so.
pub(crate) fn is_known(voices: &[Voice], resource: Resource, change: &ChangeDef) -> bool {
    let (of, is_written) = (crate_of(&change.change.name()), change.location.is_some());
    let is_own = is_written && of == crate_of(&resource.name());
    !is_own && voices.iter().any(|voice| voice.speaks_for(&of, is_written))
}
/// `ashjobs` for `ash_jobs::RunLater` and for `Ash.Jobs.RunLater`, and `ashresource` for what is built in.
fn crate_of(name: &str) -> String {
    let mut parts = name.split([':', '.']);
    let first = parts.next().unwrap_or_default();
    match first == "Ash" {
        true => plain(&format!("{first}{}", parts.next().unwrap_or_default())),
        false => plain(first),
    }
}
fn plain(name: &str) -> String {
    name.chars().filter(|char| char.is_alphanumeric()).collect::<String>().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_is_known_by_all_of_its_names() {
        assert_eq!(crate_of("ash_jobs::change::RunLater"), "ashjobs");
        assert_eq!(crate_of("Ash.Jobs.RunLater"), "ashjobs");
        assert!(plain("Ash.Jobs").starts_with("ashjobs"));
        assert!(plain("MyApp.Slow").starts_with(&crate_of("my_app::Wait")));
        assert!(!plain("Ash.Api.Expose").starts_with(&crate_of("Ash.Resource.Change.Load")));
    }
}
