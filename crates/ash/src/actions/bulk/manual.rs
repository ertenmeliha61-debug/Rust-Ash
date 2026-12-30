//! Manual actions as part of a bulk action.

use super::{Bulk, Collected, Halt, Outcome, results};
use crate::actions::writing;
use crate::data_layer::memory::put_bulk_metadata;
use crate::resource::manual::{ManualBulkResult, ManualContext, ManualResult};
use crate::{AshError, Changeset, Opts, Result};

/// The implementation of a manual action, for one record and for many.
pub(crate) struct ManualWrite<'a> {
    pub single: &'a dyn Fn(&Changeset, &ManualContext) -> Result<ManualResult>,
    /// Only when the implementation has one.
    pub many: Option<&'a dyn Fn(Vec<Changeset>, &ManualContext) -> Vec<ManualBulkResult>>,
}

/// Runs a manual action on a batch. Errors do not end the transaction, so that what else was written
/// stays, and the after transaction hooks have a chance to replace them.
pub(crate) fn write(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    returns_records: bool,
    manual: ManualWrite<'_>,
    adjust: impl Fn(&mut ManualContext),
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let Some(first) = batch.first() else { return Ok(vec![]) };
    let mut context = writing::manual_context(first, &bulk.opts);
    context.base.bulk = true;
    context.base.tenant = bulk.opts.tenant.clone();
    context.select = bulk.opts.select.clone().unwrap_or_default();
    context.return_records = returns_records;
    context.return_destroyed = returns_records;
    context.return_errors = bulk.returns_errors();
    context.batch_size = bulk.opts.batch_size.unwrap_or(super::DEFAULT_BATCH_SIZE);
    adjust(&mut context);

    let Some(many) = manual.many else {
        let mut outcomes = vec![];
        for changeset in batch {
            let result = (manual.single)(&changeset, &context)
                .and_then(|result| writing::check_manual_result(result, &changeset, &bulk.action));
            outcomes.push(match result {
                Ok(ManualResult { mut record, notifications }) => {
                    out.notify(notifications);
                    put_bulk_metadata(&mut record, &changeset);
                    Outcome::new(Ok(record), changeset)
                }
                Err(error) => Outcome::new(Err(error), changeset),
            });
        }
        return Ok(outcomes);
    };

    let results = many(batch.clone(), &context);
    let changesets = results::Changesets::new(bulk.kind, batch.clone());
    let mut outcomes = vec![];
    let mut records = vec![];
    for result in results {
        match result {
            ManualBulkResult::Record(ManualResult { record, notifications }) => {
                out.notify(notifications);
                records.push(record);
            }
            ManualBulkResult::Ok | ManualBulkResult::Notifications(_) if bulk.returns_records() => {
                let error = AshError::framework(format!(
                    "the manual implementation of {:?}.{} returned a result without a record when `return_records?` is true",
                    bulk.resource, bulk.action.name
                ));
                return Err(Halt::RollBack(error));
            }
            ManualBulkResult::Ok => out.any_success = true,
            ManualBulkResult::Notifications(notifications) => {
                out.any_success = true;
                out.notify(notifications);
            }
            // An error does not say which changeset it is about, so all of them failed.
            ManualBulkResult::Error(error) => {
                let failed =
                    |changeset: &Changeset| Outcome::new(Err(error.clone()), changeset.clone());
                outcomes.extend(batch.iter().map(failed));
            }
        }
    }
    let mut written: Vec<Outcome> = changesets
        .pair(records)?
        .into_iter()
        .map(|(record, changeset)| Outcome::new(Ok(record), changeset))
        .collect();
    written.extend(outcomes);
    Ok(written)
}
/// Manual actions are run with one record at a time when they do not implement more.
pub(crate) fn handles_batches(opts: &Opts, supported: bool) -> usize {
    if supported { opts.batch_size.unwrap_or(super::DEFAULT_BATCH_SIZE) } else { 1 }
}
