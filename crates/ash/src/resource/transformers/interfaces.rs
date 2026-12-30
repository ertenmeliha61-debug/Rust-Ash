//! Transformers for code interfaces.

use super::super::*;
use crate::Result;

pub(super) fn set_exclude_inputs(dsl: &mut ResourceDsl) -> Result<()> {
    dsl.interfaces.iter_mut().for_each(exclude_transformed_inputs);
    dsl.calculation_interfaces.iter_mut().for_each(exclude_transformed_calculation_inputs);
    Ok(())
}

/// Custom inputs that are positional arguments and set another input make it unavailable.
pub(super) fn exclude_transformed_inputs(interface: &mut Interface) {
    let is_arg = |name| interface.args.contains(&InterfaceArg::Required(name));
    let transformed = transformed_inputs(&interface.custom_inputs, is_arg);
    interface.exclude_inputs = merge(transformed, &interface.exclude_inputs);
}

pub(super) fn exclude_transformed_calculation_inputs(interface: &mut CalculationInterface) {
    let is_arg = |name| interface.args.contains(&CalculationInterfaceArg::Name(name));
    let transformed = transformed_inputs(&interface.custom_inputs, is_arg);
    interface.exclude_inputs = merge(transformed, &interface.exclude_inputs);
}

fn transformed_inputs(inputs: &[CustomInput], is_arg: impl Fn(Atom) -> bool) -> Vec<Atom> {
    (inputs.iter())
        .filter(|input| is_arg(input.argument.name))
        .filter(|input| input.transform_to != Some(input.argument.name))
        .filter_map(|input| input.transform_to)
        .collect()
}

fn merge(mut names: Vec<Atom>, others: &[Atom]) -> Vec<Atom> {
    names.extend(others);
    let mut unique = Vec::with_capacity(names.len());
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    unique
}

/// Code interfaces run through the domain of the resource, unless they say otherwise.
pub(super) fn set_code_interface_domain(dsl: &mut ResourceDsl) -> Result<()> {
    dsl.code_interface_domain = dsl.code_interface_domain.or(dsl.domain);
    Ok(())
}
