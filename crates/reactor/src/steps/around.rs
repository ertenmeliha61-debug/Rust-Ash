use super::{step_options, unfinished};
use crate::nested::{self, undo_all, undoable};
use crate::{
    Arguments, BoxError, Completion, Context, Execution, IntoOutcome, IntoSteps, Name, Nested,
    Options, Outcome, Step, StepError, StepImpl, Value,
};
use std::sync::Arc;

/// Runs the steps inside of an [`Around`] step, and returns their results by name.
pub type RunSteps<'a, V> = &'a mut dyn FnMut() -> Result<Arguments<V>, StepError>;
/// Runs steps with inputs and a context, and returns their results by name.
pub type RunTheseSteps<'a, V> =
    &'a mut dyn FnMut(Arguments<V>, Context<V>, Vec<Step<V>>) -> Result<Arguments<V>, StepError>;
type AroundFn<V> = Arc<
    dyn Fn(
            &Arguments<V>,
            &Context<V>,
            Vec<Step<V>>,
            RunTheseSteps<'_, V>,
        ) -> Result<Outcome<V>, StepError>
        + Send
        + Sync,
>;

/// Calls a function that decides when to run steps, for example inside of a lock or a transaction.
///
/// The steps get the arguments of the step as inputs, next to the inputs of the reactor. They run in
/// the thread of the function, unless [`Around::allow_async`] is set. They can not halt the reactor.
/// When the function fails after they ran, or a later step, they are undone.
///
/// ```
/// use reactor::{AnyValue, Around, Options, Reactor, Step};
///
/// let reactor = Reactor::builder("locked")
///     .step(
///         Around::<AnyValue>::new("lock", |_, _, run| {
///             // take a lock
///             let results = run()?;
///             Ok::<_, reactor::StepError>(results["work"].clone())
///         })
///         .step(Step::new("work", |_, _| Ok::<_, String>(AnyValue::new(1)))),
///     )
///     .build()?;
/// assert_eq!(reactor.run((), (), &Options::new())?.get_as::<i32>(), 1);
/// # Ok::<(), reactor::ReactorError>(())
/// ```
pub struct Around<V> {
    step: Step<V>,
    f: AroundFn<V>,
    nested: Nested<V>,
    allow_async: bool,
}
impl<V: Value> Around<V> {
    pub fn new<R: IntoOutcome<V>, E: Into<BoxError>>(
        name: impl Into<Name>,
        f: impl Fn(&Arguments<V>, &Context<V>, RunSteps<'_, V>) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        Around::with_steps(name, move |arguments, context, steps, run| {
            f(arguments, context, &mut || run(arguments.clone(), context.clone(), steps.clone()))
        })
    }
    /// [`Around::new`] for functions that change the inputs and context of the steps, or decide
    /// which of them to run.
    pub fn with_steps<R: IntoOutcome<V>, E: Into<BoxError>>(
        name: impl Into<Name>,
        f: impl Fn(&Arguments<V>, &Context<V>, Vec<Step<V>>, RunTheseSteps<'_, V>) -> Result<R, E>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        let f: AroundFn<V> = Arc::new(move |arguments, context, steps, run| {
            let result = f(arguments, context, steps, run);
            result.map(IntoOutcome::into_outcome).map_err(|e| StepError::new(e))
        });
        Around { step: unfinished(name), f, nested: Nested::new(), allow_async: false }
    }
    pub fn step(mut self, step: impl IntoSteps<V>) -> Self {
        self.nested = self.nested.step(step);
        self
    }
    /// Whether the function and the steps inside may run in other threads.
    pub fn allow_async(mut self, allow_async: bool) -> Self {
        self.allow_async = allow_async;
        self
    }
}
step_options!(Around);

struct AroundImpl<V> {
    f: AroundFn<V>,
    nested: Nested<V>,
    allow_async: bool,
}
impl<V: Value> StepImpl<V> for AroundImpl<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let name = context.current_step.clone().unwrap_or_else(|| "around".into());
        let options = if self.allow_async { Options::new() } else { Options::sync() };
        let mut executions: Vec<Execution<V>> = vec![];
        let mut run = |arguments: Arguments<V>, context: Context<V>, steps: Vec<Step<V>>| {
            let mut names = self.nested.names().to_vec();
            names.retain(|name| steps.iter().any(|step| step.name == *name));
            if steps.is_empty() {
                return Ok(Arguments::new());
            }
            let mut execution = nested::start(&name, steps, None, &arguments, &context)?;
            let completion = execution.run(&options)?;
            let results = nested::results(&names, &execution);
            executions.push(execution);
            match completion {
                Completion::Complete(_) => Ok(results),
                Completion::Halted => {
                    Err("a step inside of an `around` step can not halt the reactor".into())
                }
            }
        };
        let steps = self.nested.steps().iter().map(|step| Step::clone(step)).collect();
        let result = crate::executor::guarded(|| (self.f)(arguments, context, steps, &mut run));
        match result {
            Ok(outcome) => Ok(undoable(outcome, executions)),
            Err(error) => {
                undo_all(executions)(context)?;
                Err(error)
            }
        }
    }
    fn nested_steps(&self) -> Vec<Arc<Step<V>>> {
        self.nested.steps().to_vec()
    }
    fn arguments_are_inputs(&self) -> bool {
        true
    }
    fn describe(&self) -> String {
        "Reactor.Step.Around".into()
    }
}
impl<V: Value> IntoSteps<V> for Around<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Around { step, f, nested, allow_async } = self;
        nested.check(&step.name)?;
        if nested.names().is_empty() {
            return Err("Around contains no steps".into());
        }
        let is_async = step.async_ && allow_async;
        let mut step = step.run_async(is_async);
        step.implementation = Arc::new(AroundImpl { f, nested, allow_async });
        Ok(vec![step])
    }
}
