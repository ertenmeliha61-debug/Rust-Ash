//! Collecting the results of batches.

use super::{Bulk, Halt, Kind, helpers, notifies, results, returns_errors};
use crate::bulk::BulkStatus;
use crate::notifier::Notification;
use crate::{AshError, Atom, BulkResult, Opts, Record, Resource, Result};

/// The results so far. Only what the caller wants to have is kept.
#[derive(Default)]
pub(crate) struct Collected {
    pub any_success: bool,
    pub records: Vec<Record>,
    pub errors: Vec<AshError>,
    pub error_count: usize,
    /// In groups. The latest group comes first in the result.
    notifications: Vec<Vec<Notification>>,
    /// An error stopped the action.
    stopped: bool,
    keep_records: bool,
    keep_errors: bool,
    keep_notifications: bool,
}
impl Collected {
    pub fn new(opts: &Opts) -> Self {
        Collected {
            keep_records: Opts::is_true(opts.return_records),
            keep_errors: returns_errors(opts),
            keep_notifications: notifies(opts),
            ..Default::default()
        }
    }
    /// An empty one with the same settings.
    pub fn similar(&self) -> Self {
        Collected {
            keep_records: self.keep_records,
            keep_errors: self.keep_errors,
            keep_notifications: self.keep_notifications,
            ..Default::default()
        }
    }
    pub fn record(&mut self, record: Record) {
        if self.keep_records {
            self.records.push(record);
        }
    }
    pub fn error(&mut self, error: AshError) {
        self.error_count += 1;
        if self.keep_errors {
            self.errors.push(error);
        }
    }
    pub fn notify(&mut self, notifications: impl IntoIterator<Item = Notification>) {
        if self.keep_notifications {
            let group: Vec<Notification> = notifications.into_iter().collect();
            if !group.is_empty() {
                self.notifications.push(group);
            }
        }
    }
    /// The number of groups of notifications, for [`Collected::forget_notifications_after`].
    pub fn notified(&self) -> usize {
        self.notifications.len()
    }
    pub fn forget_notifications_after(&mut self, groups: usize) {
        self.notifications.truncate(groups);
    }
    pub fn append(&mut self, other: Collected) {
        self.any_success |= other.any_success;
        self.records.extend(other.records);
        self.errors.extend(other.errors);
        self.error_count += other.error_count;
        self.notifications.extend(other.notifications);
    }
    /// Says where the errors come from, unless it was an error that stopped the action.
    pub fn with_crumb(mut self, crumb: &str) -> Self {
        if !self.stopped {
            let errors = self.errors.into_iter();
            self.errors = errors.map(|error| error.bread_crumb(crumb)).collect();
        }
        self
    }
    /// Only the error that stopped the action is returned.
    pub fn stop(&mut self, error: AshError) {
        self.records.clear();
        self.errors.clear();
        self.error_count = 0;
        self.error(error);
        self.stopped = true;
    }

    /// The result, before notifications are sent.
    pub fn into_result(self, kind: Kind, opts: &Opts) -> BulkResult {
        // Updates and destroys only know about successes from the records that they return.
        let any_success = match (self.stopped, kind, self.keep_records) {
            (false, _, true) => !self.records.is_empty(),
            (false, Kind::Update | Kind::Destroy, false) => false,
            _ => self.any_success,
        };
        self.into_result_with(any_success, kind, opts)
    }
    /// The result of a single statement, which knows whether it wrote any record. It always has a
    /// list of records, which is empty when they were not asked for.
    pub fn into_atomic_result(self, kind: Kind, opts: &Opts) -> BulkResult {
        let (any_success, stopped) = (self.any_success, self.stopped);
        let mut result = self.into_result_with(any_success, kind, opts);
        result.records.get_or_insert_default();
        if stopped {
            result.errors.get_or_insert_default();
        }
        result
    }
    fn into_result_with(mut self, any_success: bool, kind: Kind, opts: &Opts) -> BulkResult {
        let status = match (self.error_count, any_success) {
            (0, _) => BulkStatus::Success,
            (_, true) => BulkStatus::PartialSuccess,
            (_, false) => BulkStatus::Error,
        };
        if Opts::is_true(opts.sorted) {
            let index = results::index_metadata(kind);
            self.records.sort_by_cached_key(|record| {
                let position = record.metadata.get_atom(index).cloned();
                (position.is_none(), position)
            });
        }
        BulkResult {
            status,
            records: self.keep_records.then_some(self.records),
            errors: self.keep_errors.then_some(self.errors),
            error_count: self.error_count,
            notifications: self
                .keep_notifications
                .then(|| self.notifications.into_iter().rev().flatten().collect()),
        }
    }
}

/// Sends the notifications of a bulk action, unless the caller wants to have them. Inside of
/// another action they are left to that one.
pub(crate) fn send_notifications(mut result: BulkResult, opts: &Opts) -> BulkResult {
    if Opts::is_true(opts.return_notifications) {
        return result;
    }
    if let Some(notifications) = result.notifications.take() {
        let unsent = crate::notifier::notify(notifications);
        if helpers::started_transaction() {
            helpers::queue_notifications(unsent);
        }
    }
    result
}

/// Where the notifications of the actions inside of a bulk action are, next to its own ones.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Nested {
    First,
    Last,
}
/// Runs `f` as the outermost action, if there is none yet, so that the notifications of the actions
/// in it are held back. Afterwards they are part of the result, are sent, or are left to the
/// surrounding action. The ones that can not be sent are part of the result as well. After a
/// rollback they are dropped: the change they describe never happened.
pub(crate) fn finish_transaction(
    resource: Resource,
    action: &crate::Action,
    opts: &Opts,
    nested: Nested,
    f: impl FnOnce() -> Result<BulkResult, Halt>,
) -> Result<BulkResult> {
    let mut held = helpers::HeldNotifications::start();
    let mut result = match f() {
        Ok(result) => result,
        Err(halt) => {
            // What was queued before belongs to the actions around this one.
            held.forget();
            return Ok(failure_for(halt.into(), opts));
        }
    };
    let returned = Opts::is_true(opts.return_notifications);
    if !held.outermost {
        if !returned && let Some(notifications) = result.notifications.take() {
            helpers::queue_notifications(notifications);
        }
        return Ok(result);
    }
    let own = result.notifications.take().unwrap_or_default();
    let queued = helpers::take_queued_notifications();
    let (mut notifications, last) =
        if nested == Nested::First { (queued, own) } else { (own, queued) };
    notifications.extend(last);
    if returned {
        result.notifications = Some(notifications);
    } else if notifies(opts) {
        let unsent = crate::notifier::notify(notifications);
        helpers::warn_missed(resource, action, &unsent)?;
        result.notifications = (!unsent.is_empty()).then_some(unsent);
    }
    Ok(result)
}
/// The result of an action that could not run.
pub(crate) fn failure(error: AshError) -> BulkResult {
    BulkResult {
        status: BulkStatus::Error,
        errors: Some(vec![error]),
        records: None,
        notifications: None,
        error_count: 1,
    }
}
/// The same, with only what the options ask for.
pub(crate) fn failure_for(error: AshError, opts: &Opts) -> BulkResult {
    failure(error).only_returned(opts)
}
impl BulkResult {
    /// Has records and errors exactly when the options ask for them.
    pub(crate) fn only_returned(mut self, opts: &Opts) -> Self {
        let (records, errors) = (self.records.take(), self.errors.take());
        self.records = Opts::is_true(opts.return_records).then(|| records.unwrap_or_default());
        self.errors = returns_errors(opts).then(|| errors.unwrap_or_default());
        self
    }
}
impl Bulk {
    /// The breadcrumb of errors that are returned.
    pub fn crumb(&self) -> String {
        let verb = match self.kind {
            Kind::Create => "Exception raised in bulk create",
            _ if self.action.is_update_like() => "Returned from bulk update",
            Kind::Update => "Returned from bulk update",
            Kind::Destroy => "Returned from bulk destroy",
        };
        let name: Atom = self.action.name;
        format!("{verb}: {:?}.{name}", self.resource)
    }
}
