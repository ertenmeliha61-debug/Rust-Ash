use crate::signature::{self, STANDARD_PREFIX};
use ash::{Result, map};
use ash_remote::Remote;
use base64::prelude::*;
use serde_json::{Value as Json, json};
use std::fmt;
use std::sync::LazyLock;
use std::time::Duration;

static WEBHOOKS: LazyLock<Remote> = LazyLock::new(|| {
    Remote::anywhere("webhooks").timeout(Duration::from_secs(15)).max_size(1024 * 1024)
});

/// Tells another system that something has happened, signed as in [Standard Webhooks](https://www.standardwebhooks.com).
///
/// ```no_run
/// use ash_messages::Webhook;
/// use serde_json::json;
///
/// # fn main() -> ash::Result<()> {
/// # let customer_url = "";
/// // Once for each customer. They need it to check the signature.
/// let secret = Webhook::new_secret();
/// Webhook::new(customer_url, &secret).send("order.paid", &json!({"order": 12}))?;
/// # Ok(())
/// # }
/// ```
///
/// The other system gets `{"type": "order.paid", "timestamp": "..", "data": {"order": 12}}`. Only addresses in the public
/// internet are called.
#[derive(Clone)]
pub struct Webhook {
    url: String,
    secret: String,
    id: Option<String>,
}
impl Webhook {
    /// The secret is one of [`Webhook::new_secret`]: `whsec_` and at least 24 bytes in base64.
    pub fn new(url: &str, secret: &str) -> Webhook {
        Webhook { url: url.to_owned(), secret: secret.to_owned(), id: None }
    }
    pub fn new_secret() -> String {
        format!("{STANDARD_PREFIX}{}", BASE64_STANDARD.encode(rand::random::<[u8; 32]>()))
    }
    /// The `webhook-id`, by which the other system notices a message that it got before. Without it, each call of
    /// [`send`](Webhook::send) has a new one.
    pub fn id(mut self, id: &str) -> Webhook {
        self.id = Some(id.to_owned());
        self
    }
    /// Sends it now. Any status but 200 to 299 is an error.
    pub fn send(&self, event: &str, data: &Json) -> Result<()> {
        self.send_body(&self.message_id(), &body(event, data))
    }
    /// Sends it in a job, which tries it again when it fails, always with the same id and the same text.
    ///
    /// The queue keeps the address and the secret until then. When they should not be there, write an action that reads
    /// them from your own table, and calls [`send`](Webhook::send) in it.
    pub fn send_later(&self, event: &str, data: &Json) -> Result<String> {
        signature::standard_key(&self.secret)?;
        let (url, secret) = (&*self.url, &*self.secret);
        let input =
            map! { url: url, secret: secret, id: self.message_id(), body: body(event, data) };
        crate::delivery::later("send_webhook", input)
    }
    fn message_id(&self) -> String {
        self.id.clone().unwrap_or_else(|| format!("msg_{}", uuid::Uuid::now_v7().simple()))
    }
    pub(crate) fn send_body(&self, id: &str, body: &str) -> Result<()> {
        let time = jiff::Timestamp::now().as_second();
        let signature = signature::sign_standard(&self.secret, id, time, body.as_bytes())?;
        let call = WEBHOOKS
            .post(&self.url)
            .header("webhook-id", id)
            .header("webhook-timestamp", &time.to_string())
            .header("webhook-signature", &signature);
        call.bytes("application/json", body).send().map(drop)
    }
}
fn body(event: &str, data: &Json) -> String {
    let time = jiff::Timestamp::now().to_string();
    json!({ "type": event, "timestamp": time, "data": data }).to_string()
}
impl fmt::Debug for Webhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Webhook(..)")
    }
}
