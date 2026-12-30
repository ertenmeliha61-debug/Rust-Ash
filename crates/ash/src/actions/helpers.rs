//! What every kind of action needs: resolving options, queueing notifications, and preparing the
//! records that are returned.

use super::read::requests;
use crate::changeset::PrivateContext;
use crate::config::{LogLevel, MissedNotifications};
use crate::data_layer::DlResult;
use crate::domain::{AuthorizeWhen, DomainDsl};
use crate::error::to_error_class;
use crate::gettext::error_message;
use crate::load::LoadStatement;
use crate::notifier::{Notification, notifiers_of};
use crate::query::{Query, QueryCalculation};
use crate::resource::info::Field;
use crate::resource::{
    Accept, Action, ActionStep, MultitenancyMode, MultitenancyStrategy, Resource,
};
use crate::temporal::AsOf;
use crate::tracer::{SpanType, TracerRef};
use crate::value::{ForbiddenField, NotLoaded, NotLoadedType};
use crate::{
    ActionInput, AshError, Atom, Changeset, Context, Domain, ErrorKind, Expr, Map, Opts, Record,
    Result, Subject, Value, atom,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

// ------------------------------------------------------------------------------------- Subjects

/// The parts of changesets, queries and action inputs that running an action deals with.
pub trait ActionSubject: Sized + Into<Subject> {
    fn resource(&self) -> Resource;
    fn domain(&self) -> Option<Domain>;
    fn action(&self) -> Option<&Arc<Action>>;
    fn context(&self) -> &Map;
    fn private(&self) -> &PrivateContext;
    fn private_mut(&mut self) -> &mut PrivateContext;
    fn tenant(&self) -> Option<&Value>;
    fn as_of(&self) -> Option<&AsOf>;
    fn with_domain(self, domain: Domain) -> Self;
    fn with_context(self, context: Map) -> Self;
    fn with_tenant(self, tenant: Value) -> Self;
    fn with_as_of(self, as_of: AsOf) -> Self;
    fn with_error(self, error: AshError) -> Self;
    fn with_load(self, load: LoadStatement, strict: bool) -> Self;
    /// The instant that a subject without an own one works at, when `as_of` was given.
    fn resolve_as_of(&self, as_of: Option<AsOf>) -> Option<AsOf> {
        as_of
    }
    /// The calculations that are loaded on the records this subject returns.
    fn loaded_calculations(&self) -> Vec<(Value, QueryCalculation)>;
    fn as_query(&self) -> Option<&Query> {
        None
    }
}

macro_rules! action_subject {
    ($type:ty, |$self:ident, $load:ident, $strict:ident| $with_load:expr, { $($extra:tt)* }) => {
        impl ActionSubject for $type {
            fn resource(&self) -> Resource {
                self.resource
            }
            fn domain(&self) -> Option<Domain> {
                self.domain
            }
            fn action(&self) -> Option<&Arc<Action>> {
                self.action.as_ref()
            }
            fn context(&self) -> &Map {
                &self.context
            }
            fn private(&self) -> &PrivateContext {
                &self.private
            }
            fn private_mut(&mut self) -> &mut PrivateContext {
                &mut self.private
            }
            fn tenant(&self) -> Option<&Value> {
                self.tenant.as_ref()
            }
            fn as_of(&self) -> Option<&AsOf> {
                self.as_of.as_ref()
            }
            fn with_domain(mut self, domain: Domain) -> Self {
                self.domain = Some(domain);
                self
            }
            fn with_context(self, context: Map) -> Self {
                if context.is_empty() { self } else { self.set_context(context) }
            }
            fn with_tenant(self, tenant: Value) -> Self {
                self.set_tenant(tenant)
            }
            fn with_as_of(self, as_of: AsOf) -> Self {
                <$type>::as_of(self, as_of)
            }
            fn with_error(self, error: AshError) -> Self {
                self.add_error(error)
            }
            fn with_load($self, $load: LoadStatement, $strict: bool) -> Self {
                $with_load
            }
            $($extra)*
        }
    };
}
action_subject!(Query, |self, load, strict| self.load_with(load, strict), {
    /// Reads resolve the instant once, so that everything that belongs to the read, such as
    /// related records and aggregates, is read at the same instant.
    fn resolve_as_of(&self, as_of: Option<AsOf>) -> Option<AsOf> {
        match as_of {
            Some(AsOf::Now) => Some(AsOf::Instant(crate::temporal::utc_now())),
            None if self.resource.is_temporal() => {
                let now = self.private.temporal_now.unwrap_or_else(crate::temporal::utc_now);
                Some(AsOf::Instant(now))
            }
            other => other,
        }
    }
    fn loaded_calculations(&self) -> Vec<(Value, QueryCalculation)> {
        self.calculations.iter().map(|(name, calc)| (name.clone(), calc.clone())).collect()
    }
    fn as_query(&self) -> Option<&Query> {
        Some(self)
    }
});
action_subject!(Changeset, |self, load, strict| self.load_with(load, strict), {
    fn loaded_calculations(&self) -> Vec<(Value, QueryCalculation)> {
        if self.load.is_empty() {
            return vec![];
        }
        Query::new(self.resource).load(self.load.clone()).loaded_calculations()
    }
});
action_subject!(ActionInput, |self, load, _strict| self.load(load), {
    fn loaded_calculations(&self) -> Vec<(Value, QueryCalculation)> {
        vec![]
    }
});

// -------------------------------------------------------------------------------------- Options

/// The domain that embedded resources run in: it accepts everything.
static SHADOW_DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    Domain::register(DomainDsl::new("Ash.EmbeddableType.ShadowDomain").tap(|dsl| {
        dsl.allow_unregistered = true;
        dsl.validate_config_inclusion = false;
    }))
});
pub fn maybe_embedded_domain(resource: Resource) -> Option<Domain> {
    resource.is_embedded().then(|| *SHADOW_DOMAIN)
}

/// Finds the domain, and resolves actor, tenant, `as_of`, tracers and whether to authorize from the
/// options, the scope, the subject and the domain. The subject returned has all of it applied.
pub fn set_context_and_get_opts<S: ActionSubject>(
    domain: Option<Domain>,
    subject: S,
    opts: Opts,
) -> Result<(S, Opts)> {
    let (subject, opts) = try_set_context_and_get_opts(domain, subject, opts);
    Ok((subject, opts?))
}
/// [`set_context_and_get_opts`] that gives the subject back when the options are not acceptable.
pub fn try_set_context_and_get_opts<S: ActionSubject>(
    domain: Option<Domain>,
    subject: S,
    opts: Opts,
) -> (S, Result<Opts>) {
    let mut opts = opts.apply_scope();
    if let Some(action) = subject.action() {
        opts.skip_unknown_inputs =
            Some(merge_accept(opts.skip_unknown_inputs.take(), &action.skip_unknown_inputs));
    }
    let subject = subject.with_context(opts.context.clone().unwrap_or_default());
    let resource = subject.resource();
    let domain = resource
        .domain()
        .or(opts.domain)
        .or(domain)
        .or(subject.domain())
        .or_else(|| maybe_embedded_domain(resource));
    crate::domain::verify_on_first_use(domain, resource);

    let private = subject.private();
    if opts.actor.is_none() {
        opts.actor = private.actor.clone();
    }
    if opts.tenant.is_none() {
        opts.tenant = subject.tenant().cloned();
    }
    if opts.as_of.is_none() {
        opts.as_of = subject.as_of().cloned();
    }
    if opts.authorize.is_none() {
        opts.authorize = private.authorize;
    }
    add_tracers(&mut opts, &private.tracer);

    let subject = match domain {
        Some(domain) => subject.with_domain(domain),
        None => subject,
    };
    match set_opts(opts, domain, Some(subject.private())) {
        Ok(opts) => (add_context(subject, &opts), Ok(opts)),
        Err(error) => (subject, Err(error)),
    }
}

fn merge_accept(given: Option<Accept>, action: &Accept) -> Accept {
    match (given, action) {
        (Some(Accept::All), _) | (_, Accept::All) => Accept::All,
        (None, Accept::Names(names)) => Accept::Names(names.clone()),
        (Some(Accept::Names(mut given)), Accept::Names(names)) => {
            given.extend(names.iter().copied());
            Accept::Names(given)
        }
    }
}

/// Applies the requirements of the domain to options: whether an actor is needed, and whether to
/// authorize. `private` is the private context of the subject.
pub fn set_opts(
    mut opts: Opts,
    domain: Option<Domain>,
    private: Option<&PrivateContext>,
) -> Result<Opts> {
    let Some(domain) = domain else {
        return Err(AshError::framework("Could not determine domain for action."));
    };
    let internal = private.is_some_and(|p| p.internal);
    let skip_requiring_actor = private.is_some_and(|p| p.skip_requiring_actor);
    if domain.dsl.require_actor && opts.actor.is_none() && !internal && !skip_requiring_actor {
        return Err(to_error_class(
            AshError::new(ErrorKind::DomainRequiresActor).with("domain", domain),
        ));
    }
    opts.authorize = Some(match domain.dsl.authorize {
        AuthorizeWhen::Always => {
            if opts.authorize == Some(false) {
                if !internal {
                    return Err(to_error_class(
                        AshError::new(ErrorKind::DomainRequiresAuthorization)
                            .with("domain", domain),
                    ));
                }
                false
            } else {
                true
            }
        }
        AuthorizeWhen::ByDefault => opts.authorize.unwrap_or(true),
        AuthorizeWhen::WhenRequested => opts.authorize.unwrap_or(opts.actor.is_some()),
    });
    opts.tracer = crate::tracer::all_tracers(&opts.tracer);
    Ok(opts)
}

/// The options of a bulk action that is given a query already built for its read action: the actor
/// and `authorize` are the ones the caller gave, and otherwise the ones the query was built with.
///
/// A caller that gives an actor does not take `authorize: false` from the query, so that a call
/// with an actor is never left without authorization by the query it is given.
pub fn set_opts_for_built_query(
    mut opts: Opts,
    domain: Option<Domain>,
    query: &Query,
) -> Result<Opts> {
    let private = &query.private;
    let actor_given = opts.actor.is_some();
    if !actor_given {
        opts.actor = private.actor.clone();
    }
    if opts.authorize.is_none()
        && (private.authorize == Some(true) || (private.authorize == Some(false) && !actor_given))
    {
        opts.authorize = private.authorize;
    }
    set_opts(opts, domain, Some(private))
}

/// Stores actor, `authorize`, tracers, tenant and `as_of` of the options in a subject.
pub fn add_context<S: ActionSubject>(mut subject: S, opts: &Opts) -> S {
    let private = subject.private_mut();
    if opts.actor.is_some() {
        private.actor = opts.actor.clone();
    }
    if opts.authorize.is_some() {
        private.authorize = opts.authorize;
    }
    if !opts.tracer.is_empty() {
        private.tracer = opts.tracer.clone();
    }
    let tenant = subject.tenant().or(opts.tenant.as_ref()).cloned().unwrap_or(Value::Nil);
    let subject = subject.with_tenant(tenant);
    let as_of = subject.as_of().or(opts.as_of.as_ref()).cloned();
    match subject.resolve_as_of(as_of) {
        Some(as_of) => subject.with_as_of(as_of),
        None => subject,
    }
}

fn add_tracers(opts: &mut Opts, tracers: &[TracerRef]) {
    let given = std::mem::replace(&mut opts.tracer, tracers.to_vec());
    for tracer in given {
        if !opts.tracer.contains(&tracer) {
            opts.tracer.push(tracer);
        }
    }
}

pub fn apply_opts_load<S: ActionSubject>(subject: S, opts: &Opts) -> S {
    match &opts.load {
        Some(load) => subject.with_load(load.clone(), Opts::is_true(opts.strict)),
        None => subject,
    }
}

// ------------------------------------------------------------------------------------- Temporal

/// Records when a write was made in the metadata of the record it returns, so that loading on the
/// record later uses the same instant.
pub fn put_write_as_of(metadata: &mut Map, resource: Resource, as_of: Option<&AsOf>) {
    if let Some(instant @ Value::DateTime(_)) = as_of.and_then(AsOf::write_instant)
        && resource.is_temporal()
    {
        metadata.put(atom!("as_of"), instant);
    }
}
/// A bulk write without an `as_of` uses the same `now` for every record that it writes.
pub fn pin_temporal_now(mut opts: Opts, resource: Resource) -> Opts {
    if opts.as_of.is_none() && resource.is_temporal() {
        let context = opts.context.take().unwrap_or_default();
        let private = context.get_atom(atom!("private")).and_then(Value::as_map);
        let pinned = private.is_some_and(|p| p.has_name(atom!("temporal_now")));
        opts.context = Some(if pinned {
            context
        } else {
            let now = Map::new().with(atom!("temporal_now"), Value::now());
            context.deep_merge(Map::new().with(atom!("private"), now))
        });
    }
    opts
}
/// A write over a range reads its records without an instant.
pub fn unscope_write_read_as_of(mut query: Query, as_of: Option<&AsOf>) -> Query {
    if matches!(as_of, Some(AsOf::Range(_))) {
        query.as_of = None;
        let key = Value::Atom(atom!("as_of"));
        query.context.remove(&key);
        if let Some(Value::Map(shared)) = query.context.0.get_mut(&Value::Atom(atom!("shared"))) {
            Arc::make_mut(shared).remove(&key);
        }
    }
    query
}
/// Records tenant and `as_of` in the metadata of records that were written.
pub fn stamp_record_metadata(records: &mut [Record], resource: Resource, opts: &Opts) {
    let as_of = opts.as_of.as_ref().filter(|_| resource.is_temporal());
    if opts.tenant.is_none() && as_of.is_none() {
        return;
    }
    for record in records {
        if let Some(tenant) = &opts.tenant {
            record.metadata.put(atom!("tenant"), tenant.clone());
        }
        put_write_as_of(&mut record.metadata, resource, as_of);
    }
}
/// A write over a range spans several versions of a record, so there is no single instant that
/// calculations, aggregates and relationships could be loaded at.
pub fn refuse_load_over_range(changeset: Changeset) -> Changeset {
    match &changeset.as_of {
        Some(as_of @ AsOf::Range(_)) if !changeset.load.is_empty() => {
            let error = AshError::new(ErrorKind::LoadOverRange)
                .resource(changeset.resource)
                .with("as_of", Value::from(as_of.clone()))
                .with("load", changeset.load.to_value());
            changeset.add_error(error)
        }
        _ => changeset,
    }
}
/// Only an atomic write updates every version that a range overlaps from its own values.
pub fn refuse_stream_over_range(
    resource: Resource,
    action: &Action,
    as_of: Option<&AsOf>,
) -> Result<()> {
    match as_of {
        Some(as_of @ AsOf::Range(_)) => Err(to_error_class(
            AshError::new(ErrorKind::NotAtomicOverRange)
                .resource(resource)
                .with("action", action.name)
                .with("as_of", Value::from(as_of.clone())),
        )),
        _ => Ok(()),
    }
}

// --------------------------------------------------------------------------------------- Errors

/// Passes errors through the error handlers of a changeset.
pub fn process_errors(changeset: &Changeset, errors: Vec<AshError>) -> Vec<AshError> {
    let mut changeset = changeset.clone();
    changeset.errors.clear();
    changeset.add_errors(errors).errors
}

/// Turns the result of a data layer into the result of the step of an action. The error of a step
/// ends up in the result of the transaction, which rolls it back.
pub fn data_layer_result<T>(result: DlResult<T>) -> Result<T> {
    result.map_err(|error| error.error)
}

// -------------------------------------------------------------------------------- Notifications

thread_local! {
    static QUEUED: RefCell<Option<Vec<Notification>>> = const { RefCell::new(None) };
    static STARTED_TRANSACTION: Cell<bool> = const { Cell::new(false) };
}

/// Marks this thread as running an action that sends the notifications of the actions inside of
/// it. Returns `false` when it already was: then notifications are queued, not sent.
pub fn start_transaction() -> bool {
    !STARTED_TRANSACTION.replace(true)
}
pub fn end_transaction() {
    STARTED_TRANSACTION.set(false)
}
pub fn started_transaction() -> bool {
    STARTED_TRANSACTION.get()
}

/// Holds back the notifications of the actions that run while it lives. When they panic, what they
/// queued is forgotten, since it was rolled back. An action inside of another one leaves that to the
/// outermost one, whose transaction goes on when somebody catches the panic.
pub struct HeldNotifications {
    /// Whether no surrounding action holds back notifications.
    pub outermost: bool,
    queued_before: Vec<Notification>,
}
impl HeldNotifications {
    pub fn start() -> Self {
        HeldNotifications {
            queued_before: peek_queued_notifications(),
            outermost: start_transaction(),
        }
    }
    /// Leaves the notifications to the actions themselves.
    pub fn none() -> Self {
        HeldNotifications { queued_before: peek_queued_notifications(), outermost: false }
    }
    /// Forgets what was queued in the meantime, after a rollback. When it is a transaction further out
    /// that was given up, this is left to whoever has started it.
    pub fn forget(&mut self) {
        if self.outermost || !crate::process::is_rolled_back() {
            restore_queued_notifications(std::mem::take(&mut self.queued_before));
        }
    }
}
impl Drop for HeldNotifications {
    fn drop(&mut self) {
        if self.outermost {
            if std::thread::panicking() {
                self.forget();
            }
            end_transaction();
        }
    }
}

/// Keeps notifications until the outermost action is done.
pub fn queue_notifications(notifications: Vec<Notification>) {
    if !notifications.is_empty() {
        QUEUED.with_borrow_mut(|queue| queue.get_or_insert_default().extend(notifications));
    }
}
pub fn peek_queued_notifications() -> Vec<Notification> {
    QUEUED.with_borrow(|queue| queue.clone().unwrap_or_default())
}
pub fn take_queued_notifications() -> Vec<Notification> {
    QUEUED.with_borrow_mut(|queue| queue.take().unwrap_or_default())
}
/// Resets the queue to what it was before a transaction that was rolled back, whose notifications
/// describe things that never happened. See [`peek_queued_notifications`].
pub fn restore_queued_notifications(notifications: Vec<Notification>) {
    QUEUED.with_borrow_mut(|queue| {
        *queue = (!notifications.is_empty()).then_some(notifications);
    })
}
/// Sends notifications together with the queued ones when `send` is set, and queues them
/// otherwise. What can not be sent yet is queued.
pub fn notify_or_store(mut notifications: Vec<Notification>, send: bool) {
    if send {
        notifications.extend(take_queued_notifications());
        if !notifications.is_empty() {
            queue_notifications(crate::notifier::notify(notifications));
        }
    } else {
        queue_notifications(notifications);
    }
}

/// Sends the notification of an action, or adds it to `notifications` when they are returned.
pub fn notify(
    record: &Record,
    mut notifications: Vec<Notification>,
    changeset: &Changeset,
    opts: &Opts,
) -> Result<Vec<Notification>> {
    let returned = Opts::is_true(opts.return_notifications);
    let nobody_listens =
        || notifiers_of(changeset.resource, changeset.action.as_deref()).is_empty();
    if !returned && nobody_listens() {
        return Ok(notifications);
    }
    let notification = resource_notification(changeset, Some(record.clone()), opts);
    if returned {
        notifications.insert(0, notification);
    } else if started_transaction() {
        queue_notifications(vec![notification]);
    } else {
        let unsent = crate::notifier::notify(vec![notification]);
        if let Some(action) = &changeset.action {
            warn_missed(changeset.resource, action, &unsent)?;
        }
    }
    Ok(notifications)
}
/// The notification for a write.
pub fn resource_notification(
    changeset: &Changeset,
    result: Option<Record>,
    opts: &Opts,
) -> Notification {
    let mut changeset = changeset.clone();
    for (field, value) in changeset.atomics.clone() {
        changeset.attributes.insert(field, Value::expr(value));
    }
    Notification {
        resource: Some(changeset.resource),
        domain: changeset.domain,
        actor: changeset.private.actor.clone(),
        action: changeset.action.clone(),
        for_: Some(notifiers_of(changeset.resource, changeset.action.as_deref())),
        data: result,
        metadata: opts.notification_metadata.clone().unwrap_or_default(),
        changeset: Some(Arc::new(changeset)),
        from: None,
    }
}
/// Reacts to notifications that could not be sent, as configured. Fails when the configuration
/// says so.
pub fn warn_missed(resource: Resource, action: &Action, missed: &[Notification]) -> Result<()> {
    if missed.is_empty() {
        return Ok(());
    }
    let explanation = format!(
        "Missed {} notifications in action {:?}.{}.\n\n\
         This happens when the resources are in a transaction, and you did not pass\n\
         `return_notifications?: true`. If you are in a changeset hook, you can\n\
         return the notifications. If not, you can send the notifications using\n\
         `Ash.Notifier.notify/1` once your resources are out of a transaction.\n",
        missed.len(),
        resource,
        action.name
    );
    match crate::config::get().missed_notifications {
        MissedNotifications::Ignore => Ok(()),
        MissedNotifications::Raise => Err(AshError::framework(explanation)),
        MissedNotifications::Warn => {
            crate::config::log(LogLevel::Warn, &explanation);
            Ok(())
        }
    }
}

// ------------------------------------------------------------------------------------- Batches

/// The changesets of a batch that a change applies to, by their position.
#[derive(Clone, Debug)]
pub enum AppliesTo {
    All,
    Positions(HashSet<usize>),
}
impl AppliesTo {
    pub fn contains(&self, position: usize) -> bool {
        match self {
            AppliesTo::All => true,
            AppliesTo::Positions(positions) => positions.contains(&position),
        }
    }
}

/// Splits off the changesets with hooks that wrap the whole action, which can not run as part of a
/// batch, and runs them one by one with `run_single`. The batch callbacks of the changes that apply
/// to them become hooks. `changes` tells by the index of a step in `all_changes` which changesets it
/// was applied to, and `position` is the position of a changeset in the bulk action.
///
/// Returns the remaining batch, after running its before transaction hooks, and the results.
pub fn split_and_run_simple<T>(
    batch: Vec<Changeset>,
    action: &Action,
    opts: &Opts,
    changes: &HashMap<usize, AppliesTo>,
    all_changes: &[ActionStep],
    position: fn(&PrivateContext) -> Option<crate::changeset::BulkPosition>,
    mut run_single: impl FnMut(Changeset) -> Vec<T>,
) -> (Vec<Changeset>, Vec<T>) {
    let source_context = batch.first().map(|c| c.context.clone()).unwrap_or_default();
    let mut remaining = Vec::with_capacity(batch.len());
    let mut single = vec![];
    for mut changeset in batch {
        if changeset.around_transaction.is_empty() && changeset.around_action.is_empty() {
            // Nothing goes on once a hook has given up the transaction around the bulk action.
            remaining.push(if changeset.valid && !crate::process::is_rolled_back() {
                run_before_transaction_hooks(changeset)
            } else {
                changeset
            });
        } else {
            changeset.validated_for_action = Some(action.name);
            single.push(changeset);
        }
    }

    let context = Context {
        actor: opts.actor.clone(),
        tenant: opts.tenant.clone(),
        authorize: opts.authorize,
        tracer: opts.tracer.clone(),
        source_context,
        bulk: true,
        ..Default::default()
    };
    let results = single
        .into_iter()
        .flat_map(|changeset| {
            let index = position(&changeset.private).map_or(0, |p| p.index);
            let applied = all_changes.iter().enumerate().filter_map(|(change_index, step)| {
                let ActionStep::Change(def) = step else { return None };
                let applies = changes.get(&change_index).is_some_and(|c| c.contains(index));
                applies.then(|| def.change.clone())
            });
            let applied: Vec<_> = applied
                .filter(|c| c.batch_callbacks(std::slice::from_ref(&changeset), &context))
                .collect();
            let changeset = applied.into_iter().fold(changeset, |changeset, change| {
                add_batch_callbacks_as_hooks(changeset, change, &context)
            });
            run_single(changeset)
        })
        .collect();
    (remaining, results)
}

fn add_batch_callbacks_as_hooks(
    mut changeset: Changeset,
    change: Arc<dyn crate::resource::change::Change>,
    context: &Context,
) -> Changeset {
    use crate::changeset::{AfterAction, BeforeAction};
    use crate::resource::change::BatchItem;

    if change.has_after_batch() {
        let (change, context) = (change.clone(), context.clone());
        changeset = changeset.after_action(move |changeset, record| {
            let mut result = AfterAction::from(record.clone());
            for item in change.after_batch(vec![(changeset.clone(), record)], &context) {
                match item {
                    BatchItem::Ok(record) => result.value = record,
                    BatchItem::Notification(notification) => {
                        result.notifications.push(notification)
                    }
                    BatchItem::Error(error) => return Err(error),
                }
            }
            Ok(result)
        });
    }
    if change.has_before_batch() {
        let context = context.clone();
        changeset = changeset.before_action(move |changeset| {
            let mut result = BeforeAction::from(changeset.clone());
            for item in change.before_batch(vec![changeset.clone()], &context) {
                match item {
                    BatchItem::Ok(changeset) => result.subject = changeset,
                    BatchItem::Notification(notification) => {
                        result.notifications.push(notification)
                    }
                    BatchItem::Error(error) => {
                        result.subject = result.subject.add_error(error);
                    }
                }
            }
            result
        });
    }
    changeset
}

/// Runs the before transaction hooks of a changeset, until one of them fails.
pub fn run_before_transaction_hooks(mut changeset: Changeset) -> Changeset {
    if !changeset.before_transaction.is_empty() {
        changeset = crate::can::recheck::before_transaction_hooks(changeset);
        if !changeset.valid {
            return changeset;
        }
    }
    for hook in changeset.before_transaction.clone() {
        let result =
            hook_span(&changeset, SpanType::BeforeTransaction, "before_transaction", || {
                hook(changeset.clone())
            });
        match result {
            Ok(next) => changeset = next,
            Err(error) => return changeset.add_error(error),
        }
        if !changeset.valid {
            break;
        }
    }
    changeset
}

/// Runs a hook inside of a span and a telemetry event with the same name.
pub fn hook_span<S: ActionSubject, T>(
    subject: &S,
    type_: SpanType,
    name: &'static str,
    f: impl FnOnce() -> T,
) -> T {
    let metadata = || subject_metadata(subject);
    crate::tracer::span(
        &subject.private().tracer,
        type_,
        || name.to_owned(),
        metadata,
        || crate::tracer::telemetry::span(&["ash", name], metadata, f),
    )
}

/// The metadata that spans of a subject carry.
pub fn subject_metadata<S: ActionSubject>(subject: &S) -> Map {
    let private = subject.private();
    Map::new()
        .with(atom!("domain"), subject.domain())
        .with(atom!("resource"), subject.resource())
        .with(atom!("resource_short_name"), subject.resource().short_name())
        .with(atom!("actor"), private.actor.clone())
        .with(atom!("tenant"), subject.tenant().cloned())
        .with(atom!("action"), subject.action().map(|a| a.name))
        .with(atom!("authorize?"), private.authorize)
}

/// Runs a part of the authorization of a subject inside of a span.
pub fn authorization_span<S: ActionSubject, T>(
    subject: &S,
    operation: &'static str,
    opts: &Opts,
    f: impl FnOnce() -> T,
) -> T {
    let mut given = opts.tracer.clone();
    for tracer in &subject.private().tracer {
        if !given.contains(tracer) {
            given.push(tracer.clone());
        }
    }
    let tracers = crate::tracer::all_tracers(&given);
    let action = subject.action().map(|a| a.name);
    let metadata = || {
        Map::new()
            .with(atom!("domain"), subject.domain())
            .with(atom!("resource"), subject.resource())
            .with(atom!("resource_short_name"), subject.resource().short_name())
            .with(atom!("action"), action)
            .with(atom!("phase"), Atom::new(operation))
    };
    let name = || {
        let action = action.unwrap_or_else(|| atom!("nil"));
        let span = match subject.domain() {
            Some(domain) => domain.span_name(subject.resource(), action),
            None => format!("{}.{action}", subject.resource().trace_name()),
        };
        format!("{span} authorization:{operation}")
    };
    crate::tracer::span(
        &tracers,
        SpanType::Authorization(Atom::new(operation)),
        name,
        metadata,
        || crate::tracer::telemetry::span(&["ash", "authorization", operation], metadata, f),
    )
}

// -------------------------------------------------------------------------------------- Results

/// Replaces the attributes that were not selected, and remembers the selected ones in the
/// metadata.
pub fn select(records: &mut [Record], resource: Resource, select: Option<&[Atom]>) {
    let Some(select) = select else { return };
    let mask: Vec<(Atom, Value)> = resource
        .attributes()
        .iter()
        .filter(|a| !(a.always_select || a.primary_key || select.contains(&a.name)))
        .map(|a| (a.name, not_loaded(resource, a.name, NotLoadedType::Attribute)))
        .collect();
    let selected = Value::list(select.iter().copied());
    for record in records {
        for (field, value) in &mask {
            record.fields.insert(*field, value.clone());
        }
        record.metadata.put(atom!("selected"), selected.clone());
    }
}

pub(crate) fn not_loaded(resource: Resource, field: Atom, kind: NotLoadedType) -> Value {
    Value::NotLoaded(Arc::new(NotLoaded { field, kind, resource: Some(resource) }))
}

/// Casts values that the data layer could not cast to their type itself.
pub fn load_runtime_types(
    mut records: Vec<Record>,
    query: &Query,
    attributes: bool,
) -> Result<Vec<Record>> {
    let resource = query.resource;
    let mut fields = vec![];
    if attributes {
        for attribute in resource.attributes() {
            let selected = query.select.as_ref().is_none_or(|s| s.contains(&attribute.name));
            if selected && !crate::types::cast_in_query(&attribute.type_, &attribute.constraints) {
                fields.push(attribute);
            }
        }
    }
    let calculations: Vec<_> = query
        .calculations
        .values()
        .filter_map(|c| Some((c, c.type_.as_ref()?)))
        .filter(|(c, type_)| !crate::types::cast_in_query(type_, &c.constraints))
        .collect();
    if fields.is_empty() && calculations.is_empty() {
        return Ok(records);
    }

    let invalid =
        |field: Value| AshError::unknown(error_message("is invalid")).with("field", field);
    for record in &mut records {
        for attribute in &fields {
            let Some(value) = record.fields.get_mut(&attribute.name) else { continue };
            if value.is_nil() || value.is_not_loaded() || value.is_forbidden_field() {
                continue;
            }
            *value = crate::types::cast_stored(
                &attribute.type_,
                std::mem::take(value),
                &attribute.constraints,
            )
            .map_err(|_| invalid(attribute.name.into()))?;
        }
        for (calculation, type_) in &calculations {
            let slot = match calculation.load {
                Some(field) => record.fields.get_mut(&field),
                None => record.calculations.0.get_mut(&calculation.name),
            };
            let Some(value) = slot else { continue };
            if value.is_nil() || value.is_not_loaded() {
                continue;
            }
            *value =
                crate::types::cast_stored(type_, std::mem::take(value), &calculation.constraints)
                    .map_err(|_| invalid(calculation.name.clone()))?;
        }
    }
    Ok(records)
}

/// The query that loads what a changeset asks for on the records it wrote. The load is part of the
/// action, so it runs with the context of the action, except for what a bulk or atomic write keeps
/// for itself.
pub fn with_reload_context(mut query: Query, changeset: &Changeset) -> Query {
    let mut context = changeset.context.clone();
    if let Some(Value::Map(data_layer)) = context.0.get_mut(&Value::Atom(atom!("data_layer"))) {
        Arc::make_mut(data_layer).remove(&Value::Atom(atom!("use_atomic_update_data?")));
    }
    query = query.set_context(context);
    let mut private = changeset.private.clone();
    private.bulk_create = None;
    private.bulk_update = None;
    private.bulk_destroy = None;
    query.private = private;
    query
}

/// Loads what a changeset asks for on the records it wrote.
pub fn load(
    records: Vec<Record>,
    changeset: &Changeset,
    domain: Option<Domain>,
    opts: &Opts,
) -> Result<Vec<Record>> {
    let notifier_query = changeset.action.as_ref().and_then(|a| {
        crate::notifier::notifier_calculation_query(changeset.resource, a, &changeset.context)
    });
    if records.is_empty() || (changeset.load.is_empty() && notifier_query.is_none()) {
        return Ok(records);
    }
    let mut query = Query::new(changeset.resource).load(changeset.load.clone());
    if let Some(notifier_query) = notifier_query {
        query.calculations.extend(notifier_query.calculations);
    }
    query = with_reload_context(query, changeset);
    let held = selected_attributes(&records[0]);
    query = query.ensure_selected(&held.iter().map(Atom::as_str).collect::<Vec<_>>());
    let mut opts = opts.clone();
    opts.domain = domain;
    let load = requests::Load::Query(Box::new(query));
    requests::load_after(records, &load, &opts, changeset.action.as_ref()).map_err(to_error_class)
}

/// The names of the attributes that a record holds.
pub fn selected_attributes(record: &Record) -> Vec<Atom> {
    record
        .resource
        .attributes()
        .iter()
        .map(|a| a.name)
        .filter(|name| is_selected(record, *name, false))
        .collect()
}
/// Whether a record holds a value for a field. `forbidden` is the answer for forbidden fields.
pub fn is_selected(record: &Record, field: Atom, forbidden: bool) -> bool {
    match record.get(field) {
        Some(Value::NotLoaded(_)) => false,
        Some(Value::ForbiddenField(_)) => forbidden,
        _ => true,
    }
}
/// The attributes to load on records that a bulk action wrote. A data layer may return more than
/// was selected, and field policies only apply to attributes that are part of the load.
pub fn written_records_select(
    resource: Resource,
    records: &[Record],
    select: Option<&[Atom]>,
) -> Vec<Atom> {
    let mut names = match select {
        Some(select) => select.to_vec(),
        None => resource.public_attributes().map(|a| a.name).collect(),
    };
    for name in records.first().map(selected_attributes).unwrap_or_default() {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

// -------------------------------------------------------------------------------- Field policies

/// The name of the calculation that authorizers add to find out whether an actor may see `fields`:
/// `{:__ash_fields_are_visible__, fields}`.
pub fn field_visibility_key(fields: &[Atom]) -> Value {
    Value::tuple([
        Value::Atom(atom!("__ash_fields_are_visible__")),
        Value::list(fields.iter().copied()),
    ])
}
/// The fields of a [`field_visibility_key`].
pub fn visibility_fields(key: &Value) -> Option<Vec<Atom>> {
    match key.as_tuple()? {
        [Value::Atom(name), Value::List(fields)] if name == "__ash_fields_are_visible__" => {
            Some(fields.iter().filter_map(Value::as_atom).collect())
        }
        _ => None,
    }
}

/// Finds out which fields are visible on the records of a manual action. Other actions get that from
/// the data layer, together with the records. What can not be found out is not visible.
pub fn decide_visibility<S: ActionSubject>(
    records: Vec<Record>,
    subject: &S,
    opts: &Opts,
) -> Result<Vec<Record>> {
    if subject.action().is_none_or(|action| action.manual.is_none()) {
        return Ok(records);
    }
    let is_undecided = |record: &Record, key: &Value| record.calculations.get(key).is_none();
    let undecided: Vec<(Value, QueryCalculation)> = subject
        .loaded_calculations()
        .into_iter()
        .filter(|(key, _)| visibility_fields(key).is_some())
        .filter(|(key, _)| records.iter().any(|record| is_undecided(record, key)))
        .collect();
    if undecided.is_empty() {
        return Ok(records);
    }
    let conditions: Vec<Expr> =
        undecided.iter().map(|(_, calc)| calc.module.expression(&calc.context)).collect();
    let opts = Opts {
        actor: opts.actor.clone(),
        tenant: subject.tenant().cloned(),
        domain: subject.domain(),
        context: Some(subject.context().clone()),
        ..Opts::default()
    };
    let (mut records, decisions) =
        crate::policy::authorizer::evaluate_on_records(records, &conditions, &opts)?;
    for ((key, _), visible) in undecided.into_iter().zip(decisions) {
        for (record, visible) in records.iter_mut().zip(visible) {
            record.calculations.0.entry(key.clone()).or_insert(Value::Bool(visible));
        }
    }
    Ok(records)
}

/// Replaces the fields that the actor may not see, as decided by the calculations named by
/// [`field_visibility_key`], and removes those calculations.
pub fn restrict_field_access<S: ActionSubject>(
    mut records: Vec<Record>,
    subject: &S,
) -> Vec<Record> {
    let resource = subject.resource();
    let private = subject.private();
    if private.internal || (resource.is_embedded() && !private.read.cleaning_up_field_auth) {
        return records;
    }
    // Only built when a field is hidden.
    let mut calculations: Option<Vec<(Value, QueryCalculation)>> = None;
    for record in &mut records {
        let decisions: Vec<(Value, Vec<Atom>)> = record
            .calculations
            .keys()
            .filter_map(|key| Some((key.clone(), visibility_fields(key)?)))
            .collect();
        let mut hidden = false;
        for (key, fields) in decisions {
            let visible = record.calculations.remove(&key).is_some_and(|v| v.is_truthy());
            if visible {
                continue;
            }
            hidden = true;
            let calculations = calculations.get_or_insert_with(|| subject.loaded_calculations());
            fields.into_iter().for_each(|f| hide_field(record, resource, f, calculations));
        }
        if hidden
            && let Some(query) = subject.as_query()
            && record.get_metadata(atom!("keyset")).is_some_and(|k| !k.is_nil())
        {
            crate::page::keyset::refer_forbidden(
                record,
                query.resource,
                &query.sort,
                &query.sort_input_indices,
            );
        }
    }
    records
}

fn hide_field(
    record: &mut Record,
    resource: Resource,
    field: Atom,
    calculations: &[(Value, QueryCalculation)],
) {
    let kind = match resource.field(field) {
        Some(Field::Aggregate(_)) => NotLoadedType::Aggregate,
        Some(Field::Calculation(_)) => NotLoadedType::Calculation,
        _ => NotLoadedType::Attribute,
    };
    let forbidden = |field: Atom, original_value: Value| {
        Value::ForbiddenField(Arc::new(ForbiddenField { field, kind, original_value }))
    };
    let original = if resource.is_embedded() && kind == NotLoadedType::Attribute {
        record.value(field)
    } else {
        Value::Nil
    };
    record.fields.insert(field, forbidden(field, original));

    // The same field may have been loaded under other names.
    for (key, calculation) in calculations {
        let same = match kind {
            NotLoadedType::Attribute => {
                calculation.module.name() == atom!("Ash.Resource.Calculation.LoadAttribute")
                    && calculation.module.opts().get_atom("attribute") == Some(field)
            }
            NotLoadedType::Calculation => calculation.calc_name == Some(field),
            _ => false,
        };
        if same {
            match calculation.load {
                Some(load) => {
                    record.fields.insert(load, forbidden(load, Value::Nil));
                }
                None => {
                    record.calculations.insert(key.clone(), forbidden(field, Value::Nil));
                }
            }
        }
    }
}

// -------------------------------------------------------------------------------- Multitenancy

/// How the action that this subject is part of treats multitenancy, if it overrides the default.
pub fn shared_multitenancy<S: ActionSubject>(subject: &S) -> Option<MultitenancyMode> {
    let mode = |value: &Value| value.as_atom().and_then(|a| MultitenancyMode::parse(&a));
    subject
        .private()
        .multitenancy
        .or_else(|| subject.context().get_atom(atom!("multitenancy")).and_then(mode))
}
/// The multitenancy mode in the shared context, which nested actions inherit.
pub fn multitenancy_from_context(context: &Map) -> Option<MultitenancyMode> {
    let shared = context.get_atom(atom!("shared"))?.as_map()?;
    let private = shared.get_atom(atom!("private"))?.as_map()?;
    MultitenancyMode::parse(&private.get_atom(atom!("multitenancy"))?.as_atom()?)
}
/// The fields that decide whether an upsert conflicts: those of the identity, with the
/// multitenancy attribute, or the primary key.
pub fn upsert_keys(resource: Resource, identity: Option<Atom>) -> Result<Vec<Atom>> {
    let Some(name) = identity else {
        return Ok(resource.primary_key().to_vec());
    };
    let identity = resource.identity(name).ok_or_else(|| {
        AshError::new(ErrorKind::NoIdentityFound).resource(resource).with("identity", name)
    })?;
    let mut keys = vec![];
    if !identity.all_tenants
        && resource.multitenancy_strategy() == Some(MultitenancyStrategy::Attribute)
    {
        keys.extend(resource.multitenancy_attribute());
    }
    keys.extend(
        identity.keys.iter().filter(|key| !keys.contains(key)).copied().collect::<Vec<_>>(),
    );
    Ok(keys)
}
/// The value of the multitenancy attribute that a record must have to be updated by an upsert, or
/// `None` when it does not matter. The keys of an upsert do not always include the attribute, so
/// the record that it conflicts with may belong to another tenant.
pub fn upsert_tenant_filter(changeset: &Changeset) -> Option<(Atom, Value)> {
    let resource = changeset.resource;
    let bypass = matches!(
        multitenancy_from_context(&changeset.context),
        Some(MultitenancyMode::Bypass | MultitenancyMode::BypassAll)
    );
    if bypass || resource.multitenancy_strategy() != Some(MultitenancyStrategy::Attribute) {
        return None;
    }
    changeset.tenant.as_ref()?;
    let tenant = changeset.to_tenant.as_ref()?;
    Some((resource.multitenancy_attribute()?, resource.parse_tenant_attribute(tenant)))
}
/// Fails when the resource requires a tenant and there is none.
pub fn validate_changeset_multitenancy(changeset: &Changeset) -> Result<()> {
    let resource = changeset.resource;
    if resource.multitenancy_strategy().is_some()
        && !resource.multitenancy_global()
        && changeset.tenant.is_none()
    {
        return Err(AshError::new(ErrorKind::TenantRequired).resource(resource));
    }
    Ok(())
}
