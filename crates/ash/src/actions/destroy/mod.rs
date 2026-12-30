//! Running destroy actions.

use super::helpers::{self, ActionSubject};
use super::update;
use super::writing::*;
use crate::can::action_opts;
use crate::changeset::{ActionBody, AroundActionOk};
use crate::data_layer;
use crate::notifier::Notification;
use crate::resource::manual::ManualResult;
use crate::resource::{Action, ActionType, Manual, MultitenancyMode};
use crate::value::RecordState;
use crate::{Changeset, Opts, Record, Result, Value, map};
use std::sync::Arc;

/// Runs a destroy action. The destroyed record is always part of the result.
pub(crate) fn run(changeset: Changeset, action: &Arc<Action>, opts: Opts) -> Result<Written> {
    let domain = changeset.domain;
    let (mut changeset, opts) = helpers::set_context_and_get_opts(domain, changeset, opts)?;
    if action.soft {
        changeset.action_type = ActionType::Destroy;
        if changeset.validated_for_action != Some(action.name) {
            changeset = Changeset::for_destroy(changeset, action.name, map! {}, opts.clone());
        }
        return update::run(changeset, action, opts);
    }
    // Pinned when the action runs, so that an `as_of` set after building the changeset is used.
    let changeset = changeset.pin_temporal_write_now();
    let changeset = helpers::refuse_load_over_range(helpers::apply_opts_load(changeset, &opts));
    let subject = changeset.clone();
    instrument(&subject, action, &opts, "destroy", || prepare_and_commit(changeset, action, &opts))
}

pub(super) fn prepare_and_commit(
    changeset: Changeset,
    action: &Arc<Action>,
    opts: &Opts,
) -> Result<Written> {
    let changeset = check(changeset, action, opts);
    if !changeset.valid {
        return fail_invalid(&changeset).map(|record| (record, vec![]));
    }
    let subject = changeset.clone();
    commit(changeset, action, opts).map_err(|error| action_error(&subject, error))
}

fn check(mut changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Changeset {
    if let Some(tenant) = &opts.tenant {
        changeset = changeset.set_tenant(tenant.clone());
    }
    let changeset = match action.multitenancy {
        MultitenancyMode::Enforce => require_tenant(filter_tenant_attribute(changeset)),
        MultitenancyMode::AllowGlobal => filter_tenant_attribute(changeset),
        _ => share_multitenancy(changeset, MultitenancyMode::BypassAll),
    };
    if !changeset.valid {
        return changeset;
    }
    let changeset = if changeset.validated_for_action == Some(action.name) {
        changeset
    } else {
        Changeset::for_destroy(changeset, action.name, map! {}, opts.clone())
    };
    let timeout = opts.timeout.or(changeset.timeout);
    let changeset = changeset.timeout(timeout);
    if !changeset.valid {
        return changeset;
    }
    let changeset = authorize(changeset, opts, action_opts(false));
    if !changeset.valid {
        return changeset;
    }
    changeset.add_atomic_validations()
}

fn commit(mut changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Result<Written> {
    changeset.private.actor = opts.actor.clone();
    changeset.private.authorize = opts.authorize;
    let hooks = hook_opts(&changeset, action, opts);
    let body: ActionBody = {
        let (action, opts) = (action.clone(), opts.clone());
        Arc::new(move |changeset| write(changeset, &action, &opts))
    };
    let mut done = changeset.with_hooks(&hooks, body)?;
    let select = done.changeset.select.clone();
    let record = std::slice::from_mut(&mut done.record);
    helpers::select(record, done.changeset.resource, select.as_deref());
    let metadata = &mut done.record.metadata;
    helpers::put_write_as_of(metadata, done.changeset.resource, done.changeset.as_of.as_ref());
    let notifications = report_missed(&done.changeset, done.notifications, opts)?;
    Ok((done.record, notifications))
}

/// Destroys the record. Runs in between of the hooks.
fn write(changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Result<AroundActionOk> {
    if !changeset.valid {
        return Err(own_errors(&changeset));
    }
    let resource = changeset.resource;
    let seen = changeset.clone();
    let changeset = changeset.set_action_select();
    // What was asked for has to be loaded while the record still exists.
    let changeset = load_data(changeset, opts)?;
    let mut changeset = use_tenant_of_data(changeset);
    if !bypasses_multitenancy(&changeset) {
        changeset = filter_tenant_attribute(require_tenant(changeset));
    }
    if !changeset.valid {
        return Err(own_errors(&changeset));
    }

    let result = match (changeset.take_action_result(), &action.manual) {
        (Some(result), _) => ManualResult::from(result?),
        (None, Some(Manual::Destroy(manual))) => {
            crate::can::recheck::before_manual(&changeset)?;
            let context = manual_context(&changeset, opts);
            check_manual_result(manual.destroy(&changeset, &context)?, &changeset, action)?
        }
        (None, _) => {
            let destroy = |changeset: &Changeset| data_layer::destroy(resource, changeset);
            written(resource, crate::can::recheck::write(&changeset, destroy))?;
            deleted(&changeset)?.into()
        }
    };
    let ManualResult { record, notifications } =
        manage_relationships(result, &changeset, opts, false)?;
    let returned = Opts::is_true(opts.return_destroyed);
    let notifications: Vec<Notification> =
        helpers::notify(&record, notifications, &changeset, opts)?;
    let mut records = vec![record];
    if returned {
        helpers::select(&mut records, resource, changeset.select.as_deref());
        if action.manual.is_some() {
            hide_like_before(&mut records[0], &changeset);
        }
        records = helpers::restrict_field_access(records, &changeset);
    } else {
        helpers::select(&mut records, resource, Some(&changeset.action_select));
    }
    Ok(AroundActionOk { record: single(records)?, changeset: seen, notifications })
}

fn load_data(mut changeset: Changeset, opts: &Opts) -> Result<Changeset> {
    let Some(data) = changeset.data_record().cloned() else { return Ok(changeset) };
    let mut load_opts = Opts::new().reuse_values(true);
    load_opts.actor = opts.actor.clone();
    load_opts.authorize = opts.authorize;
    load_opts.tracer = opts.tracer.clone();
    let loaded = helpers::load(vec![data], &changeset, changeset.domain, &load_opts)?;
    changeset.data = crate::changeset::ChangesetData::Record(Box::new(single(loaded)?));
    Ok(changeset)
}
/// Hides the fields of a record that a manual action returns that already were hidden on the one that
/// was loaded. Now that the record is destroyed, policies can not find it any more.
fn hide_like_before(record: &mut Record, changeset: &Changeset) {
    let Some(before) = changeset.data_record() else { return };
    for (key, _) in changeset.loaded_calculations() {
        let Some(fields) = helpers::visibility_fields(&key) else { continue };
        let is_hidden = fields.iter().any(|field| before.value(*field).is_forbidden_field());
        record.calculations.0.insert(key, Value::Bool(!is_hidden));
    }
}
/// The record as it was when it was destroyed, with the changes of the action.
pub(super) fn deleted(changeset: &Changeset) -> Result<Record> {
    let mut record = changeset.force_apply_attributes();
    record.state = RecordState::Deleted;
    Ok(record)
}
