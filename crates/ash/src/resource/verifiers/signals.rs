//! Verifiers for `emit` and `signals_in`.

use super::Report;
use crate::expr::Template;
use crate::resource::*;
use crate::signals::Signal;
use crate::{Atom, Expr};

/// The signal exists and is emitted during its phase, options refer to fields that exist, and
/// every required field of the signal is set.
pub(super) fn emits(resource: Resource, report: &mut Report) {
    for action in resource.actions() {
        for emit in &action.emits {
            if let Err(problem) = check_emit(resource, action, emit) {
                let path =
                    ["actions", action.type_.as_str(), &action.name, "emit", emit.signal.as_str()];
                report.error(resource.error(&path, problem));
            }
        }
    }
}

fn check_emit(resource: Resource, action: &Action, emit: &Emit) -> Result<(), String> {
    let signal = emit.signal_module.signal(emit.signal).ok_or_else(|| {
        format!("`{:?}` has no signal named `{:?}`.", emit.signal_module, emit.signal)
    })?;
    if emit.phase != signal.phase {
        return Err(format!(
            "Signal `{:?}` is emitted during `:{}`, so `emit` must be given `phase: :{}`, got: :{}",
            signal.name,
            signal.phase.as_str(),
            signal.phase.as_str(),
            emit.phase.as_str()
        ));
    }
    if !emit.dynamic {
        return check_payload(resource, action, emit, signal);
    }
    let given = [
        ("fields", !emit.fields.is_empty()),
        ("values", !emit.values.is_empty()),
        ("where", !emit.where_.is_empty()),
    ];
    match given.iter().find(|(_, given)| *given) {
        None => Ok(()),
        Some((option, _)) => Err(format!(
            "`{option}` can't be used with `dynamic?: true`, because the signal is built by your \
             own code."
        )),
    }
}

fn check_payload(
    resource: Resource,
    action: &Action,
    emit: &Emit,
    signal: &Signal,
) -> Result<(), String> {
    let is_signal_field = |name: Atom| signal.arguments.iter().any(|a| a.name == name);
    let fields = emit.fields.iter().map(|(name, _)| ("fields", *name));
    let values = emit.values.iter().map(|(name, _)| ("values", *name));
    if let Some((option, name)) = fields.chain(values).find(|(_, name)| !is_signal_field(*name)) {
        return Err(format!(
            "`{option}` sets `{name:?}`, but signal `{:?}` has no field with that name.",
            signal.name
        ));
    }

    let previous: Vec<Atom> = (emit.values.iter())
        .filter_map(|(_, value)| match value {
            Expr::Template(Template::Previous(field)) => Some(*field),
            _ => None,
        })
        .collect();
    let is_attribute = |name: &Atom| resource.attribute(*name).is_some();
    let is_generic = action.type_ == ActionType::Action;
    if !is_generic {
        if let Some((_, field)) = emit.fields.iter().find(|(_, field)| !is_attribute(field)) {
            return Err(format!(
                "`{field:?}` is not an attribute of the resource. To build the signal from \
                 anything else, emit it from your own code, with `dynamic?: true`."
            ));
        }
        if let Some(field) = previous.iter().find(|field| !is_attribute(field)) {
            return Err(format!("`previous({field:?})` is not an attribute of the resource."));
        }
    }
    if !previous.is_empty() && !matches!(action.type_, ActionType::Update | ActionType::Destroy) {
        return Err("`previous/1` is only for update and destroy actions.".into());
    }

    let is_set = |name: Atom| {
        emit.fields.iter().any(|(field, _)| *field == name)
            || emit.values.iter().any(|(field, _)| *field == name)
            || (if is_generic { action.argument(name).is_some() } else { is_attribute(&name) })
    };
    let missing =
        signal.arguments.iter().find(|a| !a.allow_nil && a.default.is_none() && !is_set(a.name));
    match missing {
        None => Ok(()),
        Some(argument) => Err(format!(
            "Signal `{:?}` requires `{:?}`, which is not {}. Set it with `fields` or `values`.",
            signal.name,
            argument.name,
            if is_generic { "an argument of the action" } else { "an attribute of the resource" }
        )),
    }
}

/// Signals and actions of listeners exist, options fit the type of the action, and the delivery
/// accepts the listener.
pub(super) fn listeners(resource: Resource, report: &mut Report) {
    let listeners = resource.signal_listeners();
    for (index, listener) in listeners.iter().enumerate() {
        let name = listener.name;
        let result = if listeners[..index].iter().any(|l| l.name == name) {
            Err(format!(
                "There is already a listener named `{name:?}`. Listener names must be unique \
                 within a resource."
            ))
        } else {
            check_listener(resource, listener)
        };
        if let Err(problem) = result {
            let module = listener.signal_module.name();
            report.error(resource.error(&["signals_in", "from", &module, "on", &name], problem));
        }
    }
}

fn check_listener(resource: Resource, listener: &SignalListener) -> Result<(), String> {
    let signal = listener.signal_module.signal(listener.signal).ok_or_else(|| {
        format!("`{:?}` has no signal named `{:?}`.", listener.signal_module, listener.signal)
    })?;
    let action = resource.action(listener.action).ok_or_else(|| {
        let hint = if listener.action == listener.name {
            " The action defaults to the listener's name: set `action` to run a different one."
        } else {
            ""
        };
        format!("No action named `{:?}`.{hint}", listener.action)
    })?;
    match action.type_ {
        ActionType::Read => return Err("Signal listeners cannot be read actions.".into()),
        ActionType::Action => check_generic(listener, action, signal)?,
        _ => check_bulk(resource, listener, action, signal)?,
    }
    listener.delivery.verify_listener(listener, signal, resource)
}

fn given_option(options: &[(&'static str, bool)]) -> Option<&'static str> {
    options.iter().find(|(_, given)| *given).map(|(option, _)| *option)
}

fn check_generic(
    listener: &SignalListener,
    action: &Action,
    signal: &Signal,
) -> Result<(), String> {
    let action_name = action.name;
    if let Some(option) = given_option(&[
        ("inputs", listener.inputs.is_some()),
        ("read_action", listener.read_action.is_some()),
        ("args", !listener.args.is_empty()),
        ("get_by", !listener.get_by.is_empty()),
    ]) {
        return Err(format!(
            "`{option}` is only for create, update and destroy actions, but `{action_name:?}` is a \
             generic action."
        ));
    }
    let name = listener.argument.unwrap_or_else(|| Atom::new("signal"));
    let struct_ = signal.struct_.as_ref().map(|s| s.name()).unwrap_or(signal.name);
    let example =
        if listener.batch { format!("{{:array, {struct_}}}") } else { struct_.to_string() };
    match action.argument(name) {
        None => Err(format!(
            "Action `{action_name:?}` must accept an argument named `{name:?}` for the signal, e.g \
             `argument {name:?}, {example}`."
        )),
        Some(argument) if listener.batch && !argument.type_.is_array() => Err(format!(
            "With `batch?: true`, the `{name:?}` argument of `{action_name:?}` receives a list of \
             signals, so it must be an array, e.g `argument {name:?}, {example}`."
        )),
        Some(_) => Ok(()),
    }
}

fn check_bulk(
    resource: Resource,
    listener: &SignalListener,
    action: &Action,
    signal: &Signal,
) -> Result<(), String> {
    let type_ = match action.type_ {
        ActionType::Create => "Create",
        ActionType::Update => "Update",
        _ => "Destroy",
    };
    if listener.batch {
        return Err(format!(
            "`batch?` is only for generic actions. {type_} actions always handle signals in bulk."
        ));
    }
    if listener.argument.is_some() {
        return Err(format!(
            "`argument` is only for generic actions. {type_} actions set their inputs from the \
             signal with `inputs`."
        ));
    }
    let inputs = listener.inputs.as_deref().unwrap_or_default();
    let action_inputs = resource.action_inputs(action.name);
    if let Some((input, _)) = inputs.iter().find(|(input, _)| !action_inputs.contains(input)) {
        return Err(format!("`{input:?}` is not an input of `{:?}`.", action.name));
    }
    check_signal_fields(signal, "inputs", inputs)?;
    if action.type_ != ActionType::Create {
        return check_query(resource, listener, signal);
    }
    match given_option(&[
        ("read_action", listener.read_action.is_some()),
        ("args", !listener.args.is_empty()),
        ("get_by", !listener.get_by.is_empty()),
    ]) {
        None => Ok(()),
        Some(option) => Err(format!(
            "`{option}` is only for update and destroy actions, but `{:?}` is a create action.",
            action.name
        )),
    }
}

/// Checks how the records of an update or destroy action are found.
fn check_query(
    resource: Resource,
    listener: &SignalListener,
    signal: &Signal,
) -> Result<(), String> {
    let Some(name) = listener.read_action else {
        return Err("The resource has no primary read action, so the listener must set \
                    `read_action`."
            .into());
    };
    let read_action = (resource.action(name))
        .filter(|action| action.type_ == ActionType::Read)
        .ok_or_else(|| format!("`{name:?}` is not a read action."))?;
    if let Some((arg, _)) =
        listener.args.iter().find(|(arg, _)| read_action.argument(*arg).is_none())
    {
        return Err(format!("`{arg:?}` is not an argument of the `{name:?}` read action."));
    }
    if let Some((field, _)) =
        listener.get_by.iter().find(|(field, _)| resource.attribute(*field).is_none())
    {
        return Err(format!("`get_by` field `{field:?}` is not an attribute."));
    }
    check_signal_fields(signal, "args", &listener.args)?;
    check_signal_fields(signal, "get_by", &listener.get_by)
}

fn check_signal_fields(
    signal: &Signal,
    option: &str,
    mapping: &[(Atom, Atom)],
) -> Result<(), String> {
    let is_field =
        |name: Atom| name == "signal_id" || signal.arguments.iter().any(|a| a.name == name);
    match mapping.iter().find(|(_, field)| !is_field(*field)) {
        None => Ok(()),
        Some((_, field)) => Err(format!(
            "`{option}` uses `{field:?}`, but signal `{:?}` has no field with that name.",
            signal.name
        )),
    }
}
