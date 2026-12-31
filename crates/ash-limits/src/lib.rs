//! Limits for how often an action runs, and locks so that it runs only once at a time.
//!
//! Both count for all servers that share a [store](ash_store), and for every way in which an action is called: from
//! an API, from a job, or from other code.
//!
//! ```
//! use ash::prelude::*;
//! use ash_limits::Limited;
//!
//! resource! {
//!     pub Order, domain: Shop, data_layer: Ets, extensions: [Limited];
//!     limits {
//!         limit :place, to: 2, per: 60, by: :actor
//!         lock :close_month, for: 600
//!     }
//!     attributes { uuid_primary_key :id  attribute :item, :string, public?: true }
//!     actions {
//!         create :place { accept [:item] }
//!         action :close_month { run |_input, _context| Ok(()) }
//!     }
//! }
//! domain! { pub Shop; resources { resource Order { define :place, action: :place, type: :create } } }
//!
//! # fn main() -> ash::Result<()> {
//! let ada = opts! { actor: map! { id: 1 } };
//! Shop::place(map! { item: "Tea" }, ada.clone())?;
//! Shop::place(map! { item: "Milk" }, ada.clone())?;
//! let error = Shop::place(map! { item: "Sugar" }, ada).unwrap_err();
//! assert_eq!(error.errors()[0].kind(), ErrorKind::TOO_MANY_REQUESTS);
//! // Somebody else still can.
//! Shop::place(map! { item: "Sugar" }, opts! { actor: map! { id: 2 } })?;
//! # Ok(())
//! # }
//! ```
//!
//! * [`Limited`] is the extension, with the section `limits`.
//! * [`check`] and [`with_lock`] do the same for any code.

mod count;
mod lock;
mod rules;
mod words;

pub use count::check;
pub use lock::{Lock, with_lock};

use ash::describe::ActionDescription;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    Action, ActionStep, ActionType, ChangeDef, EntitySpec, Extension, PreparationDef, ResourceDsl,
    SectionSpec,
};
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{Atom, Resource, Result, atom};
use rules::{Guard, Rule};

/// The extension for resources with limits and locks. Its section `limits` has any number of these:
///
/// `limit :action, to: 10, per: 60, by: :actor`: at most 10 calls in 60 seconds. `by` says who is counted on their
/// own: `:actor`, `:client_ip`, `:tenant`, an argument or attribute of the action, or a list, which counts every
/// combination. `:everybody` is the default. Without an actor, `:actor` is the address of the client, and when that
/// is unknown as well, all of these calls are counted together. The address is `context[:shared][:client_ip]`.
///
/// `lock :action, by: :supplier_id, for: 60, wait: 5`: only one call at a time, for each value of `by` when there
/// is one. Another call waits for `wait` seconds, which is 0 by default, and is then refused. `for` is how long the
/// lock stays when the server that has it dies. It does not limit how long the action takes.
///
/// A call that is refused fails with [`AshError::too_many_requests`](ash::AshError::too_many_requests).
#[derive(Clone, Copy, Debug)]
pub struct Limited;
impl Extension for Limited {
    fn name(&self) -> Atom {
        atom!("Ash.Limits.Limited")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let action = || option("action", ConstraintKind::Atom, "The action").required();
        let names = || ConstraintKind::WrapList(Box::new(ConstraintKind::Atom));
        let limit = EntitySpec::new("limit", &["action"])
            .option(action())
            .option(option("to", ConstraintKind::PosInteger, "How many calls").required())
            .option(option("per", ConstraintKind::PosInteger, "In how many seconds").required())
            .option(option("by", names(), "Who is counted on their own"));
        let lock = EntitySpec::new("lock", &["action"])
            .option(action())
            .option(option("by", names(), "What can run at the same time when it is different"))
            .option(
                option("for", ConstraintKind::PosInteger, "How long it outlives its server")
                    .default(60),
            )
            .option(
                option("wait", ConstraintKind::NonNegInteger, "How long to wait for it").default(0),
            );
        vec![SectionSpec::new("limits").entity(limit).entity(lock)]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddGuards]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&RulesFit]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let Some(section) = resource.section("limits") else { return Default::default() };
        let rules = rules::of(section, action.name);
        rules.iter().fold(ActionDescription::default(), |description, rule| {
            description.feature(words::describe(rule, resource, action))
        })
    }
}

struct AddGuards;
impl Transformer for AddGuards {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let Some(section) = dsl.section("limits").cloned() else { return Ok(()) };
        for action in &mut dsl.actions {
            let rules = rules::of(&section, action.name);
            if rules.is_empty() {
                continue;
            }
            let guard = Guard::new(dsl.name, action.name, rules);
            let step = match action.type_ {
                ActionType::Read | ActionType::Action => {
                    ActionStep::Preparation(PreparationDef::new(guard))
                }
                _ => ActionStep::Change(ChangeDef::new(guard)),
            };
            action.steps.insert(0, step);
            // It has to go around the transaction, which an atomic update has no place for.
            action.require_atomic = false;
        }
        Ok(())
    }
}

struct RulesFit;
impl Verifier for RulesFit {
    fn verify(&self, resource: Resource) -> Result<()> {
        let Some(section) = resource.section("limits") else { return Ok(()) };
        for entity in &section.entities {
            let Some(rule) = Rule::read(entity) else { continue };
            let problem = |message: String| {
                Err(resource
                    .error(&["limits", entity.name.as_str(), rule.action.as_str()], message))
            };
            let Some(action) = resource.action(rule.action) else {
                return problem(format!("there is no action `{}`", rule.action));
            };
            if let Some(message) = rule.problem(resource, action) {
                return problem(message);
            }
        }
        Ok(())
    }
}

/// Compiles the examples of the guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/limits.md")]
struct Guide;
