//! Tables and transactions.

use super::disk::{Change, Disk, DiskOptions};
use super::locks::{Locks, Mode, Refused};
use crate::data_layer::memory::Row;
use crate::data_layer::ordered::{Chunk, Versioned, read_chunk};
use crate::data_layer::{TransactionBody, TransactionOutcome};
use crate::process::{self, TransactionMark};
use crate::{AshError, Atom, Result, Value};
use parking_lot::{MappedRwLockReadGuard, Mutex, RwLock, RwLockReadGuard};
use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// The values of the primary key.
pub(super) type Key = Arc<Vec<Value>>;
pub(super) type Rows = BTreeMap<Key, Arc<Row>>;
/// What a transaction wrote to a table. `None` for deleted rows.
type TableWrites = BTreeMap<Key, Option<Arc<Row>>>;
pub(super) type Writes = HashMap<Atom, TableWrites>;

#[derive(Default)]
struct Table {
    rows: RwLock<Versioned<Rows>>,
}
impl Table {
    fn read(&self) -> MappedRwLockReadGuard<'_, Rows> {
        RwLockReadGuard::map(self.rows.read(), |rows: &Versioned<Rows>| &**rows)
    }
}
#[derive(Default)]
struct Store {
    tables: RwLock<BTreeMap<Atom, Arc<Table>>>,
    disk: Mutex<Option<Disk>>,
    locks: Locks,
}
static STORE: LazyLock<Store> = LazyLock::new(Store::default);

fn table(name: Atom) -> Result<Arc<Table>> {
    STORE.tables.read().get(&name).cloned().ok_or_else(|| {
        AshError::unknown(format!(
            "the table {name:?} does not exist, create it with `Mnesia::start`"
        ))
    })
}

// ---------------------------------------------------------------------------------- Tables

/// Opens the store on disk, and loads what is stored there.
pub(super) fn open(options: DiskOptions) -> Result<()> {
    let mut disk = STORE.disk.lock();
    if disk.is_some() {
        return Err(AshError::unknown("the store is already running, stop it first"));
    }
    let (mut opened, contents) = Disk::open(options)?;
    let mut tables = STORE.tables.write();
    let unknown: Vec<Atom> =
        tables.keys().copied().filter(|name| !contents.contains_key(name)).collect();
    for name in unknown {
        opened.append(&Change::CreateTable(name))?;
        let rows = tables[&name].rows.read();
        let writes = rows.iter().map(|(key, row)| (key.clone(), Some(row.clone()))).collect();
        opened.append(&Change::Transaction(&Writes::from([(name, writes)])))?;
    }
    for (name, rows) in contents {
        tables.insert(name, Arc::new(Table { rows: RwLock::new(Versioned::new(rows)) }));
    }
    *disk = Some(opened);
    Ok(())
}
/// Closes the files, and forgets all tables.
pub(super) fn close() -> Result<()> {
    let mut disk = STORE.disk.lock();
    let result = disk.as_mut().map_or(Ok(()), Disk::flush);
    *disk = None;
    STORE.tables.write().clear();
    result
}
/// Returns whether the table did not exist.
pub(super) fn create_table(name: Atom) -> Result<bool> {
    let mut disk = STORE.disk.lock();
    if STORE.tables.read().contains_key(&name) {
        return Ok(false);
    }
    if let Some(disk) = &mut *disk {
        disk.append(&Change::CreateTable(name))?;
    }
    STORE.tables.write().insert(name, Arc::default());
    Ok(true)
}
/// Waits for the transactions that use the table. Returns whether it existed.
pub(super) fn delete_table(name: Atom) -> Result<bool> {
    let mut deleted = false;
    run(&mut || match lock(name, None, Mode::Write).and_then(|()| {
        let mut disk = STORE.disk.lock();
        deleted = STORE.tables.read().contains_key(&name);
        if deleted && let Some(disk) = &mut *disk {
            disk.append(&Change::DeleteTable(name))?;
        }
        STORE.tables.write().remove(&name);
        Ok(())
    }) {
        Ok(()) => TransactionOutcome::Commit,
        Err(error) => TransactionOutcome::Rollback(error),
    })?;
    Ok(deleted)
}
/// Replaces the snapshot and the log on disk by a new snapshot.
pub(super) fn write_snapshot() -> Result<()> {
    match &mut *STORE.disk.lock() {
        Some(disk) => snapshot(disk),
        None => Ok(()),
    }
}
fn snapshot(disk: &mut Disk) -> Result<()> {
    let tables = STORE.tables.read().clone();
    disk.snapshot(tables.iter().map(|(name, table)| (*name, table.read())))
}

// ---------------------------------------------------------------------------------- Transactions

const OPEN: &str = "ash.mnesia.transaction";

pub(super) struct Transaction {
    /// Lower for older transactions.
    id: u64,
    /// Whether it can be started again when it can not get a lock. A transaction that runs an action
    /// can not, because its hooks have to run once.
    repeatable: bool,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    writes: Writes,
    failure: Option<Failure>,
}
struct Failure {
    error: AshError,
    /// Set when all transactions around the failed one have to end too.
    refused: Option<Refused>,
    fatal: bool,
}

/// The transaction that is open in this thread.
pub(super) fn current() -> Option<Arc<Transaction>> {
    process::handle(OPEN)
}
struct Open {
    transaction: Arc<Transaction>,
    _mark: TransactionMark,
}
impl Open {
    fn new(repeatable: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let transaction = Arc::new(Transaction { id, repeatable, state: Mutex::default() });
        process::put_handle(OPEN, transaction.clone());
        Open { transaction, _mark: TransactionMark::new(None) }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        process::delete_handle(OPEN);
        let error = AshError::framework("the transaction has already ended");
        self.transaction.fail(error, None, true);
        STORE.locks.release(self.transaction.id);
    }
}

impl Transaction {
    fn fail(&self, error: AshError, refused: Option<Refused>, fatal: bool) -> AshError {
        let failure = Failure { error, refused, fatal };
        self.state.lock().failure.get_or_insert(failure).error.clone()
    }
    /// Makes sure that the innermost open transaction is rolled back.
    pub fn roll_back(&self, error: AshError) {
        self.fail(error, None, false);
    }
    pub fn failure(&self) -> Option<AshError> {
        self.state.lock().failure.as_ref().map(|failure| failure.error.clone())
    }
    fn check(&self) -> Result<()> {
        self.failure().map_or(Ok(()), Err)
    }
    fn commit(&self) -> Result<()> {
        self.check()?;
        let writes = std::mem::take(&mut self.state.lock().writes);
        if writes.values().all(BTreeMap::is_empty) {
            return Ok(());
        }
        let tables: Vec<(Arc<Table>, &TableWrites)> = writes
            .iter()
            .map(|(name, writes)| Ok((table(*name)?, writes)))
            .collect::<Result<_>>()?;
        let mut disk = STORE.disk.lock();
        let Some(disk) = &mut *disk else {
            // Only the log needs an order between transactions that write to different records.
            drop(disk);
            apply(&tables);
            return Ok(());
        };
        disk.append(&Change::Transaction(&writes))?;
        apply(&tables);
        if disk.needs_snapshot()
            && let Err(error) = snapshot(disk)
        {
            // The transaction is in the log, so it is committed all the same.
            crate::config::log(crate::config::LogLevel::Error, &error.to_string());
        }
        Ok(())
    }
}
fn apply(tables: &[(Arc<Table>, &TableWrites)]) {
    for (table, writes) in tables {
        let mut rows = table.rows.write();
        for (key, row) in *writes {
            match row {
                Some(row) => rows.insert(key.clone(), row.clone()),
                None => rows.remove(key),
            };
        }
    }
}

/// Runs an operation of the data layer in a transaction, which can be repeated.
pub(super) fn run(body: TransactionBody<'_>) -> Result<()> {
    if current().is_some() {
        return run_nested(body);
    }
    let open = Open::new(true);
    loop {
        let result = match body() {
            TransactionOutcome::Commit => open.transaction.commit(),
            TransactionOutcome::Rollback(error) => Err(error),
        };
        let mut state = open.transaction.state.lock();
        let refused = state.failure.as_mut().and_then(|failure| failure.refused.take());
        let Some(refused) = refused else {
            return result;
        };
        *state = State::default();
        drop(state);
        STORE.locks.release(open.transaction.id);
        STORE.locks.wait_for_release(refused);
    }
}
/// Runs an action in a transaction. The tables that it will write to are locked before any of it
/// runs, because it can not be repeated when it meets a lock later.
pub(super) fn run_once(body: TransactionBody<'_>, mut tables: Vec<Atom>) -> Result<()> {
    if current().is_some() {
        return run_nested(body);
    }
    tables.sort_unstable();
    tables.dedup();
    let open = Open::new(false);
    let lock_all = || {
        tables
            .iter()
            .try_for_each(|table| STORE.locks.lock(open.transaction.id, *table, None, Mode::Write))
    };
    while let Err(refused) = lock_all() {
        STORE.locks.release(open.transaction.id);
        STORE.locks.wait_for_release(refused);
    }
    match body() {
        TransactionOutcome::Commit => open.transaction.commit(),
        TransactionOutcome::Rollback(error) => Err(error),
    }
}
/// A nested transaction can be rolled back on its own. What it writes is committed by the outermost
/// one.
fn run_nested(body: TransactionBody<'_>) -> Result<()> {
    let transaction = current().expect("the outer transaction is open");
    transaction.check()?;
    let before = transaction.state.lock().writes.clone();
    let restore = Restore { transaction: &transaction, before: Some(before) };
    let outcome = body();
    let failure = {
        let mut state = transaction.state.lock();
        match &state.failure {
            Some(failure) if failure.fatal => Some(failure.error.clone()),
            _ => state.failure.take().map(|failure| failure.error),
        }
    };
    match (failure, outcome) {
        (Some(error), _) | (None, TransactionOutcome::Rollback(error)) => Err(error),
        (None, TransactionOutcome::Commit) => {
            restore.keep();
            Ok(())
        }
    }
}
/// Undoes the writes of a nested transaction when it does not commit, also when it panics.
struct Restore<'a> {
    transaction: &'a Transaction,
    before: Option<Writes>,
}
impl Restore<'_> {
    fn keep(mut self) {
        self.before = None;
    }
}
impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if let Some(before) = self.before.take() {
            self.transaction.state.lock().writes = before;
        }
    }
}

// ---------------------------------------------------------------------------------- Access

fn open_transaction() -> Result<Arc<Transaction>> {
    let transaction = current()
        .ok_or_else(|| AshError::framework("the store can only be used in a transaction"))?;
    transaction.check()?;
    Ok(transaction)
}
fn lock(table: Atom, record: Option<&Key>, mode: Mode) -> Result<()> {
    let transaction = open_transaction()?;
    STORE.locks.lock(transaction.id, table, record, mode).map_err(|refused| {
        let error = AshError::unknown(format!(
            "the transaction was aborted, because another one holds a lock on the table {table:?}. \
             List every resource that an action writes to in its `touches_resources`, so that their \
             tables are locked before it runs"
        ));
        transaction.fail(error, transaction.repeatable.then_some(refused), true)
    })
}
fn written(table: Atom, key: &Key) -> Option<Option<Arc<Row>>> {
    current()?.state.lock().writes.get(&table)?.get(key).cloned()
}
pub(super) fn read(name: Atom, key: &Key) -> Result<Option<Arc<Row>>> {
    read_locked(name, key, Mode::Read)
}
/// Reads a row, and locks it for writing it later in the same transaction.
pub(super) fn read_for_update(name: Atom, key: &Key) -> Result<Option<Arc<Row>>> {
    read_locked(name, key, Mode::Write)
}
fn read_locked(name: Atom, key: &Key, mode: Mode) -> Result<Option<Arc<Row>>> {
    lock(name, Some(key), mode)?;
    let table = table(name)?;
    Ok(match written(name, key) {
        Some(written) => written,
        None => table.rows.read().get(key).cloned(),
    })
}
/// All rows of a table, in the order of their keys.
pub(super) fn read_all(name: Atom) -> Result<Vec<Arc<Row>>> {
    lock(name, None, Mode::Read)?;
    let table = table(name)?;
    let transaction = open_transaction()?;
    let state = transaction.state.lock();
    let Some(writes) = state.writes.get(&name).filter(|writes| !writes.is_empty()) else {
        return Ok(table.rows.read().values().cloned().collect());
    };
    let mut rows = table.read().clone();
    for (key, row) in writes {
        match row {
            Some(row) => rows.insert(key.clone(), row.clone()),
            None => rows.remove(key),
        };
    }
    Ok(rows.into_values().collect())
}
/// At most `count` rows of a table in the order of their keys, or the reverse.
pub(super) fn read_some(
    name: Atom,
    start: Bound<Key>,
    descending: bool,
    count: usize,
) -> Result<Chunk<Key>> {
    lock(name, None, Mode::Read)?;
    let table = table(name)?;
    let transaction = open_transaction()?;
    let state = transaction.state.lock();
    let written = state.writes.get(&name);
    Ok(read_chunk(&table.rows.read(), written, start, descending, count))
}
/// Writes a row, or deletes it.
pub(super) fn write(name: Atom, key: Key, row: Option<Row>) -> Result<()> {
    lock(name, Some(&key), Mode::Write)?;
    table(name)?;
    let transaction = open_transaction()?;
    let mut state = transaction.state.lock();
    state.writes.entry(name).or_default().insert(key, row.map(Arc::new));
    Ok(())
}
