//! The locks of the transactions that write to shared tables.
//!
//! A lock is for one item of a table (the primary key of a record, or the value of an identity), or
//! for the whole table. An item conflicts with itself and with the whole table, which conflicts
//! with every item. A transaction is granted what it already holds, and every item of a table that
//! it holds as a whole. A request is granted when it conflicts with nothing that another
//! transaction holds or asked for before, so conflicting requests are granted in the order they
//! arrive. Each waits as long as its transaction may run, and one is only refused when its wait
//! would deadlock.

use super::table::TableName;
use crate::{Atom, Value};
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Item {
    /// The whole table.
    Table,
    Record(Vec<(Atom, Value)>),
    /// An identity with its values in comparable form, or all values of the identity when their
    /// types have no comparable form.
    Identity(Atom, Option<Vec<Value>>),
}
impl Item {
    fn conflicts_with(&self, other: &Item) -> bool {
        matches!((self, other), (Item::Table, _) | (_, Item::Table)) || self == other
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum LockError {
    /// Waiting would never end.
    Deadlock,
    Timeout,
}

/// Who asks for a lock.
pub(super) struct Requester<'a> {
    /// The transaction that will hold the lock.
    pub transaction: u64,
    /// Every transaction that is open in the thread that asks. None of them ends before the request
    /// is answered.
    pub open: &'a [u64],
    /// The name of the thread that opened the transaction.
    pub thread: &'a str,
}

struct Request {
    ticket: u64,
    transaction: u64,
    open: Vec<u64>,
    item: Item,
    /// Notified when the request is granted.
    granted: Arc<Condvar>,
}
#[derive(Default)]
struct TableLocks {
    held: HashMap<Item, u64>,
    queue: Vec<Request>,
}
impl TableLocks {
    /// The transactions that a request waits for: those that hold a lock it conflicts with, and
    /// those among the first `ahead` in the queue that ask for one.
    fn blockers(&self, transaction: u64, item: &Item, ahead: usize) -> Vec<u64> {
        let holds = |item: &Item| self.held.get(item) == Some(&transaction);
        if holds(&Item::Table) || holds(item) {
            return vec![];
        }
        let mut blockers: Vec<u64> = match item {
            Item::Table => self.held.values().copied().collect(),
            item => [item, &Item::Table].iter().filter_map(|i| self.held.get(i)).copied().collect(),
        };
        let asked = self.queue[..ahead].iter().filter(|r| r.item.conflicts_with(item));
        blockers.extend(asked.map(|request| request.transaction));
        blockers.retain(|blocker| *blocker != transaction);
        blockers
    }
    /// Adds the transactions that wait on one of `waiting`.
    fn add_waiting(&self, waiting: &mut HashSet<u64>) {
        let mut asked: Vec<&Request> = vec![];
        for request in &self.queue {
            let blocks = |other: &u64| *other != request.transaction && waiting.contains(other);
            let held = match &request.item {
                Item::Table => self.held.values().any(blocks),
                item => [item, &Item::Table].iter().filter_map(|i| self.held.get(i)).any(blocks),
            };
            let conflicts = |before: &&Request| {
                before.transaction != request.transaction
                    && before.item.conflicts_with(&request.item)
            };
            if held || asked.iter().any(conflicts) {
                waiting.extend(&request.open);
            }
            if waiting.contains(&request.transaction) {
                asked.push(request);
            }
        }
    }
    /// Whether the request at a position in the queue still has to wait.
    fn is_blocked(&self, position: usize) -> bool {
        let Request { transaction, item, .. } = &self.queue[position];
        let others = |item: &Item| self.held.get(item).is_some_and(|holder| holder != transaction);
        // Mostly, somebody else holds the item itself, and the queue does not matter
        others(item)
            || others(&Item::Table)
            || !self.blockers(*transaction, item, position).is_empty()
    }
    /// Grants the waiting requests that conflict with nothing that is held or was asked for before.
    fn grant(&mut self) {
        let mut position = 0;
        while position < self.queue.len() {
            if !self.is_blocked(position) {
                let request = self.queue.remove(position);
                request.granted.notify_one();
                self.held.insert(request.item, request.transaction);
            } else {
                position += 1;
            }
        }
    }
}

#[derive(Default)]
struct Locks {
    tables: HashMap<TableName, TableLocks>,
    /// The threads that opened the transactions that asked for locks.
    threads: HashMap<u64, String>,
    next_ticket: u64,
}
static LOCKS: LazyLock<Mutex<Locks>> = LazyLock::new(Default::default);

impl Locks {
    /// Whether one of `blockers` waits, maybe through others, on one of `targets`. A transaction
    /// waits when any thread in which it is open waits.
    fn wait_on(&self, blockers: &[u64], targets: &[u64]) -> bool {
        let block_nobody = |table: &TableLocks| {
            let mut asking = table.queue.iter().map(|request| &request.transaction);
            !table.held.values().any(|holder| targets.contains(holder))
                && !asking.any(|transaction| targets.contains(transaction))
        };
        let mut waiting: HashSet<u64> = targets.iter().copied().collect();
        if self.tables.values().all(block_nobody) {
            return blockers.iter().any(|blocker| waiting.contains(blocker));
        }
        loop {
            if blockers.iter().any(|blocker| waiting.contains(blocker)) {
                return true;
            }
            let before = waiting.len();
            self.tables.values().for_each(|table| table.add_waiting(&mut waiting));
            if waiting.len() == before {
                return false;
            }
        }
    }
    fn change(&mut self, table: &TableName, f: impl FnOnce(&mut TableLocks)) {
        if let Some(locks) = self.tables.get_mut(table) {
            f(locks);
            locks.grant();
            if locks.held.is_empty() && locks.queue.is_empty() {
                self.tables.remove(table);
            }
        }
    }
}

fn lock_state() -> MutexGuard<'static, Locks> {
    LOCKS.lock()
}

/// Locks an item of a table for a transaction, until [`unlock`] or [`release`].
pub(super) fn lock(
    table: &TableName,
    item: Item,
    requester: Requester<'_>,
    deadline: Option<Instant>,
) -> Result<(), LockError> {
    let Requester { transaction, open, thread } = requester;
    let mut state = lock_state();
    state.threads.entry(transaction).or_insert_with(|| thread.to_owned());
    let locks = state.tables.entry(table.clone()).or_default();
    let blockers = locks.blockers(transaction, &item, locks.queue.len());
    if blockers.is_empty() {
        if locks.held.get(&Item::Table) != Some(&transaction) {
            locks.held.insert(item, transaction);
        }
        return Ok(());
    }
    let mut targets = open.to_vec();
    targets.push(transaction);
    if state.wait_on(&blockers, &targets) {
        return Err(LockError::Deadlock);
    }
    let ticket = state.next_ticket;
    state.next_ticket += 1;
    let granted = Arc::new(Condvar::new());
    let request = Request { ticket, transaction, open: targets, item, granted: granted.clone() };
    state.tables.entry(table.clone()).or_default().queue.push(request);
    loop {
        let timed_out = match deadline {
            Some(deadline) => granted.wait_until(&mut state, deadline).timed_out(),
            None => {
                granted.wait(&mut state);
                false
            }
        };
        let waits = |request: &Request| request.ticket == ticket;
        let waiting = state.tables.get(table).is_some_and(|locks| locks.queue.iter().any(waits));
        if !waiting {
            return Ok(());
        }
        if timed_out {
            state.change(table, |locks| locks.queue.retain(|request| !waits(request)));
            return Err(LockError::Timeout);
        }
    }
}
/// Gives up one lock of a transaction before it ends.
pub(super) fn unlock(table: &TableName, item: &Item, transaction: u64) {
    lock_state().change(table, |locks| {
        if locks.held.get(item) == Some(&transaction) {
            locks.held.remove(item);
        }
    });
}
/// Gives up the locks of a transaction when it ends.
pub(super) fn release(transaction: u64, locked: HashMap<TableName, Vec<Item>>) {
    let mut state = lock_state();
    state.threads.remove(&transaction);
    for (table, items) in locked {
        state.change(&table, |locks| {
            for item in items {
                if locks.held.get(&item) == Some(&transaction) {
                    locks.held.remove(&item);
                }
            }
        });
    }
}
/// The names of the threads whose transactions, other than the given one, hold a lock of a table.
pub(super) fn holders(table: &TableName, transaction: u64) -> Vec<String> {
    let state = lock_state();
    let held = state.tables.get(table).into_iter().flat_map(|locks| locks.held.values());
    let transactions: HashSet<&u64> = held.filter(|holder| **holder != transaction).collect();
    let mut threads: Vec<String> =
        transactions.into_iter().filter_map(|id| state.threads.get(id)).cloned().collect();
    threads.sort_unstable();
    threads.dedup();
    threads
}
