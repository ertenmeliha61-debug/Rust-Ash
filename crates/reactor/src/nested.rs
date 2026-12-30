use crate::scope::Scope;
use crate::{
    Arguments, Completion, Context, Execution, Failure, IntoSteps, Name, Options, Outcome, Reactor,
    ReactorError, Step, StepError, Value,
};
use std::sync::{Arc, Mutex};

/// The steps inside of another step.
///
/// They can use everything the surrounding reactor has. Use it to implement steps that control how
/// other steps run: return them from [`StepImpl::nested_steps`](crate::StepImpl::nested_steps), and
/// run them with [`Nested::run`] or [`Nested::start`].
#[derive(Clone)]
pub struct Nested<V> {
    steps: Vec<Arc<Step<V>>>,
    /// The names of the steps that were added, without the ones that only prepare their arguments.
    names: Vec<Name>,
    returns: Option<Name>,
    pub(crate) allow_async: bool,
    failure: Option<StepError>,
}
impl<V: Value> Default for Nested<V> {
    fn default() -> Self {
        Nested { steps: vec![], names: vec![], returns: None, allow_async: true, failure: None }
    }
}
impl<V: Value> Nested<V> {
    pub fn new() -> Self {
        Nested::default()
    }
    pub fn step(mut self, step: impl IntoSteps<V>) -> Self {
        match step.into_steps() {
            Ok(steps) => {
                self.names.extend(steps.last().map(|step| step.name.clone()));
                self.steps.extend(steps.into_iter().flat_map(Step::expand).map(Arc::new));
            }
            Err(error) => {
                self.failure.get_or_insert(error);
            }
        }
        self
    }
    /// The step whose result is the result of all of them. Defaults to the last one, except for the
    /// branches of a [`Switch`](crate::Switch).
    pub fn returns(mut self, step: impl Into<Name>) -> Self {
        self.returns = Some(step.into());
        self
    }
    /// `false` keeps a [`Switch`](crate::Switch) from running these steps in other threads.
    pub fn allow_async(mut self, allow_async: bool) -> Self {
        self.allow_async = allow_async;
        self
    }
    /// The steps, and the ones that prepare their arguments.
    pub fn steps(&self) -> &[Arc<Step<V>>] {
        &self.steps
    }
    /// The step chosen with [`Nested::returns`].
    pub(crate) fn chosen(&self) -> Option<&Name> {
        self.returns.as_ref()
    }
    pub(crate) fn result_step(&self) -> Option<&Name> {
        self.returns.as_ref().or(self.names.last())
    }
    /// Checks the steps, for the step they belong to.
    pub fn check(&self, name: &Name) -> Result<(), StepError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let invalid = |message: String| -> Result<(), StepError> {
            Err(ReactorError::from(Failure::definition(name.clone(), message)).into())
        };
        if let Some(returns) = &self.returns
            && !self.names.contains(returns)
        {
            let returns = returns.inspect();
            return invalid(format!(
                "The name `{returns}` does not refer to a direct descendant of the `{}` step.",
                name.inspect()
            ));
        }
        match crate::reactor::duplicates(&self.names) {
            Some(message) => invalid(message),
            None => Ok(()),
        }
    }

    /// Prepares the steps to run. They find the arguments in the inputs, next to the inputs of the
    /// surrounding reactor.
    pub fn start(
        &self,
        name: &Name,
        arguments: &Arguments<V>,
        context: &Context<V>,
    ) -> Result<Execution<V>, ReactorError> {
        let steps = self.steps.iter().map(|step| Step::clone(step)).collect();
        start(name, steps, self.result_step().cloned(), arguments, context)
    }
    /// The results of the steps, by name, in the order of their declaration.
    pub fn results(&self, execution: &Execution<V>) -> Arguments<V> {
        results(&self.names, execution)
    }
    pub(crate) fn names(&self) -> &[Name] {
        &self.names
    }
    /// Runs the steps as the implementation of the current step. Pauses when a step halts, and
    /// goes on when the reactor is resumed. The steps are undone together with the current step.
    pub fn run(
        &self,
        name: &Name,
        arguments: &Arguments<V>,
        context: &Context<V>,
        options: &Options,
    ) -> Result<Outcome<V>, StepError> {
        run_nested(context, options, || Ok(self.start(name, arguments, context)?))
    }
}
pub(crate) fn results<V: Value>(names: &[Name], execution: &Execution<V>) -> Arguments<V> {
    let result = |name: &Name| Some((name.clone(), execution.result(name.as_str())?.clone()));
    names.iter().filter_map(result).collect()
}
/// Prepares steps to run inside of the current step.
pub(crate) fn start<V: Value>(
    name: &Name,
    mut steps: Vec<Step<V>>,
    returns: Option<Name>,
    arguments: &Arguments<V>,
    context: &Context<V>,
) -> Result<Execution<V>, ReactorError> {
    let surroundings = context.surroundings.as_deref();
    if let Some(outer) = surroundings.and_then(|surroundings| surroundings.scope().clone()) {
        let names = steps.iter().map(|step| (step.name.clone(), step.name.clone())).collect();
        let scope = Scope::new(Some(outer), names, None);
        steps.iter_mut().for_each(|step| step.scope = Some(scope.clone()));
    }
    let results = surroundings.map_or(&[][..], |surroundings| &surroundings.results);
    let mut inputs =
        surroundings.map(|surroundings| surroundings.inputs.clone()).unwrap_or_default();
    arguments.iter().for_each(|(name, value)| inputs.insert(name, value.clone()));
    let is_known = |name: &Name| results.iter().any(|(known, _)| known == name);
    let reactor = Reactor::nested(name.clone(), steps, returns, is_known)?;
    let mut execution = Execution::new(reactor, inputs, context.nested());
    results.iter().for_each(|(name, value)| execution.provide_result(name.clone(), value.clone()));
    Ok(execution)
}

/// Runs an execution inside of a step. When the step was paused, it goes on where it was.
pub(crate) fn run_nested<V: Value>(
    context: &Context<V>,
    options: &Options,
    start: impl FnOnce() -> Result<Execution<V>, StepError>,
) -> Result<Outcome<V>, StepError> {
    let mut execution = match Suspended::<Execution<V>>::take(context) {
        Some(mut execution) => {
            execution.inherit(context);
            execution
        }
        None => start()?,
    };
    Ok(match execution.run(options)? {
        Completion::Halted => Outcome::pause(Suspended::new(execution)),
        Completion::Complete(value) => undoable(Outcome::done(value), vec![execution]),
    })
}
/// Undoes what executions did together with the current step, when there is something to undo.
pub(crate) fn undoable<V: Value>(outcome: Outcome<V>, executions: Vec<Execution<V>>) -> Outcome<V> {
    match executions.iter().any(Execution::can_undo) {
        true => outcome.with_undo(undo_all(executions)),
        false => outcome,
    }
}

/// An unfinished execution, kept until the step it belongs to runs again.
pub(crate) struct Suspended<T>(Mutex<Option<T>>);
impl<T: Send + 'static> Suspended<T> {
    pub(crate) fn new(state: T) -> Self {
        Suspended(Mutex::new(Some(state)))
    }
    pub(crate) fn take<V: Value>(context: &Context<V>) -> Option<T> {
        let suspended = context.paused_state::<Self>()?;
        suspended.0.lock().ok()?.take()
    }
}

/// Undoes what executions did, the last one first.
pub(crate) fn undo_all<V: Value>(
    executions: Vec<Execution<V>>,
) -> impl Fn(&Context<V>) -> Result<(), StepError> + Send + Sync + 'static {
    let executions = Arc::new(Mutex::new(executions));
    move |_| {
        let mut executions = executions.lock().map_err(|_| "undoing the steps panicked")?;
        let mut failures = vec![];
        while let Some(mut execution) = executions.pop() {
            if let Err(error) = execution.revert() {
                failures.splice(0..0, error.failures);
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(ReactorError::new(failures).into()) }
    }
}
