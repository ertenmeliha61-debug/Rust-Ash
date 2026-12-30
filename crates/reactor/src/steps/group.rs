use super::{step_options, unfinished};
use crate::nested::{self, Suspended, undo_all, undoable};
use crate::{
    Arguments, BoxError, Completion, Context, Execution, IntoOutcome, IntoSteps, Name, Nested,
    Options, Outcome, Step, StepError, StepImpl, Value,
};
use std::sync::Arc;

type Start<V> = (Arguments<V>, Context<V>, Vec<Step<V>>);
type BeforeAll<V> = Arc<
    dyn Fn(Arguments<V>, Context<V>, Vec<Step<V>>) -> Result<Start<V>, StepError> + Send + Sync,
>;
type AfterAll<V> = Arc<dyn Fn(Arguments<V>) -> Result<Outcome<V>, StepError> + Send + Sync>;

/// Runs functions before and after steps.
///
/// The steps get the arguments of the group as inputs, next to the inputs of the reactor. When a
/// later step fails, they are undone.
pub struct Group<V> {
    step: Step<V>,
    group: GroupImpl<V>,
}
impl<V: Value> Group<V> {
    pub fn new(name: impl Into<Name>) -> Self {
        let group = GroupImpl {
            nested: Nested::new(),
            before_all: None,
            after_all: None,
            allow_async: true,
        };
        Group { step: unfinished(name), group }
    }
    pub fn step(mut self, step: impl IntoSteps<V>) -> Self {
        self.group.nested = self.group.nested.step(step);
        self
    }
    /// Called before the first step with the arguments of the group. Can change them, and the
    /// context that the steps get.
    pub fn before_all<E: Into<BoxError>>(
        self,
        f: impl Fn(Arguments<V>, Context<V>) -> Result<(Arguments<V>, Context<V>), E>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.before_all_steps(move |arguments, context, steps| {
            f(arguments, context).map(|(arguments, context)| (arguments, context, steps))
        })
    }
    /// [`Group::before_all`] for functions that also decide which steps to run.
    pub fn before_all_steps<E: Into<BoxError>>(
        mut self,
        f: impl Fn(Arguments<V>, Context<V>, Vec<Step<V>>) -> Result<Start<V>, E>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.group.before_all = Some(Arc::new(move |arguments, context, steps| {
            f(arguments, context, steps).map_err(|e| StepError::new(e))
        }));
        self
    }
    /// Turns the results of the steps, by name, into the result of the group. By default the
    /// result is a value with a field for each step.
    pub fn after_all<R: IntoOutcome<V>, E: Into<BoxError>>(
        mut self,
        f: impl Fn(Arguments<V>) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        self.group.after_all = Some(Arc::new(move |results| {
            f(results).map(IntoOutcome::into_outcome).map_err(|e| StepError::new(e))
        }));
        self
    }
    /// Whether the group and the steps inside may run in other threads.
    pub fn allow_async(mut self, allow_async: bool) -> Self {
        self.group.allow_async = allow_async;
        self
    }
}
step_options!(Group);

struct GroupImpl<V> {
    nested: Nested<V>,
    before_all: Option<BeforeAll<V>>,
    after_all: Option<AfterAll<V>>,
    allow_async: bool,
}
/// The names of the steps whose results are wanted, and the reactor that runs them.
type Running<V> = (Vec<Name>, Execution<V>);
impl<V: Value> GroupImpl<V> {
    fn start(
        &self,
        arguments: &Arguments<V>,
        context: &Context<V>,
    ) -> Result<Running<V>, StepError> {
        let steps = self.nested.steps().iter().map(|step| Step::clone(step)).collect();
        let (arguments, context, steps) = match &self.before_all {
            Some(before_all) => before_all(arguments.clone(), context.clone(), steps)?,
            None => (arguments.clone(), context.clone(), steps),
        };
        let mut names = self.nested.names().to_vec();
        names.retain(|name| steps.iter().any(|step| step.name == *name));
        let name = context.current_step.clone().unwrap_or_else(|| "group".into());
        let execution = nested::start(&name, steps, None, &arguments, &context)?;
        Ok((names, execution))
    }
}
impl<V: Value> StepImpl<V> for GroupImpl<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let (names, mut execution) = match Suspended::<Running<V>>::take(context) {
            Some(running) => running,
            None => self.start(arguments, context)?,
        };
        execution.inherit(context);
        let options = if self.allow_async { Options::new() } else { Options::sync() };
        if let Completion::Halted = execution.run(&options)? {
            return Ok(Outcome::pause(Suspended::new((names, execution))));
        }
        let results = nested::results(&names, &execution);
        let result = match &self.after_all {
            Some(after_all) => crate::executor::guarded(|| after_all(results)),
            None => Ok(Outcome::done(results.to_value())),
        };
        match result {
            Ok(outcome) => Ok(undoable(outcome, vec![execution])),
            Err(error) => {
                undo_all(vec![execution])(context)?;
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
        "Reactor.Step.Group".into()
    }
}
impl<V: Value> IntoSteps<V> for Group<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Group { step, group } = self;
        group.nested.check(&step.name)?;
        if group.nested.names().is_empty() {
            return Err("Group contains no steps".into());
        }
        let is_async = step.async_ && group.allow_async;
        let mut step = step.run_async(is_async);
        step.implementation = Arc::new(group);
        Ok(vec![step])
    }
}
