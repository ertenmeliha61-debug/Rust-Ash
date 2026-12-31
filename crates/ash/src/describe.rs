//! What extensions do, in words for people.
//!
//! A cache, a limit or a schedule changes how an action works, but nobody can see that in its changes and
//! validations. So an extension says it itself, with [`Extension::describe_action`] and
//! [`Extension::describe_resource`]. Ash Studio shows it next to everything else that the action does.
//!
//! ```
//! use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said};
//! use ash::prelude::*;
//! use ash::resource::{Action, Extension};
//!
//! pub struct Slow;
//! impl Extension for Slow {
//!     fn name(&self) -> Atom {
//!         atom!("MyApp.Slow")
//!     }
//!     fn describe_action(&self, _: Resource, _: &Action) -> ActionDescription {
//!         let title = Said::new(
//!             "{seconds}초 기다림", "{seconds} 秒待つ", "Wait for {seconds} seconds", "等待 {seconds} 秒", "等待 {seconds} 秒",
//!         );
//!         let wait = Feature::new(Place::Before, FeatureKind::Other, title.with("seconds", "5"));
//!         ActionDescription::default().feature(wait)
//!     }
//! }
//! ```
//!
//! [`Extension::describe_action`]: crate::resource::Extension::describe_action
//! [`Extension::describe_resource`]: crate::resource::Extension::describe_resource

use crate::{Atom, Labels, Resource, UtcDateTime};
use parking_lot::RwLock;
use std::sync::Arc;

/// A sentence in the languages of the people who read it, with `{names}` for what is filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub texts: Labels,
    pub values: Vec<(&'static str, Filling)>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Filling {
    /// A name or code, the same in all languages.
    Code(String),
    Said(Said),
}
impl From<&str> for Filling {
    fn from(code: &str) -> Self {
        Filling::Code(code.to_owned())
    }
}
impl From<String> for Filling {
    fn from(code: String) -> Self {
        Filling::Code(code)
    }
}
impl From<Said> for Filling {
    fn from(said: Said) -> Self {
        Filling::Said(said)
    }
}
impl Said {
    /// In Korean, Japanese, English, Traditional Chinese as in Taiwan, and Simplified Chinese.
    pub fn new(ko: &str, ja: &str, en: &str, zh_tw: &str, zh_cn: &str) -> Said {
        let texts = [("ko", ko), ("ja", ja), ("en", en), ("zh-TW", zh_tw), ("zh-CN", zh_cn)];
        Said { texts: Labels::new(texts), values: vec![] }
    }
    /// A name that is the same in all languages, and no code: `Stripe`.
    pub fn own(name: &str) -> Said {
        Said::new(name, name, name, name, name)
    }
    /// What developers have named themselves, with their own `labels`.
    pub fn named(labels: Labels) -> Said {
        Said { texts: labels, values: vec![] }
    }
    pub fn with(mut self, name: &'static str, value: impl Into<Filling>) -> Said {
        self.values.push((name, value.into()));
        self
    }
    /// The sentence with everything filled in. In English when there is none in this language.
    pub fn text(&self, language: &str) -> String {
        let mut text =
            self.texts.get(language).or(self.texts.get("en")).unwrap_or_default().to_owned();
        for (name, value) in &self.values {
            let value = match value {
                Filling::Code(code) => code.clone(),
                Filling::Said(said) => said.text(language),
            };
            text = text.replace(&format!("{{{name}}}"), &value);
        }
        text
    }
}

/// When something happens, in the order of an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// Before anything else, such as a limit for the number of calls.
    First,
    /// Together with the changes, validations and preparations.
    Logic,
    /// After the policies have allowed it, and before a transaction begins.
    Allowed,
    /// Before the data layer is called, in the transaction when there is one.
    Before,
    /// Instead of or around the call of the data layer or function, such as a cache.
    Run,
    /// After it, still in the transaction.
    After,
    /// After the transaction was committed.
    Committed,
}
/// What it is about. It decides which icon there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureKind {
    Cache,
    Limit,
    Lock,
    /// Something that runs later.
    Job,
    Mail,
    File,
    /// A call of another system.
    Remote,
    /// Who signs in, and with what.
    Identity,
    /// A record of what has happened.
    History,
    /// Which state follows which.
    State,
    Search,
    /// Something that is only there for some.
    Switch,
    Other,
}
impl FeatureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FeatureKind::Cache => "cache",
            FeatureKind::Limit => "limit",
            FeatureKind::Lock => "lock",
            FeatureKind::Job => "job",
            FeatureKind::Mail => "mail",
            FeatureKind::File => "file",
            FeatureKind::Remote => "remote",
            FeatureKind::Identity => "identity",
            FeatureKind::History => "history",
            FeatureKind::State => "state",
            FeatureKind::Search => "search",
            FeatureKind::Switch => "switch",
            FeatureKind::Other => "other",
        }
    }
}

/// One thing that an extension does when an action runs.
#[derive(Clone, Debug)]
pub struct Feature {
    pub place: Place,
    pub kind: FeatureKind,
    /// `Use the cache for 5 minutes`
    pub title: Said,
    /// The code that says the rest, such as the key of a cache.
    pub code: Option<String>,
    /// More sentences, below the title.
    pub notes: Vec<Said>,
    /// What happens in each case, such as when something is in the cache and when it is not.
    pub cases: Vec<(Said, Said)>,
    /// Actions and resources that it has to do with.
    pub links: Vec<FeatureLink>,
    /// How the call ends when it does not go on.
    pub refusal: Option<Refusal>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureLink {
    pub resource: Resource,
    pub action: Option<Atom>,
    /// What the link is about: `runs later`, `clears`.
    pub label: Said,
}
/// What a client gets, see `ash_api::ClientError`.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}
impl Feature {
    pub fn new(place: Place, kind: FeatureKind, title: Said) -> Feature {
        let (notes, cases, links) = (vec![], vec![], vec![]);
        Feature { place, kind, title, code: None, notes, cases, links, refusal: None }
    }
    pub fn code(mut self, code: impl Into<String>) -> Feature {
        self.code = Some(code.into());
        self
    }
    pub fn note(mut self, note: Said) -> Feature {
        self.notes.push(note);
        self
    }
    pub fn case(mut self, when: Said, then: Said) -> Feature {
        self.cases.push((when, then));
        self
    }
    pub fn link(mut self, resource: Resource, action: Option<Atom>, label: Said) -> Feature {
        self.links.push(FeatureLink { resource, action, label });
        self
    }
    pub fn refuses(mut self, status: u16, code: &'static str, message: &str) -> Feature {
        self.refusal = Some(Refusal { status, code, message: message.to_owned() });
        self
    }
}

/// How an action starts when nobody calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    /// At certain times.
    Schedule,
    /// For each record that a condition is true for, at certain times.
    Condition,
    /// When another system sends something.
    Webhook,
}
impl TriggerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TriggerKind::Schedule => "schedule",
            TriggerKind::Condition => "condition",
            TriggerKind::Webhook => "webhook",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Trigger {
    pub kind: TriggerKind,
    /// Unique for the action.
    pub name: Atom,
    /// `At 03:00 on the first day of each month`
    pub title: Said,
    /// `0 3 1 * *`, or the path of a webhook.
    pub code: Option<String>,
    /// `Asia/Seoul`
    pub timezone: Option<String>,
    /// The condition of the records.
    pub condition: Option<String>,
    pub notes: Vec<Said>,
}

/// What extensions add to one action.
#[derive(Clone, Debug, Default)]
pub struct ActionDescription {
    pub features: Vec<Feature>,
    pub triggers: Vec<Trigger>,
}
impl ActionDescription {
    pub fn feature(mut self, feature: Feature) -> Self {
        self.features.push(feature);
        self
    }
    pub fn trigger(mut self, trigger: Trigger) -> Self {
        self.triggers.push(trigger);
        self
    }
}

/// The states of a field, and the actions that lead from one to another.
#[derive(Clone, Debug)]
pub struct StateMachine {
    pub field: Atom,
    /// Each with its names for people.
    pub states: Vec<(Atom, Labels)>,
    pub initial: Vec<Atom>,
    pub transitions: Vec<Transition>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub action: Atom,
    pub from: Vec<Atom>,
    pub to: Vec<Atom>,
}
/// What extensions add to a resource.
#[derive(Clone, Debug, Default)]
pub struct ResourceDescription {
    pub states: Vec<StateMachine>,
    /// `Destroyed records can be restored`
    pub notes: Vec<Said>,
}

// ----------------------------------------------------------------------------------- What happens now

/// How the runs of one action are going, for people who look after the backend.
#[derive(Clone, Debug)]
pub struct Runs {
    pub resource: Resource,
    pub action: Atom,
    /// The name of the [`Trigger`], or `None` for what other actions have asked for.
    pub trigger: Option<Atom>,
    pub next: Option<UtcDateTime>,
    pub last: Option<UtcDateTime>,
    /// Whether the last one has worked. `None` when there was none, or it still runs.
    pub worked: Option<bool>,
    /// What was wrong the last time.
    pub error: Option<String>,
    pub waiting: usize,
    pub running: usize,
    pub failed: usize,
}
type Reports = Arc<dyn Fn() -> crate::Result<Vec<Runs>> + Send + Sync>;
static REPORTS: RwLock<Option<Reports>> = RwLock::new(None);

/// Says who knows about the runs. A job queue calls this when it starts.
pub fn report_runs_with(report: impl Fn() -> crate::Result<Vec<Runs>> + Send + Sync + 'static) {
    *REPORTS.write() = Some(Arc::new(report));
}
/// What runs, has run and will run. `None` when there is no job queue. It can ask a database, so it blocks.
pub fn runs() -> Option<crate::Result<Vec<Runs>>> {
    let report = REPORTS.read().clone();
    report.map(|report| report())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_are_filled_in() {
        let when = Said::new("매일", "毎日", "every day", "每天", "每天");
        let said = Said::new(
            "{when} {name}",
            "{when}に {name}",
            "{name} {when}",
            "{when} {name}",
            "{when} {name}",
        );
        let said = said.with("name", "close_month").with("when", when);
        assert_eq!(said.text("en"), "close_month every day");
        assert_eq!(said.text("ko"), "매일 close_month");
        assert_eq!(said.text("fr"), "close_month every day");
    }
}
