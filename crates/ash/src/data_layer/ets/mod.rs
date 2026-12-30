//! A data layer that keeps records in memory (`Ash.DataLayer.Ets`), for tests, prototypes and
//! lightweight use. Everything is gone when the program ends.
//!
//! The section `ets` of a resource has these options:
//!
//! * `private?`: the table is only seen by the thread that uses it, and the threads that help it
//!   with an action. Lets tests that run at the same time use the same resource. Default `false`.
//! * `table`: the name of the table. Defaults to the name of the resource.
//! * `transaction_group`: runs the actions of the resource in transactions that are shared with
//!   every resource that names the same group.
//!
//! There are no transactions without a `transaction_group`. With one, the writes of a transaction
//! reach the tables when it commits, so others read only what was committed, and a rollback through
//! any resource of the group leaves the tables as they were. Reads take no locks. A write locks the
//! record that it writes, and the identity values that it takes, until its transaction ends. It
//! waits for locks that another transaction holds, and only fails when its wait would deadlock. A
//! write outside of any transaction runs in one of its own. The identities of the resource are
//! enforced by its writes, so they need no `pre_check_with`. A value that a destroy or update gives
//! up stays taken until its transaction commits.
//!
//! Queries scan the whole table, unless they filter by primary key, or are sorted by primary key and
//! have a limit. That makes it cheap to stream a table in the default order.

mod debug;
mod identities;
mod locks;
mod query;
mod table;
mod transaction;
mod versions;
mod write;

pub use query::EtsQuery;

use super::memory;
use super::verifiers::RequirePreCheckWith;
use super::*;
use crate::error::Result;
use crate::resource::SectionSpec;
use crate::resource::verifiers::Verifier;
use crate::types::{ConstraintKind, ConstraintSpec};
use table::Table;

/// See the [module documentation](self).
pub struct Ets;

impl Ets {
    /// Whether the table is only seen by the thread that uses it.
    pub fn is_private(resource: Resource) -> bool {
        resource.section_option("ets", "private?").is_some_and(Value::is_truthy)
    }
    /// The group of resources that share transactions with this one.
    pub fn transaction_group(resource: Resource) -> Option<Atom> {
        resource.section_option("ets", "transaction_group").and_then(Value::as_atom)
    }
    /// The name of the table.
    pub fn table(resource: Resource) -> Atom {
        resource
            .section_option("ets", "table")
            .and_then(Value::as_atom)
            .unwrap_or_else(|| resource.name())
    }
    /// Deletes everything that is stored for a resource. See [`Ets::stop_tenant`].
    pub fn stop(resource: Resource) -> Result<()> {
        Ets::stop_tenant(resource, None, None)
    }
    /// Deletes everything that is stored for a tenant of a resource with context multitenancy, or
    /// for a whole resource.
    ///
    /// For a resource in a transaction group, the table is deleted once the transactions that hold
    /// any of its locks have ended, and writes that ask for it meanwhile wait until it is gone.
    /// Fails after `timeout` milliseconds, naming the threads whose transactions hold the table, and
    /// when one of those transactions waits for one that the caller has open.
    pub fn stop_tenant(
        resource: Resource,
        tenant: Option<&Value>,
        timeout: Option<u64>,
    ) -> Result<()> {
        transaction::stop(resource, tenant, timeout)
    }
    /// Deletes everything that this thread stored in private tables.
    pub fn stop_private() {
        Table::stop_private()
    }
    /// The number of stored rows, including all versions of temporal records. `None` when nothing was
    /// ever written.
    pub fn row_count(resource: Resource, tenant: Option<&Value>) -> Option<usize> {
        Table::find(resource, tenant).map(|table| table.rows.read().len())
    }
}

struct RequirePreCheckWithOutsideOfGroups;
impl Verifier for RequirePreCheckWithOutsideOfGroups {
    fn name(&self) -> Atom {
        Atom::new("Ash.DataLayer.Ets.Verifiers.RequirePreCheckWith")
    }
    fn verify(&self, resource: Resource) -> Result<()> {
        match Ets::transaction_group(resource) {
            Some(_) => Ok(()),
            None => RequirePreCheckWith.verify(resource),
        }
    }
}

fn change(query: DlQuery, f: impl FnOnce(&mut EtsQuery)) -> DlResult<DlQuery> {
    let mut query: EtsQuery = query.take();
    f(&mut query);
    Ok(DlQuery::new(query))
}

impl DataLayer for Ets {
    fn name(&self) -> Atom {
        Atom::new("Ash.DataLayer.Ets")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::AsyncEngine => !Ets::is_private(resource),
            // A record without a primary key can not be found again.
            Feature::Update | Feature::Destroy => !resource.primary_key().is_empty(),
            Feature::Transact => Ets::transaction_group(resource).is_some(),
            Feature::Select
            | Feature::ActionSelect
            | Feature::RequiredError
            | Feature::Keyset
            | Feature::CompositeType
            | Feature::Lock(_)
            | Feature::Timeout
            | Feature::UpdateMany
            | Feature::BulkCreateWithPartialSuccess
            | Feature::BulkUpsertReturnSkipped => false,
            _ => true,
        }
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        vec![
            SectionSpec::new("ets")
                .option(
                    option(
                        "private?",
                        ConstraintKind::Bool,
                        "Gives every thread its own table, so that tests do not get in the way of \
                         each other.",
                    )
                    .default(false),
                )
                .option(option(
                    "transaction_group",
                    ConstraintKind::Atom,
                    "Runs actions in transactions that are shared with all resources that name the \
                     same group.",
                ))
                .option(option(
                    "table",
                    ConstraintKind::Atom,
                    "The name of the table. Defaults to the name of the resource.",
                )),
        ]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&RequirePreCheckWithOutsideOfGroups]
    }
    fn source(&self, resource: Resource) -> String {
        Ets::table(resource).to_string()
    }

    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        DlQuery::new(EtsQuery::new(resource, domain))
    }
    fn filter(&self, query: DlQuery, filter: &Filter, _: Resource) -> DlResult<DlQuery> {
        let mut query: EtsQuery = query.take();
        query.and_filter(filter)?;
        Ok(DlQuery::new(query))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.sort = sort.clone())
    }
    fn distinct(&self, query: DlQuery, distinct: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.distinct = distinct.clone())
    }
    fn distinct_sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.distinct_sort = sort.clone())
    }
    fn limit(&self, query: DlQuery, limit: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.limit = Some(limit))
    }
    fn offset(&self, query: DlQuery, offset: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.offset = offset)
    }
    fn select(&self, query: DlQuery, select: &[Atom], _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.select = Some(select.to_vec()))
    }
    fn set_tenant(&self, _: Resource, query: DlQuery, tenant: &Value) -> DlResult<DlQuery> {
        change(query, |query| query.tenant = tenant.clone().into_option())
    }
    fn set_as_of(
        &self,
        _: Resource,
        query: DlQuery,
        as_of: chrono::DateTime<chrono::Utc>,
    ) -> DlResult<DlQuery> {
        change(query, |query| query.as_of = Some(as_of))
    }
    fn set_context(&self, _: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        change(query, |query| query.context = context.clone())
    }
    fn combination_of(
        &self,
        parts: Vec<(CombinationType, DlQuery)>,
        resource: Resource,
        domain: Option<Domain>,
    ) -> DlResult<DlQuery> {
        let mut query = EtsQuery::new(resource, domain);
        query.combination_of =
            parts.into_iter().map(|(type_, part)| (type_, part.take())).collect();
        Ok(DlQuery::new(query))
    }
    fn add_aggregates(
        &self,
        query: DlQuery,
        aggregates: Vec<Aggregate>,
        _: Resource,
    ) -> DlResult<DlQuery> {
        change(query, |query| query.aggregates.extend(aggregates))
    }
    fn add_calculations(
        &self,
        query: DlQuery,
        calculations: Vec<(QueryCalculation, Expr)>,
        _: Resource,
    ) -> DlResult<DlQuery> {
        change(query, |query| query.calculations.extend(calculations))
    }
    fn run_query(&self, query: DlQuery, _: Resource) -> DlResult<Vec<Record>> {
        Ok(query.get::<EtsQuery>().run()?)
    }
    fn run_aggregate_query(
        &self,
        query: DlQuery,
        aggregates: &[Aggregate],
        resource: Resource,
    ) -> DlResult<Map> {
        let query: EtsQuery = query.take();
        let records = query.run()?;
        let as_of = query.reader().as_of;
        Ok(memory::aggregate_records(&records, aggregates, resource, query.domain, as_of)?)
    }
    fn run_query_with_lateral_join(
        &self,
        query: DlQuery,
        root_data: &[Record],
        _: Resource,
        path: &[LateralJoinLink],
    ) -> DlResult<Vec<Record>> {
        Ok(query::run_with_lateral_join(query.take(), root_data, path)?)
    }
    fn calculate(&self, resource: Resource, exprs: &[Expr], context: &Map) -> DlResult<Vec<Value>> {
        Ok(memory::calculate(resource, exprs, context)?)
    }

    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write::create(resource, changeset)
    }
    fn upsert(
        &self,
        resource: Resource,
        changeset: &Changeset,
        keys: &[Atom],
        identity: Option<&Identity>,
    ) -> DlResult<Upserted> {
        write::upsert(resource, changeset, keys, identity)
    }
    fn update(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write::update(resource, changeset)
    }
    fn destroy(&self, resource: Resource, changeset: &Changeset) -> DlResult<()> {
        write::destroy(resource, changeset)
    }
    fn bulk_create(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        write::bulk_create(resource, changesets, options)
    }
    /// Not truly atomic: the matching records are updated one after the other.
    fn update_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        _: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write::update_query(query.take(), changeset, options)
    }
    /// Not truly atomic: the matching records are destroyed one after the other.
    fn destroy_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        _: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write::destroy_query(query.take(), changeset, options)
    }
    /// Not announced as a feature, because it is no faster than updating one record at a time. For
    /// data layers that wrap this one.
    fn update_many(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write::update_many(resource, changesets, options)
    }

    fn transaction(
        &self,
        resource: Resource,
        body: TransactionBody<'_>,
        timeout: Option<u64>,
        reason: &TransactionReason,
    ) -> Result<()> {
        transaction::run(resource, body, timeout, reason)
    }
    fn in_transaction(&self, resource: Resource) -> bool {
        transaction::Transaction::current(resource).is_some()
    }
    fn rollback(&self, resource: Resource, error: &AshError) {
        if let Some(transaction) = transaction::Transaction::current(resource) {
            transaction.fail(error.clone());
        }
    }
    fn transaction_failure(&self, resource: Resource) -> Option<AshError> {
        transaction::Transaction::current(resource)?.failure()
    }
    fn share_transactions(&self, resource: Resource, other: Resource) -> bool {
        Ets::transaction_group(resource) == Ets::transaction_group(other)
    }

    fn prefer_lateral_join_for_many_to_many(&self) -> bool {
        false
    }
}
