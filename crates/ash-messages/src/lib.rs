//! Mail, chat messages and webhooks for Ash applications.
//!
//! ```
//! use ash_messages::{Mail, Outbox, Template};
//! use serde_json::json;
//!
//! # fn main() -> ash::Result<()> {
//! // Once, when the program starts. A real one uses `Smtp::new(&std::env::var("SMTP_URL")?)?`.
//! ash_messages::set_mailer(Outbox::new(), "Shop <shop@example.com>");
//!
//! let paid = Template::new("en")
//!     .language("en", "Thank you, {{name}}\n\nWe got your payment.", None)?
//!     .language("zh-TW", "{{name}}，謝謝您\n\n我們已收到您的付款。", None)?;
//! let mail = Mail::to("ada@example.com").template(&paid, "zh-TW", &json!({"name": "Ada"}))?;
//! ash_messages::send(mail)?;
//! # Ok(())
//! # }
//! ```
//!
//! * [`send`] sends a [`Mail`] now, and [`deliver_later`] in a job. A [`Mailer`] does the work, see [`set_mailer`].
//! * [`send_mail`] is a change that sends a mail once an action has succeeded.
//! * [`Template`] has the texts of a mail in several languages.
//! * [`Slack`] writes to a channel.
//! * [`Webhook`] tells other systems what has happened.
//! * [`webhooks`] receives what other systems tell, for resources with the extension [`Webhooks`].
//!
//! Everything blocks, apart from the router. In async code, use `tokio::task::spawn_blocking`.

mod change;
mod delivery;
mod incoming;
mod mail;
mod mailer;
mod signature;
mod slack;
mod template;
mod webhook;

pub use change::{Mails, SendMail, send_mail};
pub use delivery::{Delivery, Messages, deliver_later};
pub use incoming::{Incoming, Webhooks, webhooks};
pub use mail::{Attachment, Mail};
pub use mailer::{Folder, Mailer, Outbox, Smtp, send, set_mailer};
pub use signature::Scheme;
pub use slack::Slack;
pub use template::{Filled, Template, escape};
pub use webhook::Webhook;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/messages.md")]
struct Guide;
