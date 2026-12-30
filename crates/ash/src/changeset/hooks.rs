//! Running of hooks, transactions, and everything around the body of an action.

use super::*;
use crate::actions::create::require_input;
use crate::actions::helpers::{
    HeldNotifications, queue_notifications, started_transaction, take_queued_notifications,
    warn_missed,
};
use crate::actions::writing::own_errors;
use crate::can::recheck;
use crate::config::{self, LogLevel};
use crate::data_layer::{self, Feature, TransactionReason};
use crate::subject::SubjectRef;
use crate::tracer::{self, SpanType, TracerRef, telemetry};
use crate::{ErrorClass, ErrorKind, process};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

/// The part of an action that runs inside of all hooks. It is given a changeset whose before action
/// hooks were run. The changeset it returns is the one that after action hooks and notifiers see.
pub(crate) type ActionBody = Arc<dyn Fn(Changeset) -> Result<AroundActionOk> + Send + Sync>;

/// The options of [`Changeset::with_hooks`].
#[derive(Clone, Debug)]
pub(crate) struct HookOpts {
    /// Use a transaction, when the data layer has them.
    pub transaction: bool,
    /// Whether errors roll the transaction back.
    pub rollback_on_error: bool,
    /// Return the notifications of nested actions instead of sending them.
    pub return_notifications: bool,
    pub tracer: Vec<TracerRef>,
    /// The tenant and data layer context are filled in from the changeset.
    pub reason: TransactionReason,
}

/// The metadata of the spans around the callbacks of an action.
#[derive(Clone)]
pub(crate) struct SpanInfo {
    tracers: Vec<TracerRef>,
    resource: Resource,
    domain: Option<Domain>,
    action: Option<Atom>,
    actor: Option<Value>,
    tenant: Option<Value>,
    authorize: Option<bool>,
}
impl SpanInfo {
    pub(crate) fn of(subject: SubjectRef<'_>) -> Self {
        let private = subject.private();
        SpanInfo {
            tracers: private.tracer.clone(),
            resource: subject.resource(),
            domain: subject.domain(),
            action: subject.action().map(|a| a.name),
            actor: private.actor.clone(),
            tenant: subject.tenant().cloned(),
            authorize: private.authorize,
        }
    }
    pub(crate) fn metadata(&self) -> Map {
        Map::new()
            .with("domain", self.domain)
            .with("resource", self.resource)
            .with("resource_short_name", self.resource.short_name())
            .with("actor", self.actor.clone())
            .with("tenant", self.tenant.clone())
            .with("action", self.action)
            .with("authorize?", self.authorize)
    }
    /// Runs a hook in a span and a telemetry event of that name.
    pub(crate) fn hook<T>(&self, type_: SpanType, name: &str, f: impl FnOnce() -> T) -> T {
        tracer::span(
            &self.tracers,
            type_,
            || name.to_owned(),
            || self.metadata(),
            || telemetry::span(&["ash", name], || self.metadata(), f),
        )
    }
    /// Runs a change, validation or preparation in a span. `title` is the name of the span, and
    /// `module` the name of what is run.
    pub(crate) fn step<T>(
        &self,
        type_: SpanType,
        kind: &str,
        title: impl FnOnce() -> String,
        module: Atom,
        f: impl FnOnce() -> T,
    ) -> T {
        let metadata = || {
            Map::new().with("resource_short_name", self.resource.short_name()).with(kind, module)
        };
        tracer::span(
            &self.tracers,
            type_,
            title,
            || self.metadata(),
            || telemetry::span(&["ash", kind], metadata, f),
        )
    }
}

/// Runs a function, turning a panic into an error, together with its payload.
fn catching<T>(
    f: impl FnOnce() -> Result<T>,
) -> std::result::Result<Result<T>, (AshError, Box<dyn std::any::Any + Send>)> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("the action panicked");
        (AshError::unknown(message), payload)
    })
}

impl Changeset {
    /// Runs `body` inside of a transaction and all hooks, and sends or returns the notifications.
    ///
    /// The notifications in the result are the ones that could not be sent.
    pub(crate) fn with_hooks(self, opts: &HookOpts, body: ActionBody) -> Result<AroundActionOk> {
        if let Some(error) = self.to_error() {
            return Err(error);
        }
        let resource = self.resource;
        let mut gather_notifications = false;
        // Another thread can not be stopped once it writes, but a transaction can. So the caller gets to
        // know what really happened: whoever is told of a timeout knows that nothing was written.
        let has_deadline = self.timeout.is_some()
            && data_layer::has_deadlines(resource)
            && !process::in_transaction();
        let result = if opts.transaction
            && (self.prefers_transaction() || has_deadline)
            && data_layer::can(resource, Feature::Transact)
        {
            self.run_transaction_hooks(&mut |changeset| {
                changeset.run_in_transaction(&body, opts, &mut gather_notifications)
            })
        } else if self.timeout.is_some() {
            let action = self.action.as_ref().map(|a| a.name.as_str()).unwrap_or_default();
            let (name, timeout) = (format!("{resource:?}.{action}"), self.timeout);
            let run = move || {
                self.run_transaction_hooks(&mut |changeset| changeset.run_around_actions(&body))
            };
            if has_deadline {
                // Each statement has to be done in time on its own.
                process::with_deadline(timeout, &name, run)
            } else {
                process::with_timeout(timeout, &name, &opts.tracer, run)
            }
        } else {
            self.run_transaction_hooks(&mut |changeset| changeset.run_around_actions(&body))
        };
        let mut result = result?;
        if gather_notifications {
            // Queued by nested actions in the transaction that was just committed.
            let mut notifications = take_queued_notifications();
            notifications.append(&mut result.notifications);
            result.notifications = notifications;
        }
        if !opts.return_notifications {
            let notifications = std::mem::take(&mut result.notifications);
            if started_transaction() {
                queue_notifications(notifications);
            } else {
                result.notifications = crate::notifier::notify(notifications);
            }
        }
        Ok(result)
    }

    /// A transaction is not worth it when there is only a single write, unless the data layer
    /// says otherwise.
    fn prefers_transaction(&self) -> bool {
        let only_writes = !self.action.as_ref().is_some_and(|a| a.manual.is_some())
            && self.before_transaction.is_empty()
            && self.around_transaction.is_empty()
            && self.before_action.is_empty()
            && self.after_action.is_empty()
            && self.around_action.is_empty()
            && self.relationships.is_empty()
            && self.authorize_results.is_empty();
        !only_writes || self.resource.data_layer().prefer_transaction(self.resource)
    }

    fn run_in_transaction(
        self,
        body: &ActionBody,
        opts: &HookOpts,
        gather_notifications: &mut bool,
    ) -> Result<AroundActionOk> {
        let mut resources = vec![self.resource];
        if let Some(action) = &self.action {
            for touched in &action.touches_resources {
                let touched = touched.get();
                if !resources.contains(&touched) {
                    resources.push(touched);
                }
            }
        }
        resources.retain(|resource| !data_layer::in_transaction(*resource));
        let mut reason = opts.reason.clone();
        reason.tenant = self.tenant.clone();
        reason.data_layer_context = self
            .context
            .get_atom("data_layer")
            .and_then(Value::as_map)
            .cloned()
            .unwrap_or_default();

        let mut guard = HeldNotifications::start();
        let result = data_layer::transaction(&resources, self.timeout, &reason, || {
            match self.clone().run_around_actions(body) {
                Err(error) if opts.rollback_on_error => {
                    Err(data_layer::rollback(self.resource, error))
                }
                other => Ok(other),
            }
        });
        match result {
            Ok(Ok(result)) => {
                *gather_notifications = guard.outermost;
                Ok(result)
            }
            // The transaction was committed, so what happened in it is real.
            Ok(Err(error)) => {
                if guard.outermost
                    && let Some(action) = &self.action
                {
                    let missed = crate::notifier::notify(take_queued_notifications());
                    warn_missed(self.resource, action, &missed)?;
                }
                Err(error)
            }
            Err(error) => {
                guard.forget();
                Err(error)
            }
        }
    }

    fn warn_on_transaction_hooks(&self, kind: &str) {
        let has_hooks = match kind {
            "after_transaction" => !self.after_transaction.is_empty(),
            "before_transaction" => !self.before_transaction.is_empty(),
            _ => !self.around_transaction.is_empty(),
        };
        let silenced =
            self.context.get_atom("warn_on_transaction_hooks?") == Some(&Value::Bool(false));
        if !has_hooks
            || silenced
            || !config::get().warn_on_transaction_hooks
            || !data_layer::in_transaction(self.resource)
        {
            return;
        }
        let when = if kind == "after_transaction" { "still" } else { "already" };
        let action = self.action.as_ref().map(|a| a.name.as_str()).unwrap_or_default();
        config::log(
            LogLevel::Warn,
            &format!(
                "One or more `{kind}` hooks on `{:?}.{action}` are being executed,
but there is an ongoing transaction {when} happening.

This means that you may be running an action in a transaction that you did not design with the \
intent of running in a surrounding transaction.

You should either

1. If you are testing, and your data layer runs in a transaction, turn off the setting \
`warn_on_transaction_hooks`
2. Create another action that is safe to use in a surrounding transaction, and use that instead of \
this one
3. Silence this warning using `set_context(%{{warn_on_transaction_hooks?: false}})` in the action \
definition
4. If building a changeset manually, do #3 with `Changeset::set_context`",
                self.resource
            ),
        );
    }

    /// Runs the hooks outside of the transaction around `inner`.
    fn run_transaction_hooks(
        self,
        inner: &mut dyn FnMut(Changeset) -> Result<AroundActionOk>,
    ) -> Result<AroundActionOk> {
        self.warn_on_transaction_hooks("around_transaction");
        self.run_around_transactions(&mut |changeset| {
            changeset.warn_on_transaction_hooks("before_transaction");
            if changeset.before_transaction.is_empty() && changeset.after_transaction.is_empty() {
                // Hooks of the transaction can still have been added by before action hooks.
                let ok = inner(changeset.with_phase(Phase::Pending))?;
                let record = ok.changeset.run_after_transactions(Ok(ok.record))?;
                return Ok(AroundActionOk { record, ..ok });
            }
            let mut original = changeset.clone();
            // The changeset as before transaction hooks left it, for after transaction hooks.
            let mut prepared = None;
            let result = catching(|| {
                let changeset = changeset.run_before_transactions();
                prepared = Some(changeset.clone());
                match changeset.to_error() {
                    Some(error) => Err(error),
                    None => inner(changeset.with_phase(Phase::Pending)),
                }
            });
            if let Some(prepared) = prepared {
                original = prepared;
            }
            let (result, panic) = match result {
                Ok(result) => (result, None),
                Err((error, payload)) => (Err(error.clone()), Some((error, payload))),
            };
            let (result, changeset, notifications) = match result {
                Ok(ok) => (Ok(ok.record), ok.changeset, ok.notifications),
                Err(error) => (Err(error), original, vec![]),
            };
            match (changeset.run_after_transactions(result), panic) {
                (Ok(record), _) => Ok(AroundActionOk { record, changeset, notifications }),
                (Err(error), Some((caught, payload))) if error == caught => resume_unwind(payload),
                // A hook has replaced what the panic was about.
                (Err(error), _) => Err(error),
            }
        })
    }

    fn run_around_transactions(
        mut self,
        inner: &mut dyn FnMut(Changeset) -> Result<AroundActionOk>,
    ) -> Result<AroundActionOk> {
        if self.around_transaction.is_empty() {
            return inner(self);
        }
        self = recheck::before_transaction_hooks(self);
        if !self.valid {
            let record = self.run_after_transactions(Err(own_errors(&self)))?;
            return Ok(AroundActionOk { record, changeset: self, notifications: vec![] });
        }
        let around = self.around_transaction.remove(0);
        let changeset = self.with_phase(Phase::AroundTransaction);
        let mut outcome = None;
        let record = around(changeset.clone(), &mut |changeset| {
            let result = changeset.run_around_transactions(inner)?;
            let record = result.record.clone();
            outcome = Some(result);
            Ok(record)
        })?;
        Ok(match outcome {
            Some(outcome) => AroundActionOk { record, ..outcome },
            None => AroundActionOk { record, changeset, notifications: vec![] },
        })
    }

    /// Runs the before transaction hooks, until one of them makes the changeset invalid.
    pub(crate) fn run_before_transactions(self) -> Changeset {
        if self.before_transaction.is_empty() {
            return self;
        }
        let hooks = self.before_transaction.clone();
        let span = SpanInfo::of((&self).into());
        let mut changeset = recheck::before_transaction_hooks(self);
        if !changeset.valid {
            return changeset;
        }
        changeset = changeset.with_phase(Phase::BeforeTransaction);
        for hook in hooks {
            let current = changeset.clone();
            changeset = match span
                .hook(SpanType::BeforeTransaction, "before_transaction", || hook(current))
            {
                Ok(changeset) => changeset,
                Err(error) => return changeset.add_error(error),
            };
            if !changeset.valid {
                break;
            }
        }
        changeset
    }

    /// Runs the after transaction hooks, each with the result of the previous one.
    pub(crate) fn run_after_transactions(&self, result: Result<Record>) -> Result<Record> {
        if self.after_transaction.is_empty() {
            return result;
        }
        self.warn_on_transaction_hooks("after_transaction");
        let span = SpanInfo::of(self.into());
        let changeset = self.clone().with_phase(Phase::AfterTransaction);
        let result = changeset.after_transaction.iter().fold(result, |result, hook| {
            span.hook(SpanType::AfterTransaction, "after_transaction", || hook(&changeset, result))
        });
        // A hook can not make up for an error that ends a transaction around the action. In a batch,
        // the bulk action reports it.
        match crate::process::rollback_error(self.resource) {
            Some(error) if !self.private.is_in_batch() => result.and(Err(error)),
            _ => result,
        }
    }

    fn data_layer_supports_atomics(&self) -> bool {
        let feature = if self.action_type == ActionType::Update {
            Feature::AtomicUpdate
        } else {
            Feature::AtomicUpsert
        };
        data_layer::can(self.resource, feature)
    }
    fn atomics_not_supported(&self) -> AshError {
        AshError::new(ErrorKind::AtomicsNotSupported)
            .resource(self.resource)
            .with("action_type", self.action_type.as_atom())
    }

    /// Runs the before action hooks, until one of them makes the changeset invalid. Returns the
    /// notifications of the hooks.
    pub(crate) fn run_before_actions(self) -> (Changeset, Vec<Notification>) {
        if self.before_action.is_empty() || !self.valid {
            return (self, vec![]);
        }
        let hooks = self.before_action.clone();
        let span = SpanInfo::of((&self).into());
        let supports_atomics = self.data_layer_supports_atomics();
        let mut changeset = self.with_phase(Phase::BeforeAction);
        let mut notifications = vec![];
        for hook in hooks {
            let mut result = span.hook(SpanType::BeforeAction, "before_action", || hook(changeset));
            changeset = result.subject;
            notifications.append(&mut result.notifications);
            if !changeset.valid {
                break;
            }
        }
        if !changeset.atomics.is_empty() && !supports_atomics {
            let error = changeset.atomics_not_supported();
            changeset = changeset.add_error(error);
        } else if changeset.valid {
            changeset = changeset.hydrate_atomic_refs(true);
        }
        (changeset, notifications)
    }

    /// Runs everything that happens inside of the transaction.
    pub(crate) fn run_around_actions(mut self, body: &ActionBody) -> Result<AroundActionOk> {
        if self.valid {
            self = recheck::before_hooks(self, false);
            if !self.valid {
                return Err(own_errors(&self));
            }
        }
        if !self.around_action.is_empty() {
            let around = self.around_action.remove(0);
            let changeset = self.with_phase(Phase::AroundAction);
            return around(changeset, &mut |changeset| changeset.run_around_actions(body));
        }
        if !self.atomics.is_empty() && !self.data_layer_supports_atomics() {
            return Err(self.atomics_not_supported());
        }
        let (changeset, mut before_action_notifications) =
            self.with_phase(Phase::BeforeAction).run_before_actions();
        if !changeset.valid {
            // Input for a managed relationship is only checked for missing values now.
            let action = changeset.action.clone().filter(|a| a.type_ == ActionType::Create);
            let changeset = match action {
                Some(action) => require_input(changeset, &action),
                None => changeset,
            };
            return Err(own_errors(&changeset));
        }
        let changed = changeset.changing_attributes();
        let changeset = changeset.put_context("changed?", changed).with_phase(Phase::Pending);
        let mut result = body(changeset)?;
        result.notifications.append(&mut before_action_notifications);
        result.changeset.run_after_actions(result.record, result.notifications)
    }

    /// Runs the after action hooks, and the authorization of results.
    pub(crate) fn run_after_actions(
        self,
        mut record: Record,
        mut notifications: Vec<Notification>,
    ) -> Result<AroundActionOk> {
        let mut changeset = self;
        if !changeset.after_action.is_empty() {
            let span = SpanInfo::of((&changeset).into());
            changeset = changeset.with_phase(Phase::AfterAction);
            for hook in &changeset.after_action {
                let result =
                    span.hook(SpanType::AfterAction, "after_action", || hook(&changeset, record))?;
                record = result.value;
                if !result.notifications.is_empty() {
                    notifications.extend(result.notifications);
                    changeset.complete_notifications(&mut notifications, &record);
                }
            }
            changeset = changeset.with_phase(Phase::Pending);
        }
        let record = changeset.run_authorize_results(record)?;
        Ok(AroundActionOk { record, changeset, notifications })
    }

    /// Fills in what notifications returned from hooks leave out.
    pub(crate) fn complete_notifications(
        &self,
        notifications: &mut [Notification],
        record: &Record,
    ) {
        let mut shared = None;
        for notification in notifications {
            notification.resource.get_or_insert(self.resource);
            if notification.action.is_none() {
                notification.action = self.action.clone();
            }
            if notification.data.is_none() {
                notification.data = Some(record.clone());
            }
            if notification.changeset.is_none() {
                notification.changeset =
                    Some(shared.get_or_insert_with(|| Arc::new(self.clone())).clone());
            }
            if notification.actor.is_none() {
                notification.actor = self.private.actor.clone();
            }
        }
    }

    pub(crate) fn run_authorize_results(&self, mut record: Record) -> Result<Record> {
        for authorize in &self.authorize_results {
            record =
                authorize(self, vec![record])?.into_iter().next().ok_or_else(forbidden_error)?;
        }
        Ok(record)
    }

    pub(crate) fn with_phase(mut self, phase: Phase) -> Self {
        self.phase = phase;
        self
    }
}

/// A forbidden error without details.
pub(crate) fn forbidden_error() -> AshError {
    AshError::new(ErrorKind::Class).with_class(ErrorClass::Forbidden)
}
