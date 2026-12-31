//! The change that asks for another action.

use ash::describe::Feature;
use ash::later::Later;
use ash::prelude::*;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::{ActionType, ResourceRef};
use ash::types::Atomic;
use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

/// Runs another action once this one has succeeded. For creates, updates and destroys:
///
/// ```
/// use ash::prelude::*;
/// use ash_jobs::{Jobs, run_later};
///
/// resource! {
///     pub Order, domain: Shop, data_layer: Ets, extensions: [Jobs];
///     attributes { uuid_primary_key :id  attribute :receipt, :string }
///     actions {
///         defaults [:read]
///         create :buy { change run_later(:send_receipt) }
///         update :send_receipt { change set_attribute(:receipt, "sent") }
///     }
/// }
/// domain! { pub Shop; resources { resource Order } }
/// ```
///
/// * An update or destroy gets the record of this action. Use [`key_with`](RunLater::key_with) for another one.
/// * It runs as the same actor, and in the same tenant. Without an actor, it runs without authorization.
/// * The job belongs to the transaction of the action when the queue is in the same database. A queue in memory gets it
///   after the transaction.
///
/// The change is atomic: it only needs the result of the action, so it does not keep it from being done in one
/// statement.
pub fn run_later(action: impl Into<Atom>) -> RunLater {
    RunLater {
        action: action.into(),
        resource: None,
        wait: Duration::ZERO,
        input: Input::Fixed(Map::new()),
        key: None,
        priority: 0,
        max_attempts: None,
        is_unique: false,
        as_system: false,
    }
}

type MapFn = dyn Fn(&Changeset, &Record) -> Map + Send + Sync;
#[derive(Clone)]
enum Input {
    Fixed(Map),
    From(Arc<MapFn>),
}
/// See [`run_later`].
#[derive(Clone)]
pub struct RunLater {
    pub(crate) action: Atom,
    resource: Option<ResourceRef>,
    pub(crate) wait: Duration,
    input: Input,
    key: Option<Arc<MapFn>>,
    priority: i32,
    pub(crate) max_attempts: Option<u32>,
    is_unique: bool,
    pub(crate) as_system: bool,
}
impl RunLater {
    /// The resource of the action, if it is another one.
    pub fn on(mut self, resource: impl Into<ResourceRef>) -> Self {
        self.resource = Some(resource.into());
        self
    }
    /// Waits for this many seconds.
    pub fn wait(mut self, seconds: u64) -> Self {
        self.wait = Duration::from_secs(seconds);
        self
    }
    pub fn input(mut self, input: impl Into<Map>) -> Self {
        self.input = Input::Fixed(input.into());
        self
    }
    /// Input that depends on the changeset and on the resulting record.
    pub fn input_with(
        mut self,
        input: impl Fn(&Changeset, &Record) -> Map + Send + Sync + 'static,
    ) -> Self {
        self.input = Input::From(Arc::new(input));
        self
    }
    /// The primary key of the record to update or destroy, as in `|_, order| map! { id: order.value("customer_id") }`.
    pub fn key_with(
        mut self,
        key: impl Fn(&Changeset, &Record) -> Map + Send + Sync + 'static,
    ) -> Self {
        self.key = Some(Arc::new(key));
        self
    }
    /// More urgent ones have higher numbers. 0 is usual.
    pub fn priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }
    /// How often it is tried when it fails. 5 by default.
    pub fn max_attempts(mut self, attempts: u32) -> Self {
        self.max_attempts = Some(attempts);
        self
    }
    /// Adds nothing while the same action still waits for the same record.
    pub fn unique(mut self) -> Self {
        self.is_unique = true;
        self
    }
    /// Runs without the actor, and without authorization.
    pub fn as_system(mut self) -> Self {
        self.as_system = true;
        self
    }

    pub(crate) fn target(&self, resource: Resource) -> Resource {
        self.resource.as_ref().map_or(resource, ResourceRef::get)
    }
    /// What is wrong with it, in an action of this resource.
    pub(crate) fn check(&self, resource: Resource, source: &Action) -> Result<()> {
        let target = self.target(resource);
        let fail =
            |problem: String| Err(resource.error(&["actions", &source.name, "run_later"], problem));
        let Some(action) = target.action(self.action) else {
            return fail(format!("`{}` has no action `{}`", target.name(), self.action));
        };
        let needs_key = matches!(action.type_, ActionType::Update | ActionType::Destroy);
        if needs_key && self.key.is_none() {
            if target != resource {
                let problem =
                    format!("`{}` needs a record: say which with `key_with`", action.name);
                return fail(problem);
            }
            if source.type_ == ActionType::Destroy && !source.soft {
                return fail(format!("the record is gone when `{}` runs", action.name));
            }
        }
        match &self.input {
            Input::Fixed(input) => match crate::section::problem_of_input(target, action, input) {
                Some(problem) => fail(problem),
                None => Ok(()),
            },
            Input::From(_) => Ok(()),
        }
    }
    fn later(&self, changeset: &Changeset, record: &Record, context: &Context) -> Later {
        let target = self.target(changeset.resource);
        let mut later = Later::new(target, self.action).after(self.wait).priority(self.priority);
        let needs_key = target
            .action(self.action)
            .is_some_and(|action| matches!(action.type_, ActionType::Update | ActionType::Destroy));
        later.key = match &self.key {
            Some(key) => Some(key(changeset, record)),
            None => (needs_key && target == record.resource).then(|| record.primary_key()),
        };
        later.input = match &self.input {
            Input::Fixed(input) => input.clone(),
            Input::From(input) => input(changeset, record),
        };
        if !self.as_system {
            later.actor = context.actor.clone().and_then(Value::into_option);
        }
        later.tenant = context.tenant.clone().or_else(|| changeset.tenant.clone());
        later.max_attempts = self.max_attempts;
        if self.is_unique {
            let key = later.key.clone().unwrap_or_else(|| record.primary_key());
            let tenant = later.tenant.as_ref().map(Value::to_json);
            let key = Value::map(key).to_json();
            later.unique = Some(format!("{}.{}#{key}{tenant:?}", target.name(), self.action));
        }
        later
    }
}
impl Change for RunLater {
    fn name(&self) -> Atom {
        atom!("Ash.Jobs.RunLater")
    }
    fn opts(&self) -> Keyword {
        kw! { action: self.action, wait: self.wait.as_secs(), max_attempts: self.max_attempts }
    }
    fn features(&self, resource: Resource, _: &Action) -> Vec<Feature> {
        vec![crate::describe::feature(resource, self)]
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let (change, context) = (self.clone(), context.clone());
        changeset.after_action(move |changeset, record: Record| {
            change.later(changeset, &record, &context).add()?;
            Ok(record)
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
/// The changes of this kind that an action has, also the global ones.
pub(crate) fn changes_of(resource: Resource, action: &Action) -> Vec<&'static RunLater> {
    let Some(action) = resource.action(action.name) else { return vec![] };
    let changes = resource.action_changes(action).into_iter();
    changes.filter_map(|change| change.change.as_any()?.downcast_ref()).collect()
}
