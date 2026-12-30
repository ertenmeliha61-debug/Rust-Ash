//! Manual actions and relationships: user code in place of the data layer.

use super::{Identity, Relationship, UpsertFields};
use crate::data_layer::DlQuery;
use crate::notifier::Notification;
use crate::{AshError, Atom, Changeset, Context, Map, Query, Record, Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// The context of manual actions.
#[derive(Clone, Debug, Default)]
pub struct ManualContext {
    pub base: Context,
    pub select: Vec<Atom>,
    pub return_notifications: bool,
    pub return_destroyed: bool,
    pub upsert: bool,
    pub upsert_keys: Vec<Atom>,
    pub upsert_fields: Option<UpsertFields>,
    pub identity: Option<Identity>,
    // Bulk actions only
    pub return_records: bool,
    pub return_errors: bool,
    pub batch_size: usize,
}
impl std::ops::Deref for ManualContext {
    type Target = Context;
    fn deref(&self) -> &Context {
        &self.base
    }
}

/// A record returned by a manual action, with notifications.
#[derive(Clone, Debug)]
pub struct ManualResult {
    pub record: Record,
    pub notifications: Vec<Notification>,
}
impl From<Record> for ManualResult {
    fn from(record: Record) -> Self {
        ManualResult { record, notifications: vec![] }
    }
}
/// One result of a manual bulk action.
#[derive(Clone, Debug)]
pub enum ManualBulkResult {
    /// Succeeded, without returning the record.
    Ok,
    Record(ManualResult),
    Error(AshError),
    Notifications(Vec<Notification>),
}
/// Records returned by a manual read.
#[derive(Clone, Debug, Default)]
pub struct ManualReadResult {
    pub records: Vec<Record>,
    /// The total count, when it was asked for and is known.
    pub full_count: Option<usize>,
}
impl From<Vec<Record>> for ManualReadResult {
    fn from(records: Vec<Record>) -> Self {
        ManualReadResult { records, full_count: None }
    }
}

macro_rules! manual_write {
    ($(#[$doc:meta])* $name:ident, $single:ident, $bulk:ident, $has_bulk:ident, $func:ident, $Func:ident) => {
        $(#[$doc])*
        #[allow(unused_variables)]
        pub trait $name: Send + Sync + 'static {
            fn name(&self) -> Atom {
                Atom::new(std::any::type_name::<Self>())
            }
            fn $single(&self, changeset: &Changeset, context: &ManualContext) -> Result<ManualResult>;
            /// Handles a whole batch. Only used when the matching `has_*` method returns true.
            fn $bulk(&self, changesets: Vec<Changeset>, context: &ManualContext) -> Vec<ManualBulkResult> {
                changesets
                    .iter()
                    .map(|c| match self.$single(c, context) {
                        Ok(result) => ManualBulkResult::Record(result),
                        Err(error) => ManualBulkResult::Error(error),
                    })
                    .collect()
            }
            fn $has_bulk(&self) -> bool {
                false
            }
        }
        struct $Func<F>(F);
        impl<F, R> $name for $Func<F>
        where
            F: Fn(&Changeset, &ManualContext) -> Result<R> + Send + Sync + 'static,
            R: Into<ManualResult> + 'static,
        {
            fn name(&self) -> Atom {
                Atom::new(concat!("Ash.Resource.", stringify!($name), ".Function"))
            }
            fn $single(&self, changeset: &Changeset, context: &ManualContext) -> Result<ManualResult> {
                (self.0)(changeset, context).map(Into::into)
            }
        }
        /// Makes an implementation from a function.
        pub fn $func<F, R>(f: F) -> Arc<dyn $name>
        where
            F: Fn(&Changeset, &ManualContext) -> Result<R> + Send + Sync + 'static,
            R: Into<ManualResult> + 'static,
        {
            Arc::new($Func(f))
        }
    };
}
manual_write!(
    /// Implements a create action.
    ManualCreate,
    create,
    bulk_create,
    has_bulk_create,
    manual_create_fn,
    ManualCreateFn
);
manual_write!(
    /// Implements an update action.
    ManualUpdate,
    update,
    bulk_update,
    has_bulk_update,
    manual_update_fn,
    ManualUpdateFn
);
manual_write!(
    /// Implements a destroy action.
    ManualDestroy,
    destroy,
    bulk_destroy,
    has_bulk_destroy,
    manual_destroy_fn,
    ManualDestroyFn
);

/// Implements a read action.
#[allow(unused_variables)]
pub trait ManualRead: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// Runs the query. The data layer query has filter, sort, limit and so on applied, in case it
    /// is useful to the implementation.
    fn read(
        &self,
        query: &Query,
        data_layer_query: DlQuery,
        context: &Context,
    ) -> Result<ManualReadResult>;
    /// Loads relationships. The default (`None`) uses the regular way to load them.
    fn load_relationships(
        &self,
        query: &Query,
        records: Vec<Record>,
        context: &Context,
        lazy: bool,
    ) -> Option<Result<ManualReadResult>> {
        None
    }
}
struct ManualReadFn<F>(F);
impl<F, R> ManualRead for ManualReadFn<F>
where
    F: Fn(&Query, DlQuery, &Context) -> Result<R> + Send + Sync + 'static,
    R: Into<ManualReadResult> + 'static,
{
    fn name(&self) -> Atom {
        crate::atom!("Ash.Resource.ManualRead.Function")
    }
    fn read(
        &self,
        query: &Query,
        data_layer_query: DlQuery,
        context: &Context,
    ) -> Result<ManualReadResult> {
        (self.0)(query, data_layer_query, context).map(Into::into)
    }
}
/// Makes an implementation from a function.
pub fn manual_read_fn<F, R>(f: F) -> Arc<dyn ManualRead>
where
    F: Fn(&Query, DlQuery, &Context) -> Result<R> + Send + Sync + 'static,
    R: Into<ManualReadResult> + 'static,
{
    Arc::new(ManualReadFn(f))
}

/// The context of manual relationships.
#[derive(Clone)]
pub struct ManualRelationshipContext {
    pub base: Context,
    pub relationship: Arc<Relationship>,
    /// The query for the destination, with everything that was asked for applied.
    pub query: Query,
}
impl std::ops::Deref for ManualRelationshipContext {
    type Target = Context;
    fn deref(&self) -> &Context {
        &self.base
    }
}
/// The related records by source record. Keys are the primary key value of the source record, or
/// the map of all primary key values when there are several.
pub type RelatedByKey = HashMap<Value, Vec<Record>>;

/// What a [`ManualRelationship`] returns. All kinds can be turned into it with `into`.
#[derive(Clone, Debug)]
pub enum RelatedRecords {
    /// The related records of each source record, in the order of the source records.
    InOrder(Vec<Vec<Record>>),
    ByKey(RelatedByKey),
}
impl From<Vec<Vec<Record>>> for RelatedRecords {
    fn from(related: Vec<Vec<Record>>) -> Self {
        RelatedRecords::InOrder(related)
    }
}
impl From<Vec<Option<Record>>> for RelatedRecords {
    fn from(related: Vec<Option<Record>>) -> Self {
        RelatedRecords::InOrder(related.into_iter().map(Vec::from_iter).collect())
    }
}
impl From<RelatedByKey> for RelatedRecords {
    fn from(related: RelatedByKey) -> Self {
        RelatedRecords::ByKey(related)
    }
}

/// Loads a relationship with custom code.
pub trait ManualRelationship: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// The attributes of the source records that `load` needs. `None` selects everything.
    fn select(&self) -> Option<Vec<Atom>> {
        Some(vec![])
    }
    fn load(
        &self,
        records: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords>;
    /// For downcasting to data layer specific support of manual relationships.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}
struct ManualRelationshipFn<F>(F);
impl<F, R> ManualRelationship for ManualRelationshipFn<F>
where
    F: Fn(&[Record], &ManualRelationshipContext) -> Result<R> + Send + Sync + 'static,
    R: Into<RelatedRecords>,
{
    fn name(&self) -> Atom {
        crate::atom!("Ash.Resource.ManualRelationship.Function")
    }
    fn select(&self) -> Option<Vec<Atom>> {
        None
    }
    fn load(
        &self,
        records: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        (self.0)(records, context).map(Into::into)
    }
}
/// Makes an implementation from a function, which gets the source records with every attribute.
pub fn manual_relationship_fn<F, R>(f: F) -> Arc<dyn ManualRelationship>
where
    F: Fn(&[Record], &ManualRelationshipContext) -> Result<R> + Send + Sync + 'static,
    R: Into<RelatedRecords> + 'static,
{
    Arc::new(ManualRelationshipFn(f))
}

/// The key of a record in [`RelatedByKey`].
pub fn relationship_key(record: &Record) -> Value {
    let key: Map = record.primary_key();
    if key.len() == 1 {
        key.values().next().cloned().unwrap_or(Value::Nil)
    } else {
        Value::map(key)
    }
}
