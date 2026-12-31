//! Where jobs are kept.

use crate::entry::Entry;
use ash::{Atom, Result, UtcDateTime};
use parking_lot::{Condvar, Mutex};
use std::sync::Arc;
use std::time::Duration;

pub(crate) trait Store: Send + Sync {
    /// Adds a job, and returns its id. When there is one with the same key, nothing is added, and it is the id of that
    /// one.
    fn add(&self, entry: Entry) -> Result<String>;
    /// Starts the most urgent job of these resources that is due, or whose worker has died.
    fn take(&self, worker: &str, resources: &[Atom], lease: Duration) -> Result<Option<Entry>>;
    /// Keeps others from taking over the running jobs of a worker.
    fn renew(&self, worker: &str, lease: Duration) -> Result<()>;
    /// Saves how it went, unless somebody else has taken over the job.
    fn finish(&self, entry: &Entry) -> Result<bool>;
    /// Lets a dead job run again. Whether there was one.
    fn retry(&self, id: &str) -> Result<bool>;
    /// Whether it was still waiting.
    fn cancel(&self, id: &str) -> Result<bool>;
    /// The latest ones first.
    fn dead(&self) -> Result<Vec<Entry>>;
    /// Whether a job is waiting or running whose key begins with this.
    fn is_busy(&self, prefix: &str) -> Result<bool>;
    /// Deletes what has ended before.
    fn clean(&self, before: UtcDateTime) -> Result<()>;
    fn groups(&self) -> Result<Vec<Group>>;
}

/// All jobs of an action that were added in the same way.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub resource: Atom,
    pub action: Atom,
    pub trigger: Option<Atom>,
    pub waiting: usize,
    pub running: usize,
    pub dead: usize,
    /// When the next one runs that is there already.
    pub next: Option<UtcDateTime>,
    /// The one that was started last.
    pub last: Option<Entry>,
}

/// Wakes up the workers of this process when there is something new.
pub(crate) struct Bell {
    rung: Mutex<u64>,
    condition: Condvar,
}
pub(crate) static BELL: Bell = Bell { rung: Mutex::new(0), condition: Condvar::new() };
impl Bell {
    pub fn count(&self) -> u64 {
        *self.rung.lock()
    }
    pub fn ring(&self) {
        *self.rung.lock() += 1;
        self.condition.notify_all();
    }
    /// Waits until it has rung more often than `seen`, or for this time.
    pub fn wait(&self, seen: u64, time: Duration) {
        let mut rung = self.rung.lock();
        if *rung == seen {
            self.condition.wait_for(&mut rung, time);
        }
    }
}

pub(crate) type SharedStore = Arc<dyn Store>;
pub(crate) fn after(time: UtcDateTime, wait: Duration) -> UtcDateTime {
    let wait = wait.try_into().ok();
    wait.and_then(|wait| time.checked_add(wait)).unwrap_or(time)
}
