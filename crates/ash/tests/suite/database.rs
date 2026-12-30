//! A data layer that can do what a database can, and `Ets` can not: its transactions have a deadline,
//! and lock the records that they read when they are asked to. It only reads the attributes that are
//! selected, and has no lateral joins. The records are in `Ets`, in a transaction group.
//!
//! Tests decide what others do in between: see [`during`].

use ash::data_layer::{
    BulkCreateOptions, BulkUpdateOptions, BulkWrite, DataLayer, DlQuery, DlResult, Feature,
    LockType, TransactionBody, TransactionReason,
};
use ash::filter::Filter;
use ash::prelude::*;
use ash::query::{Aggregate, QueryCalculation};
use ash::resource::SectionSpec;
use ash::sort::Sort;
use ash::value::{NotLoaded, NotLoadedType};
use ash::{ErrorKind, Expr};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct Database;

#[derive(Clone)]
struct DatabaseQuery {
    inner: DlQuery,
    locks: bool,
    select: Option<Vec<Atom>>,
}
fn change(query: DlQuery, f: impl FnOnce(DlQuery) -> DlResult<DlQuery>) -> DlResult<DlQuery> {
    let query: DatabaseQuery = query.take();
    Ok(DlQuery::new(DatabaseQuery { inner: f(query.inner)?, ..query }))
}

// ------------------------------------------------------------------------------- What happened

/// What ran, in the order in which it was done, with the resource.
static STATEMENTS: Mutex<Vec<(Resource, String)>> = Mutex::new(vec![]);
fn done(resource: Resource, what: impl Into<String>) {
    STATEMENTS.lock().unwrap().push((resource, what.into()));
}
/// A write with the values that the record has now, except for its id.
fn wrote(resource: Resource, what: &str, record: &Record) {
    let names = resource.attribute_names().into_iter().filter(|name| *name != "id");
    let values: Vec<String> =
        names.map(|name| record[name.as_str()].to_string()).filter(|v| !v.is_empty()).collect();
    done(resource, format!("{what} {}", values.join(" ")));
}
/// The statements for a resource since the last call.
pub fn statements(resource: Resource) -> Vec<String> {
    let mut all = STATEMENTS.lock().unwrap();
    let (own, others) = std::mem::take(&mut *all).into_iter().partition(|(r, _)| *r == resource);
    *all = others;
    let own: Vec<(Resource, String)> = own;
    own.into_iter().map(|(_, statement)| statement).collect()
}

// ------------------------------------------------------------------------------- What others do

/// When somebody else does something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    /// After the first read of the action.
    AfterRead,
    /// When the data layer is about to write.
    BeforeWrite,
}
type Interruption = (Moment, Box<dyn FnOnce() + Send>);
thread_local! {
    static INTERRUPTION: RefCell<Option<Interruption>> = const { RefCell::new(None) };
    static OTHER: RefCell<Option<thread::JoinHandle<()>>> = const { RefCell::new(None) };
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}
/// Runs an action of this thread. At the given moment, `other` begins in another thread. The action goes
/// on once it is done, or has to wait for a lock.
pub fn during<T>(
    moment: Moment,
    other: impl FnOnce() + Send + 'static,
    action: impl FnOnce() -> T,
) -> T {
    INTERRUPTION.set(Some((moment, Box::new(other))));
    let result = action();
    assert!(INTERRUPTION.take().is_none(), "there was no such moment: {moment:?}");
    OTHER.take().expect("the other thread was started").join().unwrap();
    result
}
fn reached(moment: Moment) {
    let is_now = INTERRUPTION.with_borrow(|i| i.as_ref().is_some_and(|(at, _)| *at == moment));
    if !is_now {
        return;
    }
    let (_, other) = INTERRUPTION.take().unwrap();
    let other = thread::spawn(other);
    let started = Instant::now();
    while !other.is_finished() && started.elapsed() < Duration::from_millis(60) {
        thread::sleep(Duration::from_millis(1));
    }
    OTHER.set(Some(other));
}

// ----------------------------------------------------------------------------------- Deadlines

/// How long a statement about something slow takes.
pub const SLOW: Duration = Duration::from_millis(150);

/// The resources whose slow statements ran to their end.
static COMPLETED: Mutex<Vec<Resource>> = Mutex::new(vec![]);
/// How many slow statements for a resource ran to their end since the last call.
pub fn completed(resource: Resource) -> usize {
    let mut all = COMPLETED.lock().unwrap();
    let before = all.len();
    all.retain(|other| *other != resource);
    before - all.len()
}
/// A slow statement. It is ended by the deadline of its transaction.
fn wait(resource: Resource) -> DlResult<()> {
    let left = DEADLINE.get().map(|at| at.saturating_duration_since(Instant::now()));
    thread::sleep(left.map_or(SLOW, |left| left.min(SLOW)));
    if left.is_some_and(|left| left < SLOW) {
        return Err(AshError::new(ErrorKind::Timeout).into());
    }
    COMPLETED.lock().unwrap().push(resource);
    Ok(())
}
/// What is slow has that in its state, or in the name of its resource.
fn write(changeset: &Changeset, what: &str) -> DlResult<()> {
    reached(Moment::BeforeWrite);
    let mut state = changeset.attributes.get("state").cloned().unwrap_or_default();
    if what.contains("destroy") {
        state = changeset
            .data_record()
            .and_then(|record| record.get("state"))
            .cloned()
            .unwrap_or_default();
    }
    if let Some((_, expr)) = changeset.atomics.iter().find(|(name, _)| *name == "state") {
        state = format!("{expr:?}").trim_matches('"').into();
    }
    if state == "slow".into() { wait(changeset.resource) } else { Ok(()) }
}
fn read(resource: Resource, what: &str) -> DlResult<()> {
    let within = if Ets.in_transaction(resource) { "transaction" } else { "nothing" };
    let until = if DEADLINE.get().is_some() { ", deadline" } else { "" };
    done(resource, format!("{what} in {within}{until}"));
    if resource.name().contains("Slow") { wait(resource) } else { Ok(()) }
}

impl Database {
    /// Locks a record by writing it as it is. Waits for others that have written it.
    fn lock_records(&self, records: Vec<Record>, resource: Resource) -> DlResult<()> {
        for record in records {
            let locked = Ets.update(resource, &Changeset::new(record));
            // It is gone.
            if let Err(error) = locked
                && error.error.kind() != ErrorKind::StaleRecord
            {
                return Err(error);
            }
        }
        Ok(())
    }
}

impl DataLayer for Database {
    fn name(&self) -> Atom {
        atom!("Database")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::Lock(_) | Feature::Timeout | Feature::AsyncEngine | Feature::Select => true,
            Feature::LateralJoin(_) | Feature::Combine | Feature::CombineType(_) => false,
            feature => Ets.can(resource, feature),
        }
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        Ets.section_specs()
    }
    /// A write is a transaction of its own.
    fn prefer_transaction(&self, _: Resource) -> bool {
        false
    }
    fn prefer_transaction_for_atomic_updates(&self, _: Resource) -> bool {
        false
    }

    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        let inner = Ets.resource_to_query(resource, domain);
        DlQuery::new(DatabaseQuery { inner, locks: false, select: None })
    }
    fn lock(&self, query: DlQuery, _: &LockType, _: Resource) -> DlResult<DlQuery> {
        let query: DatabaseQuery = query.take();
        Ok(DlQuery::new(DatabaseQuery { locks: true, ..query }))
    }
    fn select(&self, query: DlQuery, select: &[Atom], _: Resource) -> DlResult<DlQuery> {
        let query: DatabaseQuery = query.take();
        Ok(DlQuery::new(DatabaseQuery { select: Some(select.to_vec()), ..query }))
    }
    fn filter(&self, query: DlQuery, filter: &Filter, r: Resource) -> DlResult<DlQuery> {
        change(query, |query| Ets.filter(query, filter, r))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, r: Resource) -> DlResult<DlQuery> {
        change(query, |query| Ets.sort(query, sort, r))
    }
    fn limit(&self, query: DlQuery, limit: usize, r: Resource) -> DlResult<DlQuery> {
        change(query, |query| Ets.limit(query, limit, r))
    }
    fn offset(&self, query: DlQuery, offset: usize, r: Resource) -> DlResult<DlQuery> {
        change(query, |query| Ets.offset(query, offset, r))
    }
    fn set_context(&self, r: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        change(query, |query| Ets.set_context(r, query, context))
    }
    fn add_calculations(
        &self,
        query: DlQuery,
        calculations: Vec<(QueryCalculation, Expr)>,
        r: Resource,
    ) -> DlResult<DlQuery> {
        change(query, |query| Ets.add_calculations(query, calculations, r))
    }
    fn run_query(&self, query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
        let query: DatabaseQuery = query.take();
        read(resource, if query.locks { "locking read" } else { "read" })?;
        if query.locks {
            self.lock_records(Ets.run_query(query.inner.clone(), resource)?, resource)?;
        }
        let mut records = Ets.run_query(query.inner, resource)?;
        for field in resource.attribute_names() {
            if query.select.as_ref().is_some_and(|select| !select.contains(&field)) {
                let kind = NotLoadedType::Attribute;
                let missing = Arc::new(NotLoaded { field, kind, resource: Some(resource) });
                for record in &mut records {
                    record.fields.insert(field, Value::NotLoaded(missing.clone()));
                }
            }
        }
        reached(Moment::AfterRead);
        Ok(records)
    }
    fn run_aggregate_query(
        &self,
        query: DlQuery,
        aggregates: &[Aggregate],
        resource: Resource,
    ) -> DlResult<Map> {
        read(resource, "aggregate")?;
        Ets.run_aggregate_query(query.take::<DatabaseQuery>().inner, aggregates, resource)
    }

    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write(changeset, "create")?;
        Ets.create(resource, changeset)
    }
    fn update(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write(changeset, "update")?;
        let record = Ets.update(resource, changeset)?;
        wrote(resource, "update", &record);
        Ok(record)
    }
    fn destroy(&self, resource: Resource, changeset: &Changeset) -> DlResult<()> {
        write(changeset, "destroy")?;
        Ets.destroy(resource, changeset)?;
        wrote(resource, "destroy", changeset.data_record().unwrap());
        Ok(())
    }
    fn bulk_create(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        changesets.iter().try_for_each(|changeset| write(changeset, "create"))?;
        Ets.bulk_create(resource, changesets, options)
    }
    fn update_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        resource: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write(changeset, "update query")?;
        let options = BulkUpdateOptions { return_records: true, ..options.clone() };
        let query = query.take::<DatabaseQuery>().inner;
        let written = Ets.update_query(query, changeset, resource, &options)?;
        for record in written.records.iter().flatten() {
            wrote(resource, "update", record);
        }
        Ok(written)
    }
    fn destroy_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        resource: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write(changeset, "update query")?;
        let options = BulkUpdateOptions { return_records: true, ..options.clone() };
        let query = query.take::<DatabaseQuery>().inner;
        let written = Ets.destroy_query(query, changeset, resource, &options)?;
        for record in written.records.iter().flatten() {
            wrote(resource, "destroy", record);
        }
        Ok(written)
    }

    fn transaction(
        &self,
        resource: Resource,
        body: TransactionBody<'_>,
        timeout: Option<u64>,
        reason: &TransactionReason,
    ) -> Result<(), AshError> {
        let deadline = timeout.map(|timeout| Instant::now() + Duration::from_millis(timeout));
        let before = DEADLINE.replace(deadline);
        let result = Ets.transaction(resource, body, timeout, reason);
        DEADLINE.set(before);
        result
    }
    fn in_transaction(&self, resource: Resource) -> bool {
        Ets.in_transaction(resource)
    }
    fn rollback(&self, resource: Resource, error: &AshError) {
        Ets.rollback(resource, error);
    }
    fn transaction_failure(&self, resource: Resource) -> Option<AshError> {
        Ets.transaction_failure(resource)
    }
    fn share_transactions(&self, resource: Resource, other: Resource) -> bool {
        Ets.share_transactions(resource, other)
    }
}
