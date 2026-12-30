//! Steps that run an action on many records.

use super::step::{Call, Kind, Loads, Shared, Source, TakesInput, Undoable};
use super::write::{check_upsert_identity, run_generic};
use super::{ActionStep, Outcome, Undo, enqueue_notifications};
use crate::error::to_error_class;
use crate::opts::BulkTransaction;
use crate::resource::{ActionType, AuthorizeWith};
use crate::{
    AshError, Atom, BulkResult, BulkStatus, BulkTarget, FromValue, Map, Opts, Query, Record,
    Resource, Result, Value,
};
use ::reactor::Name;
use std::sync::Arc;

/// When a bulk step is considered successful.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SuccessState {
    /// Nothing failed.
    #[default]
    Success,
    /// Something succeeded.
    PartialSuccess,
}

/// The options of all bulk steps.
#[derive(Clone, Default)]
pub struct BulkOptions {
    opts: Opts,
    success: SuccessState,
}
/// Kinds of steps for bulk actions.
#[doc(hidden)]
pub trait IsBulk {
    fn options(&mut self) -> &mut BulkOptions;
}
macro_rules! bulk_kinds {
    ($($(#[$doc:meta])* $kind:ident),*) => {$(
        $(#[$doc])*
        #[derive(Clone, Default)]
        pub struct $kind(BulkOptions);
        impl IsBulk for $kind {
            fn options(&mut self) -> &mut BulkOptions {
                &mut self.0
            }
        }
        impl Loads for $kind {}
        impl Undoable for $kind {}
    )*};
}
bulk_kinds! {
    /// See [`bulk_create`].
    BulkCreate,
    /// See [`bulk_update`].
    BulkUpdate,
    /// See [`bulk_destroy`].
    BulkDestroy
}
impl TakesInput for BulkUpdate {}
impl TakesInput for BulkDestroy {}

impl<K: Kind + IsBulk> ActionStep<K> {
    /// Sets options of the bulk action: `.options(|opts| opts.return_records(true).batch_size(50))`.
    ///
    /// By default no records, errors or notifications are returned, and nothing runs in other
    /// threads. With `notify`, notifications are sent when the reactor is complete.
    pub fn options(mut self, f: impl FnOnce(Opts) -> Opts) -> Self {
        let options = self.kind.options();
        options.opts = f(std::mem::take(&mut options.opts));
        self
    }
    /// Which status of the result makes the step succeed.
    pub fn success_state(mut self, state: SuccessState) -> Self {
        self.kind.options().success = state;
        self
    }
    /// A map to add to the metadata of notifications.
    pub fn notification_metadata(self, metadata: impl Into<Source>) -> Self {
        self.argument("notification_metadata", metadata)
    }
}

/// Runs a create action for each input in a list. The result is a [`BulkResult`].
///
/// The undo action of bulk steps is a generic action with a single argument named `bulk_result`.
pub fn bulk_create(
    name: impl Into<Name>,
    resource: impl Into<Resource>,
    inputs: impl Into<Source>,
) -> ActionStep<BulkCreate> {
    ActionStep::new(name, resource, BulkCreate::default()).argument("initial", inputs)
}
/// Runs an update action on records: a list of them, a page, or a query. The result is a
/// [`BulkResult`].
pub fn bulk_update(
    name: impl Into<Name>,
    resource: impl Into<Resource>,
    records: impl Into<Source>,
) -> ActionStep<BulkUpdate> {
    ActionStep::new(name, resource, BulkUpdate::default()).argument("initial", records)
}
/// Runs a destroy action on records: a list of them, a page, or a query. The result is a
/// [`BulkResult`].
pub fn bulk_destroy(
    name: impl Into<Name>,
    resource: impl Into<Resource>,
    records: impl Into<Source>,
) -> ActionStep<BulkDestroy> {
    ActionStep::new(name, resource, BulkDestroy::default()).argument("initial", records)
}

impl BulkOptions {
    fn check(&self, step: &Shared, kind: &str) -> Result<(), String> {
        let returns_records = Opts::is_true(self.opts.return_records);
        if step.undo != Undo::Never {
            let resource = step.resource;
            let name = step.undo_action.unwrap_or_else(|| Atom::new(""));
            let action = resource.action(name).ok_or_else(|| {
                format!("No action found matching the name `{name}` on resource `{resource:?}`.")
            })?;
            if action.type_ != ActionType::Action {
                return Err(format!(
                    "Expected the action `{name:?}` on `{resource:?}` to be a action, however it \
                     is a {}",
                    action.type_.as_str()
                ));
            }
            if !matches!(action.arguments.as_slice(), [only] if only.name == "bulk_result") {
                let kind = kind.replace('_', " ");
                return Err(format!(
                    "The undo action for a {kind} step should take a single `bulk_result` \
                     argument."
                ));
            }
        }
        if self.opts.select.as_ref().is_some_and(|s| !s.is_empty()) && !returns_records {
            return Err(
                "Setting `select` has no effect when `return_records?` is not `true`.".into()
            );
        }
        if Opts::is_true(self.opts.rollback_on_error)
            && self.opts.transaction == Some(BulkTransaction::None)
        {
            return Err(
                "Setting `rollback_on_error?` has no effect when `transaction` is `false`.".into(),
            );
        }
        if Opts::is_true(self.opts.sorted) && !returns_records {
            return Err(
                "Setting `sorted?` has no effect with `return_records?` is not `true`.".into()
            );
        }
        Ok(())
    }
    /// The options for the bulk action.
    fn opts(&self, call: &Call<'_>) -> Result<Opts> {
        let config = crate::config::get();
        let mut opts = self.opts.clone();
        opts.return_notifications = opts.notify;
        opts.max_concurrency.get_or_insert(0);
        opts.transaction.get_or_insert(BulkTransaction::Batch);
        opts.authorize_query_with.get_or_insert(AuthorizeWith::Filter);
        opts.authorize_changeset_with.get_or_insert(AuthorizeWith::Filter);
        // The errors are needed to say why the step failed.
        opts.return_errors = Some(true);
        opts.stop_on_error.get_or_insert(config.bulk_actions_default_to_errors);
        opts.resource = Some(call.shared.resource);
        if let Some(metadata) = call.given("notification_metadata") {
            opts.notification_metadata = Some(Map::from_value(metadata)?);
        }
        let own = call.action_opts()?;
        opts.load = own.load.or(opts.load);
        opts.context = own.context.or(opts.context);
        Ok(opts.or(call.subject_opts()?))
    }
    fn finish(&self, call: &Call<'_>, mut result: BulkResult) -> Result<Outcome<Value>> {
        let succeeded = match self.success {
            SuccessState::Success => result.status == BulkStatus::Success,
            SuccessState::PartialSuccess => result.status != BulkStatus::Error,
        };
        // An error in a transaction around the reactor also takes back what succeeded.
        let lost = crate::process::rollback_error(call.shared.resource);
        if !succeeded || lost.is_some() {
            let errors = result.errors.unwrap_or_default();
            return Err(match lost {
                _ if !errors.is_empty() => to_error_class(errors),
                Some(error) => error,
                None => {
                    AshError::unknown(format!("the bulk action had {} errors", result.error_count))
                }
            });
        }
        if !Opts::is_true(self.opts.return_errors) {
            result.errors = None;
        }
        if Opts::is_true(self.opts.notify) {
            enqueue_notifications(call.context, result.notifications.take().unwrap_or_default())?;
        }
        let for_undo = result.clone();
        Ok(call.undoable(Outcome::done(result), move |call, undo_action| {
            let input = crate::map! { bulk_result: for_undo.clone() };
            run_generic(call, undo_action, input, &[]).map(drop)
        }))
    }
}
/// The records of a bulk update or destroy.
fn target(value: Value) -> Result<BulkTarget> {
    Ok(match value {
        Value::Nil => BulkTarget::Records(vec![]),
        Value::Resource(resource) => resource.into(),
        Value::Record(record) => BulkTarget::Records(vec![Arc::unwrap_or_clone(record)]),
        Value::List(items) => {
            let items = Arc::unwrap_or_clone(items);
            if items.iter().all(|item| matches!(item, Value::Record(_))) {
                let records: Result<Vec<Record>> =
                    items.into_iter().map(Record::from_value).collect();
                BulkTarget::Records(records?)
            } else {
                BulkTarget::Identifiers(items)
            }
        }
        Value::Opaque(ref opaque) => {
            if let Some(query) = opaque.downcast_ref::<Query>() {
                query.clone().into()
            } else if let Some(records) = ::reactor::Value::items(&value) {
                return target(records.into());
            } else {
                return Err(AshError::framework(format!("{value:?} does not contain records")));
            }
        }
        other => return Err(AshError::framework(format!("{other:?} does not contain records"))),
    })
}

impl Kind for BulkCreate {
    const NAME: &'static str = "bulk_create";
    const STEP: &'static str = "Ash.Reactor.BulkCreateStep";
    const TYPE: ActionType = ActionType::Create;

    fn check(&self, step: &Shared) -> Result<(), String> {
        let opts = &self.0.opts;
        check_upsert_identity(step, Self::NAME, Opts::is_true(opts.upsert), opts.upsert_identity)?;
        self.0.check(step, Self::NAME)
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let initial = call.arguments.value("initial");
        let inputs = ::reactor::Value::items(&initial).ok_or_else(|| {
            AshError::framework(format!("expected a list of inputs, got: {initial:?}"))
        })?;
        let inputs: Vec<Map> = inputs.into_iter().map(Map::from_value).collect::<Result<_>>()?;
        let Shared { resource, action, .. } = call.shared;
        let result = crate::bulk_create(inputs, *resource, *action, self.0.opts(call)?);
        self.0.finish(call, result)
    }
}
impl Kind for BulkUpdate {
    const NAME: &'static str = "bulk_update";
    const STEP: &'static str = "Ash.Reactor.BulkUpdateStep";
    const TYPE: ActionType = ActionType::Update;

    fn check(&self, step: &Shared) -> Result<(), String> {
        self.0.check(step, Self::NAME)
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let target = target(call.arguments.value("initial"))?;
        let opts = self.0.opts(call)?;
        self.0.finish(call, crate::bulk_update(target, call.shared.action, call.input()?, opts))
    }
}
impl Kind for BulkDestroy {
    const NAME: &'static str = "bulk_destroy";
    const STEP: &'static str = "Ash.Reactor.BulkDestroyStep";
    const TYPE: ActionType = ActionType::Destroy;

    fn check(&self, step: &Shared) -> Result<(), String> {
        self.0.check(step, Self::NAME)
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let target = target(call.arguments.value("initial"))?;
        let opts = self.0.opts(call)?;
        self.0.finish(call, crate::bulk_destroy(target, call.shared.action, call.input()?, opts))
    }
}
