//! Tables: ordered maps from primary keys to rows.

use super::Ets;
use crate::data_layer::memory::Row;
use crate::data_layer::ordered::Versioned;
use crate::resource::MultitenancyStrategy;
use crate::{Atom, Record, Resource, Value, process};
use parking_lot::RwLock;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// The key of a row: names and values of the key fields, in the order of the primary key.
pub(super) type Key = Arc<Vec<(Atom, Value)>>;
pub(super) type Rows = BTreeMap<Key, Arc<Row>>;

pub(super) fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Identifies a table: its name, and the tenant for resources with context multitenancy.
///
/// Tenants often come from user input, so they are never interned, and looking for the table of an
/// unknown tenant allocates nothing that stays.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct TableName {
    table: Atom,
    tenant: Option<String>,
}
impl TableName {
    pub fn new(resource: Resource, tenant: Option<&Value>) -> Self {
        let by_context = resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context);
        TableName {
            table: Ets::table(resource),
            tenant: tenant.filter(|_| by_context).map(Value::to_string),
        }
    }
}

#[derive(Default)]
struct Registry(RwLock<HashMap<TableName, Arc<Table>>>);
const PRIVATE: &str = "ash.ets.private_tables";
static SHARED: LazyLock<Registry> = LazyLock::new(Registry::default);

/// Private tables belong to the thread that uses them, and to the threads that help it.
fn with_registry<T>(resource: Resource, f: impl FnOnce(&Registry) -> T) -> T {
    if Ets::is_private(resource) { f(&process::shared::<Registry>(PRIVATE)) } else { f(&SHARED) }
}

/// Readers take a snapshot of the rows, so that nothing is locked while filters are evaluated.
pub(super) struct Table {
    pub id: u64,
    pub rows: RwLock<Versioned<Rows>>,
    stopped: AtomicBool,
}
impl Table {
    /// The table of a resource, or `None` when nothing was ever written to it, which is the same as
    /// an empty table.
    pub fn find(resource: Resource, tenant: Option<&Value>) -> Option<Arc<Table>> {
        let name = TableName::new(resource, tenant);
        with_registry(resource, |registry| registry.0.read().get(&name).cloned())
    }
    pub fn find_or_create(resource: Resource, tenant: Option<&Value>) -> Arc<Table> {
        if let Some(table) = Table::find(resource, tenant) {
            return table;
        }
        let new = || {
            Arc::new(Table {
                id: next_id(),
                rows: RwLock::default(),
                stopped: AtomicBool::new(false),
            })
        };
        let name = TableName::new(resource, tenant);
        with_registry(resource, |registry| {
            registry.0.write().entry(name).or_insert_with(new).clone()
        })
    }
    /// Removes a table with everything in it.
    pub fn stop(resource: Resource, tenant: Option<&Value>) {
        let name = TableName::new(resource, tenant);
        let removed = with_registry(resource, |registry| registry.0.write().remove(&name));
        if let Some(table) = removed {
            table.stopped.store(true, Ordering::Release);
        }
    }
    /// Removes all private tables of this thread and the threads that help it.
    pub fn stop_private() {
        let registry = process::shared::<Registry>(PRIVATE);
        for (_, table) in registry.0.write().drain() {
            table.stopped.store(true, Ordering::Release);
        }
    }
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// The fields and values of a record that identify it, without the period of temporal resources.
pub(super) fn primary_key(resource: Resource, record: &Record) -> Vec<(Atom, Value)> {
    resource.primary_key().iter().map(|name| (*name, record.value(*name))).collect()
}
/// The key that a record is stored under. The versions of a record of a temporal resource are told
/// apart by their period.
pub(super) fn storage_key(resource: Resource, record: &Record) -> Key {
    let mut key = primary_key(resource, record);
    if let Some(period) = resource.temporal_attribute() {
        insert_period(&mut key, period, record.value(period));
    }
    Arc::new(key)
}
/// The key of a new record of a resource without a primary key.
pub(super) fn synthetic_key() -> Key {
    Arc::new(vec![(Atom::new("__ash_synthetic_key__"), Value::from(next_id()))])
}
/// Sets the period in a key.
pub(super) fn insert_period(key: &mut Vec<(Atom, Value)>, name: Atom, period: Value) {
    match key.iter_mut().find(|(field, _)| *field == name) {
        Some((_, value)) => *value = period,
        None => key.push((name, period)),
    }
}
