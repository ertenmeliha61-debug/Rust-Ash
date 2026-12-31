//! What bulk creates, updates and destroys have in common.
//!
//! The input is handled in batches. For each batch, changesets are built, the changes of the action
//! run on all of them, and they are written together, with hooks before and after. How a batch is
//! set up and written is up to the kind of action; everything around it happens here.

mod changes;
mod collect;
mod delivery;
mod engine;
pub(crate) mod manual;
pub(crate) mod results;

pub(crate) use changes::{after_atomic_write, after_batch_hooks, hook_condition_key};
pub(crate) use collect::{
    Collected, Nested, failure, failure_for, finish_transaction, send_notifications,
};
pub(crate) use delivery::{Delivery, stream_options};
pub(crate) use engine::{Batches, Outcome, before_actions, group_by_statement, handle_batch};

use super::{helpers, writing};
use crate::changeset::{BulkPosition, PrivateContext};
use crate::data_layer::{self, DlError, Feature, TransactionReason, can};
use crate::opts::BulkTransaction;
use crate::resource::{Action, ActionStep, ActionType, MultitenancyMode, Resource};
use crate::temporal::AsOf;
use crate::tracer::{SpanType, telemetry};
use crate::{
    AshError, Atom, Changeset, Context, Domain, ErrorKind, Map, Opts, Result, Value, atom,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const DEFAULT_BATCH_SIZE: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Create,
    Update,
    Destroy,
}
impl Kind {
    pub fn of(action: &Action) -> Self {
        match action.type_ {
            ActionType::Create => Kind::Create,
            ActionType::Destroy => Kind::Destroy,
            _ => Kind::Update,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Create => "bulk_create",
            Kind::Update => "bulk_update",
            Kind::Destroy => "bulk_destroy",
        }
    }
    fn span_type(self) -> SpanType {
        match self {
            Kind::Create => SpanType::BulkCreate,
            Kind::Update => SpanType::BulkUpdate,
            Kind::Destroy => SpanType::BulkDestroy,
        }
    }
    /// Where a changeset is in a bulk action of this kind.
    pub fn position(self) -> fn(&PrivateContext) -> Option<BulkPosition> {
        match self {
            Kind::Create => |private| private.bulk_create,
            Kind::Update => |private| private.bulk_update,
            Kind::Destroy => |private| private.bulk_destroy,
        }
    }
    /// Gives a changeset its place in the bulk action.
    pub fn place(self, changeset: &mut Changeset, index: usize) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let reference = NEXT.fetch_add(1, Ordering::Relaxed);
        let position = Some(BulkPosition { index, reference });
        match self {
            Kind::Create => changeset.private.bulk_create = position,
            Kind::Update => changeset.private.bulk_update = position,
            Kind::Destroy => changeset.private.bulk_destroy = position,
        }
    }
}

/// A bulk action, with its options resolved.
pub(crate) struct Bulk {
    pub kind: Kind,
    pub resource: Resource,
    pub domain: Option<Domain>,
    pub action: Arc<Action>,
    pub opts: Opts,
    /// The changes and validations of the action, followed by those of the resource.
    pub steps: Vec<ActionStep>,
    pub action_select: Vec<Atom>,
    /// Has the context, select and load statement for the records that are returned.
    pub base: Changeset,
}

/// Why a bulk action does not continue.
#[derive(Clone, Debug)]
pub(crate) enum Halt {
    /// The transaction is rolled back.
    RollBack(AshError),
    /// `stop_on_error`
    Stop(AshError),
}
/// Nothing goes on once a hook has given up the transaction around what it is part of.
pub(crate) fn check_transaction() -> Result<(), Halt> {
    crate::process::any_rollback_error().map_or(Ok(()), |error| Err(Halt::RollBack(error)))
}
impl From<AshError> for Halt {
    fn from(error: AshError) -> Self {
        Halt::RollBack(error)
    }
}
impl From<Halt> for AshError {
    fn from(halt: Halt) -> Self {
        match halt {
            Halt::RollBack(error) | Halt::Stop(error) => error,
        }
    }
}

impl Bulk {
    /// All changes and validations that run for an action.
    pub fn steps_of(resource: Resource, action: &Action) -> Vec<ActionStep> {
        let mut steps = action.steps.clone();
        steps.extend(resource.changes(action.type_).cloned().map(ActionStep::Change));
        if !action.skip_global_validations {
            let validations = resource.validations(action.type_).cloned();
            steps.extend(validations.map(ActionStep::Validation));
        }
        steps
    }
    /// The attributes that the data layer returns: all of them when it can not leave any out.
    pub fn action_select_of(
        resource: Resource,
        action: &Action,
        select: Option<&[Atom]>,
    ) -> Vec<Atom> {
        if can(resource, Feature::ActionSelect) {
            Bulk::needed_attributes(resource, action, select)
        } else {
            resource.attribute_names()
        }
    }
    /// The attributes that an action and its caller need.
    pub fn needed_attributes(
        resource: Resource,
        action: &Action,
        select: Option<&[Atom]>,
    ) -> Vec<Atom> {
        let mut names = resource.action_select(action.name).unwrap_or_default().to_vec();
        let select = match select {
            Some(select) => select.to_vec(),
            None => resource.selected_by_default_attribute_names(),
        };
        for name in select {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    pub fn returns_records(&self) -> bool {
        Opts::is_true(self.opts.return_records)
    }
    pub fn returns_errors(&self) -> bool {
        returns_errors(&self.opts)
    }
    /// Whether notifications are sent or returned.
    pub fn notifies(&self) -> bool {
        notifies(&self.opts)
    }
    pub fn transaction(&self) -> BulkTransaction {
        self.opts.transaction.unwrap_or(BulkTransaction::Batch)
    }
    /// Whether a transaction is open around all batches. It handles their notifications together.
    pub fn runs_in_one_transaction(&self) -> bool {
        self.transaction() == BulkTransaction::All && can(self.resource, Feature::Transact)
    }
    fn rolls_back(&self) -> bool {
        self.transaction() != BulkTransaction::None && self.opts.rollback_on_error.unwrap_or(true)
    }
    fn stops_on_error(&self) -> bool {
        self.opts.stop_on_error.unwrap_or(crate::config::get().bulk_actions_default_to_errors)
    }
    /// A data layer that can write a part of a batch has already done so when there is an error, so
    /// the results of the batch are returned before stopping.
    fn stops_after_batch(&self) -> bool {
        self.kind == Kind::Create
            && self.stops_on_error()
            && can(self.resource, Feature::BulkCreateWithPartialSuccess)
    }
    pub fn position(&self, changeset: &Changeset) -> Option<BulkPosition> {
        self.kind.position()(&changeset.private)
    }

    /// Reacts to an error as the options say. The error is returned when the action continues.
    pub fn fail(&self, error: AshError) -> Result<AshError, Halt> {
        if self.rolls_back() && data_layer::in_transaction(self.resource) {
            return Err(Halt::RollBack(data_layer::rollback(self.resource, error)));
        }
        self.stop(error)
    }
    /// Stops at an error when the options say so, without a rollback.
    pub fn stop(&self, error: AshError) -> Result<AshError, Halt> {
        if self.stops_on_error() && !self.stops_after_batch() {
            return Err(Halt::Stop(crate::error::to_error_class(error)));
        }
        Ok(error)
    }
    /// Reacts to an error of the data layer, which always ends the transaction, unless the data
    /// layer says otherwise.
    pub fn fail_data_layer(&self, failed: DlError) -> Result<AshError, Halt> {
        if writing::ends_transaction(&failed, self.resource) {
            let error = crate::error::to_error_class(failed.error);
            return Err(Halt::RollBack(data_layer::rollback(self.resource, error)));
        }
        let error = failed.error;
        if self.kind == Kind::Create { self.stop(error) } else { self.fail(error) }
    }

    /// The context for changes and validations of a batch.
    pub fn context(&self, source_context: Map) -> Context {
        Context {
            actor: self.opts.actor.clone(),
            tenant: self.opts.tenant.clone(),
            as_of: self.opts.as_of.as_ref().and_then(AsOf::write_instant).map(AsOf::from),
            authorize: Some(self.opts.authorize == Some(true)),
            tracer: self.opts.tracer.clone(),
            domain: self.domain,
            source_context,
            bulk: true,
            message: None,
        }
    }
    pub fn transaction_reason(&self, data_layer_context: Map) -> TransactionReason {
        TransactionReason {
            type_: Atom::new(self.kind.name()),
            metadata: crate::map! {
                resource: self.resource,
                action: self.action.name,
                actor: self.opts.actor.clone(),
            },
            tenant: self.opts.tenant.clone(),
            data_layer_context,
        }
    }
    /// The resources that a transaction has to include.
    pub fn transaction_resources(&self) -> Vec<Resource> {
        let mut resources = vec![self.resource];
        for touched in &self.action.touches_resources {
            let touched = touched.get();
            if !resources.contains(&touched) {
                resources.push(touched);
            }
        }
        resources
    }
}

pub(crate) fn notifies(opts: &Opts) -> bool {
    Opts::is_true(opts.notify) || Opts::is_true(opts.return_notifications)
}
pub(crate) fn returns_errors(opts: &Opts) -> bool {
    opts.return_errors.unwrap_or(crate::config::get().bulk_actions_default_to_errors)
}

/// Runs a bulk action inside of its span and telemetry event. Without a kind it is a single update
/// that was upgraded.
pub(crate) fn instrument<T>(
    kind: Option<Kind>,
    resource: Resource,
    domain: Domain,
    action: &Action,
    opts: &Opts,
    f: impl FnOnce() -> T,
) -> T {
    let metadata = || super::writing::action_metadata(resource, domain, action, opts);
    crate::tracer::span(
        &opts.tracer,
        kind.map_or(SpanType::Action, Kind::span_type),
        || domain.span_name(resource, action.name),
        metadata,
        || {
            let name = domain.short_name();
            let event = ["ash", name.as_str(), kind.map_or("action", Kind::name)];
            let run = || crate::writes::while_running(resource, action.name, f);
            telemetry::span(&event, metadata, run)
        },
    )
}

/// Fails when a tenant is required and there is none.
pub(crate) fn validate_multitenancy(
    resource: Resource,
    action: &Action,
    opts: &Opts,
) -> Result<()> {
    let inherited = opts.context.as_ref().and_then(helpers::multitenancy_from_context);
    let optional = |mode: MultitenancyMode| mode != MultitenancyMode::Enforce;
    if resource.multitenancy_strategy().is_some()
        && !resource.multitenancy_global()
        && opts.tenant.is_none()
        && !optional(action.multitenancy)
        && !inherited.is_some_and(optional)
    {
        return Err(AshError::new(ErrorKind::TenantRequired).resource(resource));
    }
    Ok(())
}

/// Applies the options that name who runs a bulk action to a changeset.
pub(crate) fn set_shared_context(changeset: Changeset, opts: &Opts) -> Changeset {
    let mut changeset = helpers::add_context(changeset, opts);
    if let Some(context) = &opts.context {
        changeset = changeset.set_context(context.clone());
    }
    if opts.accessing_from.is_some() {
        changeset.private.accessing_from = opts.accessing_from;
    }
    changeset
}
/// Applies `transform_changeset`, which runs before anything else sees the changeset.
pub(crate) fn transform(changeset: Changeset, opts: &Opts) -> Changeset {
    match &opts.transform_changeset {
        Some(transform) => transform(changeset),
        None => changeset,
    }
}
/// Casts the input. With `assume_casted` it is taken as it is.
pub(crate) fn handle_input(
    mut changeset: Changeset,
    action: &Arc<Action>,
    input: Map,
    opts: &Opts,
) -> Changeset {
    if !Opts::is_true(opts.assume_casted) {
        return changeset.handle_params(action, Some(input), opts);
    }
    changeset.arguments.clear();
    changeset.attributes.clear();
    for (key, value) in input {
        let Some(name) = key.as_text().and_then(Atom::existing) else { continue };
        if action.argument(name).is_some() {
            changeset.arguments.insert(name, value);
        } else {
            changeset.attributes.insert(name, value);
        }
    }
    changeset.handle_params(action, None, opts)
}
/// The data layer's part of the context of a changeset.
pub(crate) fn data_layer_context(changeset: Option<&Changeset>) -> Map {
    changeset
        .and_then(|c| c.context.get_atom(atom!("data_layer")))
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default()
}
