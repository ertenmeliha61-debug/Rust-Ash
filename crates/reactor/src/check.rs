//! Checks what steps refer to.

use crate::graph::Graph;
use crate::{Failure, Name, Reactor, Source, Step, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// What steps next to each other can refer to.
struct Level<'a> {
    names: HashSet<&'a Name>,
    inputs: Vec<&'a Name>,
    /// The map step that these steps belong to.
    map: Option<&'a Name>,
    /// The arguments that a map step passes on to these steps.
    passed: Vec<&'a Name>,
    outer: Option<&'a Level<'a>>,
}
impl Level<'_> {
    fn find(&self, matches: impl Fn(&Level<'_>) -> bool) -> bool {
        let mut level = Some(self);
        while let Some(current) = level {
            if matches(current) {
                return true;
            }
            level = current.outer;
        }
        false
    }
}

/// Everything that is wrong with the references of steps, and of the steps inside of them.
pub(crate) fn check<V: Value>(
    steps: &[Arc<Step<V>>],
    inputs: &[&Name],
    transforms: &HashSet<Name>,
) -> Vec<Failure> {
    let mut failures = vec![];
    let level = Level {
        names: names(steps),
        inputs: inputs.to_vec(),
        map: None,
        passed: vec![],
        outer: None,
    };
    check_level(steps, &level, transforms, &mut failures);
    failures
}
fn names<V: Value>(steps: &[Arc<Step<V>>]) -> HashSet<&Name> {
    steps.iter().map(|step| &step.name).collect()
}
fn check_level<V: Value>(
    steps: &[Arc<Step<V>>],
    level: &Level<'_>,
    transforms: &HashSet<Name>,
    failures: &mut Vec<Failure>,
) {
    let before = failures.len();
    for step in steps {
        check_step(step, level, failures);
        let arguments: Vec<&Name> = step.arguments.iter().map(|argument| &argument.name).collect();
        let is_map = step.implementation.is_map();
        let given = |is_given: bool| if is_given { arguments.clone() } else { vec![] };
        for nested in step.implementation.nested_branches() {
            let mut passed = given(is_map);
            if is_map {
                passed.extend(&level.passed);
            }
            let inner = Level {
                names: names(&nested),
                inputs: given(step.implementation.arguments_are_inputs()),
                map: is_map.then_some(&step.name),
                passed,
                outer: Some(level),
            };
            check_level(&nested, &inner, transforms, failures);
        }
    }
    if failures.len() == before {
        // Everything that is missing here is known on another level.
        let planned = Graph::default().plan(steps.to_vec(), transforms, |_| true);
        failures.extend(planned);
    }
}
fn check_step<V: Value>(step: &Step<V>, level: &Level<'_>, failures: &mut Vec<Failure>) {
    let name = &step.name;
    let mut fail = |failure| failures.push(failure);
    for (index, argument) in step.arguments.iter().enumerate() {
        if step.arguments[..index].iter().any(|other| other.name == argument.name) {
            fail(Failure::definition(
                name.clone(),
                format!(
                    "The step `{}` has several arguments named `{}`",
                    name.inspect(),
                    argument.name.inspect()
                ),
            ));
        }
        let problem = match &argument.template.source {
            Source::Input(input) if !level.find(|level| level.inputs.contains(&input)) => {
                format!(
                    "The step `{}` is expecting the Reactor to have an input named `{}` however it \
                     is not present.",
                    name.inspect(),
                    input.inspect()
                )
            }
            Source::Element(map) if !level.find(|level| level.map == Some(map)) => format!(
                "The argument `{}` of the step `{}` is sourced from an element template, which is \
                 only available inside of the map step `{}`.",
                argument.name.inspect(),
                name.inspect(),
                map.inspect()
            ),
            _ => continue,
        };
        fail(Failure::definition(name.clone(), problem));
    }
    if let Some(reactor) = step.implementation.inner_reactor()
        && let Some(message) = check_inner_inputs(step, reactor, &level.passed)
    {
        fail(Failure::definition(name.clone(), message));
    }
    for needed in step.dependencies() {
        if !level.find(|level| level.names.contains(needed)) {
            let message = format!(
                "Step `{}` depends on the result of a step named `{}` which cannot be found",
                name.inspect(),
                needed.inspect()
            );
            fail(Failure::Plan { step: name.clone(), message });
        }
    }
}
/// Compares the arguments of a step with the inputs of the reactor that it runs.
fn check_inner_inputs<V: Value>(
    step: &Step<V>,
    reactor: &Reactor<V>,
    passed: &[&Name],
) -> Option<String> {
    // A function that changes all arguments can add and remove some.
    if step.unpacks_arguments {
        return None;
    }
    let is_given = |name: &Name| {
        step.arguments.iter().any(|argument| argument.name == *name) || passed.contains(&name)
    };
    let is_input = |name: &Name| reactor.inputs().iter().any(|input| input.name == *name);
    let required = reactor.inputs().iter().filter(|input| input.default.is_none());
    let mut missing: Vec<&Name> =
        required.map(|input| &input.name).filter(|name| !is_given(name)).collect();
    let mut extra: Vec<&Name> = (step.arguments.iter())
        .map(|argument| &argument.name)
        .filter(|name| !is_input(name))
        .collect();
    let (names, what) = match (missing.is_empty(), extra.is_empty()) {
        (true, true) => return None,
        (false, _) => (&mut missing, "missing"),
        (true, false) => (&mut extra, "extra"),
    };
    names.sort();
    let names: Vec<String> = names.iter().map(|name| name.inspect()).collect();
    let kind = match step.implementation.describe().ends_with("Recurse") {
        true => "Recursion",
        false => "Composition",
    };
    Some(format!(
        "# Reactor Compose Error\n\n{kind} contains {what} arguments:\n\n  {}",
        names.join("\n  ")
    ))
}
