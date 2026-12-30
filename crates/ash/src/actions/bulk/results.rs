//! What happens to the results of a batch after its transaction.

use super::{Bulk, Collected, Halt, Kind, Outcome, check_transaction};
use crate::actions::helpers;
use crate::resource::ActionType;
use crate::tracer::panic_message;
use crate::{AshError, Atom, Changeset, Opts, Query, Record, Resource, Result, Value, atom};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The key in the metadata of a record for its position in a bulk action.
pub(crate) fn index_metadata(kind: Kind) -> Atom {
    match kind {
        Kind::Create => atom!("bulk_create_index"),
        Kind::Update => atom!("bulk_update_index"),
        Kind::Destroy => atom!("bulk_destroy_index"),
    }
}
fn reference_metadata() -> Atom {
    atom!("bulk_action_ref")
}

/// Finds the changesets that records belong to.
pub(crate) struct Changesets {
    kind: Kind,
    by_reference: HashMap<u64, Changeset>,
    by_index: HashMap<usize, u64>,
    /// In order, for data layers that do not say what their records belong to.
    references: Vec<u64>,
}
impl Changesets {
    pub fn new(kind: Kind, batch: Vec<Changeset>) -> Self {
        let mut found = Changesets {
            kind,
            by_reference: HashMap::with_capacity(batch.len()),
            by_index: HashMap::with_capacity(batch.len()),
            references: Vec::with_capacity(batch.len()),
        };
        for changeset in batch {
            let position = kind.position()(&changeset.private).unwrap_or_default();
            found.by_index.insert(position.index, position.reference);
            found.references.push(position.reference);
            found.by_reference.insert(position.reference, changeset);
        }
        found
    }
    /// Pairs records with their changesets. Records of unknown origin are paired in order when
    /// there is one for each changeset.
    pub fn pair(&self, records: Vec<Record>) -> Result<Vec<(Record, Changeset)>> {
        let in_order = records.len() == self.references.len();
        let pair = |(at, record): (usize, Record)| {
            let reference =
                self.reference_of(&record).or_else(|| in_order.then(|| self.references[at]));
            let changeset = reference.and_then(|r| self.by_reference.get(&r)).cloned();
            changeset.map(|changeset| (record, changeset)).ok_or_else(|| {
                AshError::framework("Bulk operation: Could not find changeset for loaded record.")
            })
        };
        records.into_iter().enumerate().map(pair).collect()
    }
    fn reference_of(&self, record: &Record) -> Option<u64> {
        let number = |key: Atom| {
            let value = record.get_metadata(key).and_then(Value::as_int);
            value.and_then(|value| u64::try_from(value).ok())
        };
        number(reference_metadata()).filter(|r| self.by_reference.contains_key(r)).or_else(|| {
            let index = number(index_metadata(self.kind))?;
            self.by_index.get(&usize::try_from(index).ok()?).copied()
        })
    }
}

/// Says which input an error is about.
pub(super) fn at_index(bulk: &Bulk, error: AshError, changeset: &Changeset) -> AshError {
    match bulk.position(changeset) {
        Some(position) => error.at_path(&[Value::from(position.index)]),
        None => error,
    }
}

/// Runs the after transaction hooks, loads what was asked for, and creates notifications.
pub(crate) fn process(
    bulk: &Bulk,
    outcomes: Vec<Outcome>,
    out: &mut Collected,
) -> Result<(), Halt> {
    let keep = bulk.returns_records() || bulk.notifies();
    let mut written: Vec<(Record, Changeset)> = vec![];
    let mut errors = vec![];
    for Outcome { result, changeset, hooks_done } in outcomes {
        let result = if hooks_done { result } else { finish(&changeset, result) };
        check_transaction()?;
        match result {
            Ok(mut record) => {
                out.any_success = true;
                if keep {
                    mark(bulk, &mut record, &changeset);
                    written.push((record, changeset));
                }
            }
            Err(error) => {
                let error = at_index(bulk, error, &changeset);
                errors.push(if hooks_done { error } else { bulk.fail(error)? });
            }
        }
    }

    let (records, changesets): (Vec<Record>, Vec<Changeset>) = written.into_iter().unzip();
    match load(bulk, records) {
        Ok(records) => {
            let complete = records.len() == changesets.len();
            let mut kept = Vec::with_capacity(records.len());
            for (at, record) in records.into_iter().enumerate() {
                if is_missing(&record) {
                    continue;
                }
                if bulk.notifies() && complete {
                    let notification = helpers::resource_notification(
                        &changesets[at],
                        Some(record.clone()),
                        &bulk.opts,
                    );
                    out.notify([notification]);
                }
                kept.push(record);
            }
            if bulk.kind != Kind::Create {
                helpers::select(&mut kept, bulk.resource, bulk.base.select.as_deref());
            }
            kept.into_iter().for_each(|record| out.record(record));
        }
        Err(error) => errors.push(bulk.fail(error)?),
    }
    errors.into_iter().for_each(|error| out.error(error));
    Ok(())
}
/// Runs the after transaction hooks. The record was already committed, so when a hook panics this is
/// an error of this one record, and does not take the results of the others with it.
fn finish(changeset: &Changeset, result: Result<Record>) -> Result<Record> {
    let run = || changeset.run_after_transactions(result);
    let result = catch_unwind(AssertUnwindSafe(run))
        .unwrap_or_else(|panic| Err(AshError::unknown(panic_message(&*panic))));
    match crate::process::rollback_error(changeset.resource) {
        Some(error) => result.and(Err(error)),
        None => result,
    }
}
fn mark(bulk: &Bulk, record: &mut Record, changeset: &Changeset) {
    if let Some(position) = bulk.position(changeset) {
        record.metadata.put(index_metadata(bulk.kind), position.index);
    }
    record.metadata.0.remove(&Value::Atom(reference_metadata()));
    if bulk.kind != Kind::Create {
        if let Some(tenant) = &changeset.to_tenant {
            record.metadata.put(atom!("tenant"), tenant.clone());
        }
        let as_of = changeset.as_of.as_ref();
        helpers::put_write_as_of(&mut record.metadata, changeset.resource, as_of);
    }
}
/// Loading found out that the record does not exist any more.
fn is_missing(record: &Record) -> bool {
    record
        .get_metadata(atom!("private"))
        .is_some_and(|private| private.field(atom!("missing_from_data_layer")).is_truthy())
}

fn load(bulk: &Bulk, records: Vec<Record>) -> Result<Vec<Record>> {
    let mut base = bulk.base.clone();
    if bulk.kind == Kind::Create {
        base.private.just_created_by_action = Some(bulk.action.name);
    }
    reload(records, bulk.resource, &base, &bulk.opts, bulk.kind == Kind::Destroy)
}

/// Loads on records that were written: their attributes, so that field policies apply to them, and
/// the load statement of the changeset. `lazy` keeps what was loaded before the write.
pub(crate) fn reload(
    records: Vec<Record>,
    resource: Resource,
    changeset: &Changeset,
    opts: &Opts,
    lazy: bool,
) -> Result<Vec<Record>> {
    if records.is_empty() {
        return Ok(records);
    }
    let mut load_opts = Opts::new().reuse_values(true);
    load_opts.actor = opts.actor.clone();
    load_opts.tenant = opts.tenant.clone();
    load_opts.authorize = opts.authorize;
    load_opts.tracer = opts.tracer.clone();
    load_opts.domain = changeset.domain;

    let select = helpers::written_records_select(resource, &records, changeset.select.as_deref());
    let held = select.iter().all(|name| helpers::is_selected(&records[0], *name, true));
    let restricted = opts.authorize == Some(true) && !resource.authorizers().is_empty();
    let mut hidden = vec![];
    let mut records = if held && !restricted && !prepares_reads(resource) {
        records
    } else {
        let query = Query::new(resource).load(select.clone());
        let query = helpers::with_reload_context(query, changeset);
        let mut checked = crate::load_query(records.clone(), query, load_opts.clone())?;
        hidden = unhide(&mut checked, &records, &select);
        checked
    };

    let action = changeset.action.as_ref();
    let notifiers = action
        .and_then(|a| crate::notifier::notifier_calculation_query(resource, a, &changeset.context));
    if !changeset.load.is_empty() || notifiers.is_some() {
        let mut query = Query::new(resource).load(changeset.load.clone());
        if let Some(notifiers) = notifiers {
            query.calculations.extend(notifiers.calculations);
        }
        let query = helpers::with_reload_context(query, changeset);
        load_opts.lazy = lazy.then_some(true);
        records = crate::load_query(records, query, load_opts)?;
    }
    for (record, hidden) in records.iter_mut().zip(hidden) {
        record.fields.extend(hidden);
    }
    Ok(records)
}
/// Whether the primary read action does something with its query, so that it can refuse to load the
/// records, or load more on them.
fn prepares_reads(resource: Resource) -> bool {
    let read = ActionType::Read;
    resource.primary_action(read).is_some_and(|action| !action.steps.is_empty())
        || resource.preparations(read).next().is_some()
        || resource.validations(read).next().is_some()
}
/// Gives records the values back that are hidden from the actor, since calculations and
/// relationships may need them. Returns what has to replace them again.
fn unhide(checked: &mut [Record], written: &[Record], fields: &[Atom]) -> Vec<Vec<(Atom, Value)>> {
    let of_record = |(checked, written): (&mut Record, &Record)| {
        let mut hidden = vec![];
        for name in fields {
            if let Some(value) = checked.fields.get_mut(name)
                && value.is_forbidden_field()
            {
                hidden.push((*name, std::mem::replace(value, written.value(*name))));
            }
        }
        hidden
    };
    checked.iter_mut().zip(written).map(of_record).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changeset::BulkPosition;
    use crate::resource::ResourceDsl;

    /// Data layers can name the changeset of a record in several ways, or not at all.
    #[test]
    fn records_belong_to_changesets() {
        let resource = ResourceDsl::new("BulkResults.Item")
            .tap(|dsl| dsl.require_primary_key = false)
            .build()
            .unwrap();
        for kind in [Kind::Create, Kind::Update, Kind::Destroy] {
            let batch = (0..3).map(|index| {
                let mut changeset = Changeset::new(resource);
                let position = Some(BulkPosition { index, reference: index as u64 + 10 });
                match kind {
                    Kind::Create => changeset.private.bulk_create = position,
                    Kind::Update => changeset.private.bulk_update = position,
                    Kind::Destroy => changeset.private.bulk_destroy = position,
                }
                changeset
            });
            let changesets = Changesets::new(kind, batch.collect());
            let find = |marks: &[&[(Atom, i64)]]| {
                let records = marks.iter().map(|marks| {
                    let mut record = Record::new(resource);
                    marks.iter().for_each(|(key, value)| {
                        record.put_metadata(*key, *value);
                    });
                    record
                });
                let pairs = changesets.pair(records.collect())?;
                let index =
                    |changeset: &Changeset| kind.position()(&changeset.private).unwrap().index;
                Ok::<_, AshError>(pairs.iter().map(|(_, c)| index(c)).collect::<Vec<_>>())
            };
            let (reference, index) = (reference_metadata(), index_metadata(kind));
            assert_eq!(find(&[&[(reference, 12)], &[(reference, 10)]]).unwrap(), [2, 0]);
            assert_eq!(find(&[&[(index, 2)], &[(index, 1)]]).unwrap(), [2, 1]);
            assert_eq!(find(&[&[(reference, 11), (index, 0)]]).unwrap(), [1]);
            // The reference is from another action
            assert_eq!(find(&[&[(reference, 99), (index, 0)]]).unwrap(), [0]);
            assert_eq!(find(&[&[], &[], &[]]).unwrap(), [0, 1, 2]);
            let error = find(&[&[], &[]]).unwrap_err().to_string();
            assert!(error.contains("Could not find changeset"), "{error}");
        }
    }
}
