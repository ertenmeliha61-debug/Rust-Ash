//! Actions that run later, whoever does that.
//!
//! This is what extensions and applications write to. The crate `ash-jobs` has the queue behind it, and also a
//! change for the most common case: `change run_later(:send_receipt)`.
//!
//! ```no_run
//! use ash::later::Later;
//! # use ash::prelude::*;
//! # resource! { pub Report, domain: Office, data_layer: Ets;
//! #     attributes { uuid_primary_key :id }
//! #     actions { action :send { argument :to, :string  run |_, _| Ok(()) } } }
//! # domain! { pub Office; resources { resource Report } }
//! # fn main() -> ash::Result<()> {
//! let job = Later::new(Report, "send").input(map! { to: "ada" }).after(std::time::Duration::from_secs(60)).add()?;
//! # Ok(())
//! # }
//! ```

use crate::{AshError, Atom, Map, Record, Resource, Result, Value};
use parking_lot::RwLock;
use std::sync::Arc;
use std::time::Duration;

/// One call of an action, for later.
///
/// Inside of a transaction it belongs to it, when the queue is in the same database: when the transaction is
/// rolled back, the call never happens.
#[derive(Clone, Debug)]
pub struct Later {
    pub resource: Resource,
    pub action: Atom,
    /// The primary key of the record to update or destroy.
    pub key: Option<Map>,
    pub input: Map,
    /// Who has asked for it. The action runs as this actor.
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    pub wait: Duration,
    /// Nothing is added while there is another one with the same text that has not started yet.
    pub unique: Option<String>,
    /// More urgent ones have higher numbers. 0 is usual.
    pub priority: i32,
    /// How often it is tried when it fails. The queue has a default.
    pub max_attempts: Option<u32>,
}
impl Later {
    pub fn new(resource: impl Into<Resource>, action: impl Into<Atom>) -> Later {
        Later {
            resource: resource.into(),
            action: action.into(),
            key: None,
            input: Map::new(),
            actor: None,
            tenant: None,
            wait: Duration::ZERO,
            unique: None,
            priority: 0,
            max_attempts: None,
        }
    }
    /// Updates or destroys this record.
    pub fn record(mut self, record: &Record) -> Later {
        self.key = Some(record.primary_key());
        self
    }
    pub fn input(mut self, input: impl Into<Map>) -> Later {
        self.input = input.into();
        self
    }
    pub fn actor(mut self, actor: impl Into<Value>) -> Later {
        self.actor = actor.into().into_option();
        self
    }
    pub fn tenant(mut self, tenant: impl Into<Value>) -> Later {
        self.tenant = tenant.into().into_option();
        self
    }
    pub fn after(mut self, wait: Duration) -> Later {
        self.wait = wait;
        self
    }
    pub fn unique(mut self, key: impl Into<String>) -> Later {
        self.unique = Some(key.into());
        self
    }
    pub fn priority(mut self, priority: i32) -> Later {
        self.priority = priority;
        self
    }
    pub fn max_attempts(mut self, attempts: u32) -> Later {
        self.max_attempts = Some(attempts);
        self
    }
    /// Hands it to the queue, and returns the id of the job.
    pub fn add(self) -> Result<String> {
        let queue = QUEUE.read().clone();
        let message =
            "there is no queue for actions that run later: start one, for example with `ash-jobs`";
        queue.ok_or_else(|| AshError::framework(message))?.add(self)
    }
}

/// Where the calls go.
pub trait Queue: Send + Sync {
    fn add(&self, later: Later) -> Result<String>;
}
static QUEUE: RwLock<Option<Arc<dyn Queue>>> = RwLock::new(None);

/// Replaces the queue of this process.
pub fn set_queue(queue: Arc<dyn Queue>) {
    *QUEUE.write() = Some(queue);
}
pub fn has_queue() -> bool {
    QUEUE.read().is_some()
}
