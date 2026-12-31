//! The interface between Ash and storage.

mod api;
pub mod cache;
pub mod ets;
pub mod memory;
pub mod mnesia;
mod ordered;
pub mod simple;
pub mod verifiers;

pub use api::*;

use crate::error::AshError;
use crate::expr::{FunctionRef, Operator};
use crate::filter::Filter;
use crate::query::{Aggregate, CombinationType, QueryCalculation};
use crate::resource::{AggregateKind, Identity, Relationship, UpsertFields};
use crate::sort::Sort;
use crate::{Action, Atom, Changeset, Domain, Expr, Map, Query, Record, Resource, TypeRef, Value};
use std::any::Any;
use std::sync::Arc;

/// A query of a data layer. Only the data layer that created it knows what is inside.
pub struct DlQuery(Box<dyn DynQuery>);
trait DynQuery: Send + Sync {
    fn clone_box(&self) -> Box<dyn DynQuery>;
    fn as_any(&self) -> &dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}
impl<T: Any + Clone + Send + Sync> DynQuery for T {
    fn clone_box(&self) -> Box<dyn DynQuery> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
impl DlQuery {
    pub fn new<T: Any + Clone + Send + Sync>(query: T) -> Self {
        DlQuery(Box::new(query))
    }
    pub fn get<T: Any>(&self) -> &T {
        self.try_get().expect("the query belongs to another data layer")
    }
    pub fn try_get<T: Any>(&self) -> Option<&T> {
        (*self.0).as_any().downcast_ref()
    }
    /// Takes the inner query out. Panics when it belongs to another data layer.
    pub fn take<T: Any>(self) -> T {
        *self.0.into_any().downcast().expect("the query belongs to another data layer")
    }
}
impl Clone for DlQuery {
    fn clone(&self) -> Self {
        DlQuery((*self.0).clone_box())
    }
}

/// How rows are locked by a read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LockType {
    ForUpdate,
    /// Specific to a data layer, for example `FOR SHARE`.
    Custom(String),
}
impl From<&str> for LockType {
    fn from(value: &str) -> Self {
        if value == "for_update" { LockType::ForUpdate } else { LockType::Custom(value.into()) }
    }
}

/// Something a data layer may support.
#[derive(Clone, Debug)]
pub enum Feature<'a> {
    Transact,
    Multitenancy,
    Temporal,
    Combine,
    CombineType(CombinationType),
    AtomicUpdate,
    AtomicUpsert,
    AtomicCreate,
    /// Updates and destroys that only apply when the record matches the filter of the changeset.
    ChangesetFilter,
    /// Writes only have to return the fields in `action_select`.
    ActionSelect,
    ExistsUnrelated,
    LateralJoin(&'a [Resource]),
    Join(Resource),
    AggregateUnrelated,
    Aggregate(&'a AggregateKind),
    AggregateRelationship(&'a Relationship),
    QueryAggregate(&'a AggregateKind),
    Select,
    ExprError,
    /// The `required!` function.
    RequiredError,
    Calculate,
    ExpressionCalculation,
    ExpressionCalculationSort,
    AggregateFilter,
    AggregateSort,
    BooleanFilter,
    AsyncEngine,
    BulkCreate,
    BulkCreateWithPartialSuccess,
    BulkUpsertReturnSkipped,
    UpdateQuery,
    DestroyQuery,
    UpdateMany,
    Create,
    Read,
    Update,
    Destroy,
    Limit,
    Offset,
    Keyset,
    Filter,
    CompositeType,
    /// Reads that lock the records they find. With [`LockType::ForUpdate`] and
    /// [`Feature::Transact`], updates and destroys lock their record before they are authorized, when
    /// the filter of the policies can not be a part of the write.
    Lock(&'a LockType),
    /// Filters whose operators and functions take other expressions as operands.
    NestedExpressions,
    FilterFunction(FunctionRef),
    FilterOperator(Operator),
    FilterExists,
    FilterCustomExpression,
    FilterRelationship(&'a Relationship),
    Sort,
    SortType(&'a TypeRef),
    Distinct,
    DistinctSort,
    Upsert,
    CompositePrimaryKey,
    ThroughRelationship,
    /// The transactions have a deadline: once the timeout that [`DataLayer::transaction`] is given is
    /// over, a statement that still runs is ended, and nothing that was written in the transaction
    /// stays. Together with [`Feature::Transact`], everything that has a timeout runs in one then.
    /// Without it, a write that has already begun can still succeed after its action has failed.
    Timeout,
}

/// An error of a data layer.
#[derive(Clone, Debug)]
pub struct DlError {
    pub error: AshError,
    /// The error does not require the surrounding transaction to be rolled back.
    pub no_rollback: bool,
}
impl From<AshError> for DlError {
    fn from(error: AshError) -> Self {
        DlError { error, no_rollback: false }
    }
}
impl From<DlError> for AshError {
    fn from(value: DlError) -> Self {
        value.error
    }
}
pub type DlResult<T> = Result<T, DlError>;

/// The result of an upsert.
pub enum Upserted {
    Record(Record),
    /// The upsert condition did not match, or there was nothing to update. Contains a way to get
    /// the existing record.
    Skipped(Arc<dyn Fn() -> DlResult<Option<Record>> + Send + Sync>),
}
/// The result of a write of many records. Records are only returned when they were asked for.
#[derive(Debug, Default)]
pub struct BulkWrite {
    pub records: Option<Vec<Record>>,
    /// Changesets that failed, when the data layer supports partial success.
    pub failed: Vec<(AshError, Changeset)>,
}

#[derive(Clone, Default)]
pub struct BulkCreateOptions {
    pub batch_size: usize,
    pub return_records: bool,
    pub upsert: bool,
    pub action_select: Vec<Atom>,
    pub upsert_keys: Option<Vec<Atom>>,
    pub upsert_condition: Option<Expr>,
    pub return_skipped_upsert: bool,
    pub identity: Option<Arc<Identity>>,
    pub select: Vec<Atom>,
    pub upsert_fields: Option<UpsertFields>,
    pub touch_update_defaults: bool,
    pub tenant: Option<Value>,
}
#[derive(Clone, Default)]
pub struct BulkUpdateOptions {
    pub return_records: bool,
    pub action_select: Vec<Atom>,
    pub calculations: Vec<(QueryCalculation, Expr)>,
    pub select: Vec<Atom>,
    pub tenant: Option<Value>,
}

/// One step of a lateral join: the query of the resource (its filter, tenant and so on), the
/// attributes that join it with the next step, and the relationship.
#[derive(Clone, Debug)]
pub struct LateralJoinLink {
    pub query: Query,
    pub source_attribute: Atom,
    pub destination_attribute: Atom,
    pub relationship: Arc<Relationship>,
}

/// Why a transaction is opened.
#[derive(Clone, Debug)]
pub struct TransactionReason {
    /// `create`, `read`, `update`, `destroy`, `bulk_create`, `generic`, `custom`, ...
    pub type_: Atom,
    pub metadata: Map,
    pub tenant: Option<Value>,
    pub data_layer_context: Map,
}
impl TransactionReason {
    pub fn custom() -> Self {
        TransactionReason {
            type_: Atom::new("custom"),
            metadata: Map::new(),
            tenant: None,
            data_layer_context: Map::new(),
        }
    }
}
/// The body of a transaction: returns whether to commit.
pub type TransactionBody<'a> = &'a mut dyn FnMut() -> TransactionOutcome;
#[derive(Clone, Debug)]
pub enum TransactionOutcome {
    Commit,
    Rollback(AshError),
}

/// A storage backend. Optional features are announced by [`DataLayer::can`]; the methods for
/// unsupported features are never called.
///
/// Queries are built up step by step: [`DataLayer::resource_to_query`], then `filter`, `sort` and
/// so on, and finally [`DataLayer::run_query`].
#[allow(unused_variables)]
pub trait DataLayer: Send + Sync + 'static {
    fn name(&self) -> Atom;
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool;
    /// The DSL sections of this data layer, see
    /// [`Extension::section_specs`](crate::resource::Extension::section_specs).
    fn section_specs(&self) -> Vec<crate::resource::SectionSpec> {
        vec![]
    }
    /// The names of sections that the data layer checks itself.
    fn sections(&self) -> Vec<Atom> {
        vec![]
    }
    fn transformers(&self) -> Vec<&'static dyn crate::resource::transformers::Transformer> {
        vec![]
    }
    fn verifiers(&self) -> Vec<&'static dyn crate::resource::verifiers::Verifier> {
        vec![]
    }
    /// The extension whose [project tasks](crate::tasks) belong to the data layer.
    fn extension(&self) -> Option<&'static dyn crate::resource::Extension> {
        None
    }
    /// The table or similar that holds the resource.
    fn source(&self, resource: Resource) -> String {
        String::new()
    }
    /// Additional functions for expressions.
    fn functions(&self, resource: Resource) -> Vec<FunctionRef> {
        vec![]
    }

    // Queries
    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery;
    /// Last chance to modify a query before it is translated.
    fn transform_query(&self, query: Query) -> Query {
        query
    }
    fn filter(&self, query: DlQuery, filter: &Filter, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("filter"))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("sort"))
    }
    fn distinct(&self, query: DlQuery, distinct: &Sort, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("distinct"))
    }
    fn distinct_sort(&self, query: DlQuery, sort: &Sort, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("distinct_sort"))
    }
    fn limit(&self, query: DlQuery, limit: usize, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("limit"))
    }
    fn offset(&self, query: DlQuery, offset: usize, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("offset"))
    }
    fn select(&self, query: DlQuery, select: &[Atom], resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("select"))
    }
    fn lock(&self, query: DlQuery, lock: &LockType, resource: Resource) -> DlResult<DlQuery> {
        Err(unsupported("lock"))
    }
    fn set_tenant(&self, resource: Resource, query: DlQuery, tenant: &Value) -> DlResult<DlQuery> {
        Err(unsupported("multitenancy"))
    }
    fn set_as_of(
        &self,
        resource: Resource,
        query: DlQuery,
        as_of: crate::UtcDateTime,
    ) -> DlResult<DlQuery> {
        Err(unsupported("temporal"))
    }
    fn set_context(&self, resource: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn combination_of(
        &self,
        parts: Vec<(CombinationType, DlQuery)>,
        resource: Resource,
        domain: Option<Domain>,
    ) -> DlResult<DlQuery> {
        Err(unsupported("combination_of"))
    }
    fn add_aggregates(
        &self,
        query: DlQuery,
        aggregates: Vec<Aggregate>,
        resource: Resource,
    ) -> DlResult<DlQuery> {
        Err(unsupported("aggregates"))
    }
    fn add_calculations(
        &self,
        query: DlQuery,
        calculations: Vec<(QueryCalculation, Expr)>,
        resource: Resource,
    ) -> DlResult<DlQuery> {
        Err(unsupported("calculations"))
    }
    /// Called right before the query runs, with everything applied.
    fn return_query(&self, query: DlQuery, resource: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn run_query(&self, query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
        Err(unsupported("read"))
    }
    /// Returns the value of each aggregate, by name.
    fn run_aggregate_query(
        &self,
        query: DlQuery,
        aggregates: &[Aggregate],
        resource: Resource,
    ) -> DlResult<Map> {
        Err(unsupported("aggregate queries"))
    }
    /// Runs the query once for each source record. Results carry the source key in the metadata
    /// `__lateral_join_source__`.
    fn run_query_with_lateral_join(
        &self,
        query: DlQuery,
        root_data: &[Record],
        source_resource: Resource,
        path: &[LateralJoinLink],
    ) -> DlResult<Vec<Record>> {
        Err(unsupported("lateral joins"))
    }
    /// Aggregates once per source record. Returns the aggregate values by the source key.
    fn run_aggregate_query_with_lateral_join(
        &self,
        query: DlQuery,
        aggregates: &[Aggregate],
        root_data: &[Record],
        destination_resource: Resource,
        path: &[LateralJoinLink],
    ) -> DlResult<Vec<(Value, Map)>> {
        Err(unsupported("aggregates with lateral joins"))
    }
    /// Evaluates expressions that do not depend on any row.
    fn calculate(&self, resource: Resource, exprs: &[Expr], context: &Map) -> DlResult<Vec<Value>> {
        Err(unsupported("calculate"))
    }

    // Writes
    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        Err(unsupported("create"))
    }
    fn upsert(
        &self,
        resource: Resource,
        changeset: &Changeset,
        keys: &[Atom],
        identity: Option<&Identity>,
    ) -> DlResult<Upserted> {
        Err(unsupported("upsert"))
    }
    fn update(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        Err(unsupported("update"))
    }
    fn destroy(&self, resource: Resource, changeset: &Changeset) -> DlResult<()> {
        Err(unsupported("destroy"))
    }
    fn bulk_create(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        Err(unsupported("bulk_create"))
    }
    /// Applies the atomics of the changeset to every matching row.
    fn update_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        resource: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        Err(unsupported("update_query"))
    }
    fn destroy_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        resource: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        Err(unsupported("destroy_query"))
    }
    /// Updates many records, each with its own values.
    fn update_many(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        Err(unsupported("update_many"))
    }

    // Transactions
    /// Runs `body` in a transaction. Returns the error of a rollback. `timeout` is in milliseconds,
    /// see [`Feature::Timeout`].
    fn transaction(
        &self,
        resource: Resource,
        body: TransactionBody<'_>,
        timeout: Option<u64>,
        reason: &TransactionReason,
    ) -> Result<(), AshError> {
        match body() {
            TransactionOutcome::Commit => Ok(()),
            TransactionOutcome::Rollback(error) => Err(error),
        }
    }
    fn in_transaction(&self, resource: Resource) -> bool {
        false
    }
    /// Makes sure that the transaction that is open for the resource ends with this error, whatever
    /// its body returns. Use [`rollback`] to call it.
    fn rollback(&self, resource: Resource, error: &AshError) {}
    /// Why nothing can be done any more in the transaction that is open for the resource, such as a
    /// deadlock or a timeout.
    fn transaction_failure(&self, resource: Resource) -> Option<AshError> {
        None
    }
    /// Whether two resources of this data layer have the same transactions.
    fn share_transactions(&self, resource: Resource, other: Resource) -> bool {
        true
    }

    // Preferences
    fn prefer_transaction(&self, resource: Resource) -> bool {
        true
    }
    fn prefer_transaction_for_atomic_updates(&self, resource: Resource) -> bool {
        true
    }
    fn prefer_lateral_join_for_many_to_many(&self) -> bool {
        true
    }
    fn data_layer_keyset_by_default(&self) -> bool {
        false
    }
    fn default_bulk_batch_size(&self, resource: Resource, action: &Action) -> Option<usize> {
        None
    }
}

impl std::fmt::Debug for dyn DataLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

fn unsupported(what: &str) -> DlError {
    AshError::framework(format!("the data layer does not support {what}")).into()
}
