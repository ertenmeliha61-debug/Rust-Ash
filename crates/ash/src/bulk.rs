//! The result of bulk actions.

use crate::error::{to_error_class, to_returned_error};
use crate::notifier::Notification;
pub use crate::resource::change::BatchItem;
use crate::{AshError, Record, Result};

/// How a bulk action went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkStatus {
    Success,
    /// Some of the records failed.
    PartialSuccess,
    Error,
}
/// See `Ash.BulkResult`. What it contains depends on the `return_*` options.
#[derive(Clone, Debug)]
pub struct BulkResult {
    pub status: BulkStatus,
    /// With `return_errors`.
    pub errors: Option<Vec<AshError>>,
    /// With `return_records`. A single statement for a query always has a list.
    pub records: Option<Vec<Record>>,
    /// With `return_notifications`, or when they could not be sent.
    pub notifications: Option<Vec<Notification>>,
    /// The number of errors, also when they are not returned.
    pub error_count: usize,
}
impl BulkResult {
    pub fn success() -> Self {
        BulkResult {
            status: BulkStatus::Success,
            errors: None,
            records: None,
            notifications: None,
            error_count: 0,
        }
    }
    /// Whether every record worked.
    pub fn is_success(&self) -> bool {
        self.status == BulkStatus::Success
    }
    /// An error, unless everything succeeded: the counterpart of the functions with a `!`. Use it
    /// with `return_errors?`, or the error does not say what went wrong.
    pub fn into_result(self) -> Result<Self> {
        if self.is_success() {
            return Ok(self);
        }
        let unknown = "Something went wrong with the bulk action, but no errors were produced";
        Err(to_returned_error(to_error_class(match self.errors {
            Some(errors) if !errors.is_empty() => errors,
            Some(_) => vec![AshError::unknown(format!("{unknown}."))],
            None => vec![AshError::unknown(format!(
                "{unknown} due to `return_errors?` being set to `false`."
            ))],
        })))
    }
}

/// The results of a bulk action that runs while they are read, one round of batches at a time. What
/// is not read does not happen.
///
/// There are records with `return_records`, notifications with `return_notifications`, and always
/// the errors. An error does not end the stream; stop reading to stop the action.
pub struct BulkStream<'a> {
    rounds: Box<dyn Iterator<Item = Vec<BatchItem<Record>>> + Send + 'a>,
    items: std::vec::IntoIter<BatchItem<Record>>,
}
impl<'a> BulkStream<'a> {
    pub(crate) fn new(
        rounds: impl Iterator<Item = Vec<BatchItem<Record>>> + Send + 'a,
    ) -> BulkStream<'a> {
        BulkStream { rounds: Box::new(rounds), items: vec![].into_iter() }
    }
    /// The records and errors, without the notifications.
    pub fn records(self) -> impl Iterator<Item = Result<Record>> + Send + 'a {
        self.filter_map(|item| match item {
            BatchItem::Ok(record) => Some(Ok(record)),
            BatchItem::Error(error) => Some(Err(error)),
            BatchItem::Notification(_) => None,
        })
    }
}
impl Iterator for BulkStream<'_> {
    type Item = BatchItem<Record>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(item) = self.items.next() {
                return Some(item);
            }
            self.items = self.rounds.next()?.into_iter();
        }
    }
}
