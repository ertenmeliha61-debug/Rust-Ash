//! Running update actions, and soft destroys.

mod atomic;
pub(crate) mod bulk;
pub(crate) mod many;
pub(crate) mod strategy;
mod upgrade;

use super::helpers;
use super::managed_relationships as managed;
use super::writing::*;
use crate::can::action_opts;
use crate::changeset::{ActionBody, AroundActionOk, BeforeAction};
use crate::data_layer::{self, Feature, can};
use crate::error::to_error_class;
use crate::resource::manual::ManualResult;
use crate::resource::{Action, ActionType, Manual, MultitenancyMode};
use crate::{Atom, Changeset, ErrorKind, Filter, Opts, Query, Record, Result, Value, atom, map};
use std::sync::Arc;

/// Runs an update action, or a soft destroy. It is upgraded to an atomic update when possible.
pub(crate) fn run(changeset: Changeset, action: &Arc<Action>, opts: Opts) -> Result<Written> {
    let resource = changeset.resource;
    if !changeset.valid {
        let changeset = build(changeset, action, &opts);
        let result = fail_invalid(&changeset).map_err(to_error_class);
        return result.map(|record| (record, vec![]));
    }
    if !changeset.atomics.is_empty() && !can(resource, Feature::AtomicUpdate) {
        return Err(atomics_not_supported(resource, ActionType::Update));
    }
    let changeset = bypass_multitenancy(changeset, action);
    match upgrade::to_atomic(&changeset, action, &opts)? {
        upgrade::Upgrade::Atomic(upgraded) => return upgraded.run(changeset, action, opts),
        upgrade::Upgrade::NotAtomic(reason) => {
            if action.require_atomic
                && can(resource, Feature::UpdateQuery)
                && can(resource, Feature::ExprError)
            {
                return Err(crate::AshError::new(ErrorKind::MustBeAtomic)
                    .resource(resource)
                    .with("action", action.name)
                    .with("reason", reason));
            }
        }
    }
    let domain = changeset.domain;
    let (changeset, opts) = helpers::set_context_and_get_opts(domain, changeset, opts)?;
    let changeset = helpers::refuse_load_over_range(helpers::apply_opts_load(changeset, &opts));
    let subject = changeset.clone();
    instrument(&subject, action, &opts, "update", || prepare_and_commit(changeset, action, &opts))
}

/// Updates a single record without trying to do it atomically.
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

fn check(changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Changeset {
    let changeset = match action.multitenancy {
        MultitenancyMode::Enforce => require_tenant(filter_tenant_attribute(changeset)),
        MultitenancyMode::AllowGlobal => filter_tenant_attribute(changeset),
        _ => share_multitenancy(changeset, MultitenancyMode::BypassAll),
    };
    if !changeset.valid {
        return changeset;
    }
    let changeset = build(changeset, action, opts);
    if !changeset.valid {
        return changeset;
    }
    let changeset = authorize(changeset, opts, action_opts(false));
    if !changeset.valid {
        return changeset;
    }
    changeset.add_atomic_validations()
}
/// Runs the changes of the action, unless that already happened.
fn build(changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Changeset {
    let changeset = if changeset.validated_for_action == Some(action.name) {
        changeset
    } else {
        Changeset::for_action(changeset, action.name, map! {}, opts.clone())
    };
    let timeout = opts.timeout.or(changeset.timeout);
    changeset.timeout(timeout)
}

fn commit(mut changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Result<Written> {
    if !changeset.relationships.is_empty() {
        let opts = opts.clone();
        changeset = changeset.before_action(move |changeset| {
            let before = changeset.clone();
            match managed::setup_belongs_to(changeset, &opts) {
                Ok((subject, notifications)) => BeforeAction { subject, notifications },
                Err(error) => before.add_error(error).into(),
            }
        });
    }
    let hooks = hook_opts(&changeset, action, opts);
    let body: ActionBody = {
        let (action, opts) = (action.clone(), opts.clone());
        Arc::new(move |changeset| write(changeset, &action, &opts))
    };
    let done = changeset.with_hooks(&hooks, body)?;
    finish(done, opts)
}

/// Updates the record. Runs in between of the hooks.
fn write(changeset: Changeset, action: &Arc<Action>, opts: &Opts) -> Result<AroundActionOk> {
    let resource = changeset.resource;
    // Hooks and notifiers do not see what is only added for the data layer, such as defaults.
    let seen = changeset.clone();
    if !changeset.atomics.is_empty() && !can(resource, Feature::AtomicUpdate) {
        return Err(atomics_not_supported(resource, ActionType::Update));
    }
    let changeset =
        changeset.hydrate_atomic_refs(true).apply_atomic_constraints().set_action_select();
    let (mut changeset, belongs_to_notifications) = managed::setup_belongs_to(changeset, opts)?;

    // Managing relationships may have set foreign keys.
    let changed = changeset.changing_attributes()
        || changeset.context.get_atom(atom!("changed?")).is_some_and(Value::is_truthy);
    changeset = changeset
        .put_context(atom!("changed?"), changed)
        .require_values(ActionType::Update, true, None)
        .require_values(ActionType::Update, false, Some(&action.require_attributes));
    if !bypasses_multitenancy(&changeset) {
        changeset = filter_tenant_attribute(require_tenant(changeset));
    }
    if !changeset.valid {
        return Err(own_errors(&changeset));
    }

    let mut result = match changeset.take_action_result() {
        Some(result) => ManualResult::from(result?),
        None => update(&mut changeset, action, opts, changed)?,
    };
    stamp(&mut result.record, &changeset);
    let mut result = manage_relationships(result, &changeset, opts, false)?;
    let record = std::slice::from_mut(&mut result.record);
    helpers::select(record, resource, Some(&changeset.action_select));
    result.notifications.extend(belongs_to_notifications);
    let ManualResult { record, notifications } = result;
    Ok(AroundActionOk { record, changeset: seen, notifications })
}

fn update(
    changeset: &mut Changeset,
    action: &Arc<Action>,
    opts: &Opts,
    changed: bool,
) -> Result<ManualResult> {
    let resource = changeset.resource;
    if let Some(manual @ (Manual::Update(_) | Manual::Destroy(_))) = &action.manual {
        crate::can::recheck::before_manual(changeset)?;
        let context = manual_context(changeset, opts);
        let with_defaults = changeset.clone().set_defaults(ActionType::Update, true);
        let result = match manual {
            // A soft destroy.
            Manual::Destroy(manual) => manual.destroy(&with_defaults, &context)?,
            Manual::Update(manual) => manual.update(&with_defaults, &context)?,
            _ => unreachable!("only updates and soft destroys run here"),
        };
        return check_manual_result(result, changeset, action);
    }
    if !changed {
        return unchanged(changeset).map(Into::into);
    }
    let taken = std::mem::replace(changeset, Changeset::new(resource));
    *changeset = taken.set_defaults(ActionType::Update, true).handle_allow_nil_atomics();
    if !changeset.valid {
        return Err(own_errors(changeset));
    }
    let update = |changeset: &Changeset| data_layer::update(resource, changeset);
    let mut record = written(resource, crate::can::recheck::write(changeset, update))?;
    if let Some(data) = changeset.data_record() {
        record.metadata = data.metadata.clone();
    }
    Ok(record.into())
}

/// Nothing changes, so there is nothing to write. A filter still has to match.
fn unchanged(changeset: &Changeset) -> Result<Record> {
    let resource = changeset.resource;
    written(resource, crate::can::recheck::nothing_to_write(changeset))?;
    let data = changeset.data_record().cloned().unwrap_or_else(|| Record::new(resource));
    let Some(filter) = &changeset.filter else { return Ok(data) };
    let mut query = Query::new(resource)
        .set_tenant(changeset.tenant.clone())
        .filter(filter.clone())
        .filter(Filter::for_primary_key(resource, &Value::map(data.primary_key()))?);
    if let Some(instant) = changeset.as_of.as_ref().and_then(|a| a.write_instant()) {
        query = query.as_of(instant);
    }
    query = query.select(&changeset.action_select.iter().map(Atom::as_str).collect::<Vec<_>>());
    let data_layer_query = query.data_layer_query()?;
    let found = data_layer::run_query(data_layer_query, resource);
    let mut found = helpers::data_layer_result(found)?;
    match (found.pop(), found.is_empty()) {
        (Some(current), true) => {
            let mut record = data;
            for attribute in resource.attributes() {
                if let Some(value) = current.get(attribute.name) {
                    record.put(attribute.name, value.clone());
                }
            }
            Ok(record)
        }
        _ => Err(crate::AshError::new(ErrorKind::StaleRecord).resource(resource)),
    }
}
