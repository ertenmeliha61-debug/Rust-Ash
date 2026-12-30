//! Verifiers for code interfaces, shared by resources and domains.

use super::Report;
use crate::resource::*;
use crate::{AshError, Atom, Value};

pub(super) fn arguments(resource: Resource, report: &mut Report) {
    let module = resource.name();
    for interface in resource.interfaces() {
        check_interface(module, resource, interface, report);
    }
    for interface in resource.calculation_interfaces() {
        check_calculation_interface(module, resource, interface, report);
    }
}

/// `args` are arguments, accepted attributes or custom inputs.
pub(crate) fn check_interface(
    module: Atom,
    resource: Resource,
    interface: &Interface,
    report: &mut Report,
) {
    let Some(action) = resource.action(interface.action) else {
        report.error(AshError::dsl(
            module,
            &["code_interface", &interface.name],
            format!(
                "The interface of {resource:?} refers to a non-existent action {}",
                interface.action
            ),
        ));
        return;
    };
    let supports_accept =
        matches!(action.type_, ActionType::Create | ActionType::Update | ActionType::Destroy);
    let mut not_accepted = vec![];
    let mut not_input = vec![];
    for name in interface.args.iter().map(InterfaceArg::name) {
        if interface.custom_inputs.iter().any(|input| input.argument.name == name)
            || action.argument(name).is_some()
        {
            continue;
        }
        if resource.attribute(name).is_none() {
            not_input.push(name);
        } else if supports_accept && !action.accepted().contains(&name) {
            not_accepted.push(name);
        }
    }
    let mut problems = vec![];
    let action_name = action.name;
    if !not_accepted.is_empty() {
        problems.push(format!(
            "Cannot accept the attributes `{not_accepted:?}` as args because they are not defined \
             in the `accept` list of the `{action_name:?}` action, and are not listed as a custom \
             input"
        ));
    }
    if !not_input.is_empty() {
        problems.push(format!(
            "Cannot accept the args `{not_input:?}` because they are not arguments or attributes \
             supported by the `{action_name:?}` action, and are not listed as a custom input"
        ));
    }
    for arg in &interface.args {
        if let InterfaceArg::Optional(name) = arg
            && requires_value(resource, action, *name)
        {
            problems.push(format!(
                "Code interface for {action_name} has optional argument {name} but it is not \
                 optional"
            ));
        }
    }
    if !problems.is_empty() {
        let path = ["code_interface", action_name.as_str()];
        report.error(AshError::dsl(module, &path, problems.join("\n")));
    }
}
/// Whether an accepted attribute has to be given, because it can not be `nil` and has no default.
fn requires_value(resource: Resource, action: &Action, name: Atom) -> bool {
    let Some(attribute) = resource.attribute(name) else { return false };
    let allows_nil = (attribute.allow_nil && !action.require_attributes.contains(&name))
        || action.allow_nil_input.contains(&name);
    let has_default = action.type_ == ActionType::Create && attribute.default.is_some();
    action.argument(name).is_none()
        && action.accepted().contains(&name)
        && !allows_nil
        && !has_default
}

/// `args` are arguments of the calculation, fields of the resource or custom inputs.
pub(crate) fn check_calculation_interface(
    module: Atom,
    resource: Resource,
    interface: &CalculationInterface,
    report: &mut Report,
) {
    let Some(calculation) = resource.def().calculations_by_name.get(&interface.calculation) else {
        report.error(AshError::dsl(
            module,
            &["code_interface", &interface.name],
            format!(
                "The interface of {resource:?} refers to a non-existent calculation {}",
                interface.calculation
            ),
        ));
        return;
    };
    let is_argument = |name: &Atom| calculation.arguments.iter().any(|a| a.name == *name);
    let is_field = |name: &Atom| resource.has_field(*name);
    let is_custom =
        |name: &Atom| interface.custom_inputs.iter().any(|input| input.argument.name == *name);
    let is_valid = |arg: &CalculationInterfaceArg| match arg {
        CalculationInterfaceArg::Record => true,
        CalculationInterfaceArg::Arg(name) => is_argument(name),
        CalculationInterfaceArg::Ref(name) => is_field(name),
        CalculationInterfaceArg::Name(name) => {
            is_argument(name) || is_field(name) || is_custom(name)
        }
        CalculationInterfaceArg::Optional(_) | CalculationInterfaceArg::OptionalWithDefault(..) => {
            false
        }
    };
    let invalid: Vec<Value> = (interface.args.iter())
        .map(|arg| match arg {
            CalculationInterfaceArg::Optional(arg)
            | CalculationInterfaceArg::OptionalWithDefault(arg, _) => arg,
            arg => arg,
        })
        .filter(|arg| !is_valid(arg))
        .map(show_arg)
        .collect();
    if !invalid.is_empty() {
        report.error(AshError::dsl(
            module,
            &["code_interface", &interface.name],
            format!(
                "Cannot accept the args `{:?}` because they are not arguments of the `{:?}` \
                 calculation or fields on the resource, and are not listed as a custom input",
                Value::from(invalid),
                interface.calculation
            ),
        ));
    }
}

/// The argument as it is written in the original.
fn show_arg(arg: &CalculationInterfaceArg) -> Value {
    let tagged = |tag: &str, name: Atom| Value::tuple([Value::atom(tag), Value::Atom(name)]);
    match arg {
        CalculationInterfaceArg::Name(name) => Value::Atom(*name),
        CalculationInterfaceArg::Arg(name) => tagged("arg", *name),
        CalculationInterfaceArg::Ref(name) => tagged("ref", *name),
        CalculationInterfaceArg::Record => Value::atom("_record"),
        CalculationInterfaceArg::Optional(arg) => {
            Value::tuple([Value::atom("optional"), show_arg(arg)])
        }
        CalculationInterfaceArg::OptionalWithDefault(arg, default) => {
            Value::tuple([Value::atom("optional"), show_arg(arg), default.clone()])
        }
    }
}
