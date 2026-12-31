//! State machines: an attribute that only certain actions change, from one state to the next.
//!
//! ```
//! use ash::prelude::*;
//! use ash_data::States;
//!
//! enum_type! { pub Status { :placed, :paid, :shipped, :cancelled } }
//! resource! {
//!     pub Order, domain: Shop, data_layer: Ets, extensions: [States];
//!     states {
//!         field :status
//!         initial :placed
//!         transition :pay, from: :placed, to: :paid
//!         transition :ship, from: :paid, to: :shipped
//!         transition :cancel, from: [:placed, :paid], to: :cancelled
//!     }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :status, Status, public?: true
//!     }
//!     actions {
//!         defaults [:read, create: :*]
//!         update :pay { accept [] }
//!         update :ship { accept [] }
//!         update :cancel { accept [] }
//!     }
//! }
//! domain! { pub Shop; resources { resource Order } }
//!
//! # fn main() -> ash::Result<()> {
//! let order = ash::create_input(Order, map! {}, ())?;
//! let order = ash::update_input(&order, map! {}, opts! { action: "pay" })?;
//! let order = ash::update_input(&order, map! {}, opts! { action: "ship" })?;
//! let error = ash::update_input(&order, map! {}, opts! { action: "cancel" }).unwrap_err();
//! assert!(error.to_string().contains("can not go from :shipped to :cancelled"));
//! # Ok(())
//! # }
//! ```

mod transition;
mod words;

pub use transition::{TransitionTo, transition_to};

use ash::describe::{ActionDescription, ResourceDescription, StateMachine, Transition};
use ash::prelude::*;
use ash::resource::change::builtins::SetAttribute;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    ActionStep, ActionType, Attribute, ChangeDef, DefaultValue, DslEntity, DslSection, EntitySpec,
    Extension, ResourceDsl, SectionSpec, UpsertFields,
};
use ash::types::enums::EnumValue;
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{Labels, types};
use transition::Go;

/// The extension for resources with a state. Its section `states` has these options and entities:
///
/// * `field :status`: the attribute. An enum or atom that exists, or one that is added. `:status` by default.
/// * `initial :placed`: the state of new records. With a list, the first one is the default, and create actions choose
///   another one with [`transition_to`].
/// * `transition :pay, from: :placed, to: :paid`: an update action, or a soft destroy, that changes the state. `from` and `to`
///   can be lists, and `from: :*` is any state. With several states in `to`, the action says which one with
///   [`transition_to`].
/// * `state :paid, labels: [ko: "결제 완료", en: "Paid"]`: what a state is called for people.
///
/// No other action can change the attribute: it is not writable, and an action that accepts or sets it is an error of
/// the definition.
#[derive(Clone, Copy, Debug)]
pub struct States;
impl Extension for States {
    fn name(&self) -> Atom {
        atom!("Ash.Data.States")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let names = || ConstraintKind::WrapList(Box::new(ConstraintKind::Atom));
        let transition = EntitySpec::new("transition", &["action"])
            .option(option("action", ConstraintKind::Atom, "The action that does it").required())
            .option(option("from", names(), "The states that it starts in").required())
            .option(option("to", names(), "The states that it leads to").required());
        let state = EntitySpec::new("state", &["name"])
            .option(option("name", ConstraintKind::Atom, "The state").required())
            .option(option("labels", ConstraintKind::KeywordList, "Its names for people"));
        vec![
            SectionSpec::new("states")
                .option(
                    option("field", ConstraintKind::Atom, "The attribute").default(atom!("status")),
                )
                .option(option("initial", names(), "The state of new records").required())
                .entity(transition)
                .entity(state),
        ]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddField, &AddTransitions]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&MachineWorks]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let Some(machine) = machine(resource) else { return Default::default() };
        let transitions = machine.transitions.iter().filter(|t| t.action == action.name);
        transitions.fold(ActionDescription::default(), |description, transition| {
            description.feature(words::feature(resource, &machine, transition))
        })
    }
    fn describe_resource(&self, resource: Resource) -> ResourceDescription {
        ResourceDescription {
            states: machine(resource).into_iter().collect(),
            ..Default::default()
        }
    }
}

/// The states of a resource, and what leads from one to another. `None` when it does not use [`States`].
pub fn machine(resource: impl Into<Resource>) -> Option<StateMachine> {
    let resource = resource.into();
    let section = resource.section("states")?;
    let mut machine = read(section)?;
    let known = resource.attribute(machine.field).map(|field| values(field)).unwrap_or_default();
    let names = match known.is_empty() {
        true => mentioned(&machine),
        false => known.iter().map(|(name, _)| *name).collect(),
    };
    let labels = |name: Atom| {
        let written = section.entities("state").find(|state| is_about(state, name));
        let written = written.and_then(|state| state.option("labels")?.to_keyword());
        let of_value =
            known.iter().find(|(known, _)| *known == name).map(|(_, labels)| labels.clone());
        match (written, of_value) {
            (Some(labels), _) => Labels::from_keyword(&labels),
            (None, of_value) => of_value.unwrap_or_default(),
        }
    };
    machine.states = names.iter().map(|name| (*name, labels(*name))).collect();
    let all: Vec<Atom> = names;
    for transition in &mut machine.transitions {
        if transition.from.contains(&atom!("*")) {
            transition.from = all.clone();
        }
    }
    Some(machine)
}
/// The actions that a record can take from the state that it is in. A client can show a button for each of them.
///
/// It says nothing about who may do it, for which there is [`ash::can()`].
pub fn next(record: &Record) -> Vec<Atom> {
    let Some(machine) = machine(record.resource) else { return vec![] };
    let Some(state) = name_of(&record.value(machine.field)) else { return vec![] };
    let transitions = machine.transitions.iter().filter(|t| t.from.contains(&state));
    transitions.fold(vec![], |mut actions, transition| {
        if !actions.contains(&transition.action) {
            actions.push(transition.action);
        }
        actions
    })
}

fn is_about(state: &DslEntity, name: Atom) -> bool {
    state.options.get_atom("name") == Some(name)
}
/// What is written. `None` without the section, which has no `initial` then.
fn read(section: &DslSection) -> Option<StateMachine> {
    let names = |value: Option<&Value>| -> Vec<Atom> {
        value
            .and_then(Value::as_list)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_atom)
            .collect()
    };
    let initial = names(Some(section.option("initial")?));
    let transition = |entity: &DslEntity| {
        let (from, to) = (names(entity.option("from")), names(entity.option("to")));
        Some(Transition { action: entity.options.get_atom("action")?, from, to })
    };
    let transitions = section.entities("transition").filter_map(transition).collect();
    let field = section.options.get_atom("field")?;
    Some(StateMachine { field, states: vec![], initial, transitions })
}
/// The states that the section names, in this order.
fn mentioned(machine: &StateMachine) -> Vec<Atom> {
    let transitions = machine.transitions.iter().flat_map(|t| t.from.iter().chain(&t.to));
    let mut names: Vec<Atom> = vec![];
    for name in machine.initial.iter().chain(transitions) {
        if !names.contains(name) && *name != "*" {
            names.push(*name);
        }
    }
    names
}
/// The values that an attribute allows, with what an enum calls them. Empty when it allows all.
fn values(attribute: &Attribute) -> Vec<(Atom, Labels)> {
    let TypeRef::Module(type_) = &attribute.type_ else { return vec![] };
    if let Some(type_) = type_.enum_type() {
        let values = type_.values().into_iter();
        let labels = |value: &EnumValue| match (&value.label, value.labels.is_empty()) {
            (Some(label), true) => Labels::new([("en", label.as_str())]),
            _ => value.labels.clone(),
        };
        let state = |value: EnumValue| Some((name_of(&value.value)?, labels(&value)));
        return values.filter_map(state).collect();
    }
    let one_of = attribute.constraints.get_list("one_of").unwrap_or_default();
    one_of.iter().filter_map(|value| Some((name_of(value)?, Labels::default()))).collect()
}
/// The name of a state, which is an atom or a text.
fn name_of(value: &Value) -> Option<Atom> {
    value.as_atom().or_else(|| value.as_text().map(Atom::new))
}
/// A state as a value of the attribute.
fn value_of(resource: Resource, field: Atom, state: Atom) -> Value {
    let attribute = resource.attribute(field);
    let cast = attribute.and_then(|attribute| {
        types::cast_input(&attribute.type_, state.into(), &attribute.constraints).ok()
    });
    cast.unwrap_or_else(|| state.into())
}

/// Before the actions are completed, so that `accept :*` does not contain the attribute.
struct AddField;
impl Transformer for AddField {
    fn early(&self) -> bool {
        true
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let Some(machine) = dsl.section("states").and_then(read) else { return Ok(()) };
        let Some(first) = machine.initial.first().copied() else {
            return Err(dsl.error(&["states", "initial"], "there has to be at least one state"));
        };
        if !dsl.attributes.iter().any(|attribute| attribute.name == machine.field) {
            let mut attribute = Attribute::new(machine.field, "atom");
            let states = mentioned(&machine).into_iter().map(Value::from);
            attribute.constraints = Keyword::new().with("one_of", Value::list(states));
            attribute.public = true;
            let names = ["상태", "状態", "State", "狀態", "状态"];
            attribute.labels =
                Labels::new(["ko", "ja", "en", "zh-TW", "zh-CN"].into_iter().zip(names));
            dsl.push(attribute);
        }
        let attribute = dsl.attributes.iter_mut().find(|attribute| attribute.name == machine.field);
        if let Some(attribute) = attribute {
            attribute.writable = false;
            attribute.allow_nil = false;
            attribute.default.get_or_insert(DefaultValue::Value(first.into()));
        }
        Ok(())
    }
}

struct AddTransitions;
impl Transformer for AddTransitions {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let Some(machine) = dsl.section("states").and_then(read) else { return Ok(()) };
        for action in &mut dsl.actions {
            let is_transition = machine.transitions.iter().any(|t| t.action == action.name);
            // A destroy can still become a soft one, with the extension `Archive`.
            let changes = matches!(action.type_, ActionType::Update | ActionType::Destroy);
            if is_transition && changes {
                // After all others, which can say what the next state is.
                action.steps.push(ActionStep::Change(ChangeDef::new(Go)));
            }
            // An upsert that finds a record does not start again from the first state.
            action.upsert_fields = match action.upsert_fields.take() {
                Some(UpsertFields::ReplaceAll) => {
                    Some(UpsertFields::ReplaceAllExcept(vec![machine.field]))
                }
                Some(UpsertFields::ReplaceAllExcept(mut fields)) => {
                    fields.push(machine.field);
                    Some(UpsertFields::ReplaceAllExcept(fields))
                }
                fields => fields,
            };
        }
        Ok(())
    }
}

struct MachineWorks;
impl Verifier for MachineWorks {
    fn verify(&self, resource: Resource) -> Result<()> {
        let Some(machine) = machine(resource) else { return Ok(()) };
        let fail = |path: &[&str], message: String| Err(resource.error(path, message));
        let is_known = |state: &Atom| machine.states.iter().any(|(name, _)| name == state);
        let known = || {
            let names: Vec<String> =
                machine.states.iter().map(|(name, _)| format!(":{name}")).collect();
            names.join(", ")
        };
        if let Some(unknown) = machine.initial.iter().find(|state| !is_known(state)) {
            let message = format!("`:{unknown}` is no state. There are {}", known());
            return fail(&["states", "initial"], message);
        }
        let default = resource.attribute(machine.field).and_then(|field| field.default.as_ref());
        if let Some(DefaultValue::Value(default)) = default
            && !name_of(default).is_some_and(|default| machine.initial.contains(&default))
        {
            let message = format!("the default of the attribute, {default:?}, is not one of them");
            return fail(&["states", "initial"], message);
        }
        let reachable = reachable(&machine);
        let mut seen: Vec<(Atom, Atom)> = vec![];
        for transition in &machine.transitions {
            let name = transition.action;
            let path = ["states", "transition", name.as_str()];
            let Some(action) = resource.action(name) else {
                return fail(&path, format!("there is no action `{name}`"));
            };
            if !action.is_update_like() {
                return fail(&path, format!("`{name}` is neither an update nor a soft destroy"));
            }
            if transition.to.is_empty() || transition.from.is_empty() {
                return fail(&path, "`from` and `to` need at least one state".to_owned());
            }
            let mut states = transition.from.iter().chain(&transition.to);
            if let Some(unknown) = states.find(|state| !is_known(state)) {
                return fail(&path, format!("`:{unknown}` is no state. There are {}", known()));
            }
            if let Some(never) = transition.from.iter().find(|state| !reachable.contains(state))
                && !is_from_all(resource, name)
            {
                let message =
                    format!("no record is ever in the state `:{never}`: nothing leads to it");
                return fail(&path, message);
            }
            for from in &transition.from {
                if seen.contains(&(name, *from)) {
                    return fail(
                        &path,
                        format!("it leaves `:{from}` twice. Put both states in `to`"),
                    );
                }
                seen.push((name, *from));
            }
        }
        for action in resource.actions() {
            let field = machine.field;
            let problem = if action.accepted().contains(&field) {
                Some(format!("`{field}` can not be accepted"))
            } else if matches!(&action.upsert_fields, Some(UpsertFields::Fields(fields) | UpsertFields::Replace(fields)) if fields.contains(&field))
            {
                Some(format!("`{field}` can not be one of the `upsert_fields`"))
            } else if sets(resource, action, field) {
                Some(format!("`{field}` can not be set with `set_attribute`"))
            } else {
                None
            };
            if let Some(problem) = problem {
                let hint = "only a `transition` of the section `states` changes it";
                return fail(&["actions", &action.name], format!("{problem}: {hint}"));
            }
        }
        Ok(())
    }
    fn warnings(&self, resource: Resource) -> Vec<String> {
        let Some(machine) = machine(resource) else { return vec![] };
        let reachable = reachable(&machine);
        let unused = machine.states.iter().filter(|(name, _)| !reachable.contains(name));
        unused
            .map(|(name, _)| format!("{}: nothing leads to the state `:{name}`", resource.name()))
            .collect()
    }
}
fn is_from_all(resource: Resource, action: Atom) -> bool {
    let machine = resource.section("states").and_then(read);
    let transitions = machine.map(|machine| machine.transitions).unwrap_or_default();
    transitions.iter().any(|t| t.action == action && t.from.contains(&atom!("*")))
}
fn sets(resource: Resource, action: &'static Action, field: Atom) -> bool {
    let is_write = !matches!(action.type_, ActionType::Read | ActionType::Action);
    is_write
        && resource.action_changes(action).iter().any(|def| {
            let change =
                def.change.as_any().and_then(|change| change.downcast_ref::<SetAttribute>());
            change.is_some_and(|change| change.attribute == field)
        })
}
fn reachable(machine: &StateMachine) -> Vec<Atom> {
    let mut reachable = machine.initial.clone();
    let mut index = 0;
    while let Some(state) = reachable.get(index).copied() {
        index += 1;
        let leaving = machine.transitions.iter().filter(|t| t.from.contains(&state));
        for to in leaving.flat_map(|transition| &transition.to) {
            if !reachable.contains(to) {
                reachable.push(*to);
            }
        }
    }
    reachable
}
