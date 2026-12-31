use ash::Result;
use ash_remote::Remote;
use serde_json::{Value as Json, json};
use std::fmt;
use std::sync::LazyLock;
use std::time::Duration;

static SLACK: LazyLock<Remote> =
    LazyLock::new(|| Remote::anywhere("slack").timeout(Duration::from_secs(10)).retries(2));

/// Writes to a channel of Slack, through an
/// [incoming webhook](https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks).
///
/// ```no_run
/// use ash_messages::Slack;
///
/// # fn main() -> ash::Result<()> {
/// let url = std::env::var("SLACK_WEBHOOK").unwrap_or_default();
/// Slack::webhook(&url).send("The import is done.")?;
/// # Ok(())
/// # }
/// ```
///
/// Everybody who knows the address can write there, so treat it like a password. For Mattermost and others that take the
/// same messages, it works as well.
#[derive(Clone)]
pub struct Slack {
    url: String,
}
impl Slack {
    pub fn webhook(url: &str) -> Slack {
        Slack { url: url.to_owned() }
    }
    /// Sends a text. Parts of it that come from others can not call `@channel` or hide links.
    ///
    /// It is tried again when there is no answer, so in rare cases a message is there twice.
    pub fn send(&self, text: &str) -> Result<()> {
        let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        self.send_message(&json!({ "text": text }))
    }
    /// Sends a message with [blocks](https://docs.slack.dev/block-kit) and other things that Slack knows, as it is.
    pub fn send_message(&self, message: &Json) -> Result<()> {
        SLACK.post(&self.url).json(message)?.repeatable().send().map(drop)
    }
    /// [`Slack::send`] in a job. The queue keeps the address of the channel until then.
    pub fn send_later(&self, text: &str) -> Result<String> {
        crate::delivery::later("send_chat", ash::map! { url: &*self.url, text: text })
    }
}
impl fmt::Debug for Slack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Slack(..)")
    }
}
