//! Transactions of the resources that share a `transaction_group`.
//!
//! A transaction reads committed data. Its writes wait in its store until it commits: its own reads
//! see them over the tables, everybody else reads only what was committed, and a rollback or a
//! timeout leaves the tables as they were. Reads take no locks. A write locks what it writes, the
//! record and the identity values it takes, until the transaction ends. A lock that another
//! transaction holds is waited for, and the transaction only fails when waiting would deadlock. The
//! timeout is checked at each table that is read or written, and by the commit.
//!
//! Helper threads share the open transactions of the thread that started them.

use super::Ets;
use super::locks::{self, Item, LockError, Requester};
use super::table::{Key, Rows, Table, TableName, next_id};
use crate::data_layer::memory::Row;
use crate::data_layer::ordered::{Chunk, read_chunk};
use crate::data_layer::{
    DlError, DlResult, TransactionBody, TransactionOutcome, TransactionReason,
};
use crate::error::{ErrorKind, Result};
use crate::process::{self, TransactionMark};
use crate::{AshError, Atom, Resource, Value};
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::sync::Arc;
use std::time::{Duration, Instant};

const OPEN: &str = "ash.ets.transactions";
type OpenTransactions = Vec<Arc<Transaction>>;

pub(super) struct Transaction {
    id: u64,
    group: Atom,
    timeout: Option<u64>,
    deadline: Option<Instant>,
    name: String,
    thread: String,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    /// What was written, by the id of the table.
    stores: HashMap<u64, Store>,
    locked: HashMap<TableName, Vec<Item>>,
    /// Why the transaction has to be rolled back.
    failed: Option<AshError>,
}
struct Store {
    table: Arc<Table>,
    /// `None` for deleted rows.
    writes: BTreeMap<Key, Option<Arc<Row>>>,
}

fn open_transactions() -> Arc<OpenTransactions> {
    process::handle(OPEN).unwrap_or_default()
}
fn thread_name() -> String {
    let thread = std::thread::current();
    thread.name().map_or_else(|| format!("{:?}", thread.id()), str::to_owned)
}

impl Transaction {
    fn new(
        resource: Resource,
        group: Atom,
        timeout: Option<u64>,
        reason: &TransactionReason,
    ) -> Self {
        let metadata = |name| reason.metadata.get_atom(name);
        let name = match (metadata("resource"), metadata("action")) {
            (Some(resource), Some(Value::Atom(action))) => format!("{resource:?}.{action}"),
            _ => format!("{resource:?}"),
        };
        Transaction {
            id: next_id(),
            group,
            timeout,
            deadline: timeout.map(|timeout| Instant::now() + Duration::from_millis(timeout)),
            name,
            thread: thread_name(),
            state: Mutex::default(),
        }
    }
    /// The transaction that is open for a resource in this thread.
    pub fn current(resource: Resource) -> Option<Arc<Transaction>> {
        let group = Ets::transaction_group(resource)?;
        open_transactions().iter().find(|transaction| transaction.group == group).cloned()
    }
    /// The open transaction that writes to a table.
    fn writing_to(table: &Table) -> Option<Arc<Transaction>> {
        let open = open_transactions();
        open.iter().rev().find(|t| t.state.lock().stores.contains_key(&table.id)).cloned()
    }
    /// Makes sure that the transaction is rolled back. The first error is kept.
    pub fn fail(&self, error: AshError) -> AshError {
        self.state.lock().failed.get_or_insert(error).clone()
    }
    pub fn failure(&self) -> Option<AshError> {
        self.state.lock().failed.clone()
    }
    fn timeout_error(&self) -> AshError {
        AshError::new(ErrorKind::Timeout)
            .with("timeout", self.timeout)
            .with("name", self.name.as_str())
    }
    fn check(&self) -> Result<()> {
        if let Some(error) = &self.state.lock().failed {
            return Err(error.clone());
        }
        match self.deadline {
            Some(deadline) if Instant::now() > deadline => Err(self.fail(self.timeout_error())),
            _ => Ok(()),
        }
    }
    fn lock(&self, table: TableName, item: Item, resource: Resource) -> Result<()> {
        let open: Vec<u64> = open_transactions().iter().map(|t| t.id).collect();
        let requester = Requester { transaction: self.id, open: &open, thread: &self.thread };
        match locks::lock(&table, item.clone(), requester, self.deadline) {
            Ok(()) => {
                self.state.lock().locked.entry(table).or_default().push(item);
                Ok(())
            }
            Err(LockError::Timeout) => Err(self.fail(self.timeout_error())),
            Err(LockError::Deadlock) => Err(self.fail(AshError::unknown(format!(
                "deadlock detected while waiting for a lock of {resource:?}"
            )))),
        }
    }
    fn commit(&self) -> Result<()> {
        self.check()?;
        let mut stores: Vec<Store> =
            std::mem::take(&mut self.state.lock().stores).into_values().collect();
        if stores.iter().any(|store| store.table.is_stopped()) {
            return Err(AshError::unknown(
                "a table written in the transaction was stopped before it committed",
            ));
        }
        // Everything becomes visible at once. The order prevents commits from blocking each other.
        stores.sort_by_key(|store| store.table.id);
        let mut tables: Vec<_> = stores.iter().map(|store| store.table.rows.write()).collect();
        for (rows, store) in tables.iter_mut().zip(&stores) {
            apply(rows, store.writes.iter().map(|(key, row)| (key.clone(), row.clone())));
        }
        Ok(())
    }
}
fn apply(rows: &mut Rows, writes: impl IntoIterator<Item = (Key, Option<Arc<Row>>)>) {
    for (key, row) in writes {
        match row {
            Some(row) => rows.insert(key, row),
            None => rows.remove(&key),
        };
    }
}

/// Keeps a transaction open in this thread, and ends it when dropped, also by a panic.
struct Open {
    transaction: Arc<Transaction>,
    before: Arc<OpenTransactions>,
    _mark: TransactionMark,
}
impl Open {
    fn new(transaction: Arc<Transaction>) -> Self {
        let before = open_transactions();
        let mut open = (*before).clone();
        open.push(transaction.clone());
        process::put_handle(OPEN, Arc::new(open));
        Open { transaction, before, _mark: TransactionMark::new(None) }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        process::put_handle(OPEN, self.before.clone());
        self.transaction.fail(AshError::framework("the transaction has already ended"));
        let mut state = self.transaction.state.lock();
        state.stores.clear();
        let locked = std::mem::take(&mut state.locked);
        drop(state);
        locks::release(self.transaction.id, locked);
    }
}

/// Runs `body` in a new transaction of the group of the resource.
pub(super) fn run(
    resource: Resource,
    body: TransactionBody<'_>,
    timeout: Option<u64>,
    reason: &TransactionReason,
) -> Result<()> {
    let Some(group) = Ets::transaction_group(resource) else {
        return match body() {
            TransactionOutcome::Commit => Ok(()),
            TransactionOutcome::Rollback(error) => Err(error),
        };
    };
    let open = Open::new(Arc::new(Transaction::new(resource, group, timeout, reason)));
    match body() {
        TransactionOutcome::Commit => open.transaction.commit(),
        TransactionOutcome::Rollback(error) => Err(error),
    }
}
/// Runs a write. A write to a shared table of a group that is made outside of any transaction runs
/// in one of its own, so that it waits for the transactions that hold what it writes. An update or
/// destroy for a tenant without a table has nothing to wait for.
pub(super) fn write<T>(
    resource: Resource,
    tenant: Option<&Value>,
    creates_table: bool,
    f: impl FnOnce() -> DlResult<T>,
) -> DlResult<T> {
    let needs_transaction = Ets::transaction_group(resource).is_some()
        && !Ets::is_private(resource)
        && Transaction::current(resource).is_none()
        && (creates_table || Table::find(resource, tenant).is_some());
    if !needs_transaction {
        return f();
    }
    let reason = TransactionReason { tenant: tenant.cloned(), ..TransactionReason::custom() };
    let mut f = Some(f);
    let mut result: Option<DlResult<T>> = None;
    let mut body = || {
        let written = f.take().expect("the body runs once")();
        let outcome = match &written {
            Ok(_) => TransactionOutcome::Commit,
            Err(error) => TransactionOutcome::Rollback(error.error.clone()),
        };
        result = Some(written);
        outcome
    };
    let outcome = run(resource, &mut body, None, &reason);
    match (outcome, result) {
        (Err(error), Some(Ok(_)) | None) => Err(DlError::from(error)),
        (_, Some(result)) => result,
        (Ok(()), None) => unreachable!("a committed transaction has a result"),
    }
}

/// Fails when the transaction that is open for a resource is past its timeout or has to be rolled
/// back.
pub(super) fn check(resource: Resource) -> Result<()> {
    Transaction::current(resource).map_or(Ok(()), |transaction| transaction.check())
}
/// Locks an item of a table for the transaction that is open for the resource. Private tables, which
/// nobody else reaches, need no locks.
pub(super) fn lock(
    resource: Resource,
    tenant: Option<&Value>,
    item: impl FnOnce() -> Item,
) -> Result<()> {
    let Some(transaction) = Transaction::current(resource) else {
        return Ok(());
    };
    transaction.check()?;
    if Ets::is_private(resource) {
        return Ok(());
    }
    transaction.lock(TableName::new(resource, tenant), item(), resource)
}

/// Removes the table of a resource, see [`Ets::stop_tenant`].
pub(super) fn stop(resource: Resource, tenant: Option<&Value>, timeout: Option<u64>) -> Result<()> {
    let group = Ets::transaction_group(resource).filter(|_| !Ets::is_private(resource));
    if group.is_none() || Table::find(resource, tenant).is_none() {
        Table::stop(resource, tenant);
        return Ok(());
    }
    // Asking for the lock of the whole table lets the transactions that hold any of its locks end
    // first, and makes later writes wait until the table is gone.
    let name = TableName::new(resource, tenant);
    let current = Transaction::current(resource);
    let (id, thread) = match &current {
        Some(transaction) => (transaction.id, transaction.thread.clone()),
        None => (next_id(), thread_name()),
    };
    let open: Vec<u64> = open_transactions().iter().map(|t| t.id).collect();
    let requester = Requester { transaction: id, open: &open, thread: &thread };
    let deadline = timeout.map(|timeout| Instant::now() + Duration::from_millis(timeout));
    let result = match locks::lock(&name, Item::Table, requester, deadline) {
        Ok(()) => {
            Table::stop(resource, tenant);
            Ok(())
        }
        Err(LockError::Deadlock) => Err(format!(
            "the table of {resource:?} was not stopped: \
             the transactions holding it wait for one the caller has open"
        )),
        Err(LockError::Timeout) => Err(format!(
            "the table of {resource:?} was not stopped within {}ms: the transactions of {:?} hold it",
            timeout.unwrap_or_default(),
            locks::holders(&name, id),
        )),
    };
    // The transaction of the caller keeps its other locks.
    if current.is_some() {
        locks::unlock(&name, &Item::Table, id);
    } else {
        locks::release(id, HashMap::from([(name, vec![Item::Table])]));
    }
    result.map_err(AshError::unknown)
}

/// The result of [`TableView::replace`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Replaced {
    Done,
    /// The row was changed or deleted since it was read.
    Changed,
    /// There already is a row with one of the new keys.
    Taken,
}
/// A table as the open transaction sees it: with what it wrote over what the table holds.
pub(super) struct TableView {
    table: Arc<Table>,
    transaction: Option<Arc<Transaction>>,
}
impl TableView {
    /// For reading. `None` when nothing was ever written.
    pub fn find(resource: Resource, tenant: Option<&Value>) -> Option<TableView> {
        let table = Table::find(resource, tenant)?;
        let transaction = Transaction::writing_to(&table);
        Some(TableView { table, transaction })
    }
    /// For writing. Get it after the locks for the write, because the table may be stopped while a
    /// lock is waited for.
    pub fn for_update(resource: Resource, tenant: Option<&Value>) -> Option<TableView> {
        Table::find(resource, tenant).map(|table| TableView::held(resource, table))
    }
    /// For writing, creating the table when there is none.
    pub fn for_create(resource: Resource, tenant: Option<&Value>) -> TableView {
        TableView::held(resource, Table::find_or_create(resource, tenant))
    }
    fn held(resource: Resource, table: Arc<Table>) -> TableView {
        if let Some(transaction) = Transaction::current(resource) {
            let store = || Store { table: table.clone(), writes: BTreeMap::new() };
            transaction.state.lock().stores.entry(table.id).or_insert_with(store);
            return TableView { table, transaction: Some(transaction) };
        }
        let transaction = Transaction::writing_to(&table);
        TableView { table, transaction }
    }

    /// What the open transaction wrote.
    fn with_writes<T>(
        &self,
        f: impl FnOnce(&mut BTreeMap<Key, Option<Arc<Row>>>) -> T,
    ) -> Option<Result<T>> {
        let mut state = self.transaction.as_ref()?.state.lock();
        if let Some(error) = &state.failed {
            return Some(Err(error.clone()));
        }
        state.stores.get_mut(&self.table.id).map(|store| Ok(f(&mut store.writes)))
    }
    pub fn get(&self, key: &Key) -> Result<Option<Arc<Row>>> {
        match self.with_writes(|writes| writes.get(key).cloned()).transpose()?.flatten() {
            Some(written) => Ok(written),
            None => Ok(self.table.rows.read().get(key).cloned()),
        }
    }
    /// Counts the changes of the table, without those of the open transaction.
    pub fn version(&self) -> u64 {
        self.table.rows.read().version()
    }
    /// All rows, in the order of their keys.
    pub fn rows(&self) -> Result<Vec<Arc<Row>>> {
        Ok(self
            .scan(|rows| rows.iter().map(|(key, row)| (key.clone(), row.clone())).collect())?
            .into_iter()
            .map(|(_, row)| row)
            .collect())
    }
    /// At most `count` rows in the order of their keys, or the reverse.
    pub fn chunk(&self, start: Bound<Key>, descending: bool, count: usize) -> Result<Chunk<Key>> {
        let read = |written: Option<&BTreeMap<Key, Option<Arc<Row>>>>| {
            read_chunk(&self.table.rows.read(), written, start.clone(), descending, count)
        };
        Ok(match self.with_writes(|writes| read(Some(writes))).transpose()? {
            Some(chunk) => chunk,
            None => read(None),
        })
    }
    /// The keys that a predicate matches, in order.
    pub fn keys(&self, mut matches: impl FnMut(&Key) -> bool) -> Result<Vec<Key>> {
        let rows = self.scan(|rows| {
            let rows = rows.iter().filter(|(key, _)| matches(key));
            rows.map(|(key, row)| (key.clone(), row.clone())).collect()
        })?;
        Ok(rows.into_iter().map(|(key, _)| key).filter(|key| matches(key)).collect())
    }
    /// Merges what the transaction wrote into rows of the table.
    fn scan(
        &self,
        read: impl FnOnce(&Rows) -> Vec<(Key, Arc<Row>)>,
    ) -> Result<Vec<(Key, Arc<Row>)>> {
        let stored = read(&self.table.rows.read());
        let written = self.with_writes(|writes| writes.clone()).transpose()?.unwrap_or_default();
        if written.is_empty() {
            return Ok(stored);
        }
        let mut merged: Rows = stored.into_iter().collect();
        apply(&mut merged, written);
        Ok(merged.into_iter().collect())
    }
    /// Inserts a row unless there is one with the same key. Returns whether it was inserted.
    pub fn insert_new(&self, key: Key, row: Arc<Row>) -> Result<bool> {
        let in_transaction = self.with_writes(|writes| {
            let taken = match writes.get(&key) {
                Some(written) => written.is_some(),
                None => self.table.rows.read().contains_key(&key),
            };
            if !taken {
                writes.insert(key.clone(), Some(row.clone()));
            }
            !taken
        });
        if let Some(inserted) = in_transaction {
            return inserted;
        }
        let mut rows = self.table.rows.write();
        if rows.contains_key(&key) {
            return Ok(false);
        }
        rows.insert(key, row);
        Ok(true)
    }
    /// [`TableView::write`], if the row under `key` is still the one that the changes were made for.
    /// Outside of transactions there are no locks, so another thread may have changed it. A new row
    /// never replaces another one.
    pub fn replace(
        &self,
        key: &Key,
        seen: &Arc<Row>,
        changes: Vec<(Key, Option<Arc<Row>>)>,
    ) -> Result<Replaced> {
        let is_seen = |row: &Arc<Row>| Arc::ptr_eq(row, seen);
        if self.transaction.is_some() {
            if !self.get(key)?.as_ref().is_some_and(is_seen) {
                return Ok(Replaced::Changed);
            }
            for (new, _) in changes.iter().filter(|(new, row)| new != key && row.is_some()) {
                if self.get(new)?.is_some() {
                    return Ok(Replaced::Taken);
                }
            }
            return self.write(changes).map(|()| Replaced::Done);
        }
        let mut rows = self.table.rows.write();
        if !rows.get(key).is_some_and(is_seen) {
            return Ok(Replaced::Changed);
        }
        if changes.iter().any(|(new, row)| new != key && row.is_some() && rows.contains_key(new)) {
            return Ok(Replaced::Taken);
        }
        apply(&mut rows, changes);
        Ok(Replaced::Done)
    }
    /// Writes and deletes (`None`) rows. Readers see all of the changes or none.
    pub fn write(&self, changes: Vec<(Key, Option<Arc<Row>>)>) -> Result<()> {
        let mut changes = Some(changes);
        let mut take = || changes.take().into_iter().flatten();
        match self.with_writes(|writes| writes.extend(take())) {
            Some(result) => result,
            None => {
                apply(&mut self.table.rows.write(), take());
                Ok(())
            }
        }
    }
}
