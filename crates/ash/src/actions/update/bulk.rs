//! Bulk updates and destroys that go through the records one by one (the `stream` strategy).

use crate::actions::bulk::{
    self, Batches, Bulk, Collected, DEFAULT_BATCH_SIZE, Delivery, Halt, Kind, Outcome, manual,
};
use crate::actions::read::stream::RecordStream;
use crate::actions::{destroy, helpers, writing};
use crate::can::recheck;
use crate::changeset::ChangesetData;
use crate::data_layer::memory::put_bulk_metadata;
use crate::data_layer::{self, Feature, can};
use crate::resource::{Action, ActionType, Manual, MultitenancyMode, Resource};
use crate::{BulkResult, Changeset, Domain, ErrorKind, Map, Opts, Record, Result, atom};
use std::collections::HashMap;
use std::sync::Arc;

/// A bulk update or destroy with options that are resolved. `base` has the select and load
/// statements for the results.
pub(super) fn prepare(
    domain: Option<Domain>,
    resource: Resource,
    action: &Arc<Action>,
    opts: &Opts,
) -> Bulk {
    let mut base = Changeset::new(resource);
    base.domain = domain;
    base = bulk::set_shared_context(base, opts).prepare_for_action(action, opts);
    if let Some(select) = &opts.select {
        base = base.select_names(select.iter().copied());
    }
    let base = helpers::apply_opts_load(base, opts);
    Bulk {
        kind: Kind::of(action),
        resource,
        domain,
        action: action.clone(),
        steps: Bulk::steps_of(resource, action),
        action_select: Bulk::action_select_of(resource, action, opts.select.as_deref()),
        opts: opts.clone(),
        base,
    }
}

/// Reads the records in batches, and updates or destroys them.
pub(super) fn stream<T: Delivery>(bulk: Bulk, records: RecordStream, input: Map) -> Result<T> {
    let opts = &bulk.opts;
    helpers::refuse_stream_over_range(bulk.resource, &bulk.action, opts.as_of.as_ref())?;
    let batch_size = match &bulk.action.manual {
        Some(Manual::Update(manual)) => manual::handles_batches(opts, manual.has_bulk_update()),
        Some(Manual::Destroy(manual)) => manual::handles_batches(opts, manual.has_bulk_destroy()),
        _ if bulk.action.is_update_like() => opts.batch_size.unwrap_or(DEFAULT_BATCH_SIZE),
        // Data layers destroy one record at a time, and hooks run right before and after.
        _ => 1,
    };
    let handle = move |bulk: &Bulk, batch: Vec<(usize, Record)>, out: &mut Collected| {
        let changesets =
            batch.into_iter().map(|(index, record)| set_up(bulk, index, record, &input));
        bulk::handle_batch(bulk, changesets.collect(), out)
    };
    T::of(Batches::new(Arc::new(bulk), records, batch_size, handle))
}

fn set_up(bulk: &Bulk, index: usize, record: Record, input: &Map) -> Changeset {
    let (action, opts) = (&bulk.action, &bulk.opts);
    let mut changeset = Changeset::new(record);
    changeset.domain = bulk.domain;
    if action.type_ == ActionType::Destroy {
        changeset.action_type = ActionType::Destroy;
    }
    changeset = changeset.prepare_for_action(action, opts);
    changeset = changeset.set_private_arguments_for_action(opts.private_arguments.as_ref());
    bulk.kind.place(&mut changeset, index);
    changeset = bulk::set_shared_context(changeset, opts);
    if action.is_update_like() {
        for (attribute, value) in opts.atomic_update.iter().flatten() {
            changeset = changeset.atomic_update(*attribute, value.clone());
        }
        changeset = changeset.hydrate_atomic_refs(true);
        changeset = bulk::handle_input(changeset, action, input.clone(), opts);
        changeset = changeset.apply_atomic_constraints();
    } else {
        changeset = changeset.pin_temporal_write_now();
        changeset = bulk::handle_input(changeset, action, input.clone(), opts);
    }
    if can(bulk.resource, Feature::ChangesetFilter) {
        // Records may not match the filter any more by the time they are written.
        if let Some(filter) = &opts.filter {
            changeset = changeset.filter(filter.clone());
        }
        // A record of another tenant is not found, like with the other strategies.
        if matches!(action.multitenancy, MultitenancyMode::Enforce | MultitenancyMode::AllowGlobal)
            && !writing::bypasses_multitenancy(&changeset)
        {
            changeset = writing::filter_tenant_attribute(changeset);
        }
    }
    bulk::transform(changeset, opts)
}

/// Writes a batch.
pub(crate) fn write(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    returns_records: bool,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let updates = bulk.action.is_update_like();
    let prepare = |changeset: Changeset| {
        if updates {
            let changeset = changeset.hydrate_atomic_refs(true).add_atomic_validations();
            changeset.apply_atomic_constraints()
        } else {
            changeset.add_atomic_validations()
        }
    };
    let action_select =
        Bulk::needed_attributes(bulk.resource, &bulk.action, bulk.opts.select.as_deref());
    let finish = |changeset: Changeset| {
        if !updates {
            return changeset;
        }
        let mut changeset =
            changeset.handle_allow_nil_atomics().require_values(ActionType::Update, true, None);
        changeset.action_select = action_select.clone();
        let changed = is_changed(&changeset);
        changeset.put_context(atom!("changed?"), changed)
    };
    let (ready, failed) = bulk::before_actions(bulk, batch, out, prepare, finish)?;
    let (ready, mut given) =
        if updates { (ready, HashMap::new()) } else { load_before_destroy(bulk, ready)? };
    let mut outcomes = vec![];
    if bulk.action.manual.is_some() {
        let (ready, refused) = recheck_before_manual(bulk, ready)?;
        outcomes.extend(refused);
        for group in bulk::group_by_statement(ready) {
            outcomes.extend(write_manually(bulk, group, returns_records, out)?);
        }
    } else {
        for changeset in ready {
            let written = if updates { update(bulk, changeset) } else { destroy(bulk, changeset) };
            outcomes.extend(written?);
        }
    }
    for outcome in &mut outcomes {
        let position = bulk.position(&outcome.changeset);
        if let Some(data) = position.and_then(|position| given.remove(&position.index)) {
            outcome.changeset.data = data;
        }
    }
    outcomes.extend(failed);
    Ok(outcomes)
}
fn is_changed(changeset: &Changeset) -> bool {
    changeset.changing_attributes()
        || changeset.context.get_atom(atom!("changed?")).is_some_and(|c| c.is_truthy())
}

/// Leaves out the records that the actor may not change any more.
fn recheck_before_manual(
    bulk: &Bulk,
    batch: Vec<Changeset>,
) -> Result<(Vec<Changeset>, Vec<Outcome>), Halt> {
    let mut allowed = Vec::with_capacity(batch.len());
    let mut refused = vec![];
    for changeset in batch {
        match recheck::before_manual(&changeset) {
            Ok(()) => allowed.push(changeset),
            Err(error) => {
                let changeset = changeset.add_error(error);
                let error = bulk.fail(writing::invalid(&changeset))?;
                refused.push(Outcome::new(Err(error), changeset));
            }
        }
    }
    Ok((allowed, refused))
}
fn write_manually(
    bulk: &Bulk,
    group: Vec<Changeset>,
    returns_records: bool,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    match &bulk.action.manual {
        Some(Manual::Update(manual)) => {
            let write = manual::ManualWrite {
                single: &|changeset, context| manual.update(changeset, context),
                many: if manual.has_bulk_update() {
                    Some(&|batch, context| manual.bulk_update(batch, context))
                } else {
                    None
                },
            };
            manual::write(bulk, group, returns_records, write, |_| {}, out)
        }
        Some(Manual::Destroy(manual)) => {
            let write = manual::ManualWrite {
                single: &|changeset, context| manual.destroy(changeset, context),
                many: if manual.has_bulk_destroy() {
                    Some(&|batch, context| manual.bulk_destroy(batch, context))
                } else {
                    None
                },
            };
            manual::write(bulk, group, returns_records, write, |_| {}, out)
        }
        _ => Ok(vec![]),
    }
}

/// `None` when the record does not match any more.
fn update(bulk: &Bulk, changeset: Changeset) -> Result<Option<Outcome>, Halt> {
    let result = if is_changed(&changeset) {
        // Hooks and notifiers do not see the defaults.
        let complete = changeset.clone().set_defaults(ActionType::Update, true);
        let update = |changeset: &Changeset| data_layer::update(bulk.resource, changeset);
        recheck::write(&complete.set_action_select(), update)
    } else {
        let data = changeset.data_record().cloned();
        let data = data.unwrap_or_else(|| Record::new(bulk.resource));
        recheck::nothing_to_write(&changeset).map(|()| data)
    };
    written(bulk, changeset, result)
}
fn destroy(bulk: &Bulk, changeset: Changeset) -> Result<Option<Outcome>, Halt> {
    let destroy = |changeset: &Changeset| data_layer::destroy(bulk.resource, changeset);
    let result = recheck::write(&changeset, destroy)
        .and_then(|()| destroy::deleted(&changeset).map_err(Into::into));
    written(bulk, changeset, result)
}
fn written(
    bulk: &Bulk,
    changeset: Changeset,
    result: data_layer::DlResult<Record>,
) -> Result<Option<Outcome>, Halt> {
    match result {
        Ok(mut record) => {
            put_bulk_metadata(&mut record, &changeset);
            Ok(Some(Outcome::new(Ok(record), changeset)))
        }
        Err(error) if error.error.kind() == ErrorKind::StaleRecord => Ok(None),
        Err(error) => {
            let error = bulk.fail_data_layer(error)?;
            Ok(Some(Outcome::new(Err(error), changeset)))
        }
    }
}

/// Loads what was asked for while the records still exist. Hooks and notifiers do not see it, so what
/// the changesets had before is also returned, by position.
fn load_before_destroy(
    bulk: &Bulk,
    mut batch: Vec<Changeset>,
) -> Result<(Vec<Changeset>, HashMap<usize, ChangesetData>), Halt> {
    let mut given = HashMap::new();
    let records: Vec<Record> = batch.iter().filter_map(|c| c.data_record().cloned()).collect();
    if records.len() != batch.len() {
        return Ok((batch, given));
    }
    let mut opts = Opts::new().reuse_values(true);
    opts.actor = bulk.opts.actor.clone();
    opts.tenant = bulk.opts.tenant.clone();
    opts.authorize = bulk.opts.authorize;
    opts.tracer = bulk.opts.tracer.clone();
    let mut loading = bulk.base.clone();
    loading.action = Some(bulk.action.clone());
    let loaded = helpers::load(records, &loading, bulk.domain, &opts).map_err(Halt::from)?;
    for (changeset, record) in batch.iter_mut().zip(loaded) {
        let loaded = ChangesetData::Record(Box::new(record));
        let before = std::mem::replace(&mut changeset.data, loaded);
        given.extend(bulk.position(changeset).map(|position| (position.index, before)));
    }
    Ok((batch, given))
}

/// The changeset is invalid, so nothing can be written, but its hooks may turn that into a success.
pub(super) fn invalid(changeset: &Changeset) -> BulkResult {
    match changeset.run_after_transactions(Err(writing::invalid(changeset))) {
        Ok(record) => BulkResult { records: Some(vec![record]), ..BulkResult::success() },
        Err(error) => bulk::failure(error),
    }
}
