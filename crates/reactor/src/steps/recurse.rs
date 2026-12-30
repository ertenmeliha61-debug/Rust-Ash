use super::{step_options, unfinished};
use crate::nested::run_nested;
use crate::{
    Arguments, Context, Failure, IntoSteps, Name, Options, Outcome, Reactor, ReactorError, Step,
    StepError, StepImpl, Value,
};
use std::sync::Arc;

type ExitCondition<V> = Arc<dyn Fn(&V) -> bool + Send + Sync>;

/// Runs a reactor again and again, with the fields of its result as the next inputs, until a
/// condition is met or a number of iterations is reached. The first inputs are the arguments of the
/// step.
pub struct Recurse<V> {
    step: Step<V>,
    reactor: Reactor<V>,
    exit_condition: Option<ExitCondition<V>>,
    max_iterations: Option<usize>,
}
impl<V: Value> Recurse<V> {
    pub fn new(name: impl Into<Name>, reactor: Reactor<V>) -> Self {
        Recurse { step: unfinished(name), reactor, exit_condition: None, max_iterations: None }
    }
    /// Stops when the condition is true for a result.
    pub fn exit_when(mut self, condition: impl Fn(&V) -> bool + Send + Sync + 'static) -> Self {
        self.exit_condition = Some(Arc::new(condition));
        self
    }
    pub fn max_iterations(mut self, max_iterations: usize) -> Self {
        self.max_iterations = Some(max_iterations);
        self
    }
}
step_options!(Recurse);

#[derive(Clone)]
struct Iteration<V> {
    reactor: Reactor<V>,
    exit_condition: Option<ExitCondition<V>>,
    max_iterations: Option<usize>,
    /// How many iterations are done.
    done: usize,
    previous_result: Option<V>,
}
impl<V: Value> Iteration<V> {
    fn inputs(&self, arguments: &Arguments<V>) -> Result<Arguments<V>, StepError> {
        let Some(result) = &self.previous_result else { return Ok(arguments.clone()) };
        let fields = result
            .fields()
            .ok_or_else(|| format!("`{}` cannot be converted into a map.", result.inspect()))?;
        Ok(fields.into_iter().collect())
    }
    fn is_last(&self, result: &V) -> bool {
        self.exit_condition.as_ref().is_some_and(|exit| exit(result))
            || self.max_iterations.is_some_and(|max| self.done + 1 >= max)
    }
}
impl<V: Value> StepImpl<V> for Iteration<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let step = context.surroundings.as_ref().map(|surroundings| &surroundings.step);
        let is_async = step.is_none_or(|step| step.async_);
        let options = if is_async { Options::new() } else { Options::sync() };
        let start = || Ok(self.reactor.start(self.inputs(arguments)?, context.nested())?);
        let outcome = run_nested(context, &options, start)?;
        let Outcome::Done { value, .. } = &outcome else { return Ok(outcome) };
        if self.is_last(value) {
            return Ok(outcome);
        }
        let next =
            Iteration { done: self.done + 1, previous_result: Some(value.clone()), ..self.clone() };
        let name = context.current_step.clone().unwrap_or_else(|| "recurse".into());
        let mut next = Step::with_impl(name, next).run_async(is_async);
        next.declared = step.and_then(|step| step.declared.clone());
        next.scope = step.and_then(|step| step.scope.clone());
        next.is_placed = true;
        Ok(outcome.with_steps(vec![next]))
    }
    fn inner_reactor(&self) -> Option<&Reactor<V>> {
        Some(&self.reactor)
    }
    fn describe(&self) -> String {
        "Reactor.Step.Recurse".into()
    }
}
impl<V: Value> IntoSteps<V> for Recurse<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Recurse { mut step, reactor, exit_condition, max_iterations } = self;
        if exit_condition.is_none() && max_iterations.is_none() {
            let message = "# Missing constraints for recursion.\n\n\
                           You must provide at least one of:\n  \
                           - max_iterations: a maximum number of iterations to prevent infinite \
                           loops\n  \
                           - exit_condition: a function that determines when to stop recursion";
            return Err(ReactorError::from(Failure::definition(step.name, message)).into());
        }
        step.implementation = Arc::new(Iteration {
            reactor,
            exit_condition,
            max_iterations,
            done: 0,
            previous_result: None,
        });
        Ok(vec![step])
    }
}
