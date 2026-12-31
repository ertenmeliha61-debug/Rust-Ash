use crate::Template;
use ash::{AshError, Result};
use base64::prelude::*;
use lettre::Message;
use lettre::message::header::ContentType;
use lettre::message::{Attachment as Part, Mailbox, MultiPart, SinglePart};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::fmt;

/// A mail. [`send`](crate::send) sends it now, and [`deliver_later`](crate::deliver_later) in a job.
///
/// ```
/// use ash_messages::Mail;
///
/// let mail = Mail::to("Ada <ada@example.com>")
///     .subject("Your invoice")
///     .text("It is attached.")
///     .attach("invoice.pdf", "application/pdf", b"%PDF-");
/// assert!(mail.eml("Shop <shop@example.com>").unwrap().starts_with(b"Message-ID: <"));
/// ```
///
/// Addresses are `ada@example.com` or `Ada <ada@example.com>`. Whether they are valid turns out when the mail is sent.
/// `Debug` does not show who gets it and what it says.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mail {
    /// The first part of its `Message-ID`. It stays the same when the mail is sent again.
    pub id: String,
    /// `None` for the usual sender of the application.
    pub from: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: Option<String>,
    pub subject: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub attachments: Vec<Attachment>,
}
/// Something that is attached to a [`Mail`].
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub content_type: String,
    /// In base64.
    pub content: String,
}
impl Mail {
    pub fn to(address: impl Into<String>) -> Mail {
        let id = uuid::Uuid::now_v7().to_string();
        Mail { id, to: vec![address.into()], ..Mail::default() }
    }
    /// Another one who gets it. All of them see each other.
    pub fn and_to(mut self, address: impl Into<String>) -> Mail {
        self.to.push(address.into());
        self
    }
    pub fn cc(mut self, address: impl Into<String>) -> Mail {
        self.cc.push(address.into());
        self
    }
    /// Another one who gets it, without the others knowing.
    pub fn bcc(mut self, address: impl Into<String>) -> Mail {
        self.bcc.push(address.into());
        self
    }
    /// Another sender than the one that was given to [`set_mailer`](crate::set_mailer).
    pub fn from(mut self, address: impl Into<String>) -> Mail {
        self.from = Some(address.into());
        self
    }
    pub fn reply_to(mut self, address: impl Into<String>) -> Mail {
        self.reply_to = Some(address.into());
        self
    }
    pub fn subject(mut self, subject: impl Into<String>) -> Mail {
        self.subject = subject.into();
        self
    }
    pub fn text(mut self, text: impl Into<String>) -> Mail {
        self.text = Some(text.into());
        self
    }
    /// Programs show it instead of the `text`. Give both, for those that can not. The [`escape`](crate::escape)
    /// function is for what comes from others.
    pub fn html(mut self, html: impl Into<String>) -> Mail {
        self.html = Some(html.into());
        self
    }
    /// The subject, text and HTML of a template in a language such as `zh-TW`.
    pub fn template(self, template: &Template, language: &str, values: &Json) -> Result<Mail> {
        let filled = template.fill(language, values)?;
        Ok(Mail { subject: filled.subject, text: Some(filled.text), html: filled.html, ..self })
    }
    pub fn attach(mut self, name: &str, content_type: &str, content: impl AsRef<[u8]>) -> Mail {
        self.attachments.push(Attachment {
            name: name.to_owned(),
            content_type: content_type.to_owned(),
            content: BASE64_STANDARD.encode(content),
        });
        self
    }

    /// The mail as it is sent, and as `.eml` files have it. It does not show the `bcc`.
    pub fn eml(&self, sender: &str) -> Result<Vec<u8>> {
        Ok(self.message(sender)?.formatted())
    }
    pub(crate) fn message(&self, sender: &str) -> Result<Message> {
        let from = address("from", self.from.as_deref().unwrap_or(sender))?;
        let id = format!("<{}@{}>", self.id, from.email.domain());
        let mut message =
            Message::builder().message_id(Some(id)).date_now().subject(one_line(&self.subject));
        message = message.from(from);
        for to in &self.to {
            message = message.to(address("to", to)?);
        }
        for cc in &self.cc {
            message = message.cc(address("cc", cc)?);
        }
        for bcc in &self.bcc {
            message = message.bcc(address("bcc", bcc)?);
        }
        if let Some(reply_to) = &self.reply_to {
            message = message.reply_to(address("reply_to", reply_to)?);
        }
        let text = |text: &String| SinglePart::plain(text.clone());
        let html = |html: &String| SinglePart::html(html.clone());
        let both = match (&self.text, &self.html) {
            (Some(plain), Some(rich)) => {
                Ok(MultiPart::alternative().singlepart(text(plain)).singlepart(html(rich)))
            }
            (None, Some(rich)) => Err(html(rich)),
            (plain, None) => Err(text(plain.as_ref().unwrap_or(&String::new()))),
        };
        let message = match both {
            Ok(both) if self.attachments.is_empty() => message.multipart(both),
            Err(one) if self.attachments.is_empty() => message.singlepart(one),
            Ok(both) => message.multipart(self.attach_to(MultiPart::mixed().multipart(both))?),
            Err(one) => message.multipart(self.attach_to(MultiPart::mixed().singlepart(one))?),
        };
        message.map_err(|error| {
            // It only complains about missing addresses, and does not repeat any.
            AshError::invalid_argument("mail", format!("can not be sent: {error}"))
        })
    }
    fn attach_to(&self, mut parts: MultiPart) -> Result<MultiPart> {
        let invalid = |problem| AshError::invalid_argument("attachments", problem);
        for file in &self.attachments {
            let content_type = ContentType::parse(&file.content_type)
                .map_err(|_| invalid("have a content type that is not valid"))?;
            let content = BASE64_STANDARD.decode(&file.content);
            let content = content.map_err(|_| invalid("are not valid base64"))?;
            parts = parts.singlepart(Part::new(one_line(&file.name)).body(content, content_type));
        }
        Ok(parts)
    }
}
fn address(field: &str, address: &str) -> Result<Mailbox> {
    let parsed = address.trim().parse();
    parsed.map_err(|_| AshError::invalid_argument(field, "is not a valid address for mail"))
}
/// Nothing can add another header to a mail.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
impl fmt::Debug for Mail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mail({})", self.id)
    }
}
impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Attachment({})", self.content_type)
    }
}
