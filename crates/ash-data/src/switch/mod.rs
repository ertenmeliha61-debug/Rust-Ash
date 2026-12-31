//! Switches: features that are only there for some, until they are for everybody.
//!
//! ```
//! use ash::prelude::*;
//! use ash_data::switch::{self, Rule};
//!
//! # fn main() -> ash::Result<()> {
//! # switch::keep_in_memory();
//! let (ada, bob) = (map! { id: 1 }.into(), map! { id: 2 }.into());
//! assert!(!switch::is_on("new_checkout", &ada)?);
//!
//! switch::set("new_checkout", Rule::nobody().and_for(["1"]))?;
//! assert!(switch::is_on("new_checkout", &ada)? && !switch::is_on("new_checkout", &bob)?);
//!
//! switch::set("new_checkout", Rule::everybody())?;
//! assert!(switch::is_on("new_checkout", &bob)?);
//! # Ok(())
//! # }
//! ```

mod kept;
mod words;

pub use kept::{InMemory, MemorySwitch};
#[cfg(feature = "postgres")]
pub use kept::{Switch, Switches, TABLE};

use crate::actor;
use ash::describe::Feature;
use ash::prelude::*;
use ash::resource::change::AtomicValidation;
use ash::resource::validation::{SubjectKind, Validation};
use ash::types::Atomic;
use sha2::{Digest, Sha256};
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long a process knows a switch without looking again.
const KNOWN_FOR: Duration = Duration::from_secs(10);

static IN_MEMORY: AtomicBool = AtomicBool::new(false);
/// Keeps the switches in the memory of the process, also with the feature `postgres`. For tests.
pub fn keep_in_memory() {
    IN_MEMORY.store(true, Ordering::Relaxed);
}
fn resource() -> Resource {
    #[cfg(feature = "postgres")]
    if !IN_MEMORY.load(Ordering::Relaxed) {
        return Switch::resource();
    }
    MemorySwitch::resource()
}

/// For whom a switch is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    percent: u8,
    actors: Vec<String>,
}
impl Rule {
    pub fn everybody() -> Rule {
        Rule::percent(100)
    }
    pub fn nobody() -> Rule {
        Rule::default()
    }
    /// For this part of all actors. Somebody who has it keeps it when the number grows.
    pub fn percent(percent: u8) -> Rule {
        Rule { percent: percent.min(100), actors: vec![] }
    }
    /// Also for these actors, by their primary key as a text.
    pub fn and_for<T: Into<String>>(mut self, actors: impl IntoIterator<Item = T>) -> Rule {
        self.actors.extend(actors.into_iter().map(Into::into));
        self
    }
    fn is_on(&self, name: &str, actor: &Value) -> bool {
        if self.percent >= 100 {
            return true;
        }
        let Some(key) = actor::key_of(actor) else { return false };
        self.actors.contains(&key) || part_of(name, &key) < self.percent
    }
}
/// A number below 100 that stays the same for an actor, and is another one for each switch.
fn part_of(name: &str, key: &str) -> u8 {
    let hash = Sha256::digest(format!("{name}\0{key}"));
    let number = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    (number % 100) as u8
}

fn known_as(name: &str) -> String {
    format!("data:switch:{}:{name}", resource().name())
}
/// Whether something is there for this actor. A switch that nobody has set is off.
///
/// The answer can be ten seconds old, or older by that time when the servers do not share a [store](ash_store).
pub fn is_on(name: &str, actor: &Value) -> Result<bool> {
    let (store, key) = (ash_store::get(), known_as(name));
    let known = store.get(&key)?.and_then(|bytes| from_bytes(&bytes));
    let rule = match known {
        Some(rule) => rule,
        None => {
            let rule = get(name)?.unwrap_or_default();
            store.put(&key, &to_bytes(&rule), KNOWN_FOR)?;
            rule
        }
    };
    Ok(rule.is_on(name, actor))
}
fn to_bytes(rule: &Rule) -> Vec<u8> {
    serde_json::json!([rule.percent, rule.actors]).to_string().into_bytes()
}
fn from_bytes(bytes: &[u8]) -> Option<Rule> {
    let (percent, actors) = serde_json::from_slice(bytes).ok()?;
    Some(Rule { percent, actors })
}

/// For whom a switch is on. `None` when nobody has set it.
pub fn get(name: &str) -> Result<Option<Rule>> {
    let query = Query::new(resource()).filter(expr!(name == ^name));
    let Some(found) = ash::read_one(query, opts! { authorize: false })? else { return Ok(None) };
    let percent = found["percent"].as_int().and_then(|percent| u8::try_from(percent).ok());
    let actors = found.value("actors").into_list().unwrap_or_default();
    let actors = actors.iter().map(Value::to_string).collect();
    Ok(Some(Rule { percent: percent.unwrap_or_default(), actors }))
}
/// Turns a switch on or off, for all servers.
pub fn set(name: &str, rule: Rule) -> Result<()> {
    let input = map! { name: name, percent: rule.percent, actors: rule.actors };
    ash::create_input(resource(), input, opts! { action: "set", authorize: false })?;
    ash_store::get().remove(&known_as(name)).map(|_| ())
}
/// Forgets a switch, once the feature is there for everybody and the code does not ask any more.
pub fn remove(name: &str) -> Result<()> {
    let query = Query::new(resource()).filter(expr!(name == ^name));
    let opts = opts! { authorize: false, return_errors: true };
    ash::bulk_destroy(query, "remove", (), opts).into_result()?;
    ash_store::get().remove(&known_as(name)).map(|_| ())
}

/// Refuses an action while a switch is off for the actor: `validate switch_on(:new_checkout)`.
pub fn switch_on(name: impl Into<Atom>) -> SwitchOn {
    SwitchOn { name: name.into() }
}
/// See [`switch_on`].
#[derive(Clone, Copy, Debug)]
pub struct SwitchOn {
    pub name: Atom,
}
const REFUSED: &str = "this is not available yet";
impl Validation for SwitchOn {
    fn name(&self) -> Atom {
        atom!("Ash.Data.SwitchOn")
    }
    fn opts(&self) -> Keyword {
        kw! { name: self.name }
    }
    fn features(&self, _: Resource, _: &Action) -> Vec<Feature> {
        vec![words::feature(self.name)]
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset, SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn validate(&self, _: SubjectRef<'_>, context: &Context) -> Result<()> {
        match is_on(self.name.as_str(), &context.actor.clone().unwrap_or_default())? {
            true => Ok(()),
            false => Err(AshError::invalid_changes(&[], REFUSED)),
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        self.validate(subject, context).map(|()| Atomic::Atomic(vec![]))
    }
    fn describe(&self) -> (String, Keyword) {
        (REFUSED.to_owned(), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
