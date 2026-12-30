//! Notifiers: react to changes after they were committed.

mod api;
mod dependencies;
pub mod pub_sub;
pub(crate) mod transaction;

pub use api::*;
pub use dependencies::NotifierDependencies;

use crate::load::LoadStatement;
use crate::{Action, Atom, Changeset, Domain, Map, Record, Resource, Value};
use std::sync::Arc;

/// Describes something that happened.
#[derive(Clone, Default)]
pub struct Notification {
    pub resource: Option<Resource>,
    pub domain: Option<Domain>,
    pub action: Option<Arc<Action>>,
    pub data: Option<Record>,
    pub changeset: Option<Arc<Changeset>>,
    pub actor: Option<Value>,
    /// The notifiers to send to. Defaults to the ones of the resource.
    pub for_: Option<Vec<&'static dyn Notifier>>,
    /// The thread that caused it.
    pub from: Option<std::thread::ThreadId>,
    pub metadata: Map,
}
impl Notification {
    pub fn new(resource: Resource) -> Self {
        Notification { resource: Some(resource), ..Default::default() }
    }
    /// The name of the action.
    pub fn action_name(&self) -> Option<Atom> {
        self.action.as_ref().map(|action| action.name)
    }
}
/// Lets hooks return one, several, or no notifications.
impl From<Notification> for Vec<Notification> {
    fn from(value: Notification) -> Self {
        vec![value]
    }
}
impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification")
            .field("resource", &self.resource)
            .field("action", &self.action_name())
            .field("data", &self.data)
            .field("metadata", &self.metadata)
            .finish()
    }
}

/// Receives notifications. Runs in the thread of the action, after the transaction committed, so
/// anything slow should be handed off to somewhere else.
#[allow(unused_variables)]
pub trait Notifier: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    fn notify(&self, notification: &Notification);
    /// The extension whose [project tasks](crate::tasks) belong to the notifier.
    fn extension(&self) -> Option<&'static dyn crate::resource::Extension> {
        None
    }
    /// Whether the changeset of notifications has to contain the original data, which prevents
    /// fully atomic updates.
    fn requires_original_data(&self, resource: Resource, action: &Action) -> bool {
        false
    }
    /// Loaded on the data of notifications.
    fn load(&self, resource: Resource, action: &Action) -> LoadStatement {
        LoadStatement::default()
    }
}
