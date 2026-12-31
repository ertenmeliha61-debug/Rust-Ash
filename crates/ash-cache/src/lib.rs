//! A cache for the reads and functions of Ash applications.
//!
//! A resource says which of its reads are kept, and for how many seconds:
//!
//! ```
//! use ash::prelude::*;
//! use ash_cache::Cached;
//!
//! resource! {
//!     pub Product, domain: Shop, data_layer: Ets, extensions: [Cached];
//!     cache { action :search, ttl: 300 }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :name, :string, public?: true
//!     }
//!     actions {
//!         defaults [:read, create: :*]
//!         read :search {
//!             argument :text, :string
//!             filter expr(contains(name, ^arg(:text)))
//!         }
//!     }
//! }
//! domain! { pub Shop; resources { resource Product } }
//!
//! # fn main() -> ash::Result<()> {
//! let search = || ash::read(Query::from(Product).for_read("search", map! { text: "Tea" }, ()), ());
//! ash::create_input(Product, map! { name: "Green Tea" }, ())?;
//! assert_eq!(search()?.len(), 1);
//! assert_eq!(search()?.len(), 1); // Does not ask the data layer.
//! // Every write ends what was kept.
//! ash::create_input(Product, map! { name: "Black Tea" }, ())?;
//! assert_eq!(search()?.len(), 2);
//! # Ok(())
//! # }
//! ```
//!
//! What is guaranteed, and what is not cached, is described in `docs/cache.md`.
//!
//! Anything else is kept with [`fetch`]. All of it is in the [store](ash_store) of the process, which is its memory
//! unless something else is set, such as `ash_redis::Redis`.

mod bytes;
mod fetch;
mod flight;
mod kept;
mod key;
mod read;
mod words;

pub use fetch::{fetch, fetch_value, forget, forget_resource};

use ash::data_layer::cache::ReadCache;
use ash::data_layer::ets::Ets;
use ash::describe::ActionDescription;
use ash::notifier::{Notification, Notifier};
use ash::resource::verifiers::Verifier;
use ash::resource::{Action, ActionType, DslEntity, EntitySpec, Extension, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{Atom, Resource, Result, Value, atom};
use read::Cache;
use std::time::Duration;

/// Results that are longer are not kept, unless `max_size` says something else. In bytes.
const MAX_SIZE: usize = 1_000_000;
/// A day, in seconds.
const MAX_TTL: i128 = 24 * 60 * 60;

/// The extension for resources whose reads are kept. Its section `cache` has one `action` for each of these:
///
/// * `ttl`: after how many seconds it is read again at the latest, up to a day. Required, because writes that Ash
///   does not know of, such as SQL of your own, do not end what was kept.
/// * `max_size`: results that need more bytes than this are not kept. 1 000 000 by default.
/// * `sensitive?`: whether results with `sensitive?` fields can be kept in a store outside of the process. Without
///   it, such a read is not cached there.
///
/// A resource without the section only tells the reads of other resources when it changes. With a store for several
/// servers, all resources that a kept read uses need the extension.
#[derive(Clone, Copy, Debug)]
pub struct Cached;
impl Extension for Cached {
    fn name(&self) -> Atom {
        atom!("Ash.Cache.Cached")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let action = EntitySpec::new("action", &["name"])
            .option(option("name", ConstraintKind::Atom, "A read action").required())
            .option(
                option("ttl", ConstraintKind::PosInteger, "How many seconds to keep it").required(),
            )
            .option(
                option("max_size", ConstraintKind::PosInteger, "The most bytes of a result")
                    .default(MAX_SIZE as i64),
            )
            .option(
                option("sensitive?", ConstraintKind::Bool, "Whether sensitive fields can be kept")
                    .default(false),
            );
        vec![SectionSpec::new("cache").entity(action)]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&CanBeKept]
    }
    fn notifier(&self) -> Option<&'static dyn Notifier> {
        Some(&ManualWrites)
    }
    fn read_cache(&self) -> Option<&'static dyn ReadCache> {
        Some(&Cache)
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        words::describe(resource, action)
    }
}

/// How the results of an action are kept.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rule {
    action: Atom,
    ttl: Duration,
    max_size: usize,
    sensitive: bool,
}
fn rules(resource: Resource) -> impl Iterator<Item = Rule> {
    let rule = |entity: &DslEntity| {
        let number = |name: &str| entity.option(name).and_then(Value::as_int);
        Some(Rule {
            action: entity.option("name")?.as_atom()?,
            ttl: Duration::from_secs(u64::try_from(number("ttl")?).ok()?),
            max_size: number("max_size")
                .map_or(MAX_SIZE, |size| usize::try_from(size).unwrap_or(MAX_SIZE)),
            sensitive: entity.option("sensitive?").is_some_and(Value::is_truthy),
        })
    };
    let section = resource.section("cache");
    section.into_iter().flat_map(|section| section.entities("action")).filter_map(rule)
}
fn is_cached(resource: Resource) -> bool {
    resource.def().dsl.extensions.iter().any(|extension| extension.name() == Cached.name())
}

struct CanBeKept;
impl Verifier for CanBeKept {
    fn verify(&self, resource: Resource) -> Result<()> {
        let mut names = vec![];
        for Rule { action: name, ttl, .. } in rules(resource) {
            let action = resource.action(name);
            let problem = match action {
                None => "there is no such action",
                Some(action) if action.type_ != ActionType::Read => "only reads can be kept",
                Some(action) if action.manual.is_some() => {
                    "a manual action does not read from the data layer. Use `ash_cache::fetch` in it"
                }
                Some(action) if action.modify_query.is_some() => {
                    "nobody knows what `modify_query` does to the result"
                }
                Some(action) if action.transaction == Some(true) => {
                    "nothing is kept that was read in a transaction. Remove `transaction?: true`"
                }
                _ if ttl.as_secs() as i128 > MAX_TTL => {
                    "a `ttl` can not be longer than a day, 86400"
                }
                _ if names.contains(&name) => "it is there twice",
                _ if Ets::is_private(resource) => {
                    "a table with `private?: true` is another one for each thread"
                }
                _ => {
                    names.push(name);
                    continue;
                }
            };
            return Err(resource.error(&["cache", "action"], format!("`{name}`: {problem}")));
        }
        Ok(())
    }
}

/// The data layer says itself what it has written, but not manual actions.
struct ManualWrites;
impl Notifier for ManualWrites {
    fn name(&self) -> Atom {
        atom!("Ash.Cache.ManualWrites")
    }
    fn notify(&self, notification: &Notification) {
        if let (Some(resource), Some(action)) = (notification.resource, &notification.action)
            && action.manual.is_some()
        {
            Cache.written(resource);
        }
    }
}

/// The code in the guide has to work.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/cache.md")]
struct Guide;
