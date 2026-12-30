//! Bulk creates.

use super::attributes_to_require;
use crate::actions::bulk::{
    self, Batches, Bulk, Collected, DEFAULT_BATCH_SIZE, Halt, Kind, Outcome, manual, results,
};
use crate::actions::{helpers, writing};
use crate::bulk::BulkStream;
use crate::data_layer::memory::put_bulk_metadata;
use crate::data_layer::{self, BulkCreateOptions, Feature, Upserted, can};
use crate::error::to_error_class;
use crate::resource::{Action, ActionType, Manual, MultitenancyMode, Resource, UpsertFields};
use crate::{AshError, Atom, BulkResult, Changeset, Domain, ErrorKind, Map, Opts, Record, Result};
use std::sync::Arc;

/// Creates many records.
pub(crate) fn run(
    domain: Domain,
    resource: Resource,
    action: Arc<Action>,
    inputs: impl Iterator<Item = Map>,
    opts: Opts,
) -> BulkResult {
    let opts = resolve(resource, opts);
    let span_opts = opts.clone();
    let result =
        bulk::instrument(Some(Kind::Create), resource, domain, &action, &span_opts, || {
            create_all(prepare(domain, resource, action.clone(), opts)?, inputs).finish()
        });
    result.unwrap_or_else(|error: AshError| match error.kind() {
        ErrorKind::TenantRequired => bulk::failure_for(to_error_class(error), &span_opts),
        _ => bulk::failure(to_error_class(error)),
    })
}
/// Creates many records, while the results are read.
pub(crate) fn stream<'a>(
    domain: Domain,
    resource: Resource,
    action: Arc<Action>,
    inputs: impl Iterator<Item = Map> + Send + 'a,
    opts: Opts,
) -> Result<BulkStream<'a>> {
    let opts = resolve(resource, opts);
    Ok(create_all(prepare(domain, resource, action, opts)?, inputs).stream())
}
fn resolve(resource: Resource, opts: Opts) -> Opts {
    let mut opts = opts.apply_scope();
    if Opts::is_true(opts.return_notifications) {
        opts.notify = Some(true);
    }
    if opts.select.is_none() {
        opts.select = Some(resource.attribute_names());
    }
    opts
}

fn prepare(domain: Domain, resource: Resource, action: Arc<Action>, opts: Opts) -> Result<Bulk> {
    let upsert = Opts::is_true(opts.upsert) || action.upsert;
    if upsert && opts.upsert_fields.is_none() && action.upsert_fields.is_none() {
        return Err(AshError::framework(
            "For bulk actions, `upsert_fields` must be specified if upsert? is set to true`",
        ));
    }
    let mut subject = Changeset::new(resource);
    subject.action = Some(action.clone());
    let (_, opts) = helpers::set_context_and_get_opts(Some(domain), subject, opts)?;
    bulk::validate_multitenancy(resource, &action, &opts)?;
    let action_select = Bulk::action_select_of(resource, &action, opts.select.as_deref());
    let base = base_changeset(domain, resource, &action, &opts, upsert)?;
    Ok(Bulk {
        kind: Kind::Create,
        resource,
        domain: Some(domain),
        steps: Bulk::steps_of(resource, &action),
        action,
        action_select,
        opts,
        base,
    })
}

/// What all changesets start from.
fn base_changeset(
    domain: Domain,
    resource: Resource,
    action: &Arc<Action>,
    opts: &Opts,
    upsert: bool,
) -> Result<Changeset> {
    let identity = opts.upsert_identity.or(action.upsert_identity);
    let keys =
        if upsert { helpers::upsert_keys(resource, identity).unwrap_or_default() } else { vec![] };
    let condition = opts.upsert_condition.clone().or_else(|| action.upsert_condition.clone());
    let fields = opts.upsert_fields.as_ref().or(action.upsert_fields.as_ref());

    let mut changeset = Changeset::new(resource);
    changeset.domain = Some(domain);
    let private = &mut changeset.private;
    private.upsert = upsert;
    private.upsert_identity = identity;
    private.upsert_fields =
        fields.map(|fields| Changeset::expand_upsert_fields(fields, resource, &keys));
    private.upsert_condition = condition.clone();
    private.return_skipped_upsert =
        opts.return_skipped_upsert.unwrap_or(action.return_skipped_upsert);
    private.touch_update_defaults = Some(opts.touch_update_defaults.unwrap_or(true));

    changeset = bulk::set_shared_context(changeset, opts).prepare_for_action(action, opts);
    if let Some(after_action) = opts.after_action.clone() {
        changeset =
            changeset.after_action(move |changeset, record| after_action(changeset, record));
    }
    if let Some(condition) = condition {
        changeset = changeset.filter(condition);
    }
    // Errors in the options are errors of every input.
    Ok(changeset)
}

/// The batches of a bulk create.
type CreateBatches<R> =
    Batches<R, fn(&Bulk, Vec<(usize, Map)>, &mut Collected) -> Result<(), Halt>>;

fn create_all<R: Iterator<Item = Map>>(
    bulk: Bulk,
    inputs: R,
) -> CreateBatches<impl Iterator<Item = Result<Map>> + use<R>> {
    let batch_size = match &bulk.action.manual {
        Some(Manual::Create(manual)) => {
            manual::handles_batches(&bulk.opts, manual.has_bulk_create())
        }
        _ if in_bulk(&bulk) => {
            let preferred = data_layer::default_bulk_batch_size(bulk.resource, &bulk.action);
            bulk.opts.batch_size.or(preferred).unwrap_or(DEFAULT_BATCH_SIZE)
        }
        _ => 1,
    };
    Batches::new(Arc::new(bulk), inputs.map(Ok), batch_size, create_batch)
}
fn create_batch(bulk: &Bulk, batch: Vec<(usize, Map)>, out: &mut Collected) -> Result<(), Halt> {
    // Only casting depends on the input; the lazy defaults of a batch share one value.
    let defaults = matching_defaults(bulk.resource);
    let changesets = batch.into_iter().map(|(index, input)| set_up(bulk, index, input, &defaults));
    bulk::handle_batch(bulk, changesets.collect(), out)
}
/// Whether the data layer can create a whole batch.
fn in_bulk(bulk: &Bulk) -> bool {
    let private = &bulk.base.private;
    can(bulk.resource, Feature::BulkCreate)
        && (!private.upsert
            || !private.return_skipped_upsert
            || can(bulk.resource, Feature::BulkUpsertReturnSkipped))
}

/// The values of defaults that have to be the same for all attributes that share them.
fn matching_defaults(resource: Resource) -> Map {
    let mut values: Vec<(crate::resource::DefaultValue, crate::Value)> = vec![];
    let mut defaults = Map::new();
    for attribute in resource.attributes() {
        let Some(default @ crate::resource::DefaultValue::Lazy(_)) = &attribute.default else {
            continue;
        };
        if !attribute.match_other_defaults {
            continue;
        }
        let known = values.iter().find(|(d, _)| d == default).map(|(_, value)| value.clone());
        let value = known.unwrap_or_else(|| {
            let value = default.resolve();
            values.push((default.clone(), value.clone()));
            value
        });
        defaults.put(attribute.name, value);
    }
    defaults
}

fn set_up(bulk: &Bulk, index: usize, input: Map, defaults: &Map) -> Changeset {
    let mut changeset = bulk.base.clone();
    bulk.kind.place(&mut changeset, index);
    changeset = changeset.set_private_arguments_for_action(bulk.opts.private_arguments.as_ref());
    changeset = bulk::handle_input(changeset, &bulk.action, input, &bulk.opts);
    // A temporal write resolves `now` to the time that it is made at.
    if !bulk.resource.is_temporal() {
        for (name, value) in defaults {
            if let Some(name) = name.as_atom()
                && !changeset.changing_attribute(name)
            {
                changeset = changeset.force_change_attribute(name, value.clone());
            }
        }
    }
    changeset = changeset.set_defaults(ActionType::Create, true);
    changeset = match bulk.action.multitenancy {
        MultitenancyMode::Enforce | MultitenancyMode::AllowGlobal => {
            writing::set_tenant_attribute(changeset)
        }
        _ => writing::share_multitenancy(changeset, MultitenancyMode::BypassAll),
    };
    if changeset.private.upsert
        && let Some((attribute, value)) = helpers::upsert_tenant_filter(&changeset)
    {
        changeset = changeset.filter(crate::Expr::field(attribute).eq(value));
    }
    bulk::transform(changeset, &bulk.opts)
}

/// Writes a batch.
pub(crate) fn write(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    returns_records: bool,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let required = attributes_to_require(bulk.resource);
    let (ready, failed) =
        bulk::before_actions(bulk, batch, out, std::convert::identity, |changeset| {
            let changeset = changeset.require_values(ActionType::Create, true, Some(&required));
            if changeset.valid {
                changeset.handle_allow_nil_atomics().apply_atomic_constraints()
            } else {
                changeset
            }
        })?;
    let identity = bulk.base.private.upsert_identity;
    let keys = if bulk.base.private.upsert && !ready.is_empty() {
        Some(helpers::upsert_keys(bulk.resource, identity)?)
    } else {
        None
    };
    let mut outcomes = vec![];
    for group in bulk::group_by_statement(ready) {
        outcomes.extend(match &bulk.action.manual {
            Some(Manual::Create(_)) => {
                write_manually(bulk, group, returns_records, keys.as_deref(), out)?
            }
            _ if in_bulk(bulk) => write_group(bulk, group, returns_records, keys.as_deref(), out)?,
            _ => write_one_by_one(bulk, group, keys.as_deref().unwrap_or_default(), out)?,
        });
    }
    outcomes.extend(failed);
    Ok(outcomes)
}

fn write_manually(
    bulk: &Bulk,
    group: Vec<Changeset>,
    returns_records: bool,
    keys: Option<&[Atom]>,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let Some(Manual::Create(manual)) = &bulk.action.manual else { return Ok(vec![]) };
    let private = &bulk.base.private;
    let write = manual::ManualWrite {
        single: &|changeset, context| manual.create(changeset, context),
        many: if manual.has_bulk_create() {
            Some(&|batch, context| manual.bulk_create(batch, context))
        } else {
            None
        },
    };
    let adjust = |context: &mut crate::resource::manual::ManualContext| {
        context.upsert = private.upsert;
        context.upsert_keys = keys.unwrap_or_default().to_vec();
        context.upsert_fields = private.upsert_fields.clone().map(UpsertFields::Fields);
        let identity = private.upsert_identity.and_then(|name| bulk.resource.identity(name));
        context.identity = identity.cloned();
    };
    let mut outcomes = manual::write(bulk, group, returns_records, write, adjust, out)?;
    for outcome in &mut outcomes {
        if let Ok(record) = &mut outcome.result {
            out.any_success = true;
            let record = std::slice::from_mut(record);
            helpers::stamp_record_metadata(record, bulk.resource, &bulk.opts);
        }
    }
    Ok(outcomes)
}

fn finish_records(bulk: &Bulk, records: &mut [Record]) {
    helpers::stamp_record_metadata(records, bulk.resource, &bulk.opts);
    helpers::select(records, bulk.resource, Some(&bulk.action_select));
}
fn all_failed(changesets: Vec<Changeset>, error: AshError) -> Vec<Outcome> {
    changesets.into_iter().map(|c| Outcome::new(Err(error.clone()), c)).collect()
}

fn write_group(
    bulk: &Bulk,
    group: Vec<Changeset>,
    returns_records: bool,
    keys: Option<&[Atom]>,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let private = &bulk.base.private;
    let identity = private.upsert_identity.and_then(|name| bulk.resource.identity(name));
    let tenant = bulk.opts.tenant.as_ref();
    let options = BulkCreateOptions {
        batch_size: bulk.opts.batch_size.unwrap_or(DEFAULT_BATCH_SIZE),
        return_records: returns_records,
        upsert: private.upsert,
        action_select: bulk.action_select.clone(),
        upsert_keys: keys.map(<[Atom]>::to_vec),
        upsert_condition: private.upsert_condition.clone(),
        return_skipped_upsert: private.return_skipped_upsert,
        identity: identity.cloned().map(Arc::new),
        select: bulk.opts.select.clone().unwrap_or_default(),
        upsert_fields: private.upsert_fields.clone().map(UpsertFields::Fields),
        touch_update_defaults: private.touch_update_defaults.unwrap_or(true),
        tenant: tenant.map(|tenant| crate::tenant::to_tenant(tenant, bulk.resource)),
    };
    let mut writes = group.clone();
    for changeset in &mut writes {
        changeset.tenant = changeset.to_tenant.clone();
        changeset.action_select = bulk.action_select.clone();
    }
    match data_layer::bulk_create(bulk.resource, writes, &options) {
        Ok(written) => {
            out.any_success |= written.records.is_none() || !written.failed.is_empty();
            let mut records = written.records.unwrap_or_default();
            finish_records(bulk, &mut records);
            let mut outcomes: Vec<Outcome> = results::Changesets::new(bulk.kind, group)
                .pair(records)?
                .into_iter()
                .map(|(record, changeset)| Outcome::new(Ok(record), changeset))
                .collect();
            let failed = written.failed.into_iter();
            outcomes.extend(failed.map(|(error, changeset)| Outcome::new(Err(error), changeset)));
            Ok(outcomes)
        }
        Err(error) => Ok(all_failed(group, bulk.fail_data_layer(error)?)),
    }
}

fn write_one_by_one(
    bulk: &Bulk,
    group: Vec<Changeset>,
    keys: &[Atom],
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let private = &bulk.base.private;
    let identity = private.upsert_identity.and_then(|name| bulk.resource.identity(name));
    let mut outcomes = vec![];
    for mut changeset in group {
        changeset.action_select = bulk.action_select.clone();
        let result = if private.upsert {
            match data_layer::upsert(bulk.resource, &changeset, keys, identity) {
                Ok(Upserted::Record(record)) => Ok(Some(record)),
                Ok(Upserted::Skipped(existing)) if private.return_skipped_upsert => existing(),
                Ok(Upserted::Skipped(_)) => Ok(None),
                Err(error) => Err(error),
            }
        } else {
            data_layer::create(bulk.resource, &changeset).map(Some)
        };
        match result {
            Ok(Some(mut record)) => {
                finish_records(bulk, std::slice::from_mut(&mut record));
                put_bulk_metadata(&mut record, &changeset);
                outcomes.push(Outcome::new(Ok(record), changeset));
            }
            Ok(None) => out.any_success = true,
            Err(failed) => {
                let error = bulk.stop(failed.error)?;
                outcomes.push(Outcome::new(Err(error), changeset));
            }
        }
    }
    Ok(outcomes)
}
