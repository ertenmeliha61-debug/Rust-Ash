//! What creates, updates and destroys of a single record have in common.

use super::helpers;
use super::managed_relationships as managed;
use crate::can::Authorized;
use crate::changeset::{AroundActionOk, HookOpts};
use crate::data_layer::{self, DlError, DlResult, TransactionReason};
use crate::error::to_error_class;
use crate::notifier::Notification;
use crate::resource::manual::{ManualContext, ManualResult};
use crate::resource::{Action, ActionType, MultitenancyMode, MultitenancyStrategy, Resource};
use crate::tracer::{SpanType, telemetry, try_span};
use crate::{
    AshError, Atom, Changeset, Domain, ErrorKind, Map, Opts, Record, Result, Subject, Value, atom,
    map,
};
use std::sync::Arc;

/// A written record, and the notifications that were not sent.
pub(crate) type Written = (Record, Vec<Notification>);

/// Runs an action inside of its span and telemetry event. Errors become class errors that say which
/// action they come from.
pub(super) fn instrument<T>(
    changeset: &Changeset,
    action: &Action,
    opts: &Opts,
    event: &str,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let resource = changeset.resource;
    let domain = required_domain(changeset)?;
    let metadata = || action_metadata(resource, domain, action, opts);
    let crumb = |error: AshError| {
        to_error_class(error)
            .bread_crumb(format!("Error returned from: {resource:?}.{}", action.name))
    };
    try_span(
        &opts.tracer,
        SpanType::Action,
        || domain.span_name(resource, action.name),
        metadata,
        || {
            let name = domain.short_name();
            let run = || crate::writes::while_running(resource, action.name, f);
            telemetry::span(&["ash", name.as_str(), event], metadata, || run().map_err(crumb))
        },
    )
}
pub(super) fn action_metadata(
    resource: Resource,
    domain: Domain,
    action: &Action,
    opts: &Opts,
) -> Map {
    map! {
        domain: domain,
        resource: resource,
        resource_short_name: resource.short_name(),
        actor: opts.actor.clone(),
        tenant: opts.tenant.clone(),
        action: action.name,
        "authorize?": opts.authorize,
    }
}
pub(super) fn required_domain(changeset: &Changeset) -> Result<Domain> {
    changeset.domain.ok_or_else(|| AshError::framework("Could not determine domain for action."))
}

/// Actions that bypass multitenancy do so for everything that they run.
pub(super) fn bypass_multitenancy(changeset: Changeset, action: &Action) -> Changeset {
    match action.multitenancy {
        MultitenancyMode::Bypass | MultitenancyMode::BypassAll => {
            share_multitenancy(changeset, MultitenancyMode::BypassAll)
        }
        _ => changeset,
    }
}
/// Makes the changeset and nested actions treat multitenancy as given.
pub(super) fn share_multitenancy(changeset: Changeset, mode: MultitenancyMode) -> Changeset {
    let private = map! { multitenancy: Atom::new(mode.as_str()) };
    changeset.set_context(map! { shared: map! { private: private } })
}
pub(super) fn bypasses_multitenancy(changeset: &Changeset) -> bool {
    matches!(
        helpers::shared_multitenancy(changeset),
        Some(MultitenancyMode::Bypass | MultitenancyMode::BypassAll)
    )
}
/// The multitenancy attribute and its value for the tenant of the changeset.
pub(super) fn tenant_attribute(changeset: &Changeset) -> Option<(Atom, Value)> {
    let resource = changeset.resource;
    if resource.multitenancy_strategy() != Some(MultitenancyStrategy::Attribute) {
        return None;
    }
    let tenant = changeset.tenant.as_ref().and(changeset.to_tenant.as_ref())?;
    Some((resource.multitenancy_attribute()?, resource.parse_tenant_attribute(tenant)))
}
/// Sets the tenant of a new record.
pub(super) fn set_tenant_attribute(changeset: Changeset) -> Changeset {
    match tenant_attribute(&changeset) {
        Some((attribute, value)) => changeset.force_change_attribute(attribute, value),
        None => changeset,
    }
}
/// Requires an existing record to belong to the tenant.
pub(super) fn filter_tenant_attribute(changeset: Changeset) -> Changeset {
    match tenant_attribute(&changeset) {
        Some((attribute, value)) => changeset.filter(crate::Expr::field(attribute).eq(value)),
        None => changeset,
    }
}
pub(super) fn require_tenant(changeset: Changeset) -> Changeset {
    match helpers::validate_changeset_multitenancy(&changeset) {
        Ok(()) => changeset,
        Err(error) => changeset.add_error(error),
    }
}
/// Uses the tenant that the original record was read with, if there is one.
pub(super) fn use_tenant_of_data(changeset: Changeset) -> Changeset {
    let tenant = changeset.data_record().and_then(|r| r.get_metadata(atom!("tenant"))).cloned();
    match tenant {
        Some(tenant) if !tenant.is_nil() => changeset.set_tenant(tenant),
        _ => changeset,
    }
}

/// Runs the authorizers. The changeset returned has the filters and hooks they need, or an error.
/// `how` are the options of the check.
pub(super) fn authorize(changeset: Changeset, opts: &Opts, how: Opts) -> Changeset {
    if opts.authorize != Some(true) || changeset.resource.authorizers().is_empty() {
        return changeset;
    }
    match crate::can::authorize_write(changeset.clone(), opts.actor.as_ref(), how) {
        Ok(Authorized::Yes(changeset)) => changeset,
        Ok(Authorized::Forbidden(error)) | Err(error) => changeset.add_error(error),
    }
}

/// Fails with the errors of an invalid changeset, after giving its after transaction hooks a chance
/// to replace them. The errors went through the error handlers when they were added.
pub(super) fn fail_invalid(changeset: &Changeset) -> Result<Record> {
    let error = changeset
        .to_error()
        .unwrap_or_else(|| crate::error::to_error_class(Vec::<AshError>::new()));
    changeset.run_after_transactions(Err(error))
}
/// The class error for an error that happened while the action ran.
pub(super) fn action_error(changeset: &Changeset, error: AshError) -> AshError {
    let handled = was_handled(changeset, &error);
    let mut errors = flatten(error);
    if !handled {
        errors = helpers::process_errors(changeset, errors);
    }
    let mut subject = changeset.clone();
    subject.errors.clear();
    crate::error::to_error_class_for(errors, subject.into())
}
/// Whether an error consists of errors that were added to the changeset, and went through its error
/// handler then.
fn was_handled(changeset: &Changeset, error: &AshError) -> bool {
    let Some(Subject::Changeset(subject)) = error.data().subject.as_deref() else { return false };
    match (&changeset.handle_errors, &subject.handle_errors) {
        (Some(handler), Some(other)) => Arc::ptr_eq(handler, other),
        _ => false,
    }
}
/// The errors in a class error. An empty one says something as well, for example that an authorizer
/// forbids the action.
fn flatten(error: AshError) -> Vec<AshError> {
    let leaves: Vec<AshError> = error.leaves().into_iter().cloned().collect();
    if error.is_class() && !leaves.is_empty() { leaves } else { vec![error] }
}
/// The error of a changeset that became invalid, as part of a bulk action. The latest error is first.
pub(super) fn invalid(changeset: &Changeset) -> AshError {
    to_error_class(changeset.errors.iter().rev().cloned().collect::<Vec<_>>())
}
/// [`invalid`] for the changeset of a single action, which [`action_error`] recognizes.
pub(crate) fn own_errors(changeset: &Changeset) -> AshError {
    changeset.to_error().unwrap_or_else(|| to_error_class(changeset.errors.clone()))
}

pub(super) fn atomics_not_supported(resource: Resource, type_: ActionType) -> AshError {
    AshError::new(ErrorKind::AtomicsNotSupported)
        .resource(resource)
        .with("action_type", type_.as_atom())
}
pub(super) fn stale_record(changeset: &Changeset) -> AshError {
    data_layer::memory::stale_record(changeset.resource, changeset.filter.as_ref())
}

/// The options for running the hooks of a changeset around its data layer operation.
pub(super) fn hook_opts(changeset: &Changeset, action: &Action, opts: &Opts) -> HookOpts {
    let mut metadata = map! {
        resource: changeset.resource,
        action: action.name,
        actor: opts.actor.clone(),
    };
    if action.type_ != ActionType::Create {
        metadata.put(atom!("record"), changeset.data_record().map(Value::from));
    }
    let data_layer_context = changeset.context.get_atom(atom!("data_layer"));
    HookOpts {
        transaction: action.transaction != Some(false),
        rollback_on_error: opts.rollback_on_error.unwrap_or(true),
        return_notifications: Opts::is_true(opts.return_notifications),
        tracer: opts.tracer.clone(),
        reason: TransactionReason {
            type_: action.type_.as_atom(),
            metadata,
            tenant: changeset.tenant.clone(),
            data_layer_context: data_layer_context
                .and_then(Value::as_map)
                .cloned()
                .unwrap_or_default(),
        },
    }
}

pub(super) fn manual_context(changeset: &Changeset, opts: &Opts) -> ManualContext {
    let mut base = changeset.build_context();
    base.actor = opts.actor.clone();
    base.authorize = opts.authorize;
    base.tracer = opts.tracer.clone();
    ManualContext {
        base,
        select: changeset.select.clone().or(opts.select.clone()).unwrap_or_default(),
        return_notifications: Opts::is_true(opts.return_notifications),
        return_destroyed: Opts::is_true(opts.return_destroyed),
        ..Default::default()
    }
}

/// Manual actions must return a record of their resource.
pub(super) fn check_manual_result(
    result: ManualResult,
    changeset: &Changeset,
    action: &Action,
) -> Result<ManualResult> {
    if result.record.resource == changeset.resource {
        return Ok(result);
    }
    Err(AshError::new(ErrorKind::InvalidReturnType).message(format!(
        "Manual action {:?} on {:?} returned an invalid result.\n\n\
         Expected a record of the resource, got: {:?}",
        action.name, changeset.resource, result.record
    )))
}

/// Remembers the tenant and time of the write in the metadata of the record.
pub(super) fn stamp(record: &mut Record, changeset: &Changeset) {
    if let Some(tenant) = &changeset.tenant {
        record.metadata.put(atom!("tenant"), tenant.clone());
    }
    helpers::put_write_as_of(&mut record.metadata, changeset.resource, changeset.as_of.as_ref());
}

/// Manages the relationships of a record that was written. `related_at_creation` says that a record
/// that was just created may already have related records.
pub(super) fn manage_relationships(
    mut result: ManualResult,
    changeset: &Changeset,
    opts: &Opts,
    related_at_creation: bool,
) -> Result<ManualResult> {
    if changeset.relationships.is_empty() {
        return Ok(result);
    }
    let loaded = managed::load(result.record, changeset, opts, related_at_creation)?;
    let (record, mut notifications) = managed::manage_relationships(loaded, changeset, opts)?;
    notifications.append(&mut result.notifications);
    Ok(ManualResult { record, notifications })
}

/// Loads, notifies and hides fields, after the transaction.
pub(super) fn finish(done: AroundActionOk, opts: &Opts) -> Result<Written> {
    let AroundActionOk { record, changeset, notifications } = done;
    let mut load_opts = Opts::new().reuse_values(true);
    load_opts.actor = opts.actor.clone();
    load_opts.authorize = opts.authorize;
    load_opts.tracer = opts.tracer.clone();
    let records = helpers::load(vec![record], &changeset, changeset.domain, &load_opts)?;
    let mut records = notify_all(records, notifications, &changeset, opts)?;
    helpers::select(&mut records.0, changeset.resource, changeset.select.as_deref());
    let record = single(helpers::restrict_field_access(records.0, &changeset))?;
    Ok((record, report_missed(&changeset, records.1, opts)?))
}
fn notify_all(
    records: Vec<Record>,
    mut notifications: Vec<Notification>,
    changeset: &Changeset,
    opts: &Opts,
) -> Result<(Vec<Record>, Vec<Notification>)> {
    for record in &records {
        notifications = helpers::notify(record, notifications, changeset, opts)?;
    }
    Ok((records, notifications))
}
pub(super) fn single(mut records: Vec<Record>) -> Result<Record> {
    records.pop().ok_or_else(|| AshError::framework("the written record got lost"))
}
/// Returns notifications when they were asked for, and complains about unsent ones otherwise.
pub(super) fn report_missed(
    changeset: &Changeset,
    notifications: Vec<Notification>,
    opts: &Opts,
) -> Result<Vec<Notification>> {
    if Opts::is_true(opts.return_notifications) {
        return Ok(notifications);
    }
    if let Some(action) = &changeset.action {
        helpers::warn_missed(changeset.resource, action, &notifications)?;
    }
    Ok(vec![])
}

/// The action to run for a changeset: the option, the one the changeset was built with, or the
/// primary action.
pub(crate) fn action_to_run(
    resource: Resource,
    given: Option<Atom>,
    preset: Option<&Arc<Action>>,
    type_: ActionType,
) -> Result<Arc<Action>> {
    let action = match (given, preset) {
        (Some(name), _) => resource.action(name).cloned().ok_or_else(|| {
            AshError::new(ErrorKind::NoSuchAction)
                .resource(resource)
                .with("action", name)
                .with("type", type_.as_atom())
        })?,
        (None, Some(action)) => action.clone(),
        (None, None) => resource.require_primary_action(type_)?.clone(),
    };
    if action.type_ != type_ {
        return Err(AshError::new(ErrorKind::InvalidActionType)
            .resource(resource)
            .with("action", action.name)
            .with("type", type_.as_atom()));
    }
    Ok(action)
}

/// The result of a write by the data layer. A failed one ends the transaction, whatever
/// `rollback_on_error?` says.
pub(super) fn written<T>(resource: Resource, result: DlResult<T>) -> Result<T> {
    result.map_err(|failed| {
        if ends_transaction(&failed, resource) {
            return data_layer::rollback(resource, failed.error);
        }
        failed.error
    })
}
/// Whether an error of the data layer ends the transaction. It does not when the data layer says
/// that nothing happened, or when there was no record to write.
pub(super) fn ends_transaction(failed: &DlError, resource: Resource) -> bool {
    !failed.no_rollback
        && failed.error.kind() != ErrorKind::StaleRecord
        && data_layer::in_transaction(resource)
}
