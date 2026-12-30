use super::builtins;
use crate::config::{self, LogLevel};
use crate::expr::function::{FunctionArgs, ReturnType, builtins as builtin_functions};
use crate::expr::{CustomExpression as Expression, FunctionRef, Operator as Op};
use crate::manifest::{
    ArgSpec, ArgumentSignature, CustomExpression, FilterCapabilities, Function, FunctionSignatures,
    Operator, SortCapabilities,
};
use crate::{Atom, Map, Resource};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Lists all operators and functions that can be used in filters: the built in ones, the ones of the
/// data layers of `resources`, and the [custom expressions](config::Config::custom_expressions).
pub fn build_capabilities(resources: &[Resource]) -> (FilterCapabilities, SortCapabilities) {
    let operators: Vec<Operator> = builtins::OPERATORS.iter().map(operator).collect();
    let builtin = builtin_functions().iter().map(|f| function(*f, None));
    let functions: Vec<Function> = builtin.chain(data_layer_functions(resources)).collect();
    let custom_expressions: Vec<CustomExpression> =
        config::get().custom_expressions.iter().map(|e| custom_expression(*e)).collect();
    let filter = FilterCapabilities {
        predicate_operators: operators.iter().filter(|o| o.predicate).map(|o| o.name).collect(),
        predicate_functions: functions.iter().filter(|f| f.predicate).map(|f| f.name).collect(),
        predicate_custom_expressions: (custom_expressions.iter())
            .filter(|e| e.predicate)
            .map(|e| e.name)
            .collect(),
        operators,
        functions,
        custom_expressions,
        ..Default::default()
    };
    (filter, SortCapabilities::default())
}

/// The functions of every data layer, each of them once. The first resource of a data layer stands
/// for all of them.
fn data_layer_functions(resources: &[Resource]) -> Vec<Function> {
    let mut representatives: BTreeMap<Atom, Resource> = BTreeMap::new();
    for resource in resources {
        representatives.entry(resource.data_layer().name()).or_insert(*resource);
    }
    let mut functions: Vec<Function> = vec![];
    for (data_layer, resource) in representatives {
        for function_ in functions_of(resource) {
            let function = function(function_, Some(data_layer));
            if !functions.iter().any(|other| other.module == function.module) {
                functions.push(function);
            }
        }
    }
    functions
}
/// A data layer that can not list its functions should not get in the way of everything else.
fn functions_of(resource: Resource) -> Vec<FunctionRef> {
    let data_layer = resource.data_layer();
    catch_unwind(AssertUnwindSafe(|| data_layer.functions(resource))).unwrap_or_else(|panic| {
        let message = (panic.downcast_ref::<String>().map(String::as_str))
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("unknown error");
        let text = format!(
            "{}.functions/1 raised during manifest capability building ({message}); its predicate \
             functions will not be included in the manifest catalog.",
            data_layer.name()
        );
        config::log(LogLevel::Warn, &text);
        vec![]
    })
}

fn operator((operator, module, doc): &(Op, &str, &str)) -> Operator {
    let name = Atom::new(operator.symbol());
    let signatures = operator.signatures();
    Operator {
        name,
        module: Atom::new(&format!("Ash.Query.Operator.{module}")),
        aliases: Some(operator.name()).filter(|alias| *alias != name).into_iter().collect(),
        predicate: operator.is_predicate(),
        signatures: signatures.iter().map(|s| ArgumentSignature::from(&s.types)).collect(),
        returns: signatures.first().and_then(|s| ArgSpec::of_result(&s.returns)),
        description: description(doc),
        custom: Map::new(),
    }
}
fn function(function: FunctionRef, data_layer: Option<Atom>) -> Function {
    let builtin = builtins::FUNCTIONS.iter().find(|(name, ..)| function.name() == *name);
    let (module, description) = match builtin.filter(|_| data_layer.is_none()) {
        Some((_, module, doc)) => {
            (Atom::new(&format!("Ash.Query.Function.{module}")), description(doc))
        }
        None => (Atom::new(function.module()), function.description().and_then(description)),
    };
    Function {
        name: function.name(),
        module,
        predicate: function.predicate(),
        signatures: match function.args() {
            FunctionArgs::Variadic => FunctionSignatures::VarArgs,
            FunctionArgs::Overloads(overloads) => FunctionSignatures::Known(
                overloads.iter().map(|args| ArgumentSignature::from(&args[..])).collect(),
            ),
        },
        returns: function.returns().first().and_then(|r: &ReturnType| ArgSpec::of_result(r)),
        description,
        data_layer,
        custom: Map::new(),
    }
}
fn custom_expression(expression: &dyn Expression) -> CustomExpression {
    let signatures = expression.arguments();
    CustomExpression {
        name: expression.name(),
        module: Atom::new(expression.module()),
        predicate: expression.predicate(),
        signatures: signatures.iter().map(|args| ArgumentSignature::from(&args[..])).collect(),
        description: expression.description().and_then(description),
        custom: Map::new(),
    }
}
fn description(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}
