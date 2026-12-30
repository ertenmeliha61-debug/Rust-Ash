use crate::argument::TransformFn;
use crate::executor::{Completion, Execution};
use crate::graph::{Graph, input_step};
use crate::step::transform_step;
use crate::{
    Arguments, BoxError, Context, Failure, IntoSteps, Middleware, Name, Options, ReactorError,
    Source, Step, StepError, Template, Value,
};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

/// Something a reactor needs to run.
#[derive(Clone)]
pub struct Input<V> {
    pub name: Name,
    pub description: Option<String>,
    pub transform: Option<TransformFn<V>>,
    /// Used when the input is not given. Inputs without a default are required.
    pub default: Option<V>,
}
impl<V: Value> Input<V> {
    pub fn new(name: impl Into<Name>) -> Self {
        Input { name: name.into(), description: None, transform: None, default: None }
    }
    pub fn describe(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    pub fn default(mut self, default: impl Into<V>) -> Self {
        self.default = Some(default.into());
        self
    }
    /// Changes the value before other steps get it, in a step of its own.
    pub fn transform<R: Into<V>, E: Into<BoxError>>(
        mut self,
        f: impl Fn(V) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        self.transform =
            Some(Arc::new(move |v| f(v).map(Into::into).map_err(|e| StepError::new(e))));
        self
    }
}
impl<V: Value> From<&str> for Input<V> {
    fn from(name: &str) -> Self {
        Input::new(name)
    }
}

struct Definition<V> {
    name: Name,
    description: Option<String>,
    inputs: Vec<Input<V>>,
    /// The steps as they were defined. The ones that change inputs and arguments are only part of
    /// the graph.
    steps: Vec<Arc<Step<V>>>,
    graph: Graph<V>,
    /// The inputs that a step changes.
    transforms: HashSet<Name>,
    /// The one that is called first is the first one.
    middleware: Vec<Arc<dyn Middleware<V>>>,
    returns: Option<Name>,
}

/// A set of steps with a plan of how to run them. Cheap to clone; every run is independent.
pub struct Reactor<V>(Arc<Definition<V>>);
impl<V> Clone for Reactor<V> {
    fn clone(&self) -> Self {
        Reactor(self.0.clone())
    }
}
impl<V: Value> Reactor<V> {
    pub fn builder(name: impl Into<Name>) -> Builder<V> {
        Builder {
            name: name.into(),
            description: None,
            inputs: vec![],
            steps: vec![],
            middleware: vec![],
            returns: None,
            failures: vec![],
        }
    }
    /// A reactor made of steps inside of another step. `is_known` tells whether the surrounding
    /// reactor provides the result of a step.
    pub(crate) fn nested(
        name: Name,
        steps: Vec<Step<V>>,
        returns: Option<Name>,
        is_known: impl Fn(&Name) -> bool,
    ) -> Result<Self, ReactorError> {
        let steps = in_order(steps);
        let mut graph = Graph::default();
        let failures = graph.plan(steps.clone(), &HashSet::new(), is_known);
        if !failures.is_empty() {
            return Err(ReactorError::new(failures));
        }
        Ok(Reactor(Arc::new(Definition {
            name,
            description: None,
            inputs: vec![],
            steps,
            graph,
            transforms: HashSet::new(),
            middleware: vec![],
            returns,
        })))
    }
    pub fn name(&self) -> &Name {
        &self.0.name
    }
    pub fn description(&self) -> Option<&str> {
        self.0.description.as_deref()
    }
    pub fn inputs(&self) -> &[Input<V>] {
        &self.0.inputs
    }
    pub fn steps(&self) -> &[Arc<Step<V>>] {
        &self.0.steps
    }
    /// The step whose result is the result of the reactor.
    pub fn returns(&self) -> Option<&Name> {
        self.0.returns.as_ref()
    }
    /// The one that is called first is the first one.
    pub fn middleware(&self) -> &[Arc<dyn Middleware<V>>] {
        &self.0.middleware
    }
    pub(crate) fn graph(&self) -> &Graph<V> {
        &self.0.graph
    }
    pub(crate) fn transforms(&self) -> &HashSet<Name> {
        &self.0.transforms
    }

    /// Runs every step, and returns the result. When a step fails, the effects of the steps before
    /// it are reverted.
    ///
    /// A reactor that may halt has to be run with [`Reactor::start`], so that it can be resumed.
    pub fn run(
        &self,
        inputs: impl Into<Arguments<V>>,
        context: impl Into<Context<V>>,
        options: &Options,
    ) -> Result<V, ReactorError> {
        match self.start(inputs, context)?.run(options)? {
            Completion::Complete(value) => Ok(value),
            Completion::Halted => Err(Failure::Halted.into()),
        }
    }
    /// Prepares an execution, which can be resumed when it halts, and undone when it completed.
    pub fn start(
        &self,
        inputs: impl Into<Arguments<V>>,
        context: impl Into<Context<V>>,
    ) -> Result<Execution<V>, ReactorError> {
        let given = inputs.into();
        let mut inputs = Arguments::new();
        let mut missing = vec![];
        for input in &self.0.inputs {
            match given.get(input.name.as_str()).or(input.default.as_ref()) {
                Some(value) => inputs.insert(input.name.clone(), value.clone()),
                None => missing.push(input.name.clone()),
            }
        }
        if !missing.is_empty() {
            missing.sort();
            return Err(Failure::MissingInputs(missing).into());
        }
        Ok(Execution::new(self.clone(), inputs, context.into()))
    }
}
impl<V: Value> fmt::Debug for Reactor<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reactor")
            .field("name", &self.0.name)
            .field("steps", &self.0.steps)
            .field("returns", &self.0.returns)
            .finish_non_exhaustive()
    }
}

/// Builds a [`Reactor`].
pub struct Builder<V> {
    name: Name,
    description: Option<String>,
    inputs: Vec<Input<V>>,
    steps: Vec<Step<V>>,
    middleware: Vec<Arc<dyn Middleware<V>>>,
    returns: Option<Name>,
    failures: Vec<Failure>,
}
impl<V: Value> Builder<V> {
    pub fn describe(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// Declares an input: a name, or an [`Input`] with options.
    pub fn input(mut self, input: impl Into<Input<V>>) -> Self {
        self.inputs.push(input.into());
        self
    }
    /// Adds a step. Steps run when what they need is available. The ones that could start at the
    /// same time start in the order in which they were added.
    pub fn step(mut self, step: impl IntoSteps<V>) -> Self {
        match step.into_steps() {
            Ok(steps) => self.steps.extend(steps),
            Err(error) => self.failures.push(match error.downcast_ref::<ReactorError>() {
                Some(nested) if nested.failures.len() == 1 => nested.failures[0].clone(),
                _ => Failure::definition(None, error.to_string()),
            }),
        }
        self
    }
    /// Adds middleware, which is called before the one that was added so far.
    pub fn middleware(mut self, middleware: impl Middleware<V>) -> Self {
        self.middleware.insert(0, Arc::new(middleware));
        self
    }
    /// Sets the step whose result is the result of the reactor. Without it, the result of the last
    /// declared step is returned.
    pub fn returns(mut self, step: impl Into<Name>) -> Self {
        self.returns = Some(step.into());
        self
    }
    /// Checks the definition, and plans the execution.
    pub fn build(self) -> Result<Reactor<V>, ReactorError> {
        let Builder { name, description, inputs, steps, middleware, returns, mut failures } = self;
        let names: Vec<Name> = steps.iter().map(|step| step.name.clone()).collect();
        if names.is_empty() && failures.is_empty() {
            failures.push(Failure::definition(None, "Reactor contains no steps"));
        }
        if let Some(message) = duplicates(&names) {
            failures.push(Failure::definition(None, message));
        }
        let returns = returns.or_else(|| names.last().cloned());
        if let Some(returns) = &returns
            && !names.contains(returns)
        {
            let returns = returns.inspect();
            let message =
                format!("Return value `{returns}` does not correspond with an existing step");
            failures.push(Failure::definition(None, message));
        }
        let input_names: Vec<&Name> = inputs.iter().map(|input| &input.name).collect();
        for (index, input) in input_names.iter().enumerate() {
            if input_names[..index].contains(input) {
                let message = format!("There are several inputs named `{}`", input.inspect());
                failures.push(Failure::definition(None, message));
            }
        }

        let changed = inputs.iter().filter_map(|input| {
            let source = Template::new(Source::Input(input.name.clone()));
            let step = transform_step(input_step(&input.name), source, input.transform.clone()?);
            Some(step.run_async(true))
        });
        let expanded = steps.iter().cloned().flat_map(Step::expand);
        let expanded = in_order(changed.chain(expanded).collect());
        let transforms: HashSet<Name> = (inputs.iter())
            .filter(|input| input.transform.is_some())
            .map(|input| input.name.clone())
            .collect();
        let mut graph = Graph::default();
        failures.extend(crate::check::check(&expanded, &input_names, &transforms));
        if failures.is_empty() {
            failures = graph.plan(expanded, &transforms, |_| false);
        }
        if !failures.is_empty() {
            return Err(ReactorError::new(failures));
        }
        let steps = steps.into_iter().map(Arc::new).collect();
        Ok(Reactor(Arc::new(Definition {
            name,
            description,
            inputs,
            steps,
            graph,
            transforms,
            middleware,
            returns,
        })))
    }
}
/// The steps, which know at which position they are.
fn in_order<V>(steps: Vec<Step<V>>) -> Vec<Arc<Step<V>>> {
    let place = |(index, mut step): (usize, Step<V>)| {
        step.position = vec![index];
        Arc::new(step)
    };
    steps.into_iter().enumerate().map(place).collect()
}
/// What is wrong when several steps have the same name.
pub(crate) fn duplicates(names: &[Name]) -> Option<String> {
    let mut counts: Vec<(&Name, usize)> = vec![];
    let mut sorted: Vec<&Name> = names.iter().collect();
    sorted.sort();
    for name in sorted {
        match counts.last_mut() {
            Some((last, count)) if *last == name => *count += 1,
            _ => counts.push((name, 1)),
        }
    }
    counts.retain(|(_, count)| *count > 1);
    let details = match counts.as_slice() {
        [] => return None,
        [(name, count)] => format!(
            "There are {count} steps named `{}`. Step names must be unique.",
            name.inspect()
        ),
        counts => {
            let lines = counts.iter().map(|(name, count)| {
                format!("  - `{}` is repeated {count} times.", name.inspect())
            });
            format!(
                "All step names must be unique, however you have the following duplicated step \
                 names:\n\n{}",
                lines.collect::<Vec<_>>().join("\n")
            )
        }
    };
    Some(format!("Reactor contains duplicate steps:\n\n{details}"))
}
