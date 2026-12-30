//! How the caller gets the results of a bulk action: all at once, or while the action runs.

use super::engine::Indexed;
use super::{
    Batches, Bulk, Collected, Halt, Kind, Nested, failure_for, finish_transaction,
    send_notifications,
};
use crate::bulk::BulkStream;
use crate::config::{LogLevel, log};
use crate::data_layer;
use crate::error::to_error_class;
use crate::opts::BulkTransaction;
use crate::resource::change::BatchItem;
use crate::{AshError, BulkResult, Map, Opts, Record, Result};

/// What a bulk action returns.
pub(crate) trait Delivery: Sized {
    /// The action did everything already.
    fn done(result: BulkResult) -> Self;
    /// The action found out that it can not run.
    fn failed(error: AshError, opts: &Opts) -> Result<Self>;
    /// The action still has to go through its input.
    fn of<I, R, H>(batches: Batches<R, H>) -> Result<Self>
    where
        I: Send + 'static,
        R: Iterator<Item = Result<I>> + Send + 'static,
        H: Fn(&Bulk, Vec<Indexed<I>>, &mut Collected) -> Result<(), Halt> + Send + Sync + 'static;
}
impl Delivery for BulkResult {
    fn done(result: BulkResult) -> Self {
        result
    }
    fn failed(error: AshError, opts: &Opts) -> Result<Self> {
        Ok(failure_for(to_error_class(error), opts))
    }
    fn of<I, R, H>(batches: Batches<R, H>) -> Result<Self>
    where
        I: Send + 'static,
        R: Iterator<Item = Result<I>> + Send + 'static,
        H: Fn(&Bulk, Vec<Indexed<I>>, &mut Collected) -> Result<(), Halt> + Send + Sync + 'static,
    {
        batches.finish()
    }
}
impl Delivery for BulkStream<'static> {
    fn done(result: BulkResult) -> Self {
        BulkStream::new(std::iter::once(items(result)))
    }
    fn failed(error: AshError, _: &Opts) -> Result<Self> {
        Err(error)
    }
    fn of<I, R, H>(batches: Batches<R, H>) -> Result<Self>
    where
        I: Send + 'static,
        R: Iterator<Item = Result<I>> + Send + 'static,
        H: Fn(&Bulk, Vec<Indexed<I>>, &mut Collected) -> Result<(), Halt> + Send + Sync + 'static,
    {
        Ok(batches.stream())
    }
}

impl<I, R, H> Batches<R, H>
where
    I: Send,
    R: Iterator<Item = Result<I>>,
    H: Fn(&Bulk, Vec<Indexed<I>>, &mut Collected) -> Result<(), Halt> + Sync,
{
    /// Goes through all batches, in a single transaction when the options say so.
    pub fn finish(self) -> Result<BulkResult> {
        let bulk = self.bulk.clone();
        let finish = |collected: Collected| {
            collected.with_crumb(&bulk.crumb()).into_result(bulk.kind, &bulk.opts)
        };
        if !bulk.runs_in_one_transaction() {
            return Ok(send_notifications(finish(self.run()?), &bulk.opts));
        }
        let mut once = Some(self);
        let nested = if bulk.kind == Kind::Create { Nested::First } else { Nested::Last };
        finish_transaction(bulk.resource, &bulk.action, &bulk.opts, nested, || {
            data_layer::transaction(
                &bulk.transaction_resources(),
                bulk.opts.timeout,
                &bulk.transaction_reason(Map::new()),
                || {
                    let batches = once
                        .take()
                        .ok_or_else(|| AshError::framework("the transaction ran twice"))?;
                    Ok(finish(batches.run()?))
                },
            )
        })
    }
    /// Goes through the batches when their results are asked for.
    pub fn stream<'a>(mut self) -> BulkStream<'a>
    where
        I: 'a,
        R: Send + 'a,
        H: Send + 'a,
    {
        BulkStream::new(std::iter::from_fn(move || {
            let round = self.next()?;
            let (kind, opts) = (self.bulk.kind, &self.bulk.opts);
            Some(items(send_notifications(round.into_result(kind, opts), opts)))
        }))
    }
}
fn items(result: BulkResult) -> Vec<BatchItem<Record>> {
    let records = result.records.into_iter().flatten().map(BatchItem::Ok);
    let errors = result.errors.into_iter().flatten().map(BatchItem::Error);
    let notifications = result.notifications.into_iter().flatten().map(BatchItem::Notification);
    records.chain(errors).chain(notifications).collect()
}

/// The options for a bulk action whose results are streamed. Errors are part of the stream, and it is
/// up to the caller to stop at one.
pub(crate) fn stream_options(mut opts: Opts) -> Result<Opts> {
    if opts.transaction == Some(BulkTransaction::All) {
        return Err(AshError::framework(
            "Cannot specify `transaction: :all` and stream the results together",
        ));
    }
    if Opts::is_true(opts.sorted) {
        return Err(AshError::framework(
            "Cannot specify `sorted?: true` and stream the results together",
        ));
    }
    let returned =
        [opts.return_notifications, opts.return_records, opts.return_errors, opts.return_nothing];
    if !returned.into_iter().any(Opts::is_true) {
        log(
            LogLevel::Warn,
            "The results of a bulk action are streamed, but no `return_*` options were set.\n\
             You probably want to set `return_notifications`, `return_records`, or `return_errors` \
             as well.\nTo disable this message, set `return_nothing`.",
        );
    }
    opts.return_errors = Some(true);
    opts.stop_on_error = Some(false);
    Ok(opts)
}
