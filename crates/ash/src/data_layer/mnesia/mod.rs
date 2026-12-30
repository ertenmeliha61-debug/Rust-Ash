//! A transactional data layer in memory, which can keep a copy on disk (`Ash.DataLayer.Mnesia`).
//!
//! Create the tables when the program starts, with [`Mnesia::start`] or
//! [`Mnesia::start_on_disk`]. Without a directory, everything is gone when the program ends. The
//! section `mnesia` of a resource has the option `table`, the name of the table, which defaults to
//! the name of the resource. Unlike its namesake, a store is not shared between nodes.
//!
//! Actions run in transactions that lock the tables of the resource and of the `touches_resources`
//! of the action before anything else happens, so that conflicting actions run one after another. An
//! action that meets the lock of another one on a resource that it did not declare fails, because it
//! can not start again. Transactions can be nested, and a nested one can be rolled back on its own.
//!
//! This data layer is *unoptimized*: it reads all records from a table and filters them, unless the
//! filter is for a primary key, or the query is sorted by primary key and has a limit, as in streams. It is not recommended for large amounts of data.

mod codec;
mod disk;
mod locks;
mod store;
mod write;

pub use disk::DiskOptions;

use super::memory::{self, Reader};
use super::ordered::Scan;
use super::verifiers::RequirePreCheckWith;
use super::*;
use crate::error::Result;
use crate::resource::SectionSpec;
use crate::resource::verifiers::Verifier;
use crate::sort::runtime::runtime_sort;
use crate::types::{ConstraintKind, ConstraintSpec};
use std::ops::Bound;

/// See the [module documentation](self).
pub struct Mnesia;

impl Mnesia {
    /// The name of the table of a resource.
    pub fn table(resource: Resource) -> Atom {
        resource
            .section_option("mnesia", "table")
            .and_then(Value::as_atom)
            .unwrap_or_else(|| resource.name())
    }
    /// Creates the tables of the resources of a domain, and of more resources, unless they exist.
    /// Resources with other data layers are ignored.
    pub fn start(domain: Option<Domain>, resources: &[Resource]) -> Result<()> {
        let of_domain = domain.map(|domain| domain.resources()).unwrap_or_default();
        for resource in of_domain.iter().chain(resources).filter(|r| uses_mnesia(**r)) {
            store::create_table(Mnesia::table(*resource))?;
        }
        Ok(())
    }
    /// Loads what is stored in a directory, and keeps every change from now on there. A transaction
    /// is on disk before anybody sees its writes. Then creates tables like [`Mnesia::start`].
    pub fn start_on_disk(
        options: DiskOptions,
        domain: Option<Domain>,
        resources: &[Resource],
    ) -> Result<()> {
        store::open(options)?;
        Mnesia::start(domain, resources)
    }
    /// Forgets all tables. What is on disk stays there for the next start.
    pub fn stop() -> Result<()> {
        store::close()
    }
    /// Creates the table of a resource. Returns whether it did not exist.
    pub fn create_table(resource: Resource) -> Result<bool> {
        store::create_table(Mnesia::table(resource))
    }
    /// Deletes the table of a resource with everything in it, also from disk, after waiting for the
    /// transactions that use it. Returns whether it existed.
    pub fn delete_table(resource: Resource) -> Result<bool> {
        store::delete_table(Mnesia::table(resource))
    }
    /// Writes all tables to a new file and empties the log. Happens on its own when the log reaches
    /// [`DiskOptions::max_log_size`].
    pub fn write_snapshot() -> Result<()> {
        store::write_snapshot()
    }
}
fn uses_mnesia(resource: Resource) -> bool {
    resource.data_layer().name() == Mnesia.name()
}

/// Runs an operation in a transaction, or in a nested one. An error rolls it back.
fn atomically<T>(mut f: impl FnMut() -> DlResult<T>) -> DlResult<T> {
    let mut result = None;
    let outcome = store::run(&mut || {
        let outcome = f();
        let commit = match &outcome {
            Ok(_) => TransactionOutcome::Commit,
            Err(error) => TransactionOutcome::Rollback(error.error.clone()),
        };
        result = Some(outcome);
        commit
    });
    match (outcome, result) {
        (Ok(()), Some(result)) | (Err(_), Some(result @ Err(_))) => result,
        (Err(error), _) => Err(error.into()),
        (Ok(()), None) => Err(AshError::framework("the transaction did not run").into()),
    }
}

#[derive(Clone)]
struct MnesiaQuery {
    resource: Resource,
    domain: Option<Domain>,
    filter: Option<Filter>,
    sort: Sort,
    limit: Option<usize>,
    offset: usize,
    tenant: Option<Value>,
    context: Map,
    aggregates: Vec<Aggregate>,
    calculations: Vec<(QueryCalculation, Expr)>,
}
impl MnesiaQuery {
    fn new(resource: Resource, domain: Option<Domain>) -> Self {
        MnesiaQuery {
            resource,
            domain,
            filter: None,
            sort: vec![],
            limit: None,
            offset: 0,
            tenant: None,
            context: Map::new(),
            aggregates: vec![],
            calculations: vec![],
        }
    }
    fn run(&self) -> Result<Vec<Record>> {
        let context = Reader::from_context(self.domain, &self.context);
        let reader = Reader { tenant: self.tenant.clone().or(context.tenant.clone()), ..context };
        let limit = self.limit.unwrap_or(usize::MAX);
        let records = match self.first_records(&reader)? {
            Some(records) => records,
            None => {
                let records = memory::cast_rows(self.stored_rows()?, self.resource)?;
                let records = reader.filter(records, self.filter.as_ref())?;
                runtime_sort(records, &self.sort, &reader.eval_opts(self.resource))?
            }
        };
        let records = records.into_iter().skip(self.offset).take(limit).collect();
        let records = memory::add_aggregates(records, &self.aggregates, self.domain)?;
        memory::add_calculations(records, &self.calculations, self.resource, self.domain, &[])
    }
    fn exact_keys(&self) -> Option<Vec<store::Key>> {
        let keys = memory::exact_primary_keys(self.resource, self.filter.as_ref()?)?;
        let key = |key: Vec<(Atom, Value)>| key.into_iter().map(|(_, value)| value).collect();
        Some(keys.into_iter().map(|values| Arc::new(key(values))).collect())
    }
    fn stored_rows(&self) -> Result<Vec<Arc<memory::Row>>> {
        let table = Mnesia::table(self.resource);
        Ok(match self.exact_keys() {
            Some(keys) => {
                let read = || keys.iter().filter_map(|key| store::read(table, key).transpose());
                atomically(|| Ok(read().collect::<Result<_, _>>()?))?
            }
            None => atomically(|| Ok(store::read_all(table)?))?,
        })
    }
    /// Reads no more than needed when the table has the order of the query.
    fn first_records(&self, reader: &Reader) -> Result<Option<Vec<Record>>> {
        let filter = self.filter.as_ref();
        let (Some(limit), None) = (self.limit, self.exact_keys()) else { return Ok(None) };
        let Some(scan) = Scan::new(self.resource, &self.sort, filter) else { return Ok(None) };
        let table = Mnesia::table(self.resource);
        let read = |start: Bound<store::Key>, descending, count| {
            Ok(atomically(|| Ok(store::read_some(table, start.clone(), descending, count)?))?)
        };
        let needed = self.offset.saturating_add(limit);
        let filter = |records| reader.filter(records, filter);
        scan.run(self.resource, needed, Arc::new, read, filter).map(Some)
    }
}
fn change(query: DlQuery, f: impl FnOnce(&mut MnesiaQuery)) -> DlResult<DlQuery> {
    let mut query: MnesiaQuery = query.take();
    f(&mut query);
    Ok(DlQuery::new(query))
}

/// The tables that an action locks: those of its resource, and of the resources that it touches.
fn transaction_tables(resource: Resource, reason: &TransactionReason) -> Vec<Atom> {
    let mut resources = vec![resource];
    if let Some(Value::Resource(resource)) = reason.metadata.get_atom("resource") {
        resources.push(*resource);
        let action = reason.metadata.get_atom("action").and_then(Value::as_atom);
        if let Some(action) = action.and_then(|action| resource.action(action)) {
            resources.extend(action.touches_resources.iter().map(|touched| touched.get()));
        }
    }
    resources.into_iter().filter(|r| uses_mnesia(*r)).map(Mnesia::table).collect()
}

impl DataLayer for Mnesia {
    fn name(&self) -> Atom {
        Atom::new("Ash.DataLayer.Mnesia")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        !matches!(
            feature,
            Feature::Multitenancy
                | Feature::Temporal
                | Feature::Combine
                | Feature::CombineType(_)
                | Feature::LateralJoin(_)
                | Feature::Select
                | Feature::ActionSelect
                | Feature::RequiredError
                | Feature::BulkCreateWithPartialSuccess
                | Feature::BulkUpsertReturnSkipped
                | Feature::UpdateQuery
                | Feature::DestroyQuery
                | Feature::UpdateMany
                | Feature::Keyset
                | Feature::CompositeType
                | Feature::Lock(_)
                | Feature::Distinct
                | Feature::DistinctSort
                | Feature::Timeout
        )
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let doc = "The name of the table. Defaults to the name of the resource.";
        let table = ConstraintSpec::new("table", ConstraintKind::Atom, doc);
        vec![SectionSpec::new("mnesia").option(table)]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&RequirePreCheckWith]
    }
    fn source(&self, resource: Resource) -> String {
        Mnesia::table(resource).to_string()
    }

    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        DlQuery::new(MnesiaQuery::new(resource, domain))
    }
    fn filter(&self, query: DlQuery, filter: &Filter, _: Resource) -> DlResult<DlQuery> {
        let mut query: MnesiaQuery = query.take();
        query.filter = Some(match query.filter.take() {
            Some(existing) => existing.and(filter.clone())?,
            None => filter.clone(),
        });
        Ok(DlQuery::new(query))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.sort = sort.clone())
    }
    fn limit(&self, query: DlQuery, limit: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.limit = Some(limit))
    }
    fn offset(&self, query: DlQuery, offset: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.offset = offset)
    }
    fn set_tenant(&self, _: Resource, query: DlQuery, tenant: &Value) -> DlResult<DlQuery> {
        change(query, |query| query.tenant = tenant.clone().into_option())
    }
    fn set_context(&self, _: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        change(query, |query| query.context = context.clone())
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
        Ok(query.get::<MnesiaQuery>().run()?)
    }
    fn run_aggregate_query(
        &self,
        query: DlQuery,
        aggregates: &[Aggregate],
        resource: Resource,
    ) -> DlResult<Map> {
        let query: MnesiaQuery = query.take();
        let records = query.run()?;
        Ok(memory::aggregate_records(&records, aggregates, resource, query.domain, None)?)
    }
    fn calculate(&self, resource: Resource, exprs: &[Expr], context: &Map) -> DlResult<Vec<Value>> {
        Ok(memory::calculate(resource, exprs, context)?)
    }

    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write::create(resource, changeset)
    }
    fn upsert(
        &self,
        _: Resource,
        changeset: &Changeset,
        keys: &[Atom],
        identity: Option<&Identity>,
    ) -> DlResult<Upserted> {
        atomically(|| write::upsert(changeset, keys, identity))
    }
    fn update(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write::update(resource, changeset)
    }
    fn destroy(&self, _: Resource, changeset: &Changeset) -> DlResult<()> {
        atomically(|| Ok(write::remove(changeset)?))
    }
    fn bulk_create(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        write::bulk_create(resource, changesets, options)
    }

    fn transaction(
        &self,
        resource: Resource,
        body: TransactionBody<'_>,
        _timeout: Option<u64>,
        reason: &TransactionReason,
    ) -> Result<()> {
        store::run_once(body, transaction_tables(resource, reason))
    }
    fn in_transaction(&self, _: Resource) -> bool {
        store::current().is_some()
    }
    fn transaction_failure(&self, _: Resource) -> Option<AshError> {
        store::current()?.failure()
    }
    fn rollback(&self, _: Resource, error: &AshError) {
        if let Some(transaction) = store::current() {
            transaction.roll_back(error.clone());
        }
    }
}
