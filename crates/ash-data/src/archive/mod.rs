//! Soft deletes: a destroyed record gets a time, disappears from all reads, and can come back.
//!
//! ```
//! use ash::prelude::*;
//! use ash_data::Archive;
//!
//! resource! {
//!     pub Note, domain: Notes, data_layer: Ets, extensions: [Archive];
//!     archive { restore? true }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :text, :string, public?: true
//!     }
//!     actions { defaults [:read, :destroy, create: :*] }
//! }
//! domain! { pub Notes; resources { resource Note } }
//!
//! # fn main() -> ash::Result<()> {
//! let note = ash::create_input(Note, map! { text: "Buy milk" }, ())?;
//! ash::destroy(&note, ())?;
//! assert_eq!(ash::read(Note, ())?.len(), 0);
//!
//! let archived = ash::read(Query::new(Note).for_read("read_archived", map! {}, ()), ())?;
//! ash::update_input(&archived[0], map! {}, opts! { action: "restore" })?;
//! assert_eq!(ash::read(Note, ())?.len(), 1);
//! # Ok(())
//! # }
//! ```

mod change;
mod words;

use ash::describe::{ActionDescription, ResourceDescription};
use ash::prelude::*;
use ash::resource::action_impl::action_fn;
use ash::resource::change::builtins::cascade_destroy;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    ActionStep, ActionType, Attribute, BulkStrategy, ChangeDef, Extension, ResourceDsl, SectionSpec,
};
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{Labels, UtcDateTime};
use change::{PutIn, RestoreRelated, TakeOut};
use jiff::SignedDuration;

const READ_ARCHIVED: &str = "read_archived";
const RESTORE: &str = "restore";
const PURGE: &str = "purge";
const PURGE_EXPIRED: &str = "purge_expired";
/// A thousand years. A duration can not have any number of hours.
const MOST_HOURS: i64 = 1000 * 366 * 24;
/// The best one that the changes of the resource allow.
const ANY_STRATEGY: [BulkStrategy; 3] =
    [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream];

/// The extension for resources that are not really deleted. Its section `archive` has these options:
///
/// * `attribute :archived_at`: the time at which it was destroyed. It is added when there is none.
/// * `restore?`: whether there is an action `:restore`. `true` by default.
/// * `purge?`: whether there is an action `:purge`, which deletes an archived record for good. `false` by default.
/// * `keep_days 30`: adds a function `:purge_expired`, which purges what is in the archive for longer than this, and
///   returns how many it were. Let a schedule of `ash-jobs` call it.
/// * `cascade [:comments]`: relationships whose records are destroyed as well. They come back together with it when they
///   use the extension, too.
/// * `keep_unique [:unique_mail]`: identities that archived records still count for.
/// * `except [:audit]`: reads that also find archived records, updates that also change them, and destroys that really
///   delete.
///
/// All destroy actions become soft, and all reads and updates leave archived records alone. The read action
/// `:read_archived` finds them.
#[derive(Clone, Copy, Debug)]
pub struct Archive;
impl Extension for Archive {
    fn name(&self) -> Atom {
        atom!("Ash.Data.Archive")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let names = || ConstraintKind::WrapList(Box::new(ConstraintKind::Atom));
        let none = || Value::list(Vec::<Value>::new());
        vec![
            SectionSpec::new("archive")
                .option(
                    option("attribute", ConstraintKind::Atom, "When it was destroyed")
                        .default(atom!("archived_at")),
                )
                .option(option("restore?", ConstraintKind::Bool, "Add `:restore`").default(true))
                .option(option("purge?", ConstraintKind::Bool, "Add `:purge`").default(false))
                .option(option("keep_days", ConstraintKind::PosInteger, "Add `:purge_expired`"))
                .option(option("cascade", names(), "What is destroyed as well").default(none()))
                .option(
                    option("keep_unique", names(), "Identities that count archived records")
                        .default(none()),
                )
                .option(option("except", names(), "Actions that know no archive").default(none())),
        ]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddParts, &AddArchive]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&ArchiveWorks]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        words::describe(resource, action)
    }
    fn describe_resource(&self, resource: Resource) -> ResourceDescription {
        ResourceDescription { notes: words::notes(resource), ..Default::default() }
    }
}

/// What is written in the section.
#[derive(Clone, Debug)]
struct Settings {
    attribute: Atom,
    restore: bool,
    purge: bool,
    keep_days: Option<u64>,
    cascade: Vec<Atom>,
    keep_unique: Vec<Atom>,
    except: Vec<Atom>,
}
impl Settings {
    fn read(dsl: &ResourceDsl) -> Settings {
        let option = |name: &str| dsl.section_option("archive", name);
        let is_on = |name: &str| option(name) == Some(&Value::Bool(true));
        let names = |name: &str| -> Vec<Atom> {
            let names = option(name).and_then(Value::as_list).unwrap_or_default();
            names.iter().filter_map(Value::as_atom).collect()
        };
        let days = option("keep_days").and_then(Value::as_int);
        Settings {
            attribute: option("attribute").and_then(Value::as_atom).unwrap_or(atom!("archived_at")),
            restore: is_on("restore?"),
            purge: is_on("purge?"),
            keep_days: days.and_then(|days| u64::try_from(days).ok()),
            cascade: names("cascade"),
            keep_unique: names("keep_unique"),
            except: names("except"),
        }
    }
    fn of(resource: Resource) -> Settings {
        Settings::read(&resource.def().dsl)
    }
    fn is_living(&self) -> Expr {
        Expr::call("is_nil", vec![Expr::field(self.attribute)])
    }
    fn is_archived(&self) -> Expr {
        self.is_living().not()
    }
}
/// Whether a record is in the archive.
pub fn is_archived(record: &Record) -> bool {
    uses_archive(record.resource) && !record.value(Settings::of(record.resource).attribute).is_nil()
}
fn uses_archive(resource: Resource) -> bool {
    resource.extensions().iter().any(|extension| extension.name() == Archive.name())
}

fn labels(texts: [&str; 5]) -> Labels {
    Labels::new(["ko", "ja", "en", "zh-TW", "zh-CN"].into_iter().zip(texts))
}
/// Early, so that other extensions see what is added.
struct AddParts;
impl Transformer for AddParts {
    fn early(&self) -> bool {
        true
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let settings = Settings::read(dsl);
        let name = settings.attribute;
        let mut attribute = Attribute::new(name, "utc_datetime_usec");
        attribute.labels =
            labels(["보관 일시", "アーカイブ日時", "Archived at", "封存時間", "归档时间"]);
        dsl.push_new(attribute);
        for attribute in dsl.attributes.iter_mut().filter(|attribute| attribute.name == name) {
            // Only the actions of the archive set it, and these need to know it.
            attribute.writable = false;
            attribute.always_select = true;
        }
        for action in added_actions(&settings) {
            dsl.push_new(action);
        }
        Ok(())
    }
}

struct AddArchive;
impl Transformer for AddArchive {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let settings = Settings::read(dsl);
        let both = |condition: Option<Expr>, other: Expr| match condition {
            Some(condition) => Some(condition.and(other)),
            None => Some(other),
        };
        // It has a filter on purpose.
        dsl.primary_read_warning = false;
        for action in &mut dsl.actions {
            let is_added = [READ_ARCHIVED, RESTORE, PURGE].contains(&action.name.as_str());
            if is_added || settings.except.contains(&action.name) {
                continue;
            }
            match action.type_ {
                ActionType::Read => {
                    action.filter = both(action.filter.take(), settings.is_living());
                }
                // An upsert neither changes an archived record nor brings it back.
                ActionType::Create => {
                    action.upsert_condition =
                        both(action.upsert_condition.take(), settings.is_living());
                }
                ActionType::Destroy => {
                    action.soft = true;
                    action.steps.push(change(PutIn));
                    for relationship in &settings.cascade {
                        let cascade = cascade_destroy(*relationship, Keyword::new());
                        action.steps.push(ActionStep::Change(ChangeDef::new(cascade)));
                    }
                }
                // It could have been archived since it was read.
                ActionType::Update => {
                    action.steps.push(change(ash::resource::change::builtins::filter(
                        settings.is_living(),
                    )));
                }
                ActionType::Action => {}
            }
        }
        for identity in &mut dsl.identities {
            if !settings.keep_unique.contains(&identity.name) {
                identity.where_ = both(identity.where_.take(), settings.is_living());
            }
        }
        Ok(())
    }
}
fn change(change: impl ash::resource::change::IntoChange) -> ActionStep {
    ActionStep::Change(ChangeDef::new(change))
}
fn added_actions(settings: &Settings) -> Vec<Action> {
    let archived = Action::read(READ_ARCHIVED).tap(|action| {
        action.filter = Some(settings.is_archived());
        action.transaction = Some(false);
        action.pagination = Some(ash::resource::Pagination {
            required: false,
            offset: true,
            keyset: true,
            ..Default::default()
        });
        action.labels =
            labels(["보관함 조회", "アーカイブを取得", "Read archive", "查詢封存", "查询归档"]);
    });
    let mut actions = vec![archived];
    if settings.restore {
        actions.push(Action::update(RESTORE).tap(|action| {
            action.accept = Some(ash::resource::Accept::Names(vec![]));
            action.atomic_upgrade_with = Some(Atom::new(READ_ARCHIVED));
            action.steps.push(change(TakeOut));
            if !settings.cascade.is_empty() {
                // It has to know when the record was archived, to find the others.
                action.require_atomic = false;
                action.steps.push(change(RestoreRelated));
            }
            action.labels = labels(["복원", "復元", "Restore", "還原", "恢复"]);
        }));
    }
    if settings.purge || settings.keep_days.is_some() {
        actions.push(Action::destroy(PURGE).tap(|action| {
            action.accept = Some(ash::resource::Accept::Names(vec![]));
            action.atomic_upgrade_with = Some(Atom::new(READ_ARCHIVED));
            let only_archived = ash::resource::change::builtins::filter(settings.is_archived());
            action.steps.push(change(only_archived));
            action.labels =
                labels(["영구 삭제", "完全に削除", "Delete permanently", "永久刪除", "永久删除"]);
        }));
    }
    if let Some(days) = settings.keep_days {
        actions.push(Action::generic(PURGE_EXPIRED).tap(|action| {
            action.returns = Some("integer".into());
            action.run = Some(action_fn(move |input: &ActionInput, context: &Context| {
                purge_expired(input.resource, days, context)
            }));
            action.labels = labels([
                "오래된 보관 항목 영구 삭제",
                "古いアーカイブを完全に削除",
                "Purge old records",
                "永久刪除過期封存",
                "永久删除过期归档",
            ]);
        }));
    }
    actions
}
fn purge_expired(resource: Resource, days: u64, context: &Context) -> Result<i64> {
    let attribute = Settings::of(resource).attribute;
    let hours = i64::try_from(days).unwrap_or(i64::MAX).saturating_mul(24);
    let age = SignedDuration::from_hours(hours.min(MOST_HOURS));
    let Some(before) = UtcDateTime::now().checked_sub(age) else { return Ok(0) };
    let mut opts = context.to_opts();
    let expired = Query::new(resource)
        .for_read(READ_ARCHIVED, map! {}, opts.clone())
        .filter(Expr::op("<", Expr::field(attribute), Value::from(before)));
    opts.return_records = Some(true);
    opts.return_errors = Some(true);
    opts.strategy = Some(ANY_STRATEGY.to_vec());
    let purged = ash::bulk_destroy(expired, PURGE, map! {}, opts).into_result()?;
    Ok(purged.records.map_or(0, |records| records.len()) as i64)
}

struct ArchiveWorks;
impl Verifier for ArchiveWorks {
    fn verify(&self, resource: Resource) -> Result<()> {
        let settings = Settings::of(resource);
        let fail =
            |option: &str, message: String| Err(resource.error(&["archive", option], message));
        let attribute = resource.attribute(settings.attribute);
        let type_ =
            attribute.map(|attribute| attribute.type_.name().to_string()).unwrap_or_default();
        if !type_.to_lowercase().contains("datetime") {
            return fail("attribute", format!("`{}` has to be a datetime", settings.attribute));
        }
        for name in &settings.cascade {
            if resource.relationship(*name).is_none() {
                return fail("cascade", format!("there is no relationship `{name}`"));
            }
        }
        for name in &settings.keep_unique {
            if resource.identity(*name).is_none() {
                return fail("keep_unique", format!("there is no identity `{name}`"));
            }
        }
        for name in &settings.except {
            match resource.action(*name).map(|action| action.type_) {
                None => return fail("except", format!("there is no action `{name}`")),
                Some(ActionType::Read | ActionType::Update | ActionType::Destroy) => {}
                Some(_) => {
                    let message = format!("`{name}` is neither a read, an update nor a destroy");
                    return fail("except", message);
                }
            }
        }
        // The name of an action of the resource itself wins, and has to do the same.
        let own = |name: &str| resource.action(name).map(|action| action.type_);
        let needed = [
            (true, READ_ARCHIVED, ActionType::Read),
            (settings.keep_days.is_some(), PURGE, ActionType::Destroy),
        ];
        for (_, name, type_) in needed.into_iter().filter(|(is_needed, _, _)| *is_needed) {
            if own(name) != Some(type_) {
                let message = format!("the action `{name}` has to be a {}", type_.as_str());
                return fail("attribute", message);
            }
        }
        Ok(())
    }
    fn warnings(&self, resource: Resource) -> Vec<String> {
        let related = |name: &Atom| resource.relationship(*name)?.try_destination();
        let cascade = Settings::of(resource).cascade.into_iter();
        let gone =
            cascade.filter(|name| related(name).is_some_and(|related| !uses_archive(related)));
        let warning = |name: Atom| {
            format!(
                "{}: `cascade [:{name}]` really deletes these records, because their resource does not use Archive",
                resource.name()
            )
        };
        gone.map(warning).collect()
    }
}
