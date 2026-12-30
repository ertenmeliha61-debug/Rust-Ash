//! Steps that create, update and destroy a record, or run a generic action.

use super::step::{Call, Kind, Loads, Shared, Source, TakesInput, Undoable};
use super::{ActionStep, Outcome, Undo, enqueue_notifications};
use crate::changeset::Initial;
use crate::resource::{Accept, Action, ActionType};
use crate::{ActionInput, AshError, Atom, Changeset, Map, Record, Resource, Result, Value};
use ::reactor::Name;

/// The undo action of a step, checked for its type and its only argument.
fn check_undo_action(
    step: &Shared,
    types: &[ActionType],
    wrong_type: &str,
    argument: Option<(&str, &str)>,
) -> Result<(), String> {
    if step.undo == Undo::Never {
        return Ok(());
    }
    let resource = step.resource;
    let name = step.undo_action.unwrap_or_else(|| Atom::new(""));
    let action: &Action = resource.action(name).ok_or_else(|| {
        format!("No action found matching the name `{name}` on resource `{resource:?}`.")
    })?;
    if !types.contains(&action.type_) {
        return Err(wrong_type.to_owned());
    }
    match (argument, action.arguments.as_slice()) {
        (Some((expected, _)), [only]) if only.name == expected => Ok(()),
        (Some((_, message)), _) => Err(message.to_owned()),
        (None, _) => Ok(()),
    }
}
/// What a step starts from. A step can get a changeset from a [`change`](super::change) step.
fn initial(value: Value, step: &str, resource: Option<Resource>) -> Result<Initial> {
    match (value, resource) {
        (Value::Nil, Some(resource)) | (Value::Resource(resource), Some(_)) => {
            Ok(Initial::Resource(resource))
        }
        (Value::Record(record), None) => {
            Ok(Initial::Record(Box::new(std::sync::Arc::unwrap_or_clone(record))))
        }
        (Value::Opaque(opaque), _) if opaque.downcast_ref::<Changeset>().is_some() => {
            let changeset = opaque.downcast_ref::<Changeset>().cloned();
            Ok(Initial::Changeset(Box::new(changeset.expect("it was checked before"))))
        }
        (other, _) => {
            Err(AshError::framework(format!("the step `:{step}` can not start from {other:?}")))
        }
    }
}
/// The changeset as the only argument of the undo action.
fn changeset_argument(changeset: &Changeset) -> Map {
    crate::map! { changeset: changeset.clone() }
}

/// See [`create`].
#[derive(Clone, Debug, Default)]
pub struct Create {
    upsert: bool,
    upsert_identity: Option<Atom>,
}
/// Runs a create action. The result is the record.
///
/// The undo action is a destroy or update action. When it has an argument named `changeset`, it gets
/// the changeset that created the record.
pub fn create(name: impl Into<Name>, resource: impl Into<Resource>) -> ActionStep<Create> {
    ActionStep::new(name, resource, Create::default())
}
impl TakesInput for Create {}
impl Undoable for Create {}
impl Loads for Create {}
impl ActionStep<Create> {
    /// Starts from a changeset, or from another resource.
    pub fn initial(self, initial: impl Into<Source>) -> Self {
        self.argument("initial", initial)
    }
    pub fn upsert(mut self, upsert: bool) -> Self {
        self.kind.upsert = upsert;
        self
    }
    pub fn upsert_identity(mut self, identity: impl Into<Atom>) -> Self {
        self.kind.upsert_identity = Some(identity.into());
        self
    }
}
impl Kind for Create {
    const NAME: &'static str = "create";
    const STEP: &'static str = "Ash.Reactor.CreateStep";
    const TYPE: ActionType = ActionType::Create;

    fn check(&self, step: &Shared) -> Result<(), String> {
        check_upsert_identity(step, Self::NAME, self.upsert, self.upsert_identity)?;
        check_undo_action(
            step,
            &[ActionType::Destroy, ActionType::Update],
            "The undo action for a create step should be either a destroy or an update action.",
            None,
        )
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let mut opts = call.subject_opts()?;
        opts.upsert = Some(self.upsert);
        opts.upsert_identity = self.upsert_identity;
        let Shared { name, resource, action, .. } = call.shared;
        let initial = initial(call.arguments.value("initial"), name.as_str(), Some(*resource))?;
        let changeset = Changeset::for_create(initial, *action, call.input()?, opts);
        let opts = call.action_opts()?.return_notifications(true);
        let (record, notifications) =
            crate::create_returning_notifications(changeset.clone(), opts)?;
        enqueue_notifications(call.context, notifications)?;
        let created = record.clone();
        Ok(call.undoable(Outcome::done(record), move |call, undo_action| {
            undo_create(call, undo_action, &created, &changeset)
        }))
    }
}
fn undo_create(
    call: &Call<'_>,
    undo_action: Atom,
    record: &Record,
    changeset: &Changeset,
) -> Result<()> {
    let mut opts = call.subject_opts()?;
    opts.skip_unknown_inputs = Some(Accept::from(["changeset"]));
    let input = changeset_argument(changeset);
    let action_opts = silent(undo_opts(call)?);
    let action = call.shared.resource.action(undo_action);
    if action.is_some_and(|action| action.type_ == ActionType::Destroy) {
        let changeset = Changeset::for_destroy(record, undo_action, input, opts);
        crate::destroy_returning_notifications(changeset, action_opts)?;
    } else {
        let changeset = Changeset::for_update(record, undo_action, input, opts);
        crate::update_returning_notifications(changeset, action_opts)?;
    }
    Ok(())
}
pub(super) fn check_upsert_identity(
    step: &Shared,
    kind: &str,
    upsert: bool,
    identity: Option<Atom>,
) -> Result<(), String> {
    match identity {
        Some(identity) if upsert && step.resource.identity(identity).is_none() => Err(format!(
            "The {kind} step `:{}` refers to an identity named `{identity}` but it does not exist.",
            step.name
        )),
        _ => Ok(()),
    }
}

/// See [`update`].
#[derive(Clone, Copy, Debug)]
pub struct Update;
/// Runs an update action on the record or changeset that `initial` refers to. The result is the
/// updated record.
///
/// The undo action is an update action with a single argument named `changeset`.
pub fn update(
    name: impl Into<Name>,
    resource: impl Into<Resource>,
    initial: impl Into<Source>,
) -> ActionStep<Update> {
    ActionStep::new(name, resource, Update).argument("initial", initial)
}
impl TakesInput for Update {}
impl Undoable for Update {}
impl Loads for Update {}
impl Kind for Update {
    const NAME: &'static str = "update";
    const STEP: &'static str = "Ash.Reactor.UpdateStep";
    const TYPE: ActionType = ActionType::Update;

    fn check(&self, step: &Shared) -> Result<(), String> {
        check_undo_action(
            step,
            &[ActionType::Update],
            "The undo action for an update step should also be an update.",
            Some((
                "changeset",
                "The undo action for an update step should take a single `changeset` argument.",
            )),
        )
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let Shared { name, action, .. } = call.shared;
        let initial = initial(call.arguments.value("initial"), name.as_str(), None)?;
        let changeset =
            Changeset::for_update(initial, *action, call.input()?, call.subject_opts()?);
        let opts = call.action_opts()?.return_notifications(true);
        let (record, notifications) =
            crate::update_returning_notifications(changeset.clone(), opts)?;
        enqueue_notifications(call.context, notifications)?;
        let updated = record.clone();
        Ok(call.undoable(Outcome::done(record), move |call, undo_action| {
            let input = changeset_argument(&changeset);
            let changeset =
                Changeset::for_update(&updated, undo_action, input, call.subject_opts()?);
            crate::update_returning_notifications(changeset, silent(undo_opts(call)?)).map(drop)
        }))
    }
}
/// The options for running an undo action.
fn undo_opts(call: &Call<'_>) -> Result<crate::Opts> {
    let mut opts = crate::Opts::new().domain(call.domain()?);
    opts.authorize = call.shared.authorize;
    Ok(opts)
}

/// Nobody hears of a change that is undone, so nobody has to know that it was undone either: the
/// notifications are returned, to be dropped.
fn silent(opts: crate::Opts) -> crate::Opts {
    opts.return_notifications(true)
}

/// See [`destroy`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Destroy {
    return_destroyed: bool,
}
/// Runs a destroy action on the record or changeset that `initial` refers to. The result is the
/// record when it is needed to undo the step, or when `return_destroyed` is set, and `:ok`
/// otherwise.
///
/// The undo action is a create action with a single argument named `record`.
pub fn destroy(
    name: impl Into<Name>,
    resource: impl Into<Resource>,
    initial: impl Into<Source>,
) -> ActionStep<Destroy> {
    ActionStep::new(name, resource, Destroy::default()).argument("initial", initial)
}
impl TakesInput for Destroy {}
impl Undoable for Destroy {}
impl Loads for Destroy {}
impl ActionStep<Destroy> {
    pub fn return_destroyed(mut self, return_destroyed: bool) -> Self {
        self.kind.return_destroyed = return_destroyed;
        self
    }
}
impl Kind for Destroy {
    const NAME: &'static str = "destroy";
    const STEP: &'static str = "Ash.Reactor.DestroyStep";
    const TYPE: ActionType = ActionType::Destroy;

    fn check(&self, step: &Shared) -> Result<(), String> {
        check_undo_action(
            step,
            &[ActionType::Create],
            "The undo action for an destroy step should be a create action.",
            Some((
                "record",
                "The undo action for an destroy step should take a single `record` argument.",
            )),
        )
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let Shared { name, resource, action, undo, .. } = call.shared;
        let return_destroyed = self.return_destroyed || undo.applies(*resource);
        let opts = call.subject_opts()?.return_destroyed(return_destroyed);
        let initial = initial(call.arguments.value("initial"), name.as_str(), None)?;
        let changeset = Changeset::for_destroy(initial, *action, call.input()?, opts);
        let opts =
            call.action_opts()?.return_notifications(true).return_destroyed(return_destroyed);
        let (record, notifications) = crate::destroy_returning_notifications(changeset, opts)?;
        enqueue_notifications(call.context, notifications)?;
        let Some(record) = record.filter(|_| return_destroyed) else {
            return Ok(Outcome::done(Atom::new("ok")));
        };
        let destroyed = record.clone();
        Ok(call.undoable(Outcome::done(record), move |call, undo_action| {
            let input = crate::map! { record: &destroyed };
            let resource = call.shared.resource;
            let changeset =
                Changeset::for_create(resource, undo_action, input, call.subject_opts()?);
            crate::create_returning_notifications(changeset, silent(undo_opts(call)?)).map(drop)
        }))
    }
}

/// See [`action`].
#[derive(Clone, Copy, Debug)]
pub struct GenericAction;
/// Runs a generic action. The result is what the action returns.
///
/// The undo action is another generic action. It gets the result as `result_to_undo`, and, when it
/// has such an argument, the input as `input_to_undo`.
pub fn action(
    name: impl Into<Name>,
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
) -> ActionStep<GenericAction> {
    ActionStep::new(name, resource, GenericAction).action(action)
}
impl TakesInput for GenericAction {}
impl Undoable for GenericAction {}
impl Kind for GenericAction {
    const NAME: &'static str = "action";
    const STEP: &'static str = "Ash.Reactor.ActionStep";
    const TYPE: ActionType = ActionType::Action;

    fn check(&self, step: &Shared) -> Result<(), String> {
        check_undo_action(
            step,
            &[ActionType::Action],
            "The undo action for a generic action step should also be a generic action.",
            None,
        )
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let input = call.input()?;
        let value = run_generic(call, call.shared.action, input.clone(), &[])?;
        let result = value.clone();
        Ok(call.undoable(Outcome::done(value), move |call, undo_action| {
            let input = crate::map! { result_to_undo: result.clone(), input_to_undo: &input };
            run_generic(call, undo_action, input, &["input_to_undo"]).map(drop)
        }))
    }
}
pub(super) fn run_generic(
    call: &Call<'_>,
    action: Atom,
    input: Map,
    skip_unknown_inputs: &[&str],
) -> Result<Value> {
    let mut opts = call.subject_opts()?;
    opts.skip_unknown_inputs = Some(Accept::from(skip_unknown_inputs));
    let input = ActionInput::for_action(call.shared.resource, action, input, opts);
    let input = input.set_context(call.action_context()?.unwrap_or_default());
    crate::run_action(input, undo_opts(call)?)
}
