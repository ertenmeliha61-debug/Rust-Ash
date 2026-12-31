use crate::Mail;
use ash::{AshError, Result};
use lettre::Transport;
use lettre::transport::smtp::{self, SmtpTransport};
use parking_lot::{Mutex, RwLock};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Sends mails. The ones here are [`Smtp`], [`Outbox`] and [`Folder`]. Write your own for a service with an API.
pub trait Mailer: Send + Sync + 'static {
    /// Blocks until the mail was accepted. `sender` is for mails without a `from`.
    fn send(&self, mail: &Mail, sender: &str) -> Result<()>;
}
struct Current {
    mailer: Arc<dyn Mailer>,
    sender: Arc<str>,
}
static CURRENT: RwLock<Option<Current>> = RwLock::new(None);

/// Decides how this process sends mails, and who they come from, such as `Shop <shop@example.com>`. Call it once, when the
/// program starts.
pub fn set_mailer(mailer: impl Mailer, sender: &str) {
    *CURRENT.write() = Some(Current { mailer: Arc::new(mailer), sender: sender.into() });
}
/// Sends a mail now, and blocks until the mail server has accepted it.
///
/// Do not call it in the transaction of an action: when that is rolled back, the mail has already gone. Use
/// [`deliver_later`](crate::deliver_later) there.
pub fn send(mail: Mail) -> Result<()> {
    let current = CURRENT.read().as_ref().map(|now| (now.mailer.clone(), now.sender.clone()));
    let message = "nobody sends mails yet: call `ash_messages::set_mailer` when the program starts";
    let (mailer, sender) = current.ok_or_else(|| AshError::framework(message))?;
    mailer.send(&mail, &sender)
}

/// Sends mails to a mail server over SMTP. It keeps the connections for the next ones.
pub struct Smtp(SmtpTransport);
impl Smtp {
    /// * `smtps://user:password@smtp.example.com` for TLS from the beginning, usually with the port 465
    /// * `smtp://user:password@smtp.example.com:587?tls=required` for STARTTLS
    /// * `smtp://localhost:1025` without encryption, for programs that show mails during development
    ///
    /// Special characters in the user and password have to be [encoded](ash_remote::encode). Reading the text from a
    /// variable of the environment keeps the password out of the code.
    pub fn new(url: &str) -> Result<Smtp> {
        if url.starts_with("smtp://") && url.contains('@') && !url.contains("tls=required") {
            return Err(AshError::framework(
                "the password for the mail server would be sent without encryption: use `smtps://`, or add \
                 `?tls=required`",
            ));
        }
        // The error of `lettre` could repeat the password.
        let builder = SmtpTransport::from_url(url).map_err(|_| {
            AshError::framework(
                "the address of the mail server is not valid: it looks like \
                 `smtps://user:password@smtp.example.com`",
            )
        })?;
        Ok(Smtp(builder.timeout(Some(Duration::from_secs(15))).build()))
    }
}
impl Mailer for Smtp {
    fn send(&self, mail: &Mail, sender: &str) -> Result<()> {
        let sent = self.0.send(&mail.message(sender)?);
        sent.map(drop).map_err(|error| refused(&error))
    }
}
/// Without the text of the server, which can have addresses in it.
fn refused(error: &smtp::Error) -> AshError {
    let status = error.status().map(|status| format!(" with the status {status}"));
    let status = status.unwrap_or_default();
    match error {
        _ if error.is_permanent() => {
            AshError::unknown(format!("the mail server refuses the mail{status}"))
        }
        _ if error.is_timeout() => AshError::unavailable("the mail server does not answer in time"),
        _ if error.is_tls() => {
            AshError::unavailable("there is no encrypted connection to the mail server")
        }
        _ if status.is_empty() => {
            AshError::unavailable("there is no working connection to the mail server")
        }
        _ => AshError::unavailable(format!("the mail server does not take the mail now{status}")),
    }
}

/// Keeps the last 1000 mails in memory, for tests and development. Clones share them.
///
/// ```
/// use ash_messages::{Mail, Outbox};
///
/// # fn main() -> ash::Result<()> {
/// let outbox = Outbox::new();
/// ash_messages::set_mailer(outbox.clone(), "Shop <shop@example.com>");
/// ash_messages::send(Mail::to("ada@example.com").subject("Hello").text("How are you?"))?;
/// assert_eq!(outbox.mails()[0].subject, "Hello");
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Default)]
pub struct Outbox(Arc<Mutex<VecDeque<Mail>>>);
impl Outbox {
    pub fn new() -> Outbox {
        Outbox::default()
    }
    /// The mails so far, the oldest one first.
    pub fn mails(&self) -> Vec<Mail> {
        self.0.lock().iter().cloned().collect()
    }
    pub fn clear(&self) {
        self.0.lock().clear();
    }
}
impl Mailer for Outbox {
    fn send(&self, mail: &Mail, sender: &str) -> Result<()> {
        mail.message(sender)?;
        let mut mails = self.0.lock();
        if mails.len() == 1000 {
            mails.pop_front();
        }
        mails.push_back(mail.clone());
        Ok(())
    }
}

/// Writes each mail to a `.eml` file, which programs for mail can open. For development.
#[derive(Clone, Debug)]
pub struct Folder(PathBuf);
impl Folder {
    pub fn new(path: impl Into<PathBuf>) -> Folder {
        Folder(path.into())
    }
}
impl Mailer for Folder {
    fn send(&self, mail: &Mail, sender: &str) -> Result<()> {
        let is_name =
            !mail.id.is_empty() && mail.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !is_name {
            return Err(AshError::invalid_argument(
                "mail",
                "has an `id` that is no name of a file",
            ));
        }
        let eml = mail.eml(sender)?;
        fs::create_dir_all(&self.0).map_err(AshError::from_std)?;
        fs::write(self.0.join(format!("{}.eml", mail.id)), eml).map_err(AshError::from_std)
    }
}
