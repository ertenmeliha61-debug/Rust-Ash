//! What happens with files when an action runs.

use crate::attachment::{Attachment, is_attachment};
use crate::kind::{content_type, ending, head_of, safe_name, size_text};
use crate::storage::{About, failed, storage};
use crate::temporary::Temporary;
use crate::ticket::{Holder, Ticket};
use crate::{Files, words};
use ash::actions::helpers::{queue_notifications, started_transaction};
use ash::changeset::{AfterAction, BeforeAction};
use ash::config::{LogLevel, log};
use ash::describe::Feature;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::process;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::{ActionType, Extension};
use ash::types::Atomic;
use ash::types::file::File;
use sha2::{Digest, Sha256};
use std::any::Any;
use std::io::Read;

/// Stores the file of an argument, and puts it into an attribute of the type [`Attachment`].
///
/// ```
/// use ash::prelude::*;
/// use ash_files::{Attachment, Files, store_file};
///
/// resource! {
///     pub Product, domain: Shop, data_layer: Ets, extensions: [Files];
///     attributes { uuid_primary_key :id  attribute :photo, Attachment, public?: true }
///     actions {
///         update :change_photo {
///             argument :photo, :file, allow_nil?: false
///             change store_file(:photo, max_size: 5_000_000, types: ["image/png", "image/jpeg"])
///         }
///     }
/// }
/// domain! { pub Shop; resources { resource Product } }
/// ```
///
/// * `max_size` is in bytes, and 10 MB by default.
/// * `types` are the types that are accepted. For png, jpeg, gif, webp, pdf and zip the content decides, and not what the
///   client says. Without it, all are.
/// * `from` is the argument, when it is not called like the attribute. Its type is `:file`, or `:string` for the
///   ticket of a file that was sent to the storage directly.
///
/// The file is stored before the transaction, and removed again when the action fails. `nil` removes the file of the
/// record, and without the argument it stays. The resource needs the extension [`Files`].
pub fn store_file(attribute: impl Into<Atom>) -> StoreFile {
    let attribute = attribute.into();
    StoreFile { attribute, argument: attribute, max_size: 10_000_000, types: vec![] }
}
/// See [`store_file`].
#[derive(Clone, Debug)]
pub struct StoreFile {
    pub(crate) attribute: Atom,
    pub(crate) argument: Atom,
    pub(crate) max_size: u64,
    pub(crate) types: Vec<String>,
}
impl StoreFile {
    pub fn from(mut self, argument: impl Into<Atom>) -> StoreFile {
        self.argument = argument.into();
        self
    }
    /// In bytes.
    pub fn max_size(mut self, bytes: u64) -> StoreFile {
        self.max_size = bytes;
        self
    }
    /// One type, or a list of them: `["image/png", "image/jpeg"]`
    pub fn types(mut self, types: impl Into<Value>) -> StoreFile {
        let types = types.into();
        let types = types.as_list().map_or_else(|| vec![types.clone()], <[Value]>::to_vec);
        self.types = types.iter().map(|type_| type_.to_string().to_ascii_lowercase()).collect();
        self
    }

    /// The change of an action that stores the file of an argument.
    pub(crate) fn of(
        resource: Resource,
        action: Atom,
        argument: &str,
    ) -> Option<&'static StoreFile> {
        let mut all = StoreFile::all(resource, action).into_iter();
        all.find(|store| store.argument.as_str() == argument)
    }
    pub(crate) fn all(resource: Resource, action: Atom) -> Vec<&'static StoreFile> {
        let changes = resource.action(action).map(|action| resource.action_changes(action));
        let changes = changes.into_iter().flatten();
        changes.filter_map(|change| change.change.as_any()?.downcast_ref()).collect()
    }

    pub(crate) fn check_size(&self, size: u64) -> Result<()> {
        match size > self.max_size {
            true => Err(AshError::invalid_argument(self.argument, self.too_large())),
            false => Ok(()),
        }
    }
    pub(crate) fn too_large(&self) -> String {
        format!("is larger than {}", size_text(self.max_size))
    }
    pub(crate) fn check_type(&self, type_: &str) -> Result<()> {
        match self.types.is_empty() || self.types.iter().any(|known| known == type_) {
            true => Ok(()),
            false => Err(AshError::invalid_argument(self.argument, self.wrong_type())),
        }
    }
    pub(crate) fn wrong_type(&self) -> String {
        format!("has to be {}", words::types(&self.types).text("en"))
    }

    fn plan(&self, resource: Resource, given: Value, holder: &Holder<'_>) -> Result<Plan> {
        let (source, name, type_, size) = match given {
            Value::File(file) => {
                let reading = "reading a file";
                // The length of anything else is not known, and maybe nobody can read it a second time.
                let file = match file.path() {
                    Some(_) => (*file).clone(),
                    None => Temporary::of(&file, self.max_size + 1).map_err(failed(reading))?,
                };
                let size = file.path().map(std::fs::metadata).and_then(std::result::Result::ok);
                let size =
                    size.ok_or_else(|| AshError::unavailable("a file to store is gone"))?.len();
                self.check_size(size)?;
                let head = head_of(&file).map_err(failed(reading))?;
                let type_ = content_type(&head, file.content_type().as_deref());
                let name = file.filename().unwrap_or_default();
                (Source::File(file), name, type_, size)
            }
            Value::Str(text) => {
                let ticket = Ticket::verify(&text, holder).ok_or_else(|| {
                    AshError::invalid_argument(
                        self.argument,
                        "is no longer valid. Send the file again",
                    )
                })?;
                self.check_size(ticket.size)?;
                (Source::Sent(ticket.key), ticket.filename, ticket.content_type, ticket.size)
            }
            _ => return Err(AshError::invalid_argument(self.argument, "has to be a file")),
        };
        self.check_type(&type_)?;
        let key = new_key(resource, self.attribute, &type_);
        let filename = safe_name(&name, &type_);
        let attachment = Attachment { key, filename, content_type: type_, size, sha256: None };
        Ok(Plan { rule: self.clone(), source, attachment })
    }
}
/// `product/photo/0b6c.png`
pub(crate) fn new_key(resource: Resource, attribute: Atom, type_: &str) -> String {
    let plain = |name: Atom| -> String {
        let is_fine = |char: &char| char.is_ascii_alphanumeric() || *char == '_';
        name.chars().filter(is_fine).collect()
    };
    let (resource, attribute) = (plain(resource.short_name()), plain(attribute));
    let ending = ending(type_).map(|ending| format!(".{ending}")).unwrap_or_default();
    format!("{resource}/{attribute}/{}{ending}", uuid::Uuid::new_v4())
}

enum Source {
    File(File),
    /// The key where a client has put it.
    Sent(String),
}
/// A file that was checked, and is stored when the action runs.
struct Plan {
    rule: StoreFile,
    source: Source,
    attachment: Attachment,
}
impl Plan {
    fn store(&self) -> Result<(Attachment, New)> {
        let (storage, mut attachment) = (storage()?, self.attachment.clone());
        let key = attachment.key.clone();
        match &self.source {
            Source::File(file) => {
                let (size, content_type) = (attachment.size, attachment.content_type.clone());
                let about = About { size, content_type, sha256: hash(file)? };
                // Also removed when the storage has it, but could not say so.
                let new = New(Some(key));
                storage.put(&attachment.key, file, &about)?;
                attachment.sha256 = Some(about.sha256);
                Ok((attachment, new))
            }
            // The client can still change what it has sent. So the copy is what is checked.
            Source::Sent(sent) => {
                let refused =
                    |message: &str| AshError::invalid_argument(self.rule.argument, message);
                if storage.info(sent)?.is_none() {
                    return Err(refused("was not sent, or was already used"));
                }
                let new = New(Some(key));
                let key = &attachment.key;
                storage.copy(sent, key, &attachment.content_type)?;
                let info = storage.info(key)?;
                if info.is_none_or(|info| info.size != attachment.size) {
                    return Err(refused("has another size than was said"));
                }
                let mut head = vec![];
                if let Some(content) = storage.open(key, None)? {
                    let mut start = content.take(crate::kind::HEAD as u64);
                    start.read_to_end(&mut head).map_err(failed("reading a file"))?;
                }
                let type_ = content_type(&head, Some(&attachment.content_type));
                if type_ != attachment.content_type {
                    return Err(refused("has another type than was said"));
                }
                Ok((attachment, new))
            }
        }
    }
}
pub(crate) fn hash(file: &File) -> Result<String> {
    let mut hash = Sha256::new();
    let mut content = file.open().map_err(failed("reading a file"))?;
    std::io::copy(&mut content, &mut hash).map_err(failed("reading a file"))?;
    Ok(crate::s3::hex(&hash.finalize()))
}
/// A new file, which is removed again unless something has it. Also when the action panics.
struct New(Option<String>);
impl New {
    fn keep(mut self) {
        self.0 = None;
    }
}
impl Drop for New {
    fn drop(&mut self) {
        self.0.iter().for_each(|key| remove(key));
    }
}
/// A file that stays does no harm but for its place, so the action goes on.
fn remove(key: &str) {
    if let Err(error) = storage().and_then(|storage| storage.remove(key)) {
        log(LogLevel::Error, &format!("the file {key} could not be removed: {error}"));
    }
}

impl Change for StoreFile {
    fn name(&self) -> Atom {
        atom!("Ash.Files.StoreFile")
    }
    fn opts(&self) -> Keyword {
        let types: Vec<Value> = self.types.iter().map(|type_| type_.as_str().into()).collect();
        kw! { attribute: self.attribute, from: self.argument, max_size: self.max_size, types: types }
    }
    fn features(&self, resource: Resource, _: &Action) -> Vec<Feature> {
        vec![words::stores(self, resource)]
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let resource = changeset.resource;
        if let Some(problem) = self.problem(resource) {
            return changeset.add_error(AshError::framework(problem));
        }
        let (attribute, action) = (self.attribute, changeset.action.as_ref().map(|a| a.name));
        let given = match changeset.fetch_argument(self.argument) {
            None => return changeset,
            Some(Value::Nil) => return changeset.force_change_attribute(attribute, Value::Nil),
            Some(given) => given,
        };
        let holder = Holder {
            actor: context.actor.as_ref(),
            tenant: context.tenant.as_ref(),
            resource,
            action: action.unwrap_or(atom!("none")),
            argument: self.argument,
        };
        let plan = match self.plan(resource, given, &holder) {
            Ok(plan) => plan,
            Err(error) => return changeset.add_error(error),
        };
        // Everything that comes later can already see it, such as the check for required attributes.
        changeset.force_change_attribute(attribute, plan.attachment.to_value()).around_transaction(
            move |changeset, run| {
                let (attachment, new) = plan.store()?;
                let record =
                    run(changeset.force_change_attribute(attribute, attachment.to_value()))?;
                new.keep();
                if let Source::Sent(key) = &plan.source {
                    remove(key);
                }
                Ok(record)
            },
        )
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        let reason = "each record gets a file of its own. Use the strategy :stream";
        Ok(Atomic::NotAtomic(reason.to_owned()))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
impl StoreFile {
    /// What is wrong with how it is used.
    pub(crate) fn problem(&self, resource: Resource) -> Option<String> {
        let (name, attribute) = (resource.name(), self.attribute);
        if !resource.extensions().iter().any(|extension| extension.name() == Files.name()) {
            return Some(format!("{name} needs the extension `ash_files::Files` for `store_file`"));
        }
        match resource.attribute(attribute) {
            Some(attribute) if is_attachment(&attribute.type_) => None,
            _ => Some(format!(
                "`store_file(:{attribute})` in {name} needs an `attribute :{attribute}, ash_files::Attachment`"
            )),
        }
    }
}

/// Removes the files that records do not have any more. The extension adds it to all updates and destroys.
#[derive(Clone, Debug)]
pub(crate) struct RemoveOld(pub Vec<Atom>);
const FIND_FIRST: &str =
    "it changes a file, and the old one has to be found first. Set `require_atomic? false`";
/// Where the hooks of [`RemoveOld`] keep what the record had before.
const OLD: &str = "ash_files";
impl RemoveOld {
    /// The record as it is before the write, with its files.
    fn remember(&self, changeset: Changeset, context: &Context) -> Changeset {
        let is_touched = |name: &Atom| is_gone(&changeset) || changeset.changing_attribute(*name);
        let names: Vec<Atom> = self.0.iter().copied().filter(is_touched).collect();
        let Some(record) = changeset.data_record().filter(|_| !names.is_empty()) else {
            return changeset;
        };
        let is_missing = |name: &Atom| matches!(record.value(*name), Value::NotLoaded(_));
        let record = match names.iter().any(is_missing) {
            true => {
                let opts = opts! { authorize: false };
                let opts = Opts { tenant: context.tenant.clone(), ..opts };
                match ash::load(record.clone(), names.clone(), opts) {
                    Ok(record) => record,
                    Err(error) => return changeset.add_error(error),
                }
            }
            false => record.clone(),
        };
        let keys = names.iter().filter_map(|name| {
            let key = Attachment::of(&record.value(*name))?.key;
            Some((Value::Atom(*name), Value::from(key)))
        });
        let keys: Map = keys.collect();
        changeset.set_context(Map::new().with(OLD, keys))
    }
}
/// Whether the record does not exist after the action.
fn is_gone(changeset: &Changeset) -> bool {
    let is_soft = changeset.action.as_ref().is_some_and(|action| action.soft);
    changeset.action_type == ActionType::Destroy && !is_soft
}
/// Removes files when the write is final: a rollback of a transaction around the action keeps them.
fn afterwards(
    changeset: Changeset,
    bulk: bool,
    old: impl Fn(&Changeset, &Record) -> Vec<Value> + Send + Sync + 'static,
) -> Changeset {
    if !bulk {
        // Notifications are sent after the commit of the outermost transaction, and forgotten by a rollback.
        return changeset.after_action(move |changeset, record: Record| {
            let notifications = removal(changeset.resource, old(changeset, &record));
            Ok(AfterAction::with_notifications(record, notifications))
        });
    }
    // Bulk actions only send them when somebody asks for it.
    changeset.after_transaction(move |changeset, result| {
        let Ok(record) = &result else { return result };
        let keys = old(changeset, record);
        if !process::in_transaction() {
            keys.iter().filter_map(Value::as_str).for_each(remove);
        } else if started_transaction() {
            queue_notifications(removal(changeset.resource, keys));
        } else if !keys.is_empty() {
            let name = changeset.resource.name();
            let reason =
                "nobody says when the transaction around the action ends. Use `ash::transact`";
            log(LogLevel::Warn, &format!("old files of {name} are not removed: {reason}"));
        }
        result
    })
}
fn removal(resource: Resource, keys: Vec<Value>) -> Vec<Notification> {
    if keys.is_empty() {
        return vec![];
    }
    let metadata = Map::new().with("files", keys);
    vec![Notification { for_: Some(vec![&Remover]), metadata, ..Notification::new(resource) }]
}
struct Remover;
impl Notifier for Remover {
    fn name(&self) -> Atom {
        atom!("Ash.Files.Remover")
    }
    fn notify(&self, notification: &Notification) {
        let keys = notification.metadata.get_atom("files").and_then(Value::as_list);
        keys.unwrap_or_default().iter().filter_map(Value::as_str).for_each(remove);
    }
}

impl Change for RemoveOld {
    fn name(&self) -> Atom {
        atom!("Ash.Files.RemoveOld")
    }
    fn opts(&self) -> Keyword {
        kw! { attributes: self.0.clone() }
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        let (this, bulk, context) = (self.clone(), context.bulk, context.clone());
        let changeset = changeset
            .before_action(move |changeset| BeforeAction::from(this.remember(changeset, &context)));
        afterwards(changeset, bulk, |changeset, _| {
            let old = changeset.context.get_atom(OLD).and_then(Value::as_map);
            let is_old = |(name, key): &(&Value, &Value)| {
                let new = name.as_atom().and_then(|name| changeset.fetch_change(name));
                let new = new.as_ref().and_then(Attachment::of).map(|new| new.key);
                is_gone(changeset) || new.as_deref() != key.as_str()
            };
            let old = old.into_iter().flat_map(Map::iter).filter(is_old);
            old.map(|(_, key)| key.clone()).collect()
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        if !is_gone(changeset) {
            return Ok(match self.0.iter().any(|name| changeset.changing_attribute(*name)) {
                true => Atomic::NotAtomic(FIND_FIRST.to_owned()),
                false => Atomic::Atomic(AtomicChange::none()),
            });
        }
        let names: Vec<&str> = self.0.iter().map(Atom::as_str).collect();
        let attributes = self.0.clone();
        // What was destroyed comes back with its files.
        let changeset = changeset.clone().ensure_selected(&names);
        // A statement for many records does not know them.
        let bulk = context.bulk || changeset.data_record().is_none();
        let changeset = afterwards(changeset, bulk, move |_, record| {
            let files = attributes.iter().filter_map(|name| Attachment::of(&record.value(*name)));
            files.map(|file| file.key.into()).collect()
        });
        Ok(Atomic::Atomic(AtomicChange::changeset(changeset)))
    }
}
