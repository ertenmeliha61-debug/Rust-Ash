//! The locks of transactions.
//!
//! A lock covers a record or a whole table, for reading or writing. A transaction only ever waits
//! for younger ones, so there are no deadlocks. One that meets a lock of an older transaction has to
//! give up everything and start again.

use super::store::Key;
use crate::Atom;
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Read,
    Write,
}
type Holders = HashMap<u64, Mode>;

#[derive(Default)]
struct TableLocks {
    whole: Holders,
    records: HashMap<Key, Holders>,
}
impl TableLocks {
    /// Whether the transaction already holds what it asks for.
    fn is_covered(&self, request: &Request) -> bool {
        let covers = |holders: &Holders| {
            let held = holders.get(&request.transaction);
            held.is_some_and(|held| *held == Mode::Write || request.mode == Mode::Read)
        };
        let record = request.record.as_ref().and_then(|record| self.records.get(record));
        covers(&self.whole) || record.is_some_and(covers)
    }
}
#[derive(PartialEq)]
struct Request {
    transaction: u64,
    table: Atom,
    /// `None` for the whole table.
    record: Option<Key>,
    mode: Mode,
}
impl Request {
    fn conflicts_with(&self, other: &Request) -> bool {
        self.table == other.table
            && self.transaction != other.transaction
            && (self.mode == Mode::Write || other.mode == Mode::Write)
            && (self.record.is_none() || other.record.is_none() || self.record == other.record)
    }
}

#[derive(Default)]
struct State {
    tables: HashMap<Atom, TableLocks>,
    /// What each transaction holds locks for, by table.
    held: HashMap<u64, HashMap<Atom, Vec<Option<Key>>>>,
    waiting: Vec<Request>,
    /// Counts the transactions that gave up their locks.
    releases: u64,
}
impl State {
    /// The transactions that hold a lock that conflicts with a request, and the older ones that wait
    /// for one.
    fn blockers(&self, request: &Request) -> Vec<u64> {
        let conflicting = |holders: &Holders| -> Vec<u64> {
            holders
                .iter()
                .filter(|(transaction, mode)| {
                    **transaction != request.transaction
                        && (request.mode == Mode::Write || **mode == Mode::Write)
                })
                .map(|(transaction, _)| *transaction)
                .collect()
        };
        let mut blockers = vec![];
        if let Some(locks) = self.tables.get(&request.table) {
            if locks.is_covered(request) {
                return blockers;
            }
            blockers.extend(conflicting(&locks.whole));
            match &request.record {
                Some(record) => {
                    blockers.extend(locks.records.get(record).map(conflicting).unwrap_or_default())
                }
                None => locks.records.values().for_each(|h| blockers.extend(conflicting(h))),
            }
        }
        // Whoever waits for the table already waits for a transaction that has a lock in it.
        let held = self.held.get(&request.transaction);
        if !held.is_some_and(|held| held.contains_key(&request.table)) {
            let older = self.waiting.iter().filter(|other| {
                other.transaction < request.transaction && other.conflicts_with(request)
            });
            blockers.extend(older.map(|other| other.transaction));
        }
        blockers
    }
    fn grant(&mut self, request: Request) {
        let locks = self.tables.entry(request.table).or_default();
        let record = request.record.clone();
        let holders = match request.record {
            Some(record) => locks.records.entry(record).or_default(),
            None => &mut locks.whole,
        };
        match holders.entry(request.transaction) {
            Entry::Vacant(entry) => {
                entry.insert(request.mode);
                let held = self.held.entry(request.transaction).or_default();
                held.entry(request.table).or_default().push(record);
            }
            Entry::Occupied(mut entry) if request.mode == Mode::Write => {
                entry.insert(Mode::Write);
            }
            Entry::Occupied(_) => {}
        }
    }
}

/// An older transaction holds the lock.
#[derive(Debug)]
pub(super) struct Refused {
    /// Pass this to [`Locks::wait_for_release`] before trying again.
    releases: u64,
}

#[derive(Default)]
pub(super) struct Locks {
    state: Mutex<State>,
    changed: Condvar,
}
impl Locks {
    /// Locks a record, or a whole table for `None`.
    pub fn lock(
        &self,
        transaction: u64,
        table: Atom,
        record: Option<&Key>,
        mode: Mode,
    ) -> Result<(), Refused> {
        let request = || Request { transaction, table, record: record.cloned(), mode };
        let mut state = self.state.lock();
        loop {
            let blockers = state.blockers(&request());
            if blockers.is_empty() {
                state.grant(request());
                return Ok(());
            }
            if blockers.iter().any(|blocker| *blocker < transaction) {
                return Err(Refused { releases: state.releases });
            }
            state.waiting.push(request());
            self.changed.wait(&mut state);
            let position = state.waiting.iter().position(|waiting| *waiting == request());
            state.waiting.remove(position.expect("only this thread removes its request"));
        }
    }
    /// Gives up every lock of a transaction.
    pub fn release(&self, transaction: u64) {
        let mut state = self.state.lock();
        for (table, records) in state.held.remove(&transaction).unwrap_or_default() {
            let Some(locks) = state.tables.get_mut(&table) else { continue };
            locks.whole.remove(&transaction);
            for record in records.into_iter().flatten() {
                if let Entry::Occupied(mut holders) = locks.records.entry(record) {
                    holders.get_mut().remove(&transaction);
                    if holders.get().is_empty() {
                        holders.remove();
                    }
                }
            }
            if locks.whole.is_empty() && locks.records.is_empty() {
                state.tables.remove(&table);
            }
        }
        state.releases += 1;
        self.changed.notify_all();
    }
    /// Waits until any transaction gave up its locks since a request was refused.
    pub fn wait_for_release(&self, refused: Refused) {
        let mut state = self.state.lock();
        while state.releases == refused.releases {
            self.changed.wait(&mut state);
        }
    }
}
