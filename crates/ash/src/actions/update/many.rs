//! `update_many`: updates many records, each with its own input.
//!
//! Changes that can be done atomically are applied with one statement for all records that share
//! the same expressions. The strategies are:
//!
//! * `atomic`: everything at once.
//! * `atomic_batches`, the default: in batches of `batch_size`.
//! * `stream`: one record at a time, for what can not be done atomically. Without it, such changes
//!   fail.
//!
//! A record that does not exist any more is an error: `StaleRecord` when a record was given, and
//! `NotFound` for an identifier.

use super::atomic::{authorize_changeset, authorize_query};
use super::strategy::{Request, primary_key_filter};
use crate::actions::bulk::{self, after_atomic_write, after_batch_hooks, failure, results};
use crate::actions::{helpers, writing};
use crate::changeset::FullyAtomicOpts;
use crate::data_layer::{self, BulkUpdateOptions, Feature, TransactionReason, can};
use crate::error::{to_ash_error, to_error_class};
use crate::notifier::Notification;
use crate::resource::{Action, ActionStep, BulkStrategy, ChangeDef, MultitenancyMode, Resource};
use crate::types::Atomic;
use crate::{
    AshError, Atom, BulkResult, BulkStatus, Changeset, Context, Domain, ErrorKind, Map, Opts,
    Query, Record, Result, Value, map,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const DEFAULT_BATCH_SIZE: usize = 1000;

/// A record to update.
struct Target {
    /// The record was given, as opposed to its primary key.
    is_record: bool,
    record: Record,
    key: Map,
    input: Map,
}
/// A target with the changeset for it.
struct Prepared {
    target: Target,
    changeset: Changeset,
}
#[derive(Default)]
struct Updated {
    records: Vec<Record>,
    errors: Vec<AshError>,
    notifications: Vec<Notification>,
}
impl Updated {
    fn append(&mut self, other: Updated) {
        self.records.extend(other.records);
        self.errors.extend(other.errors);
        self.notifications.extend(other.notifications);
    }
}

struct UpdateMany {
    domain: Domain,
    resource: Resource,
    action: Arc<Action>,
    opts: Opts,
    strategies: Vec<BulkStrategy>,
}

pub(crate) fn run(
    domain: Domain,
    resource: Resource,
    action: Arc<Action>,
    inputs: impl Iterator<Item = (Value, Map)>,
    opts: Opts,
) -> BulkResult {
    let run = || -> Result<BulkResult> {
        let mut opts = helpers::set_opts(opts.apply_scope(), Some(domain), None)?;
        opts.domain = Some(domain);
        bulk::validate_multitenancy(resource, &action, &opts)?;
        let strategies = opts.strategy.clone().unwrap_or(vec![BulkStrategy::AtomicBatches]);
        UpdateMany { domain, resource, action, opts, strategies }.run(inputs)
    };
    run().unwrap_or_else(|error| failure(to_error_class(error)))
}

impl UpdateMany {
    fn allows(&self, strategy: BulkStrategy) -> bool {
        self.strategies.contains(&strategy)
    }

    fn run(&self, inputs: impl Iterator<Item = (Value, Map)>) -> Result<BulkResult> {
        let batch_size = if self.allows(BulkStrategy::AtomicBatches) {
            self.opts.batch_size.unwrap_or(DEFAULT_BATCH_SIZE).max(1)
        } else {
            usize::MAX
        };
        let mut inputs = inputs.peekable();
        let mut all = Updated::default();
        while inputs.peek().is_some() {
            let targets: Result<Vec<Target>> = inputs
                .by_ref()
                .take(batch_size)
                .map(|(target, input)| self.target(target, input))
                .collect();
            all.append(self.run_batch(targets?)?);
            if crate::process::is_rolled_back() {
                // Nothing can be written in the transaction around this any more.
                break;
            }
        }
        let mut result = BulkResult {
            status: match (all.records.len(), all.errors.len()) {
                (_, 0) => BulkStatus::Success,
                (0, _) => BulkStatus::Error,
                _ => BulkStatus::PartialSuccess,
            },
            error_count: all.errors.len(),
            records: Opts::is_true(self.opts.return_records).then_some(all.records),
            errors: Opts::is_true(self.opts.return_errors).then_some(all.errors),
            notifications: None,
        };
        if Opts::is_true(self.opts.return_notifications) {
            result.notifications = Some(all.notifications);
            return Ok(result);
        }
        // Only sent once every batch was committed.
        if helpers::started_transaction() {
            helpers::queue_notifications(all.notifications);
        } else {
            let unsent = crate::notifier::notify(all.notifications);
            helpers::warn_missed(self.resource, &self.action, &unsent)?;
        }
        Ok(result)
    }

    /// Records are matched by their primary key, so that is what an identifier has to be.
    fn target(&self, target: Value, input: Map) -> Result<Target> {
        let resource = self.resource;
        let keys = resource.primary_key();
        if let Value::Record(record) = &target
            && record.resource == resource
        {
            let record = (**record).clone();
            return Ok(Target { is_record: true, key: record.primary_key(), record, input });
        }
        let key: Option<Map> = match (&target, keys) {
            (Value::Map(map), _) => keys
                .iter()
                .map(|key| Some((Value::Atom(*key), map.get_name(*key)?.clone())))
                .collect(),
            (value, [key]) => Some(Map::new().with(*key, value.clone())),
            _ => None,
        };
        let Some(key) = key else {
            let keys = Value::list(keys);
            let help = match &target {
                Value::Map(_) => format!(
                    "`update_many` identifies records by their primary key {keys:?}. Pass a record or a map containing the full primary key."
                ),
                _ => format!("provide a record or a map of the primary key {keys:?}"),
            };
            return Err(AshError::framework(format!(
                "Cannot use {target:?} as an identifier for {resource:?}: {help}"
            )));
        };
        let record = Record::build(resource, key.clone());
        Ok(Target { is_record: false, key: record.primary_key(), record, input })
    }

    /// The changeset for a target, or why it can not be applied atomically.
    fn prepare(&self, target: &Target) -> Result<Atomic<Changeset>> {
        let mut opts = Opts::new();
        opts.domain = Some(self.domain);
        opts.actor = self.opts.actor.clone();
        opts.tenant = self.opts.tenant.clone();
        opts.as_of = self.opts.as_of.clone();
        opts.authorize = self.opts.authorize;
        opts.context = self.opts.context.clone();
        opts.timeout = self.opts.timeout;
        opts.tracer = self.opts.tracer.clone();
        let atomic_opts = FullyAtomicOpts {
            data: Some(target.record.clone()),
            // The expressions have to be the same for all records.
            reference_changes_via_conflict: true,
            ..Default::default()
        };
        let input = target.input.clone();
        Ok(
            match Changeset::fully_atomic_with(
                self.resource,
                &self.action,
                input,
                opts,
                &atomic_opts,
            )? {
                Atomic::Atomic(changeset) => Atomic::Atomic(match self.action.multitenancy {
                    MultitenancyMode::Bypass | MultitenancyMode::BypassAll => changeset,
                    _ => writing::filter_tenant_attribute(changeset),
                }),
                not_atomic => not_atomic,
            },
        )
    }

    fn run_batch(&self, targets: Vec<Target>) -> Result<Updated> {
        let resource = self.resource;
        let authorizes = self.opts.authorize == Some(true) && !resource.authorizers().is_empty();
        let in_one_statement = can(resource, Feature::UpdateMany)
            && (self.allows(BulkStrategy::Atomic) || self.allows(BulkStrategy::AtomicBatches))
            && (!authorizes || can(resource, Feature::ChangesetFilter));
        let atomic_capable = can(resource, Feature::UpdateQuery);
        let (mut together, mut separate, mut invalid) = (vec![], vec![], vec![]);
        let mut blocked = false;
        for target in targets {
            match self.prepare(&target)? {
                Atomic::Atomic(changeset) if !changeset.valid => {
                    invalid.push(to_ash_error(changeset.errors.into_iter().rev().collect()));
                }
                Atomic::Atomic(changeset)
                    if in_one_statement && self.fits_one_statement(&changeset) =>
                {
                    together.push(Prepared { target, changeset });
                }
                Atomic::Atomic(_) if atomic_capable => separate.push(target),
                _ if self.allows(BulkStrategy::Stream) => separate.push(target),
                _ => blocked = true,
            }
        }

        let reason = TransactionReason {
            type_: Atom::new("bulk_update"),
            metadata: map! { resource: resource, action: self.action.name },
            tenant: self.opts.tenant.clone(),
            data_layer_context: Map::new(),
        };
        // This is about the request, not about any of the records.
        let blocked = blocked.then(|| self.no_matching_strategy());
        let mut work = Some((together, separate, invalid));
        let written =
            data_layer::transaction::<_, AshError>(&[resource], self.opts.timeout, &reason, || {
                let (together, separate, invalid) = work.take().unwrap_or_default();
                let mut updated = self.update_together(together)?;
                updated.errors.extend(invalid);
                let mut notifications = vec![];
                for target in separate {
                    let mut written = self.update_separately(target);
                    notifications.push(std::mem::take(&mut written.notifications));
                    updated.append(written);
                    if crate::process::is_rolled_back() {
                        break;
                    }
                }
                // Those of the latest record come first.
                updated.notifications.extend(notifications.into_iter().rev().flatten());
                updated.errors.extend(blocked.clone());
                Ok(updated)
            });
        Ok(written.unwrap_or_else(|error| Updated { errors: vec![error], ..Default::default() }))
    }

    /// Hooks that need more than the written records can not run after a single statement for many
    /// records.
    fn fits_one_statement(&self, changeset: &Changeset) -> bool {
        let needs_more = |def: &ChangeDef| {
            let change = &def.change;
            change.has_before_batch()
                || (!def.where_.is_empty() && (change.has_after_batch() || change.has_change()))
        };
        let of_action = self.action.steps.iter().any(|step| match step {
            ActionStep::Change(def) => needs_more(def),
            _ => false,
        });
        changeset.after_transaction.is_empty()
            && !of_action
            && !self.resource.changes(self.action.type_).any(needs_more)
    }

    fn update_together(&self, prepared: Vec<Prepared>) -> Result<Updated> {
        let mut updated = Updated::default();
        if prepared.is_empty() {
            return Ok(updated);
        }
        let authorized: Result<Vec<Prepared>> =
            prepared.into_iter().map(|prepared| self.authorize(prepared)).collect();
        let prepared = match authorized {
            Ok(prepared) => prepared,
            Err(error) => {
                updated.errors.push(error);
                return Ok(updated);
            }
        };
        let needs_records = prepared.iter().any(|p| !p.changeset.after_action.is_empty());
        let mut found: HashSet<Map> = HashSet::new();
        for group in group_by_statement(&prepared) {
            self.update_group(&group, needs_records, &mut found, &mut updated)?;
        }
        if Opts::is_true(self.opts.return_records) {
            updated.records = self.reload(std::mem::take(&mut updated.records))?;
        }
        let missing = prepared.iter().filter(|p| !found.contains(&p.target.key));
        updated.errors.extend(missing.map(|p| self.missing(&p.target)));
        Ok(updated)
    }

    /// Policies can depend on everything in a changeset, so each one is authorized on its own. The
    /// resulting filter becomes part of the changeset.
    fn authorize(&self, prepared: Prepared) -> Result<Prepared> {
        if self.opts.authorize != Some(true) || self.resource.authorizers().is_empty() {
            return Ok(prepared);
        }
        let Prepared { target, changeset } = prepared;
        let request = self.request(target.input.clone(), self.opts.clone());
        let mut context = changeset.context.clone();
        context.put("query_for", Atom::new("bulk_update"));
        let mut opts = Opts::new().authorize(false).context(context);
        opts.actor = self.opts.actor.clone();
        opts.tenant = changeset.tenant.clone();
        opts.tracer = self.opts.tracer.clone();
        let mut query = Query::new(self.resource);
        query.private.internal = true;
        let mut query = query.for_read(request.read_action()?.name, map! {}, opts);
        if !target.is_record {
            // The caller did not read the record yet, so it has to be allowed to.
            let opts = Opts { authorize_query: Some(true), ..self.opts.clone() };
            query = authorize_query(query, &changeset, &opts)?;
        }
        let (query, mut changeset) = authorize_changeset(query, changeset, &self.opts)?;
        if let Some(filter) = query.filter {
            changeset = changeset.filter(filter);
        }
        match changeset.to_error() {
            Some(error) => Err(error),
            None => Ok(Prepared { target, changeset }),
        }
    }

    fn update_group(
        &self,
        group: &[&Prepared],
        needs_records: bool,
        found: &mut HashSet<Map>,
        updated: &mut Updated,
    ) -> Result<()> {
        // They only differ in their values, so any of them can stand for all.
        let representative = &group[0].changeset;
        let steps = bulk::Bulk::steps_of(self.resource, &self.action);
        let context = self.context(representative);
        let hooks =
            after_batch_hooks(representative, &steps, &context).map_err(AshError::framework)?;
        let notifies = bulk::notifies(&self.opts);
        let returns_records = Opts::is_true(self.opts.return_records)
            || notifies
            || needs_records
            || !hooks.is_empty();
        let action_select = if returns_records {
            self.opts.select.clone().unwrap_or_else(|| self.resource.attribute_names())
        } else {
            self.resource.primary_key().to_vec()
        };
        let tenant = self.opts.tenant.as_ref();
        let options = BulkUpdateOptions {
            // Always needed, to find out which records do not exist any more.
            return_records: true,
            select: self.opts.select.clone().unwrap_or_else(|| action_select.clone()),
            action_select,
            calculations: vec![],
            tenant: tenant.map(|tenant| crate::tenant::to_tenant(tenant, self.resource)),
        };
        let changesets = group.iter().map(|prepared| {
            let mut changeset = prepared.changeset.clone();
            changeset.tenant = changeset.to_tenant.clone();
            changeset
        });
        let written = data_layer::update_many(self.resource, changesets.collect(), &options);
        let records = writing::written(self.resource, written)?.records.unwrap_or_default();

        let by_key: HashMap<&Map, &Changeset> =
            group.iter().map(|p| (&p.target.key, &p.changeset)).collect();
        let written: Vec<(Changeset, Record)> = records
            .into_iter()
            .map(|record| {
                let key = record.primary_key();
                let changeset = by_key.get(&key).copied().unwrap_or(representative).clone();
                // Records whose hooks fail were still written, so they are not missing.
                found.insert(key);
                (changeset, record)
            })
            .collect();
        let (mut notifications, mut of_records) = (vec![], vec![]);
        let written =
            after_atomic_write(written, &hooks, &context, &mut notifications, &mut updated.errors);
        for (changeset, record) in written {
            match changeset.clone().run_after_actions(record, vec![]) {
                Ok(done) => {
                    if notifies {
                        let record = Some(done.record.clone());
                        let written =
                            helpers::resource_notification(&changeset, record, &self.opts);
                        let mut of_record = vec![written];
                        of_record.extend(done.notifications);
                        of_records.push(of_record);
                    }
                    updated.records.push(done.record);
                }
                // The record stays updated.
                Err(error) => updated.errors.push(error),
            }
        }
        if notifies {
            // Those of the latest record come first.
            notifications.extend(of_records.into_iter().rev().flatten());
            updated.notifications.extend(notifications);
        }
        Ok(())
    }
    fn context(&self, changeset: &Changeset) -> Context {
        Context {
            actor: self.opts.actor.clone(),
            tenant: self.opts.tenant.clone(),
            authorize: self.opts.authorize,
            tracer: self.opts.tracer.clone(),
            ..Context { bulk: true, ..changeset.build_context() }
        }
    }
    /// The data layer returns more than what was selected, which the actor may not be allowed to
    /// see.
    fn reload(&self, records: Vec<Record>) -> Result<Vec<Record>> {
        let mut base = Changeset::new(self.resource);
        base.domain = Some(self.domain);
        base.select = self.opts.select.clone();
        if let Some(context) = &self.opts.context {
            base = base.set_context(context.clone());
        }
        let mut records = results::reload(records, self.resource, &base, &self.opts, false)?;
        let select = self.opts.select.clone();
        let select = select.unwrap_or_else(|| self.resource.selected_by_default_attribute_names());
        helpers::select(&mut records, self.resource, Some(&select));
        Ok(records)
    }

    fn request(&self, input: Map, opts: Opts) -> Request {
        Request::new(self.domain, self.resource, self.action.clone(), input, opts)
    }
    /// Goes through a bulk update, which runs every kind of hook.
    fn update_separately(&self, target: Target) -> Updated {
        let opts = Opts {
            return_records: Some(true),
            return_errors: Some(true),
            return_notifications: Some(bulk::notifies(&self.opts)),
            stop_on_error: Some(false),
            strategy: Some(self.strategies.clone()),
            batch_size: None,
            select: None,
            ..self.opts.clone()
        };
        let request = self.request(target.input.clone(), opts);
        let result = if target.is_record {
            request.run_list(std::iter::once(target.record.clone()))
        } else {
            let query = Query::new(self.resource);
            let filter = primary_key_filter(self.resource, std::slice::from_ref(&target.record));
            request.run_query(query.filter(filter))
        };
        let mut updated = Updated {
            notifications: result.notifications.unwrap_or_default(),
            ..Default::default()
        };
        let errors = result.errors.unwrap_or_default();
        match result.records.unwrap_or_default().pop() {
            Some(record) if errors.is_empty() => updated.records.push(record),
            _ if errors.is_empty() => updated.errors.push(self.missing(&target)),
            _ => updated.errors.push(to_ash_error(errors)),
        }
        updated
    }

    fn missing(&self, target: &Target) -> AshError {
        if target.is_record {
            return AshError::new(ErrorKind::StaleRecord).resource(self.resource);
        }
        AshError::new(ErrorKind::NotFound)
            .resource(self.resource)
            .with("primary_key", target.key.clone())
    }
    fn no_matching_strategy(&self) -> AshError {
        let opts = Opts { strategy: Some(self.strategies.clone()), ..self.opts.clone() };
        self.request(Map::new(), opts).no_matching_strategy(&[
            (
                "not_atomic_reason",
                "the change cannot be applied atomically, and the data layer cannot update these records atomically".into(),
            ),
            ("not_stream_reason", "`:stream` is not one of the requested strategies".into()),
        ])
    }
}

/// Changesets with the same expressions and filter share a statement.
fn group_by_statement(prepared: &[Prepared]) -> Vec<Vec<&Prepared>> {
    let mut groups: Vec<Vec<&Prepared>> = vec![];
    for next in prepared {
        let position = groups.iter().rposition(|group| {
            let (a, b) = (&group[0].changeset, &next.changeset);
            a.atomics == b.atomics && a.filter == b.filter
        });
        match position {
            Some(position) => groups[position].push(next),
            None => groups.push(vec![next]),
        }
    }
    groups
}
