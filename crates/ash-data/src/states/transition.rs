//! The changes that lead from one state to the next.

use super::{machine, name_of, value_of};
use ash::data_layer::Feature;
use ash::describe::StateMachine;
use ash::prelude::*;
use ash::resource::ActionType;
use ash::resource::change::{AtomicChange, AtomicValidation, Change};
use ash::types::Atomic;
use std::any::Any;

const MESSAGE: &str = "can not go from %{from} to %{to}";

/// Says which state an action leads to, when its transition has several in `to`, or which one a new record begins in:
///
/// ```
/// use ash::prelude::*;
/// use ash_data::{States, states::transition_to};
///
/// resource! {
///     pub Claim, domain: Insurance, data_layer: Ets, extensions: [States];
///     states {
///         initial [:sent, :draft]
///         transition :decide, from: :sent, to: [:accepted, :refused]
///         transition :send, from: :draft, to: :sent
///     }
///     attributes { uuid_primary_key :id }
///     actions {
///         defaults [:read]
///         create :start { primary? true  change transition_to(:draft) }
///         update :send { accept [] }
///         update :decide {
///             argument :fair?, :boolean, allow_nil?: false
///             change transition_to(:accepted), where: [argument_equals(:fair?, true)]
///             change transition_to(:refused), where: [argument_equals(:fair?, false)]
///         }
///     }
/// }
/// domain! { pub Insurance; resources { resource Claim } }
/// # fn main() -> ash::Result<()> {
/// let claim = ash::create_input(Claim, map! {}, ())?;
/// let claim = ash::update_input(&claim, map! {}, opts! { action: "send" })?;
/// let claim = ash::update_input(&claim, map! { "fair?": true }, opts! { action: "decide" })?;
/// assert_eq!(claim["status"], atom!("accepted").into());
/// # Ok(())
/// # }
/// ```
pub fn transition_to(state: impl Into<Atom>) -> TransitionTo {
    TransitionTo { state: state.into() }
}
/// See [`transition_to`].
#[derive(Clone, Copy, Debug)]
pub struct TransitionTo {
    pub state: Atom,
}
impl TransitionTo {
    /// The same for a changeset, for changes of your own.
    pub fn apply(self, changeset: Changeset) -> Changeset {
        let resource = changeset.resource;
        let Some(machine) = machine(resource) else {
            let message = format!("`{}` has no section `states`", resource.name());
            return changeset.add_error(AshError::framework(message));
        };
        let field = machine.field;
        if changeset.action_type == ActionType::Create {
            if !machine.initial.contains(&self.state) {
                let message = format!("`:{}` is not one of the `initial` states", self.state);
                return changeset.add_error(AshError::framework(message));
            }
            let mut changeset = changeset.force_change_attribute(field, self.state);
            // An upsert that finds a record leaves its state alone.
            changeset.defaults.push(field);
            return changeset;
        }
        let action = changeset.action.as_ref().map(|action| action.name);
        if !machine.transitions.iter().any(|t| Some(t.action) == action) {
            let name = action.map(|name| name.to_string()).unwrap_or_default();
            let message = format!("the section `states` has no transition for the action `{name}`");
            return changeset.add_error(AshError::framework(message));
        }
        changeset.force_change_attribute(field, self.state)
    }
}
impl Change for TransitionTo {
    fn name(&self) -> Atom {
        atom!("Ash.Data.TransitionTo")
    }
    fn opts(&self) -> Keyword {
        kw! { state: self.state }
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        self.apply(changeset)
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.apply(changeset.clone()))))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Checks the state, and sets the new one. The last change of every action with a transition.
#[derive(Clone, Copy, Debug)]
pub(super) struct Go;
impl Go {
    /// The states that lead to the new one, which is set. `None` when there is an error already.
    fn start(self, changeset: Changeset) -> (Changeset, Option<Check>) {
        let resource = changeset.resource;
        let Some(machine) = machine(resource) else { return (changeset, None) };
        let to = match target(&machine, &changeset) {
            Ok(to) => to,
            Err(error) => return (changeset.add_error(error), None),
        };
        let action = changeset.action.as_ref().map(|action| action.name);
        let own = machine.transitions.iter().filter(|t| Some(t.action) == action);
        let from = own.filter(|t| t.to.contains(&to)).flat_map(|t| t.from.iter().copied());
        let check = Check { field: machine.field, from: from.collect(), to };
        (changeset.force_change_attribute(machine.field, to), Some(check))
    }
}
/// The state that a change has asked for, or the only one that there is.
fn target(machine: &StateMachine, changeset: &Changeset) -> Result<Atom> {
    if let Some(state) = changeset.fetch_change(machine.field).as_ref().and_then(name_of) {
        return Ok(state);
    }
    let action = changeset.action.as_ref().map(|action| action.name);
    let own = machine.transitions.iter().filter(|t| Some(t.action) == action);
    let mut states: Vec<Atom> = own.flat_map(|transition| transition.to.iter().copied()).collect();
    states.dedup();
    match states[..] {
        [state] => Ok(state),
        _ => {
            let names: Vec<String> = states.iter().map(|state| format!(":{state}")).collect();
            Err(AshError::framework(format!(
                "`{}` leads to one of {}. Say which with `change transition_to(..)`",
                action.map(|name| name.to_string()).unwrap_or_default(),
                names.join(", ")
            )))
        }
    }
}
struct Check {
    field: Atom,
    from: Vec<Atom>,
    to: Atom,
}
impl Check {
    fn refusal(&self, from: Value) -> AshError {
        let vars = kw! { from: from.clone(), to: self.to };
        AshError::invalid_attribute(self.field, MESSAGE).value(from).vars(&vars)
    }
    /// The same check by the data layer, so that only one of two calls at the same time wins.
    fn validation(&self, resource: Resource) -> AtomicValidation {
        let current = Expr::field(self.field);
        let from = self.from.iter().map(|state| value_of(resource, self.field, *state));
        let vars =
            vec![(atom!("from").into(), current.clone()), (atom!("to").into(), self.to.into())];
        let fields = vec![
            (atom!("field").into(), self.field.into()),
            (atom!("value").into(), current.clone()),
            (atom!("message").into(), MESSAGE.into()),
            (atom!("vars").into(), Expr::Map(vars)),
        ];
        let kind = Atom::new(ErrorKind::InvalidAttribute.name());
        let error = Expr::call("error", vec![kind.into(), Expr::Map(fields)]);
        let is_there = Expr::call("is_nil", vec![current.clone()]);
        let condition = is_there.or(current.is_in(Value::list(from)).not());
        AtomicValidation { fields: Some(vec![self.field]), condition, error }
    }
}
impl Change for Go {
    fn name(&self) -> Atom {
        atom!("Ash.Data.States.Go")
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let (mut changeset, check) = self.start(changeset);
        let Some(check) = check else { return changeset };
        // It is not there when the record was read without it.
        let current = changeset.fetch_data(check.field).filter(|value| !value.is_not_loaded());
        if let Some(current) = current
            && !name_of(&current).is_some_and(|state| check.from.contains(&state))
        {
            return changeset.add_error(check.refusal(current));
        }
        let resource = changeset.resource;
        let can = |feature| ash::data_layer::can(resource, feature);
        if can(Feature::ExprError) && can(Feature::AtomicUpdate) {
            changeset.atomic_validations.push(check.validation(resource));
            return changeset;
        }
        let from = check.from.iter().map(|state| value_of(resource, check.field, *state));
        changeset.filter(Expr::field(check.field).is_in(Value::list(from)))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        let resource = changeset.resource;
        let (changeset, check) = self.start(changeset.clone());
        let validations = check.iter().map(|check| check.validation(resource)).collect();
        Ok(Atomic::Atomic(AtomicChange { validations, ..AtomicChange::changeset(changeset) }))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
}
