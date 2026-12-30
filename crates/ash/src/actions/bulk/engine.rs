//! Taking batches through the steps of an action.

use super::changes::{self, Applied};
use super::{Bulk, Collected, Halt, Kind, check_transaction, data_layer_context, results};
use crate::actions::helpers::{self, HeldNotifications};
use crate::actions::managed_relationships as managed;
use crate::actions::{create, update, writing};
use crate::can::action_opts;
use crate::data_layer::{self, Feature, can};
use crate::opts::BulkTransaction;
use crate::process::is_rolled_back;
use crate::resource::ActionType;
use crate::tracer::SpanType;
use crate::{AshError, Changeset, Record, Result};
use std::iter::{Enumerate, Fuse};
use std::sync::Arc;

/// What became of a changeset.
pub(crate) struct Outcome {
    pub result: Result<Record>,
    pub changeset: Changeset,
    /// The after transaction hooks already ran.
    pub hooks_done: bool,
}
impl Outcome {
    pub fn new(result: Result<Record>, changeset: Changeset) -> Self {
        Outcome { result, changeset, hooks_done: false }
    }
}

/// An input with its position.
pub(crate) type Indexed<I> = (usize, I);

/// A bulk action that goes through its input in batches, several at the same time when that is
/// allowed. `handle` takes care of one batch, and adds what comes out of it to the results.
pub(crate) struct Batches<R: Iterator, H> {
    pub bulk: Arc<Bulk>,
    inputs: Enumerate<Fuse<R>>,
    batch_size: usize,
    handle: H,
    done: bool,
}
impl<I, R, H> Batches<R, H>
where
    I: Send,
    R: Iterator<Item = Result<I>>,
    H: Fn(&Bulk, Vec<Indexed<I>>, &mut Collected) -> Result<(), Halt> + Sync,
{
    pub fn new(bulk: Arc<Bulk>, inputs: R, batch_size: usize, handle: H) -> Self {
        let inputs = inputs.fuse().enumerate();
        Batches { bulk, inputs, batch_size: batch_size.max(1), handle, done: false }
    }

    /// Goes through all batches.
    pub fn run(mut self) -> Result<Collected, Halt> {
        let mut all = Collected::new(&self.bulk.opts);
        while !self.done {
            match self.next_round(&mut all) {
                Ok(()) => {}
                Err(Halt::Stop(error)) => {
                    all.stop(error);
                    break;
                }
                Err(halt) => return Err(halt),
            }
        }
        Ok(all)
    }
    /// Handles the batches that can run at the same time. What happened before an error is also part
    /// of the results. `None` when nothing is left.
    pub fn next(&mut self) -> Option<Collected> {
        if self.done {
            return None;
        }
        let mut round = Collected::new(&self.bulk.opts);
        if let Err(halt) = self.next_round(&mut round) {
            self.done = true;
            round.error(halt.into());
        }
        Some(round)
    }
    /// An error of the input ends the action after the batches that were read before it.
    fn next_round(&mut self, all: &mut Collected) -> Result<(), Halt> {
        let concurrency = concurrency(&self.bulk);
        let mut batches = vec![];
        let mut failed = None;
        while batches.len() < concurrency && failed.is_none() {
            let mut batch = vec![];
            for (index, input) in self.inputs.by_ref().take(self.batch_size) {
                match input {
                    Ok(input) => batch.push((index, input)),
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                }
            }
            if batch.is_empty() {
                break;
            }
            batches.push(batch);
        }
        self.done = batches.len() < concurrency || failed.is_some();

        let bulk = &*self.bulk;
        let results = if batches.len() > 1 {
            run_concurrently(bulk, batches, &self.handle, all)
        } else {
            let mut results = vec![];
            for batch in batches {
                let mut collected = all.similar();
                let halted = in_batch_span(bulk, || (self.handle)(bulk, batch, &mut collected));
                results.push((collected, halted));
            }
            results
        };
        for (collected, halted) in results {
            let batch_failed = collected.error_count > 0;
            all.append(collected);
            halted?;
            if batch_failed && bulk.stops_after_batch() {
                self.done = true;
                return Ok(());
            }
            if let Err(halt) = check_transaction() {
                self.done = true;
                return if batch_failed { Ok(()) } else { Err(halt) };
            }
        }
        if let Some(error) = failed {
            all.error(bulk.fail(crate::error::to_error_class(error))?);
        }
        Ok(())
    }
}
fn concurrency(bulk: &Bulk) -> usize {
    match bulk.opts.max_concurrency {
        Some(limit) if limit > 1 && can(bulk.resource, Feature::AsyncEngine) => limit,
        _ => 1,
    }
}
fn in_batch_span<T>(bulk: &Bulk, f: impl FnOnce() -> T) -> T {
    let Some(domain) = bulk.domain else { return f() };
    let (resource, action) = (bulk.resource, &bulk.action);
    crate::tracer::span(
        &bulk.opts.tracer,
        SpanType::BulkBatch,
        || domain.span_name(resource, action.name),
        || writing::action_metadata(resource, domain, action, &bulk.opts),
        f,
    )
}
fn run_concurrently<I: Send>(
    bulk: &Bulk,
    batches: Vec<Vec<Indexed<I>>>,
    handle: &(impl Fn(&Bulk, Vec<Indexed<I>>, &mut Collected) -> Result<(), Halt> + Sync),
    all: &Collected,
) -> Vec<(Collected, Result<(), Halt>)> {
    let limit = batches.len();
    let mut jobs: Vec<Box<dyn FnOnce() -> (Collected, Result<(), Halt>) + Send + '_>> = vec![];
    for batch in batches {
        let mut collected = all.similar();
        jobs.push(Box::new(move || {
            // Nested actions leave their notifications to this thread.
            let queued = helpers::take_queued_notifications();
            let held = HeldNotifications::start();
            let halted = in_batch_span(bulk, || handle(bulk, batch, &mut collected));
            collected.notify(helpers::take_queued_notifications());
            drop(held);
            helpers::restore_queued_notifications(queued);
            (collected, halted)
        }));
    }
    crate::process::run_all(jobs, Some(limit), &bulk.opts.tracer)
}

/// Runs the changes, authorizes, and writes a batch of changesets.
pub(crate) fn handle_batch(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    out: &mut Collected,
) -> Result<(), Halt> {
    let Applied { mut batch, changes, returns_records, in_order } =
        changes::run_action_changes(bulk, batch);
    if bulk.kind != Kind::Create {
        batch = authorize(bulk, batch);
    }
    if !in_order {
        batch.sort_by_key(|changeset| bulk.position(changeset).map(|p| p.index));
    }
    if bulk.kind == Kind::Create {
        let required =
            batch.into_iter().map(|changeset| create::require_input(changeset, &bulk.action));
        batch = authorize(bulk, required.collect());
    }

    // Changesets with hooks around the whole action run on their own.
    let mut halted = None;
    let (batch, singles) = helpers::split_and_run_simple(
        batch,
        &bulk.action,
        &bulk.opts,
        &changes,
        &bulk.steps,
        bulk.kind.position(),
        |changeset| match halted {
            Some(_) => vec![],
            // A hook replaced the error that ended the transaction.
            None if is_rolled_back() => vec![],
            None => match run_single(bulk, changeset, out) {
                Ok(result) => vec![result],
                Err(halt) => {
                    halted = Some(halt);
                    vec![]
                }
            },
        },
    );
    if let Some(halt) = halted {
        return Err(halt);
    }
    if let Err(halt) = check_transaction() {
        // A transaction around the bulk action does not report the error itself.
        let errors: Vec<AshError> = singles.into_iter().filter_map(Result::err).collect();
        if errors.is_empty() {
            return Err(halt);
        }
        errors.into_iter().for_each(|error| out.error(error));
        return Ok(());
    }

    let mut outcomes = vec![];
    let mut valid = Vec::with_capacity(batch.len());
    for changeset in batch {
        let changeset = refuse_unauthorized_insert(bulk, changeset);
        if changeset.valid {
            valid.push(changeset);
            continue;
        }
        // The hooks may turn the error into a success, so they run before deciding to stop.
        let result = match changeset.run_after_transactions(Err(writing::invalid(&changeset))) {
            Err(error) => {
                bulk.fail(match bulk.kind {
                    Kind::Create => results::at_index(bulk, error.clone(), &changeset),
                    _ => error.clone(),
                })?;
                Err(error)
            }
            ok => ok,
        };
        outcomes.push(Outcome { result, changeset, hooks_done: true });
    }
    if valid.is_empty() {
        results::process(bulk, outcomes, out)?;
    } else {
        let (written, held) = write_in_transaction(bulk, valid, &changes, returns_records, out)?;
        outcomes.extend(written);
        // Hooks after the transaction run before anybody hears of what happened in it.
        let processed = results::process(bulk, outcomes, out);
        send_held(bulk, held)?;
        processed?;
    }
    for single in singles {
        match single {
            Ok(record) => out.record(record),
            Err(error) => out.error(error),
        }
    }
    Ok(())
}

fn authorize(bulk: &Bulk, batch: Vec<Changeset>) -> Vec<Changeset> {
    let opts = &bulk.opts;
    let how = action_opts(false);
    // Without a transaction to run checks in, they run right away.
    let without_transaction =
        bulk.kind != Kind::Create && bulk.transaction() == BulkTransaction::None;
    let authorize = |mut changeset: Changeset| {
        changeset.private.without_transaction = without_transaction;
        if changeset.valid { writing::authorize(changeset, opts, how.clone()) } else { changeset }
    };
    batch.into_iter().map(authorize).collect()
}

/// A create that is authorized by looking at the inserted record needs a transaction to roll it back.
/// Without one, it must not be inserted in the first place.
fn refuse_unauthorized_insert(bulk: &Bulk, changeset: Changeset) -> Changeset {
    let resource = bulk.resource;
    let has_transaction = || {
        data_layer::in_transaction(resource)
            || bulk.transaction() == BulkTransaction::Batch && can(resource, Feature::Transact)
    };
    if bulk.kind == Kind::Create && !changeset.authorize_results.is_empty() && !has_transaction() {
        let error = crate::can::cannot_filter_creates(resource, Some(bulk.action.name));
        return changeset.add_error(error);
    }
    changeset
}

fn run_single(
    bulk: &Bulk,
    changeset: Changeset,
    out: &mut Collected,
) -> Result<Result<Record>, Halt> {
    let position = bulk.position(&changeset);
    let mut opts = bulk.opts.clone();
    opts.return_destroyed = Some(bulk.returns_records());
    opts.atomic_upgrade = Some(false);
    opts.context = None;
    if bulk.kind != Kind::Create && bulk.runs_in_one_transaction() {
        opts.return_notifications = Some(bulk.notifies());
    }
    let result = match bulk.kind {
        Kind::Create => create::run(changeset.clone(), &bulk.action, opts),
        Kind::Update => update::run(changeset.clone(), &bulk.action, opts),
        Kind::Destroy => crate::actions::destroy::run(changeset.clone(), &bulk.action, opts),
    };
    match result {
        Ok((mut record, notifications)) => {
            // Updates and destroys only remember the successes of batches.
            out.any_success |= bulk.kind == Kind::Create;
            out.notify(notifications);
            if let Some(position) = position {
                record.put_metadata(results::index_metadata(bulk.kind), position.index);
            }
            Ok(Ok(record))
        }
        Err(error) => {
            let error = if bulk.kind == Kind::Create {
                results::at_index(bulk, error, &changeset)
            } else {
                error
            };
            bulk.fail(error).map(Err)
        }
    }
}

/// Writes a batch in a transaction of its own, when the options and the data layer allow it.
/// When it is rolled back, all of its changesets failed. Also returns what holds back the
/// notifications of nested actions, see [`send_held`].
fn write_in_transaction(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    changes: &changes::ChangeMap,
    returns_records: bool,
    out: &mut Collected,
) -> Result<(Vec<Outcome>, HeldNotifications), Halt> {
    if bulk.transaction() != BulkTransaction::Batch || !can(bulk.resource, Feature::Transact) {
        let has_deadline =
            data_layer::has_deadlines(bulk.resource) && !crate::process::in_transaction();
        let timeout = bulk.opts.timeout.filter(|_| has_deadline);
        let name = format!("{:?}.{}", bulk.resource, bulk.action.name);
        let outcomes = crate::process::with_deadline(timeout, &name, || {
            write_batch(bulk, batch, changes, returns_records, out)
        })?;
        return Ok((outcomes, HeldNotifications::none()));
    }
    let reason = bulk.transaction_reason(data_layer_context(batch.first()));
    let mut held = match bulk.notifies() {
        true => HeldNotifications::start(),
        false => HeldNotifications::none(),
    };
    let notified = out.notified();
    let result =
        data_layer::transaction(&bulk.transaction_resources(), bulk.opts.timeout, &reason, || {
            write_batch(bulk, batch.clone(), changes, returns_records, out)
        });
    if result.is_err() {
        // They describe things that were rolled back.
        held.forget();
        out.forget_notifications_after(notified);
    }
    match result {
        Ok(outcomes) => Ok((outcomes, held)),
        Err(Halt::RollBack(error)) => {
            let failed = |changeset| Outcome::new(Err(error.clone()), changeset);
            Ok((batch.into_iter().map(failed).collect(), held))
        }
        Err(halt) => {
            send_held(bulk, held)?;
            Err(halt)
        }
    }
}
/// Sends the notifications of nested actions, unless another action around this one does it.
fn send_held(bulk: &Bulk, held: HeldNotifications) -> Result<(), Halt> {
    let outermost = held.outermost;
    drop(held);
    if outermost {
        let nested = helpers::take_queued_notifications();
        let unsent = crate::notifier::notify(nested);
        helpers::warn_missed(bulk.resource, &bulk.action, &unsent).map_err(Halt::Stop)?;
    }
    Ok(())
}

/// Runs everything that happens inside of the transaction.
fn write_batch(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    changes: &changes::ChangeMap,
    returns_records: bool,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let has_hooks = |changeset: &Changeset| {
        !changeset.after_action.is_empty()
            || !changeset.after_transaction.is_empty()
            || !changeset.authorize_results.is_empty()
    };
    let returns_records =
        returns_records || bulk.returns_records() || bulk.notifies() || batch.iter().any(has_hooks);
    let (batch, refused) = recheck_before_hooks(bulk, batch, changes)?;
    let batch = changes::before_batch(bulk, batch, changes, out)?;
    let mut outcomes = match bulk.kind {
        Kind::Create => create::bulk::write(bulk, batch, returns_records, out)?,
        _ => update::bulk::write(bulk, batch, returns_records, out)?,
    };
    outcomes.extend(refused);
    let outcomes = run_after_actions(bulk, outcomes, out)?;
    changes::after_batch(bulk, outcomes, changes, out)
}

/// Locks the records of a batch, and looks whether they may still be written, if anything runs before
/// that.
fn recheck_before_hooks(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    changes: &changes::ChangeMap,
) -> Result<(Vec<Changeset>, Vec<Outcome>), Halt> {
    let of_batch = changes::has_before_batch(bulk, changes);
    let mut allowed = Vec::with_capacity(batch.len());
    let mut refused = vec![];
    for changeset in batch {
        let was_valid = changeset.valid;
        let changeset = crate::can::recheck::before_hooks(changeset, of_batch);
        if was_valid && !changeset.valid {
            let error = bulk.fail(writing::invalid(&changeset))?;
            refused.push(Outcome::new(Err(error), changeset));
        } else {
            allowed.push(changeset);
        }
    }
    Ok((allowed, refused))
}

/// Manages relationships and runs the after action hooks of every record that was written.
fn run_after_actions(
    bulk: &Bulk,
    outcomes: Vec<Outcome>,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let mut finished = Vec::with_capacity(outcomes.len());
    for Outcome { result, changeset, hooks_done } in outcomes {
        let record = match result {
            Ok(record) if !hooks_done => record,
            result => {
                finished.push(Outcome { result, changeset, hooks_done });
                continue;
            }
        };
        let metadata = record.metadata.clone();
        let upserting = bulk.kind == Kind::Create && changeset.private.upsert;
        let managed =
            writing::manage_relationships(record.into(), &changeset, &bulk.opts, upserting)
                .and_then(|managed| {
                    let subject = changeset.clone();
                    out.notify(managed.notifications);
                    subject.run_after_actions(managed.record, vec![])
                });
        check_transaction()?;
        finished.push(match managed {
            Ok(mut done) => {
                out.notify(done.notifications);
                if bulk.kind != Kind::Create {
                    done.record.metadata = done.record.metadata.merge(metadata);
                }
                Outcome::new(Ok(done.record), done.changeset)
            }
            Err(error) => Outcome::new(Err(bulk.roll_back(error)?), changeset),
        });
    }
    Ok(finished)
}

impl Bulk {
    /// Rolls back when there is something to roll back. Unlike [`Bulk::fail`] this does not stop:
    /// the after transaction hooks may still turn the error into a success.
    fn roll_back(&self, error: AshError) -> Result<AshError, Halt> {
        if self.rolls_back() && data_layer::in_transaction(self.resource) {
            return Err(Halt::RollBack(data_layer::rollback(self.resource, error)));
        }
        Ok(error)
    }
}

/// Prepares the changesets of a batch for the data layer: runs their before action hooks, in between
/// of `prepare` and `finish`, and sets up their `belongs_to` relationships. Returns the ones that are
/// ready, and those that failed.
pub(crate) fn before_actions(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    out: &mut Collected,
    prepare: impl Fn(Changeset) -> Changeset,
    finish: impl Fn(Changeset) -> Changeset,
) -> Result<(Vec<Changeset>, Vec<Outcome>), Halt> {
    let mut ready = Vec::with_capacity(batch.len());
    let mut failed = vec![];
    for mut changeset in batch {
        if changeset.valid {
            changeset = prepare(changeset);
        }
        if changeset.valid {
            let (after, notifications) = changeset.run_before_actions();
            changeset = after;
            check_transaction()?;
            // This also ends a transaction around an action that does not use one itself.
            if !changeset.valid
                && bulk.kind != Kind::Create
                && bulk.opts.rollback_on_error.unwrap_or(true)
                && data_layer::in_transaction(bulk.resource)
            {
                let error = writing::invalid(&changeset);
                return Err(Halt::RollBack(data_layer::rollback(bulk.resource, error)));
            }
            out.notify(notifications);
            if changeset.valid {
                changeset = finish(changeset);
            }
        }
        if changeset.valid && !changeset.relationships.is_empty() {
            let before = changeset.clone();
            changeset = match managed::setup_belongs_to(changeset, &bulk.opts) {
                Ok((changeset, notifications)) => {
                    out.notify(notifications);
                    changeset
                }
                Err(error) => before.add_error(error),
            };
            check_transaction()?;
        }
        if changeset.valid && changeset.action_type == ActionType::Create {
            changeset = managed::validate_required_belongs_to(changeset, true);
        }
        if changeset.valid {
            ready.push(changeset);
        } else {
            failed.push(Outcome::new(Err(writing::invalid(&changeset)), changeset));
        }
    }
    Ok((ready, failed))
}

/// Groups changesets that can be written by the same statement, in order of their first member.
pub(crate) fn group_by_statement(batch: Vec<Changeset>) -> Vec<Vec<Changeset>> {
    let mut groups: Vec<Vec<Changeset>> = vec![];
    for changeset in batch {
        let same = |group: &&mut Vec<Changeset>| {
            let other = &group[0];
            other.atomics == changeset.atomics
                && other.create_atomics == changeset.create_atomics
                && other.filter == changeset.filter
        };
        match groups.iter_mut().rev().find(same) {
            Some(group) => group.push(changeset),
            None => groups.push(vec![changeset]),
        }
    }
    groups
}
