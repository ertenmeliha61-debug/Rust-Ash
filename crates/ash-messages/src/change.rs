use crate::{Mail, deliver_later, send};
use ash::config::{LogLevel, log};
use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said};
use ash::prelude::*;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::{Action, Extension};
use ash::types::Atomic;
use ash::{Result, later};
use std::any::Any;
use std::sync::Arc;

type MailFn = dyn Fn(&Changeset, &Record) -> Result<Option<Mail>> + Send + Sync;

/// Sends a mail when a create, update or destroy has succeeded:
///
/// ```
/// use ash::prelude::*;
/// use ash_messages::{Mail, Mails, send_mail};
///
/// resource! {
///     pub User, domain: Accounts, data_layer: Ets, extensions: [Mails];
///     attributes { uuid_primary_key :id  attribute :email, :string, allow_nil?: false }
///     actions {
///         create :sign_up {
///             accept [:email]
///             change send_mail(|_, user| {
///                 Ok(Mail::to(user.value("email").to_string()).subject("Welcome").text("Good to have you here."))
///             })
///         }
///     }
/// }
/// domain! { pub Accounts; resources { resource User } }
/// ```
///
/// * The function can also return `Ok(None::<Mail>)`, and then there is no mail.
/// * With a queue, such as the one of `ash-jobs`, this is [`deliver_later`]: the job belongs to the transaction, and is
///   tried again when it fails. A mail that can not be made, because of an address that is not valid, fails the action.
/// * Without one, the mail is sent after the transaction of the action, and the caller waits for it. When that fails, there
///   is a line in the log, and the action has worked nevertheless. Inside of `ash::transact`, that is after the action, and not after
///   the transaction around it: use a queue there.
///
/// The extension [`Mails`] shows it to people, and is not needed for sending.
pub fn send_mail<M: Into<Option<Mail>>>(
    mail: impl Fn(&Changeset, &Record) -> Result<M> + Send + Sync + 'static,
) -> SendMail {
    let mail =
        move |changeset: &Changeset, record: &Record| mail(changeset, record).map(Into::into);
    SendMail { mail: Arc::new(mail), about: None }
}
/// See [`send_mail`].
#[derive(Clone)]
pub struct SendMail {
    mail: Arc<MailFn>,
    about: Option<Said>,
}
impl SendMail {
    /// What the mail is, for people who look at the action: `the invoice`.
    pub fn about(mut self, about: Said) -> SendMail {
        self.about = Some(about);
        self
    }
}
impl Change for SendMail {
    fn name(&self) -> Atom {
        atom!("Ash.Messages.SendMail")
    }
    fn features(&self, _: Resource, _: &Action) -> Vec<Feature> {
        vec![describe(self)]
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let (in_transaction, afterwards) = (self.mail.clone(), self.mail.clone());
        let changeset = changeset.after_action(move |changeset, record: Record| {
            if later::has_queue()
                && let Some(mail) = in_transaction(changeset, &record)?
            {
                deliver_later(mail)?;
            }
            Ok(record)
        });
        changeset.after_transaction(move |changeset, result| {
            if let Ok(record) = &result
                && !later::has_queue()
            {
                let sent = afterwards(changeset, record).and_then(|mail| mail.map_or(Ok(()), send));
                if let Err(error) = sent {
                    let name = changeset.resource.name();
                    log(LogLevel::Error, &format!("a mail of {name} was not sent: {error}"));
                }
            }
            result
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// The extension that shows the mails of [`send_mail`] to people who look at the actions of a resource.
#[derive(Clone, Copy, Debug)]
pub struct Mails;
impl Extension for Mails {
    fn name(&self) -> Atom {
        atom!("Ash.Messages.Mails")
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let Some(action) = resource.action(action.name) else {
            return ActionDescription::default();
        };
        let changes = resource.action_changes(action).into_iter();
        let mails = changes.filter_map(|change| change.change.as_any()?.downcast_ref::<SendMail>());
        mails.fold(ActionDescription::default(), |all, mail| all.feature(describe(mail)))
    }
}
fn describe(mail: &SendMail) -> Feature {
    let title = match &mail.about {
        Some(about) => Said::new(
            "메일 보내기: {about}",
            "メールを送る: {about}",
            "Send a mail: {about}",
            "寄送郵件：{about}",
            "发送邮件：{about}",
        )
        .with("about", about.clone()),
        None => Said::new("메일 보내기", "メールを送る", "Send a mail", "寄送郵件", "发送邮件"),
    };
    Feature::new(Place::Committed, FeatureKind::Mail, title).note(Said::new(
        "변경이 저장된 뒤에만 보냅니다",
        "変更が保存されたあとにだけ送ります",
        "Only sent once the change is saved",
        "變更儲存成功後才會寄出",
        "更改保存成功后才会发送",
    ))
}
