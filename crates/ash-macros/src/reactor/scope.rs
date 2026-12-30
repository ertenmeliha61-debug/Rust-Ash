//! The names in a reactor: its inputs and steps, and who refers to them.
//!
//! Steps can use the inputs, and the results of the steps next to them and of the steps next to
//! everything they are nested in. The results of nested steps are not visible from the outside.

use crate::entity;
use crate::util::{self, Name};
use std::cell::RefCell;
use syn::{Error, LitStr, Result};

/// A step that waits for another one.
struct Reference {
    name: Name,
    /// The steps that could have been meant.
    visible: Vec<String>,
}
/// What steps inside of a step get from it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Other,
    /// Elements, and all arguments.
    Map,
    /// The arguments as inputs.
    GivesInputs,
}
/// Something that is being parsed: a step, a branch of a switch, or the whole reactor.
#[derive(Default)]
struct Frame {
    /// The name of the step.
    name: Option<Name>,
    kind: Kind,
    arguments: Vec<Name>,
    /// The inputs of its action.
    action_inputs: Vec<Name>,
    references: Vec<Reference>,
    /// The inputs that the step itself refers to.
    inputs: Vec<Name>,
    /// The ones that steps inside of it refer to.
    nested_inputs: Vec<Name>,
    returns: Option<Name>,
    /// How many errors there were before it.
    errors: usize,
    /// The steps directly inside of it, with everything they and the steps inside of them wait for.
    steps: Vec<(Name, Vec<Reference>)>,
}
#[derive(Default)]
struct Scope {
    inputs: Vec<Name>,
    frames: Vec<Frame>,
}
thread_local! {
    static SCOPE: RefCell<Scope> = RefCell::default();
}
fn with<T>(f: impl FnOnce(&mut Scope) -> T) -> T {
    SCOPE.with(|scope| f(&mut scope.borrow_mut()))
}
fn open(frame: Frame) {
    with(|scope| scope.frames.push(Frame { errors: entity::error_count(), ..frame }));
}
/// Checks what is inside of the innermost frame. Returns the steps and inputs that it needs from the
/// outside.
fn close() -> (Vec<Reference>, Vec<Name>) {
    let frame = with(|scope| scope.frames.pop()).unwrap_or_default();
    // What is missing may be what could not be parsed
    if let Some(name) = &frame.returns
        && entity::error_count() == frame.errors
    {
        let steps: Vec<&str> = frame.steps.iter().map(|(name, _)| name.text.as_str()).collect();
        if !steps.contains(&name.text.as_str()) {
            entity::report(util::unknown("step", name, &steps));
        }
    }
    let mut references = frame.references;
    references.extend(resolve(frame.steps));
    let mut inputs = frame.nested_inputs;
    if frame.kind == Kind::GivesInputs {
        inputs.retain(|name| !texts(&frame.arguments).contains(&name.text.as_str()));
    }
    inputs.extend(frame.inputs);
    (references, inputs)
}
fn with_frame(f: impl FnOnce(&mut Frame)) {
    with(|scope| scope.frames.last_mut().map(f));
}
fn texts(names: &[Name]) -> Vec<&str> {
    names.iter().map(|name| name.text.as_str()).collect()
}

pub fn declare_input(name: &Name) -> Result<()> {
    with(|scope| {
        if texts(&scope.inputs).contains(&name.text.as_str()) {
            let message = format!("there are several inputs named `{}`", name.text);
            return Err(Error::new(name.span, message));
        }
        scope.inputs.push(name.clone());
        Ok(())
    })
}
pub fn declare_argument(name: &Name) -> Result<()> {
    with(|scope| {
        let Some(frame) = scope.frames.last_mut() else { return Ok(()) };
        if texts(&frame.arguments).contains(&name.text.as_str()) {
            let message = format!("there are several arguments named `{}`", name.text);
            return Err(Error::new(name.span, message));
        }
        frame.arguments.push(name.clone());
        Ok(())
    })
}
/// Inputs of an action that are not changed by a function can only be given once.
pub fn declare_action_input(name: &Name) -> Result<()> {
    with(|scope| {
        let Some(frame) = scope.frames.last_mut() else { return Ok(()) };
        if texts(&frame.action_inputs).contains(&name.text.as_str()) {
            let message = format!("there are multiple inputs for `{}`", name.text);
            return Err(Error::new(name.span, message));
        }
        frame.action_inputs.push(name.clone());
        Ok(())
    })
}
/// The step in `return :step`.
pub fn returns(name: &Name) {
    with_frame(|frame| frame.returns = Some(name.clone()));
}
pub fn use_input(name: &Name) {
    with_frame(|frame| frame.inputs.push(name.clone()));
}
pub fn use_step(name: &Name) {
    with_frame(|frame| {
        frame.references.push(Reference { name: name.clone(), visible: vec![] });
    });
}
pub fn use_element(name: &Name) -> Result<()> {
    with(|scope| {
        // The arguments of a map step itself have no element
        let around = &scope.frames[..scope.frames.len().saturating_sub(1)];
        let maps: Vec<Name> =
            around.iter().filter(|f| f.kind == Kind::Map).filter_map(|f| f.name.clone()).collect();
        if texts(&maps).contains(&name.text.as_str()) {
            return Ok(());
        }
        if maps.is_empty() {
            let message =
                format!("`element(:{})` is only available inside of a map step", name.text);
            return Err(Error::new(name.span, message));
        }
        Err(util::unknown("map step", name, &texts(&maps)))
    })
}
/// Checks that the current step has an argument for every placeholder of a text.
pub fn check_placeholders(text: &LitStr) -> Result<()> {
    let value = text.value();
    let mut chars = value.chars().peekable();
    while let Some(char) = chars.next() {
        if chars.peek() == Some(&char) && matches!(char, '{' | '}') {
            chars.next();
        } else if char == '{' {
            let placeholder: String = chars.by_ref().take_while(|c| *c != '}').collect();
            let name = placeholder.trim().split('.').next().unwrap_or_default();
            let name = Name::new(name, text.span());
            with(|scope| {
                // A map step passes its arguments on
                let mut frames = scope.frames.iter().rev();
                let own = frames.next().into_iter();
                let passed = frames.take_while(|frame| frame.kind == Kind::Map);
                let arguments: Vec<&str> =
                    own.chain(passed).flat_map(|frame| texts(&frame.arguments)).collect();
                if arguments.contains(&name.text.as_str()) {
                    return Ok(());
                }
                Err(util::unknown("argument", &name, &arguments))
            })?;
        }
    }
    Ok(())
}

/// Parses a step. Returns `None` when there is an error that was reported already.
pub fn step<T>(name: &Name, kind: Kind, parse: impl FnOnce() -> Result<T>) -> Result<Option<T>> {
    let errors = entity::error_count();
    open(Frame { name: Some(name.clone()), kind, ..Frame::default() });
    let result = parse();
    let (mut references, inputs) = close();
    if result.is_err() {
        references.clear();
    }
    let mut taken = false;
    with_frame(|around| {
        taken = around.steps.iter().any(|(other, _)| other.text == name.text);
        around.steps.push((name.clone(), references));
        around.nested_inputs.extend(inputs);
    });
    if taken && result.is_ok() {
        let message = format!("there are several steps named `{}`", name.text);
        return Err(Error::new(name.span, message));
    }
    match result {
        Err(_) if entity::error_count() > errors => Ok(None),
        result => result.map(Some),
    }
}
/// Parses steps that can not see the ones next to them, although they belong to the same step.
pub fn branch<T>(parse: impl FnOnce() -> Result<T>) -> Result<T> {
    open(Frame::default());
    let result = parse();
    let (references, inputs) = close();
    with_frame(|frame| {
        frame.references.extend(references);
        frame.nested_inputs.extend(inputs);
    });
    result
}
/// Parses a whole reactor.
pub fn reactor(parse: impl FnOnce()) {
    SCOPE.take();
    let errors = entity::error_count();
    open(Frame::default());
    parse();
    let (references, used_inputs) = close();
    let Scope { inputs, .. } = SCOPE.take();
    if entity::error_count() > errors {
        return;
    }
    for name in used_inputs {
        if !texts(&inputs).contains(&name.text.as_str()) {
            entity::report(util::unknown("input", &name, &texts(&inputs)));
        }
    }
    for Reference { name, visible } in references {
        let visible: Vec<&str> = visible.iter().map(String::as_str).collect();
        entity::report(util::unknown("step", &name, &visible));
    }
}

/// Reports steps that wait for each other. Returns what the steps need from the outside.
fn resolve(steps: Vec<(Name, Vec<Reference>)>) -> Vec<Reference> {
    let position = |name: &Name| steps.iter().position(|(other, _)| other.text == name.text);
    let edges: Vec<Vec<usize>> = steps
        .iter()
        .map(|(_, references)| references.iter().filter_map(|r| position(&r.name)).collect())
        .collect();
    if let Some(cycle) = find_cycle(&edges) {
        let names: Vec<String> =
            cycle.iter().map(|index| format!("`{}`", steps[*index].0.text)).collect();
        let message = match names.as_slice() {
            [name] => format!("the step {name} waits for itself"),
            names => format!("the steps {} wait for each other", names.join(", ")),
        };
        entity::report(Error::new(steps[cycle[0]].0.span, message));
    }
    let names: Vec<String> = steps.iter().map(|(name, _)| name.text.clone()).collect();
    let mut missing = vec![];
    for (step, references) in steps {
        for mut reference in references {
            if !names.contains(&reference.name.text) {
                reference.visible.extend(names.iter().filter(|name| **name != step.text).cloned());
                missing.push(reference);
            }
        }
    }
    missing
}
fn find_cycle(edges: &[Vec<usize>]) -> Option<Vec<usize>> {
    fn visit(at: usize, edges: &[Vec<usize>], done: &mut [bool], path: &mut Vec<usize>) -> bool {
        if let Some(start) = path.iter().position(|other| *other == at) {
            path.drain(..start);
            return true;
        }
        if done[at] {
            return false;
        }
        path.push(at);
        if edges[at].iter().any(|next| visit(*next, edges, done, path)) {
            return true;
        }
        path.pop();
        done[at] = true;
        false
    }
    let mut done = vec![false; edges.len()];
    let mut path = vec![];
    (0..edges.len()).any(|start| visit(start, edges, &mut done, &mut path)).then_some(path)
}
