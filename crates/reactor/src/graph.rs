use crate::name::Part;
use crate::scope::Scope;
use crate::{Failure, Name, Source, Step, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

/// The name of the step that changes an input before other steps get it.
pub(crate) fn input_step(input: &Name) -> Name {
    Name::composite([Part::from("__reactor__"), "transform".into(), "input".into(), input.into()])
}

/// What a step refers to.
#[derive(Default)]
struct References {
    results: Vec<Name>,
    inputs: Vec<Name>,
}
impl References {
    fn add<V: Value>(&mut self, step: &Step<V>) {
        for argument in &step.arguments {
            match &argument.template.source {
                Source::Result(name) => self.results.push(name.clone()),
                Source::Input(name) => self.inputs.push(name.clone()),
                Source::Element(_) | Source::Value(_) => {}
            }
        }
        self.results.extend(step.wait_for.iter().cloned());
    }
    fn extend(&mut self, other: References) {
        self.results.extend(other.results);
        self.inputs.extend(other.inputs);
    }
    /// What the steps inside of a step need from the outside.
    fn inside<V: Value>(step: &Step<V>) -> Self {
        let mut all = References::default();
        for branch in step.implementation.nested_branches() {
            let mut references = References::default();
            for inner in &branch {
                references.add(inner);
                references.extend(References::inside(inner));
            }
            let own: HashSet<&Name> = branch.iter().map(|step| step.declared_name()).collect();
            references.results.retain(|name| !own.contains(name));
            all.extend(references);
        }
        if step.implementation.arguments_are_inputs() {
            all.inputs.retain(|name| !step.arguments.iter().any(|argument| argument.name == *name));
        }
        all
    }
}
/// The steps that have to run before a step.
pub(crate) struct Needs {
    all: Vec<Name>,
    /// The ones that steps inside of the step refer to.
    pub(crate) nested: Vec<Name>,
}
impl Needs {
    /// `transforms` tells which inputs are changed by a step.
    fn of<V: Value>(step: &Step<V>, transforms: &HashSet<Name>) -> Self {
        let actual = |references: References| {
            let results = references.results.into_iter();
            let mut names: Vec<Name> =
                results.map(|name| Scope::resolve(&step.scope, &name).clone()).collect();
            let changed = references.inputs.iter().filter(|name| transforms.contains(*name));
            names.extend(changed.map(input_step));
            names.sort();
            names.dedup();
            names
        };
        let mut own = References::default();
        own.add(step);
        let nested = actual(References::inside(step));
        let mut all = actual(own);
        all.extend(nested.iter().cloned());
        Needs { all, nested }
    }
}

/// The order in which steps start that could start at the same time: as they are declared, then the
/// ones that run other reactors, then the ones with composite names.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Position {
    Declared(Vec<usize>),
    Created(u64),
    Composite(Name),
}
impl Position {
    fn of<V>(step: &Step<V>) -> Self {
        match step.created {
            Some(number) => Position::Created(number),
            None if step.name.is_composite() => Position::Composite(step.name.clone()),
            None => Position::Declared(step.position.clone()),
        }
    }
}

/// The steps that are not done, and which of them wait for which others.
pub(crate) struct Graph<V> {
    nodes: HashMap<Name, Node<V>>,
    /// Steps that can start.
    ready: BTreeSet<(Position, Name)>,
    /// Steps that wait before they are retried.
    backoffs: BTreeSet<(Instant, Name)>,
}
struct Node<V> {
    step: Arc<Step<V>>,
    needs: Arc<Needs>,
    waits_for: HashSet<Name>,
    dependents: Vec<Name>,
    /// It runs, or waits before it is retried.
    is_held: bool,
}
impl<V> Clone for Node<V> {
    fn clone(&self) -> Self {
        Node {
            step: self.step.clone(),
            needs: self.needs.clone(),
            waits_for: self.waits_for.clone(),
            dependents: self.dependents.clone(),
            is_held: self.is_held,
        }
    }
}
impl<V> Clone for Graph<V> {
    fn clone(&self) -> Self {
        Graph {
            nodes: self.nodes.clone(),
            ready: self.ready.clone(),
            backoffs: self.backoffs.clone(),
        }
    }
}
impl<V> Default for Graph<V> {
    fn default() -> Self {
        Graph { nodes: HashMap::new(), ready: BTreeSet::new(), backoffs: BTreeSet::new() }
    }
}
impl<V: Value> Graph<V> {
    /// Adds steps. A step takes the place of one with the same name. `is_done` tells whether a step
    /// that is not part of the graph finished before.
    pub(crate) fn plan(
        &mut self,
        steps: Vec<Arc<Step<V>>>,
        transforms: &HashSet<Name>,
        is_done: impl Fn(&Name) -> bool,
    ) -> Vec<Failure> {
        let mut names = vec![];
        for step in steps {
            let needs = Arc::new(Needs::of(&step, transforms));
            names.push(step.name.clone());
            let old = self.nodes.remove(&step.name);
            if let Some(old) = &old {
                self.ready.remove(&(Position::of(&old.step), step.name.clone()));
            }
            let dependents = old.map(|old| old.dependents).unwrap_or_default();
            let node = Node { step, needs, waits_for: HashSet::new(), dependents, is_held: false };
            self.nodes.insert(node.step.name.clone(), node);
        }
        let mut failures = vec![];
        for name in &names {
            let needs = self.nodes[name].needs.clone();
            for needed in needs.all.iter().filter(|needed| *needed != name) {
                if let Some(node) = self.nodes.get_mut(needed) {
                    if !node.dependents.contains(name) {
                        node.dependents.push(name.clone());
                    }
                    let node = self.nodes.get_mut(name).expect("it was just added");
                    node.waits_for.insert(needed.clone());
                } else if !is_done(needed) {
                    let message = format!(
                        "Step `{}` depends on the result of a step named `{}` which cannot be found",
                        name.inspect(),
                        needed.inspect()
                    );
                    failures.push(Failure::Plan { step: name.clone(), message });
                }
            }
            self.update(name);
        }
        failures.extend(self.find_cycle(&names).map(Failure::Cycle));
        failures
    }
    /// Adds a step to the ones that can start, or removes it.
    fn update(&mut self, name: &Name) {
        let Some(node) = self.nodes.get(name) else { return };
        let entry = (Position::of(&node.step), name.clone());
        if node.waits_for.is_empty() && !node.is_held {
            self.ready.insert(entry);
        } else {
            self.ready.remove(&entry);
        }
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    pub(crate) fn contains(&self, name: &Name) -> bool {
        self.nodes.contains_key(name)
    }
    pub(crate) fn steps(&self) -> impl Iterator<Item = &Arc<Step<V>>> {
        self.nodes.values().map(|node| &node.step)
    }
    /// The steps that can start, the first one first.
    pub(crate) fn ready(&self) -> impl Iterator<Item = &Arc<Step<V>>> {
        self.ready.iter().map(|(_, name)| &self.nodes[name].step)
    }
    pub(crate) fn needs(&self, name: &Name) -> Option<Arc<Needs>> {
        self.nodes.get(name).map(|node| node.needs.clone())
    }
    fn hold(&mut self, name: &Name, is_held: bool) {
        if let Some(node) = self.nodes.get_mut(name) {
            node.is_held = is_held;
        }
        self.update(name);
    }
    /// Keeps a step from starting again while it runs.
    pub(crate) fn start(&mut self, name: &Name) {
        self.hold(name, true);
    }
    /// Lets a step start again.
    pub(crate) fn stop(&mut self, name: &Name) {
        self.hold(name, false);
    }
    /// Keeps a step from starting until [`Graph::end_backoffs`] is called after that time.
    pub(crate) fn back_off(&mut self, name: &Name, until: Instant) {
        self.hold(name, true);
        self.backoffs.insert((until, name.clone()));
    }
    pub(crate) fn next_backoff(&self) -> Option<Instant> {
        self.backoffs.first().map(|(until, _)| *until)
    }
    /// Lets steps start that waited long enough. Returns whether there are any.
    pub(crate) fn end_backoffs(&mut self, now: Instant) -> bool {
        let mut some = false;
        while self.next_backoff().is_some_and(|until| until <= now)
            && let Some((_, name)) = self.backoffs.pop_first()
        {
            self.hold(&name, false);
            some = true;
        }
        some
    }
    /// Removes a step that is done, which may let the ones start that wait for it.
    pub(crate) fn complete(&mut self, name: &Name) {
        let Some(node) = self.nodes.remove(name) else { return };
        self.ready.remove(&(Position::of(&node.step), name.clone()));
        for dependent in node.dependents {
            if let Some(node) = self.nodes.get_mut(&dependent) {
                node.waits_for.remove(name);
                self.update(&dependent);
            }
        }
    }
    /// The names of steps that can never run, because they wait for each other. Looks at the given
    /// steps, and at the ones they wait for.
    fn find_cycle(&self, start: &[Name]) -> Option<Vec<Name>> {
        let mut done: HashSet<Name> = HashSet::new();
        let mut start = start.to_vec();
        start.sort();
        for name in start {
            let mut path: Vec<(Name, Vec<Name>)> = vec![];
            let mut next = Some(name);
            loop {
                if let Some(name) = next.take().filter(|name| !done.contains(name)) {
                    if let Some(start) = path.iter().position(|(other, _)| *other == name) {
                        return Some(path.drain(start..).map(|(name, _)| name).collect());
                    }
                    let mut waits_for: Vec<Name> =
                        self.nodes[&name].waits_for.iter().cloned().collect();
                    waits_for.sort_by(|a, b| b.cmp(a));
                    path.push((name, waits_for));
                }
                let Some((_, waits_for)) = path.last_mut() else { break };
                next = waits_for.pop();
                if next.is_none()
                    && let Some((name, _)) = path.pop()
                {
                    done.insert(name);
                }
            }
        }
        None
    }
}
