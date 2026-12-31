//! Files that clients send to the storage themselves, before they call an action.

use crate::token::{Purpose, sign, verify};
use ash::{Atom, Resource, Value};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

/// How long a file waits for its action.
pub(crate) const TICKET_TIME: Duration = Duration::from_secs(24 * 60 * 60);
/// The folder where it waits.
pub(crate) const WAITING: &str = "waiting";

/// What a client was allowed to send. Only the same actor can use it, and only for the same argument.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ticket {
    /// Where the file waits.
    pub key: String,
    pub filename: String,
    pub content_type: String,
    pub size: u64,
}
/// Who can use a ticket, and what for.
pub(crate) struct Holder<'a> {
    pub actor: Option<&'a Value>,
    pub tenant: Option<&'a Value>,
    pub resource: Resource,
    pub action: Atom,
    pub argument: Atom,
}
impl Holder<'_> {
    fn hash(&self) -> String {
        let actor = self.actor.filter(|actor| !actor.is_nil()).map(identity);
        let tenant = self.tenant.map(identity);
        let Holder { resource, action, argument, .. } = self;
        let all = format!("{actor:?} {tenant:?} {} {action} {argument}", resource.name());
        crate::s3::hex(&Sha256::digest(all))
    }
}
/// A user stays the same when their name changes.
fn identity(value: &Value) -> String {
    match value {
        Value::Record(record) => format!("{:?} {:?}", record.resource, record.primary_key()),
        Value::Map(map) if map.has_name("id") => format!("{:?}", value.field("id")),
        value => format!("{value:?}"),
    }
}
impl Ticket {
    pub fn sign(&self, holder: &Holder<'_>) -> String {
        let Ticket { key, filename, content_type, size } = self;
        let about = json!([key, filename, content_type, size, holder.hash()]);
        sign(Purpose::Ticket, about, TICKET_TIME)
    }
    pub fn verify(text: &str, holder: &Holder<'_>) -> Option<Ticket> {
        let (about, _) = verify(Purpose::Ticket, text)?;
        let text = |index: usize| about[index].as_str().map(str::to_owned);
        (about[4].as_str() == Some(&holder.hash())).then_some(())?;
        Some(Ticket {
            key: text(0)?,
            filename: text(1)?,
            content_type: text(2)?,
            size: about[3].as_u64()?,
        })
    }
}
