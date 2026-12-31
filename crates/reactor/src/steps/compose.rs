use super::{ReturnArgument, step_options, unfinished};
use crate::name::Part;
use crate::nested::run_nested;
use crate::{
    Arguments, Context, IntoSteps, Name, Options, Outcome, Reactor, Source, Step, StepError,
    StepImpl, Template, Value,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Runs another reactor. The arguments of the step are its inputs, and its result is the result of
/// the step. When the outer reactor fails, everything the inner one did is undone.
///
/// The inner reactor runs in a step of its own, named `{:compose, :name}`.
pub struct Compose<V> {
    step: Step<V>,
    inner: Inner<V>,
}
impl<V: Value> Compose<V> {
    pub fn new(name: impl Into<Name>, reactor: Reactor<V>) -> Self {
        let inner = Inner { reactor, undo: true, allow_async: true, is_started: false };
        Compose { step: unfinished(name), inner }
    }
    /// `false` keeps the effects of the inner reactor when the outer one fails.
    pub fn support_undo(mut self, undo: bool) -> Self {
        self.inner.undo = undo;
        self
    }
    /// Whether the steps of the inner reactor may run in other threads. They may by default.
    pub fn allow_async(mut self, allow_async: bool) -> Self {
        self.inner.allow_async = allow_async;
        self
    }
}
step_options!(Compose);

#[derive(Clone)]
struct Inner<V> {
    reactor: Reactor<V>,
    undo: bool,
    allow_async: bool,
    /// Whether this is the step that runs the reactor.
    is_started: bool,
}
impl<V: Value> StepImpl<V> for Inner<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        if self.undo
            && !self.is_started
            && let Some(surroundings) = &context.surroundings
        {
            return Ok(Outcome::done(V::nil()).with_steps(self.steps(&surroundings.step)));
        }
        let options = if self.allow_async { Options::new() } else { Options::sync() };
        let start = || Ok(self.reactor.start(arguments.clone(), context.nested())?);
        let mut outcome = run_nested(context, &options, start)?;
        if let Outcome::Done { undo, .. } = &mut outcome
            && !self.undo
        {
            *undo = None;
        }
        Ok(outcome)
    }
    /// The effects of the inner reactor are undone by what its run returned.
    fn can_undo(&self, _: &Step<V>) -> bool {
        self.undo && self.is_started
    }
    fn is_undone(&self, _: &Step<V>) -> bool {
        self.undo
    }
    fn inner_reactor(&self) -> Option<&Reactor<V>> {
        Some(&self.reactor)
    }
    fn describe(&self) -> String {
        "Reactor.Step.Compose".into()
    }
}
impl<V: Value> Inner<V> {
    /// The step that runs the reactor, and the one that returns its result.
    fn steps(&self, current: &Step<V>) -> Vec<Step<V>> {
        static CREATED: AtomicU64 = AtomicU64::new(0);
        let mut run = Step::clone(current);
        run.name = Name::composite([Part::from("compose"), Part::from(&current.name)]);
        run.declared = None;
        run.created = Some(CREATED.fetch_add(1, Ordering::Relaxed));
        run.is_placed = true;
        run.implementation = Arc::new(Inner { is_started: true, ..self.clone() });
        let result = Template::new(Source::Result(run.name.clone()));
        let mut finish = Step::with_impl(&current.name, ReturnArgument("composed"))
            .argument("composed", result)
            .max_retries(0);
        finish.declared = current.declared.clone();
        finish.scope = current.scope.clone();
        finish.is_placed = true;
        vec![run, finish]
    }
}
impl<V: Value> IntoSteps<V> for Compose<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Compose { mut step, inner } = self;
        step.implementation = Arc::new(inner);
        Ok(vec![step])
    }
}
