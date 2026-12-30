//! What happens to the records of exposed resources.

use ash::config::{LogLevel, log};
use ash::notifier::{Notification, Notifier};
use ash::resource::ActionType;
use ash::{AshError, Atom, Resource, Result, Value, atom};
use serde_json::{Map as JsonMap, Value as Json, json};
use std::sync::{Arc, LazyLock, OnceLock};
use tokio::sync::broadcast;

/// How many changes a slow listener can be behind, before it misses some.
const CAPACITY: usize = 4096;

/// A record was created, updated or destroyed.
///
/// This says which one it was, but not what is in it: nobody has decided yet who may see that. Read it
/// again for each client, with [`List::keys`](crate::List::keys).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub resource: Resource,
    pub action: Atom,
    /// [`ActionType::Create`], [`ActionType::Update`] or [`ActionType::Destroy`].
    pub type_: ActionType,
    pub key: JsonMap<String, Json>,
    /// The tenant that the action ran for.
    pub tenant: Option<Value>,
}

/// `None` when some were lost.
static CHANGES: LazyLock<broadcast::Sender<Option<Arc<Change>>>> =
    LazyLock::new(|| broadcast::channel(CAPACITY).0);
static RELAY: OnceLock<Box<dyn Relay>> = OnceLock::new();
/// Tells the messages of this process from those of others.
static ORIGIN: LazyLock<String> = LazyLock::new(ash::uuid::generate);

/// The changes from now on, of all resources with the extension [`Expose`](crate::Expose). They come after
/// the transaction is committed.
pub fn changes() -> Changes {
    Changes(CHANGES.subscribe())
}
/// See [`changes`].
#[derive(Debug)]
pub struct Changes(broadcast::Receiver<Option<Arc<Change>>>);
impl Changes {
    /// Waits for the next change. `None` when some were lost, because this was not called often enough or
    /// because a [`Relay`] has [said so](missed). Nothing is lost when the future is dropped before it is
    /// done.
    pub async fn next(&mut self) -> Option<Arc<Change>> {
        match self.0.recv().await {
            Ok(change) => change,
            Err(broadcast::error::RecvError::Lagged(_)) => None,
            // The sender is never dropped.
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        }
    }
}
/// Tells everybody who listens that changes of other processes were lost, for example because the
/// connection of the [`Relay`] was. Clients get to know that what they have may be out of date.
pub fn missed() {
    let _ = CHANGES.send(None);
}

/// Carries changes to the other processes of an application, for example with `NOTIFY` of PostgreSQL,
/// Redis or NATS. Without one, clients only hear of what the process does that they are connected to.
pub trait Relay: Send + Sync + 'static {
    /// Called in the thread of the action, so hand off what takes long. Every process that gets the
    /// message, also this one, gives it to [`receive`].
    fn send(&self, message: String);
}
/// Sets the relay, once.
pub fn set_relay(relay: impl Relay) -> Result<()> {
    let result = RELAY.set(Box::new(relay));
    result.map_err(|_| AshError::framework("there is a relay for changes already"))
}
/// Takes a message of a [`Relay`]. Those from this process are left out.
pub fn receive(message: &str) -> Result<()> {
    let wrong = || AshError::framework("this is not a message about a change");
    let json: Json = serde_json::from_str(message).map_err(|_| wrong())?;
    if json["origin"].as_str() == Some(ORIGIN.as_str()) {
        return Ok(());
    }
    let name = json["resource"].as_str().and_then(Atom::existing).ok_or_else(wrong)?;
    let resource = Resource::lookup(name).ok_or_else(wrong)?;
    let action = json["action"].as_str().and_then(Atom::existing).ok_or_else(wrong)?;
    let type_ = resource.action(action).ok_or_else(wrong)?.type_;
    let key = json["key"].as_object().ok_or_else(wrong)?.clone();
    let tenant = Value::from(json["tenant"].clone()).into_option();
    let _ = CHANGES.send(Some(Arc::new(Change { resource, action, type_, key, tenant })));
    Ok(())
}

/// The notifier of [`Expose`](crate::Expose).
#[derive(Clone, Copy, Debug)]
pub struct Feed;
impl Notifier for Feed {
    fn name(&self) -> Atom {
        atom!("Ash.Api.Feed")
    }
    fn notify(&self, notification: &Notification) {
        let Notification {
            resource: Some(resource), action: Some(action), data: Some(record), ..
        } = notification
        else {
            return;
        };
        let key = record.primary_key();
        let key: JsonMap<String, Json> =
            key.iter().map(|(name, value)| (name.to_string(), value.to_json())).collect();
        let tenant = notification.changeset.as_ref().and_then(|changeset| changeset.tenant.clone());
        let change =
            Change { resource: *resource, action: action.name, type_: action.type_, key, tenant };
        if let Some(relay) = RELAY.get() {
            let tenant = change.tenant.as_ref().map(Value::to_json);
            let message = json!({
                "origin": *ORIGIN,
                "resource": resource.name().as_str(),
                "action": action.name.as_str(),
                "key": change.key,
                "tenant": tenant,
            });
            let send = || relay.send(message.to_string());
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(send)).is_err() {
                log(LogLevel::Error, "the relay for changes panicked");
            }
        }
        // An error only says that nobody listens.
        let _ = CHANGES.send(Some(Arc::new(change)));
    }
}
