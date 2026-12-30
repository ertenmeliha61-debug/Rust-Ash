//! Running create actions.

pub(crate) mod bulk;

use super::helpers;
use super::managed_relationships as managed;
use super::writing::*;
use crate::can::action_opts;
use crate::changeset::{ActionBody, AroundActionOk};
use crate::data_layer::{self, Feature, Upserted, can};
use crate::resource::manual::ManualResult;
use crate::resource::{
    Action, ActionType, Attribute, Manual, MultitenancyMode, RelationshipType, Resource,
    UpsertFields,
};
use crate::{AshError, Atom, Changeset, Opts, Result, map};
use std::sync::Arc;

/// Runs a create action.
pub(crate) fn run(changeset: Changeset, action: &Arc<Action>, opts: Opts) -> Result<Written> {
    let resource = changeset.resource;
    if !changeset.create_atomics.is_empty() && !can(resource, Feature::AtomicCreate) {
        return Err(atomics_not_supported(resource, ActionType::Create));
    }
    if !changeset.atomics.is_empty() {
        if !changeset.private.upsert {
            return Err(AshError::invalid_changes(
                &[],
                "atomic_update cannot be used on create actions. Use atomic_set for setting values during create.",
            ));
        }
        if !can(resource, Feature::AtomicUpsert) {
            return Err(atomics_not_supported(resource, ActionType::Create));
        }
    }
    let changeset = bypass_multitenancy(changeset, action);
    let domain = changeset.domain;
    let (changeset, opts) = helpers::set_context_and_get_opts(domain, changeset, opts)?;
    let changeset = helpers::apply_opts_load(changeset, &opts);
    let subject = changeset.clone();
    instrument(&subject, action, &opts, "create", || prepare_and_commit(changeset, action, &opts))
}

/// How a create reacts to existing records.
#[derive(Clone)]
struct Upsert {
    enabled: bool,
    identity: Option<Atom>,
    /// Returns the existing record when the upsert condition does not match.
    return_skipped: bool,
}

fn prepare_and_commit(
    mut changeset: Changeset,
    action: &Arc<Action>,
    opts: &Opts,
) -> Result<Written> {
    let resource = changeset.resource;
    let enabled = action.upsert || Opts::is_true(opts.upsert) || changeset.private.upsert;
    let identity = action
        .upsert_identity
        .filter(|_| enabled)
        .or(opts.upsert_identity)
        .or(changeset.private.upsert_identity);
    let return_skipped =
        Opts::is_true(opts.return_skipped_upsert) || changeset.private.return_skipped_upsert;
    let upsert = Upsert { enabled, identity, return_skipped };

    let keys =
        if enabled { helpers::upsert_keys(resource, identity).unwrap_or_default() } else { vec![] };
    // Fields given when running the action win over the ones the changeset was built with.
    let given = &changeset.private;
    let spec = given
        .upsert_fields_spec
        .as_ref()
        .filter(|_| given.upsert_fields == given.upsert_fields_initial);
    let fields = match (opts.upsert_fields.as_ref().or(spec), &given.upsert_fields) {
        (None, Some(fields)) => Some(fields.clone()),
        (spec, _) => spec
            .or(action.upsert_fields.as_ref())
            .map(|spec| Changeset::expand_upsert_fields(spec, resource, &keys)),
    };
    let private = &mut changeset.private;
    private.upsert = enabled;
    private.upsert_identity = identity;
    private.upsert_fields = fields;
    private.touch_update_defaults = Some(opts.touch_update_defaults.unwrap_or(true));
    // The condition that the changeset was built with is already part of its filter.
    if let Some(condition) = &opts.upsert_condition
        && changeset.private.upsert_condition.as_ref() != Some(condition)
    {
        changeset = changeset.filter(condition.clone());
    }

    let changeset = check(changeset, action, opts, &upsert);
    if !changeset.valid {
        return fail_invalid(&changeset).map(|record| (record, vec![]));
    }
    let subject = changeset.clone();
    commit(changeset, action, opts, &upsert).map_err(|error| action_error(&subject, error))
}

/// Everything that can fail before the action starts, in order. Stops at the first failure.
fn check(changeset: Changeset, action: &Arc<Action>, opts: &Opts, upsert: &Upsert) -> Changeset {
    let changeset = match action.multitenancy {
        MultitenancyMode::Enforce => require_tenant(set_tenant_attribute(changeset)),
        MultitenancyMode::AllowGlobal => {
            share_multitenancy(set_tenant_attribute(changeset), MultitenancyMode::AllowGlobal)
        }
        _ => share_multitenancy(changeset, MultitenancyMode::BypassAll),
    };
    if !changeset.valid {
        return changeset;
    }
    let changeset = if changeset.validated_for_action == Some(action.name) {
        changeset
    } else {
        Changeset::for_create(changeset, action.name, map! {}, opts.clone())
    };
    let changeset = changeset.set_defaults(ActionType::Create, true);
    let timeout = opts.timeout.or(changeset.timeout);
    let changeset = changeset.timeout(timeout);
    if !changeset.valid {
        return changeset;
    }
    if upsert.enabled && !can(changeset.resource, Feature::Upsert) {
        return changeset.add_error(AshError::invalid_changes(
            &[],
            "Upsert is not supported by the data layer for this resource",
        ));
    }
    authorize(changeset, opts, action_opts(true))
}

fn commit(
    changeset: Changeset,
    action: &Arc<Action>,
    opts: &Opts,
    upsert: &Upsert,
) -> Result<Written> {
    let resource = changeset.resource;
    let keys = helpers::upsert_keys(resource, upsert.identity)?;
    let mut changeset = set_tenant(changeset);
    if upsert.enabled
        && let Some((attribute, value)) = helpers::upsert_tenant_filter(&changeset)
    {
        changeset = changeset.filter(crate::Expr::field(attribute).eq(value));
    }
    let hooks = hook_opts(&changeset, action, opts);
    let body: ActionBody = {
        let (action, opts, upsert) = (action.clone(), opts.clone(), upsert.clone());
        Arc::new(move |changeset| write(changeset, &action, &opts, &upsert, &keys))
    };
    let mut done = changeset.with_hooks(&hooks, body)?;
    done.changeset.private.just_created_by_action = Some(action.name);
    finish(done, opts)
}

fn set_tenant(changeset: Changeset) -> Changeset {
    let changeset = use_tenant_of_data(changeset);
    let optional = helpers::shared_multitenancy(&changeset)
        .is_some_and(|mode| mode != MultitenancyMode::Enforce);
    if optional { changeset } else { set_tenant_attribute(require_tenant(changeset)) }
}

/// Creates the record. Runs in between of the hooks.
fn write(
    changeset: Changeset,
    action: &Arc<Action>,
    opts: &Opts,
    upsert: &Upsert,
    keys: &[Atom],
) -> Result<AroundActionOk> {
    let resource = changeset.resource;
    // Hooks may have added atomics.
    if (!changeset.create_atomics.is_empty() && !can(resource, Feature::AtomicCreate))
        || (!changeset.atomics.is_empty() && !can(resource, Feature::AtomicUpsert))
    {
        return Err(atomics_not_supported(resource, ActionType::Create));
    }
    let changeset =
        changeset.hydrate_atomic_refs(true).apply_atomic_constraints().set_action_select();
    let (mut changeset, belongs_to_notifications) = managed::setup_belongs_to(changeset, opts)?;
    let given = changeset.take_action_result();
    if given.is_none() {
        changeset = require_input(changeset, action);
        if changeset.valid && action.manual.is_none() {
            changeset = require_all(changeset);
        }
    }
    if !changeset.valid {
        return Err(own_errors(&changeset));
    }

    let mut result = match given {
        Some(result) => ManualResult::from(result?),
        None => create(&mut changeset, action, opts, upsert, keys)?,
    };
    stamp(&mut result.record, &changeset);
    let mut result = manage_relationships(result, &changeset, opts, upsert.enabled)?;
    if action.manual.is_none() {
        let record = std::slice::from_mut(&mut result.record);
        helpers::select(record, resource, Some(&changeset.action_select));
    }
    result.notifications.extend(belongs_to_notifications);
    Ok(AroundActionOk { record: result.record, changeset, notifications: result.notifications })
}

fn create(
    changeset: &mut Changeset,
    action: &Arc<Action>,
    opts: &Opts,
    upsert: &Upsert,
    keys: &[Atom],
) -> Result<ManualResult> {
    let resource = changeset.resource;
    if let Some(Manual::Create(manual)) = &action.manual {
        let mut context = manual_context(changeset, opts);
        context.upsert = upsert.enabled;
        context.upsert_keys = keys.to_vec();
        context.upsert_fields = changeset.private.upsert_fields.clone().map(UpsertFields::Fields);
        context.identity = upsert.identity.and_then(|name| resource.identity(name)).cloned();
        return check_manual_result(manual.create(changeset, &context)?, changeset, action);
    }
    let record = if upsert.enabled {
        let identity = upsert.identity.and_then(|name| resource.identity(name));
        let upserted = data_layer::upsert(resource, changeset, keys, identity);
        match written(resource, upserted)? {
            Upserted::Record(record) => record,
            Upserted::Skipped(existing) if upsert.return_skipped => {
                helpers::data_layer_result(existing())?.ok_or_else(|| stale_record(changeset))?
            }
            Upserted::Skipped(_) => return Err(stale_record(changeset)),
        }
    } else {
        *changeset =
            std::mem::replace(changeset, Changeset::new(resource)).handle_allow_nil_atomics();
        if !changeset.valid {
            return Err(own_errors(changeset));
        }
        written(resource, data_layer::create(resource, changeset))?
    };
    Ok(record.into())
}

/// Requires the values that the input has to provide.
pub(crate) fn require_input(changeset: Changeset, action: &Action) -> Changeset {
    changeset.require_values(ActionType::Create, false, None).require_values(
        ActionType::Update,
        false,
        Some(&action.require_attributes),
    )
}
/// The last check before the data layer: every value that may not be `nil` has to be there.
fn require_all(changeset: Changeset) -> Changeset {
    let required = attributes_to_require(changeset.resource);
    let changeset = changeset.require_values(ActionType::Create, true, Some(&required));
    managed::validate_required_belongs_to(changeset, true)
}
/// The attributes that a record must have. Those of `belongs_to` relationships are checked on their
/// own.
pub(super) fn attributes_to_require(resource: Resource) -> Vec<Atom> {
    let foreign_keys: Vec<Atom> = resource
        .relationships()
        .iter()
        .filter(|r| r.type_ == RelationshipType::BelongsTo)
        .map(|r| r.source_attribute())
        .collect();
    let required = |a: &&Attribute| !a.allow_nil && !a.generated && !foreign_keys.contains(&a.name);
    resource.attributes().iter().filter(required).map(|a| a.name).collect()
}
