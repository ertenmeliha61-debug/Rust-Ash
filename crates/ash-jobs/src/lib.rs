//! Actions that run later, at certain times, or for records that need it.
//!
//! ```
//! use ash::prelude::*;
//! use ash_jobs::{Jobs, Worker, run_later};
//!
//! resource! {
//!     pub Order, domain: Shop, data_layer: Ets, extensions: [Jobs];
//!     jobs {
//!         schedule :close_month, cron: "0 3 1 * *", timezone: "Asia/Seoul"
//!         trigger :remind, where: expr(status == "open" and not reminded), cron: "*/10 * * * *"
//!     }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :status, :string, default: "open"
//!         attribute :reminded, :boolean, default: false
//!         attribute :receipt, :string
//!     }
//!     actions {
//!         defaults [:read]
//!         create :buy { change run_later(:send_receipt) }
//!         update :send_receipt { change set_attribute(:receipt, "sent") }
//!         update :remind { change set_attribute(:reminded, true) }
//!         action :close_month { run |_, _| Ok(()) }
//!     }
//! }
//! domain! { pub Shop; resources { resource Order } }
//!
//! # fn main() -> ash::Result<()> {
//! // In a real program: `let running = Worker::new([Shop::domain()]).start()?;`
//! let worker = Worker::new([Shop::domain()]).in_memory();
//! worker.run_waiting()?;
//! let order = ash::create_input(Order, (), opts! { action: "buy" })?;
//! assert_eq!(worker.run_waiting()?, 1);
//! assert_eq!(ash::reload(&order, ())?["receipt"], "sent".into());
//! # Ok(())
//! # }
//! ```
//!
//! With the feature `postgres`, jobs are rows of the table `ash_jobs`, so that adding one belongs to the transaction of
//! the action that asks for it. Without it they are kept in memory, which is meant for development and tests.
//!
//! * [`run_later`] is the change for the usual case, and [`Later`] is for everything else.
//! * [`Jobs`] is the extension with `schedule` and `trigger`, and [`Cron`] says when they run.
//! * [`Worker`] runs the jobs.
//! * [`dead`], [`retry`] and [`cancel`] are for the people who look after them.
//!
//! What is guaranteed, and what is not, is described in `docs/jobs.md`.

mod call;
mod cron;
mod describe;
mod entry;
mod memory;
#[cfg(feature = "postgres")]
pub mod postgres;
mod run;
mod run_later;
mod section;
mod store;
mod words;
mod worker;

pub use cron::Cron;
pub use describe::action as describe_action;
pub use entry::{DEFAULT_ATTEMPTS, Entry, State};
#[cfg(feature = "postgres")]
pub use postgres::{Job, JobQueue};
pub use run_later::{RunLater, run_later};
pub use section::Jobs;
pub use worker::{Running, Worker};

use ash::later::{Later, Queue, set_queue};
use ash::resource::ActionType;
use ash::{AshError, Result};
use call::Call;
use parking_lot::RwLock;
use std::sync::Arc;
use store::{SharedStore, after};

/// The queue of this process.
static STORE: RwLock<Option<SharedStore>> = RwLock::new(None);

fn default_store() -> SharedStore {
    #[cfg(feature = "postgres")]
    return postgres::store();
    #[cfg(not(feature = "postgres"))]
    memory::store()
}
fn current() -> SharedStore {
    STORE.read().clone().unwrap_or_else(default_store)
}
fn install(store: SharedStore) {
    *STORE.write() = Some(store.clone());
    set_queue(Arc::new(Adder(store)));
}

/// Lets a process add jobs that does not run any. A [`Worker`] does this itself when it starts.
#[cfg(feature = "postgres")]
pub fn use_database() {
    install(postgres::store());
}
/// Keeps the jobs in the memory of this process, for development and tests. A [`Worker`] that is
/// [`in_memory`](Worker::in_memory) does this itself when it starts.
pub fn use_memory() {
    install(memory::store());
}

struct Adder(SharedStore);
impl Queue for Adder {
    fn add(&self, later: Later) -> Result<String> {
        let Later { resource, .. } = later;
        let action = resource.action(later.action).ok_or_else(|| {
            let message = format!("`{}` has no action `{}`", resource.name(), later.action);
            AshError::framework(message)
        })?;
        let is_about_record = matches!(action.type_, ActionType::Update | ActionType::Destroy);
        if later.key.is_some() && !is_about_record {
            let name = format!("{}.{}", resource.name(), action.name);
            let message = format!("`{name}` is not about a record: pass its key as input");
            return Err(AshError::framework(message));
        }
        let call = Call {
            key: later.key,
            input: later.input,
            actor: later.actor,
            tenant: later.tenant,
            scan: false,
        };
        let call = call.encode(resource, action)?;
        let mut entry = entry::Entry::new(resource.name(), action.name, call);
        entry.run_at = after(entry.run_at, later.wait);
        entry.priority = later.priority;
        entry.unique_key = later.unique;
        entry.max_attempts = later.max_attempts.unwrap_or(DEFAULT_ATTEMPTS).max(1);
        self.0.add(entry)
    }
}

/// The jobs that have failed as often as they may, the latest ones first.
pub fn dead() -> Result<Vec<Entry>> {
    current().dead()
}
/// Runs a [`dead`] job again, with all of its attempts.
pub fn retry(id: &str) -> Result<()> {
    match current().retry(id)? {
        true => Ok(()),
        false => Err(AshError::framework(format!("there is no job `{id}` that was given up"))),
    }
}
/// Keeps a job from running. An error when it has started already.
pub fn cancel(id: &str) -> Result<()> {
    match current().cancel(id)? {
        true => Ok(()),
        false => Err(AshError::framework(format!("there is no job `{id}` that still waits"))),
    }
}

/// Runs the examples of the guide.
#[cfg(all(doctest, feature = "postgres"))]
#[doc = include_str!("../../../docs/jobs.md")]
struct Guide;
