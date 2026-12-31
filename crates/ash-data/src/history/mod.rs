//! Who changed what, and when: every write adds a version with the old and new values.
//!
//! ```
//! use ash::prelude::*;
//! use ash_data::{History, history};
//!
//! resource! {
//!     pub Page, domain: Wiki, data_layer: Ets, extensions: [History];
//!     history { ignore [:updated_at] }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :title, :string, public?: true
//!         update_timestamp :updated_at
//!     }
//!     actions { defaults [:read, :destroy, create: :*, update: :*] }
//! }
//! domain! { pub Wiki; resources { resource Page } }
//!
//! # fn main() -> ash::Result<()> {
//! let page = ash::create_input(Page, map! { title: "Home" }, ())?;
//! let page = ash::update_input(&page, map! { title: "Start" }, opts! { actor: map! { id: 7 } })?;
//!
//! let versions = history::of(&page)?;
//! assert_eq!(versions.len(), 2);
//! assert_eq!(versions[0]["action"], "update".into());
//! assert_eq!(versions[0]["actor_key"], "7".into());
//! let title = versions[0]["changes"].field("title");
//! assert_eq!(title.field("from"), "Home".into());
//! assert_eq!(title.field("to"), "Start".into());
//! # Ok(())
//! # }
//! ```

mod record;
mod version;
mod words;

pub use version::{InMemory, MemoryVersion};
#[cfg(not(feature = "postgres"))]
pub use version::{InMemory as Versions, MemoryVersion as Version};
#[cfg(feature = "postgres")]
pub use version::{TABLE, Version, Versions};

use ash::data_layer::{self, Feature};
use ash::describe::{ActionDescription, ResourceDescription};
use ash::prelude::*;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{ActionType, ChangeDef, Extension, ResourceDsl, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};
use record::AddVersions;

/// The extension for resources whose changes are kept. Its section `history` has these options:
///
/// * `ignore [:updated_at]`: attributes that nobody needs to know about. An update that only changes these adds nothing.
/// * `store_input?`: also keeps the input of the action, without what is sensitive. `false` by default.
///
/// The versions of a resource in PostgreSQL are in the table of [`Version`], with the feature `postgres`. They are written
/// in the transaction of the action. Those of all other resources are in memory, as [`MemoryVersion`].
///
/// The old values have to be read first, so updates and destroys lock the record and do not run as one statement. Bulk
/// updates and destroys need `strategy: &[BulkStrategy::Stream]`, or they are refused.
#[derive(Clone, Copy, Debug)]
pub struct History;
impl Extension for History {
    fn name(&self) -> Atom {
        atom!("Ash.Data.History")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let names = ConstraintKind::WrapList(Box::new(ConstraintKind::Atom));
        let none = Value::list(Vec::<Value>::new());
        vec![
            SectionSpec::new("history")
                .option(option("ignore", names, "Attributes that are left out").default(none))
                .option(
                    option("store_input?", ConstraintKind::Bool, "Keep the input of the action")
                        .default(false),
                ),
        ]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddHistory]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&HistoryWorks]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        match is_write(action) {
            true => ActionDescription::default().feature(words::feature(resource, action)),
            false => ActionDescription::default(),
        }
    }
    fn describe_resource(&self, _: Resource) -> ResourceDescription {
        ResourceDescription { notes: vec![words::note()], ..Default::default() }
    }
}
fn is_write(action: &Action) -> bool {
    matches!(action.type_, ActionType::Create | ActionType::Update | ActionType::Destroy)
}
fn ignored(resource: Resource) -> Vec<Atom> {
    let ignored = resource.section_option("history", "ignore").and_then(Value::as_list);
    ignored.unwrap_or_default().iter().filter_map(Value::as_atom).collect()
}
fn stores_input(resource: Resource) -> bool {
    resource.section_option("history", "store_input?") == Some(&Value::Bool(true))
}

/// The versions of a record, the latest first. Also of one that was destroyed, as long as its primary key is known.
///
/// The fields of a version are `resource`, `key`, `action`, `action_type`, `at`, `actor_resource`, `actor_key`, `tenant`,
/// `request_id`, `changes` and `input`. `changes` has `{from, to}` for each attribute, as in JSON, or
/// `{changed: true}` when it is sensitive.
pub fn of(record: &Record) -> Result<Vec<Record>> {
    of_key(record.resource, record.primary_key())
}
/// The versions of the record with this primary key, the latest first.
pub fn of_key(resource: impl Into<Resource>, key: impl Into<Map>) -> Result<Vec<Record>> {
    let resource = resource.into();
    let (name, key) = (resource.name(), crate::actor::key_text(&key.into()));
    let query = Query::new(version_resource(resource))
        .filter(expr!(resource == ^name.as_str() and key == ^key))
        .sort("-at,-id");
    Ok(ash::read(query, opts! { authorize: false })?.into_iter().collect())
}
/// Where the versions of a resource are. It is an ordinary resource, for queries of your own.
pub fn version_resource(resource: impl Into<Resource>) -> Resource {
    #[cfg(feature = "postgres")]
    if is_in_postgres(resource.into()) {
        return Version::resource();
    }
    #[cfg(not(feature = "postgres"))]
    let _ = resource.into();
    MemoryVersion::resource()
}
#[cfg(feature = "postgres")]
fn is_in_postgres(resource: Resource) -> bool {
    use ash::data_layer::DataLayer;
    resource.data_layer().name() == ash_postgres::Postgres.name()
}

struct AddHistory;
impl Transformer for AddHistory {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let all: Vec<Atom> = dsl.attributes.iter().map(|attribute| attribute.name).collect();
        for action in dsl.actions.iter_mut().filter(|action| is_write(action)) {
            // The versions need everything, whatever the caller selects.
            action.action_select = Some(all.clone());
            action.require_atomic = false;
        }
        let mut change = ChangeDef::new(AddVersions);
        change.on = vec![ActionType::Create, ActionType::Update, ActionType::Destroy];
        dsl.push(change);
        Ok(())
    }
}

struct HistoryWorks;
impl Verifier for HistoryWorks {
    fn verify(&self, resource: Resource) -> Result<()> {
        let unknown =
            ignored(resource).into_iter().find(|name| resource.attribute(*name).is_none());
        if let Some(unknown) = unknown {
            let message = format!("there is no attribute `{unknown}`");
            return Err(resource.error(&["history", "ignore"], message));
        }
        #[cfg(feature = "postgres")]
        if is_in_postgres(resource) && ash_postgres::Postgres::repo(resource) != atom!("default") {
            let message = "the versions are in the default database, so they can not belong to the \
                           transactions of another `repo`";
            return Err(resource.error(&["history"], message));
        }
        let transacts = data_layer::can(resource, Feature::Transact);
        for action in resource.actions().iter().filter(|action| is_write(action)) {
            if action.manual.is_some() && action.type_ != ActionType::Create {
                continue;
            }
            if transacts && !action.is_transactional() {
                let message = "it has `transaction? false`, so that a version could be missing";
                return Err(resource.error(&["actions", &action.name], message));
            }
        }
        Ok(())
    }
}
