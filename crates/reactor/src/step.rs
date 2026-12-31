use crate::argument::{GuardFn, TransformFn};
use crate::name::Part;
use crate::scope::Scope;
use crate::{
    Argument, Arguments, BoxError, Context, Guard, Location, Name, Reactor, Source, StepError,
    Template, TransformError, Value,
};
use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// Reverts the effects of a step.
pub type UndoFn<V> = Arc<dyn Fn(&Context<V>) -> Result<Undone, StepError> + Send + Sync>;

/// How a step ended. Plain values are turned into [`Outcome::Done`].
pub enum Outcome<V> {
    /// The step is done.
    Done {
        value: V,
        /// Called when a later step fails.
        undo: Option<UndoFn<V>>,
        /// Steps to add to the running reactor. They can refer to each other, and to everything that
        /// this step can refer to. When one of them has the name of this step, its result takes the
        /// place of `value`.
        steps: Vec<Step<V>>,
    },
    /// The step is done, and the reactor should stop until it is resumed.
    Halt(V),
    /// The reactor should stop, and run this step again when it is resumed. The step finds the
    /// state in [`Context::paused_state`].
    Pause(Arc<dyn Any + Send + Sync>),
    /// Run the step again, if it has retries left.
    Retry(Option<StepError>),
}
impl<V> Outcome<V> {
    pub fn done(value: impl Into<V>) -> Self {
        Outcome::Done { value: value.into(), undo: None, steps: vec![] }
    }
    pub fn halt(value: impl Into<V>) -> Self {
        Outcome::Halt(value.into())
    }
    pub fn pause<T: Any + Send + Sync>(state: T) -> Self {
        Outcome::Pause(Arc::new(state))
    }
    pub fn retry() -> Self {
        Outcome::Retry(None)
    }
    pub fn retry_because(reason: impl Into<BoxError>) -> Self {
        Outcome::Retry(Some(StepError::new(reason)))
    }
    /// Sets the function that reverts what the step did. Only applies to [`Outcome::Done`].
    pub fn with_undo<R: Into<Undone>, E: Into<BoxError>>(
        mut self,
        f: impl Fn(&Context<V>) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        if let Outcome::Done { undo, .. } = &mut self {
            *undo =
                Some(Arc::new(move |ctx| f(ctx).map(Into::into).map_err(|e| StepError::new(e))));
        }
        self
    }
    /// Adds steps to the running reactor. Only applies to [`Outcome::Done`].
    pub fn with_steps(mut self, new_steps: Vec<Step<V>>) -> Self {
        if let Outcome::Done { steps, .. } = &mut self {
            steps.extend(new_steps);
        }
        self
    }
}
/// What functions can return as the result of a step.
pub trait IntoOutcome<V> {
    fn into_outcome(self) -> Outcome<V>;
}
impl<V: Value> IntoOutcome<V> for V {
    fn into_outcome(self) -> Outcome<V> {
        Outcome::done(self)
    }
}
impl<V> IntoOutcome<V> for Outcome<V> {
    fn into_outcome(self) -> Outcome<V> {
        self
    }
}

/// What to do about the error of a step.
pub enum Compensation<V> {
    /// Nothing: the reactor fails with the error.
    Fail,
    /// Go on with this result.
    Continue(V),
    /// Run the step again, if it has retries left.
    Retry(Option<StepError>),
}
impl<V> Compensation<V> {
    /// Go on with this result.
    pub fn resume_with(value: impl Into<V>) -> Self {
        Compensation::Continue(value.into())
    }
    pub fn retry() -> Self {
        Compensation::Retry(None)
    }
    pub fn retry_because(reason: impl Into<BoxError>) -> Self {
        Compensation::Retry(Some(StepError::new(reason)))
    }
}
/// Only cleans up: the reactor fails with the error.
impl<V> From<()> for Compensation<V> {
    fn from(_: ()) -> Self {
        Compensation::Fail
    }
}
/// How undoing a step went.
pub enum Undone {
    Done,
    /// Try again.
    Retry(Option<StepError>),
}
impl From<()> for Undone {
    fn from(_: ()) -> Self {
        Undone::Done
    }
}

/// What a step does. For most steps a function is enough, see [`Step::new`].
#[allow(unused_variables)]
pub trait StepImpl<V: Value>: Send + Sync + 'static {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError>;

    fn can_compensate(&self, step: &Step<V>) -> bool {
        false
    }
    /// Called when [`StepImpl::run`] fails. It can clean up what the failed attempt left behind,
    /// and decide how to go on.
    fn compensate(
        &self,
        error: &StepError,
        arguments: &Arguments<V>,
        context: &Context<V>,
    ) -> Result<Compensation<V>, StepError> {
        Ok(Compensation::Fail)
    }
    fn can_undo(&self, step: &Step<V>) -> bool {
        false
    }
    /// Whether the effects are undone when a later step fails, for tools that show it. A step can also leave
    /// that to the steps that it adds.
    fn is_undone(&self, step: &Step<V>) -> bool {
        self.can_undo(step)
    }
    /// Reverts the effects of a successful run, because a later step failed.
    fn undo(
        &self,
        value: &V,
        arguments: &Arguments<V>,
        context: &Context<V>,
    ) -> Result<Undone, StepError> {
        Ok(Undone::Done)
    }
    /// How long to wait before the next try.
    fn backoff(
        &self,
        reason: Option<&StepError>,
        arguments: &Arguments<V>,
        context: &Context<V>,
    ) -> Option<Duration> {
        None
    }
    /// Whether the step may run in another thread, at the same time as other steps.
    fn is_async(&self, step: &Step<V>) -> bool {
        step.async_
    }
    /// Steps that run inside of this one, and that can refer to everything that this step can refer
    /// to. What they need is available when the step runs, see [`Nested`](crate::Nested).
    fn nested_steps(&self) -> Vec<Arc<Step<V>>> {
        vec![]
    }
    /// The [`StepImpl::nested_steps`] in groups of which only one runs.
    fn nested_branches(&self) -> Vec<Vec<Arc<Step<V>>>> {
        vec![self.nested_steps()]
    }
    /// Whether the steps inside find the arguments of this step in the inputs.
    fn arguments_are_inputs(&self) -> bool {
        false
    }
    /// Whether the steps inside run for every item of a collection.
    fn is_map(&self) -> bool {
        false
    }
    /// The step inside of this one whose result it uses, for diagrams.
    fn returned_step(&self) -> Option<&Name> {
        None
    }
    /// The same for one of the [`StepImpl::nested_branches`].
    fn returned_from(&self, _branch: usize) -> Option<&Name> {
        None
    }
    /// What kind of [`StepImpl::nested_branches`] the one at the index is, for diagrams.
    fn describe_branch(&self, index: usize) -> String {
        format!("{index}.")
    }
    /// Another reactor that this step runs.
    fn inner_reactor(&self) -> Option<&Reactor<V>> {
        None
    }
    /// For tools that want to know more about a kind of step.
    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
    /// The kind of step, for diagrams and debugging.
    fn describe(&self) -> String {
        let name = std::any::type_name::<Self>();
        name.split('<').next().unwrap_or(name).rsplit("::").next().unwrap_or(name).to_owned()
    }
}

type RunFn<V> = dyn Fn(&Arguments<V>, &Context<V>) -> Result<Outcome<V>, StepError> + Send + Sync;
/// A step made from a function.
struct Function<V>(Box<RunFn<V>>);
impl<V: Value> StepImpl<V> for Function<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        (self.0)(arguments, context)
    }
    fn describe(&self) -> String {
        "Reactor.Step.AnonFn".into()
    }
}

pub(crate) type CompensateFn<V> = Arc<
    dyn Fn(&StepError, &Arguments<V>, &Context<V>) -> Result<Compensation<V>, StepError>
        + Send
        + Sync,
>;
pub(crate) type StepUndoFn<V> =
    Arc<dyn Fn(&V, &Arguments<V>, &Context<V>) -> Result<Undone, StepError> + Send + Sync>;
pub(crate) type BackoffFn<V> =
    Arc<dyn Fn(Option<&StepError>, &Arguments<V>, &Context<V>) -> Option<Duration> + Send + Sync>;
/// Changes all arguments of a step at once.
pub type TransformAllFn<V> =
    Arc<dyn Fn(Arguments<V>) -> Result<Arguments<V>, StepError> + Send + Sync>;

/// A unit of work with dependencies.
///
/// A step runs as soon as everything its arguments refer to is available. It can revert its effects
/// when a later step fails ([`Step::undo`]), and react to its own errors ([`Step::compensate`]).
#[derive(Clone)]
pub struct Step<V> {
    pub name: Name,
    pub description: Option<String>,
    pub arguments: Vec<Argument<V>>,
    /// Steps that have to run first, although their results are not used.
    pub wait_for: Vec<Name>,
    pub guards: Vec<GuardFn<V>>,
    pub transform: Option<TransformAllFn<V>>,
    /// `None` for no limit.
    pub max_retries: Option<usize>,
    pub async_: bool,
    /// Additional values in the context of the step.
    pub context: Vec<(Name, V)>,
    /// Where the step was written.
    pub location: Option<Location>,
    pub implementation: Arc<dyn StepImpl<V>>,
    pub(crate) compensate: Option<CompensateFn<V>>,
    pub(crate) undo: Option<StepUndoFn<V>>,
    pub(crate) backoff: Option<BackoffFn<V>>,
    /// The name in the definition, when the step has another one in the running reactor.
    pub(crate) declared: Option<Name>,
    /// What the names mean that the step refers to.
    pub(crate) scope: Option<Arc<Scope<V>>>,
    /// Counts the steps that were made to run another reactor.
    pub(crate) created: Option<u64>,
    /// Where the step is in the definition: its index, or the position of the step that added it
    /// and then its index among the added ones.
    pub(crate) position: Vec<usize>,
    /// The fields of the only argument are the arguments.
    pub(crate) unpacks_arguments: bool,
    /// Whether the name is the one in the running reactor.
    pub(crate) is_placed: bool,
    /// Whether it only changes arguments of another step.
    pub(crate) is_transform: bool,
}
impl<V: Value> Step<V> {
    /// A step that calls a function.
    ///
    /// ```
    /// use reactor::{AnyValue, Step, input};
    ///
    /// let double = Step::<AnyValue>::new("double", |arguments, _| {
    ///     Ok::<_, String>(AnyValue::new(arguments["number"].get_as::<i32>() * 2))
    /// })
    /// .argument("number", input("number"));
    /// ```
    pub fn new<R: IntoOutcome<V>, E: Into<BoxError>>(
        name: impl Into<Name>,
        run: impl Fn(&Arguments<V>, &Context<V>) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        let run = move |arguments: &Arguments<V>, context: &Context<V>| {
            run(arguments, context).map(IntoOutcome::into_outcome).map_err(|e| StepError::new(e))
        };
        Step::with_impl(name, Function(Box::new(run)))
    }
    /// A step that is implemented by a type.
    pub fn with_impl(name: impl Into<Name>, implementation: impl StepImpl<V>) -> Self {
        Step {
            name: name.into(),
            description: None,
            arguments: vec![],
            wait_for: vec![],
            guards: vec![],
            transform: None,
            max_retries: None,
            async_: true,
            context: vec![],
            location: None,
            implementation: Arc::new(implementation),
            compensate: None,
            undo: None,
            backoff: None,
            declared: None,
            scope: None,
            created: None,
            position: vec![],
            unpacks_arguments: false,
            is_placed: false,
            is_transform: false,
        }
    }
    pub fn describe(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// Sets where the step was written. The macros do it.
    pub fn at(mut self, location: Option<Location>) -> Self {
        self.location = location;
        self
    }
    /// Calls a function with the step, like the method of the same name of all other steps.
    pub fn configure(self, f: impl FnOnce(Self) -> Self) -> Self {
        f(self)
    }
    /// Adds an argument, and with it a dependency on where it comes from.
    pub fn argument(self, name: impl Into<Name>, template: impl Into<Template<V>>) -> Self {
        self.with_argument(Argument::new(name, template))
    }
    /// Adds an argument with options.
    pub fn with_argument(mut self, argument: Argument<V>) -> Self {
        self.arguments.push(argument);
        self
    }
    /// Runs the step after another one, without using its result.
    pub fn wait_for(mut self, step: impl Into<Name>) -> Self {
        self.wait_for.push(step.into());
        self
    }
    /// Decides whether the step runs, and what its result is otherwise. Of several guards, the one
    /// that was added last is asked first.
    pub fn guard(
        mut self,
        guard: impl Fn(&Arguments<V>, &Context<V>) -> Guard<V> + Send + Sync + 'static,
    ) -> Self {
        self.guards.push(Arc::new(guard));
        self
    }
    /// Only runs the step when the predicate is true. Its result is nil otherwise.
    pub fn when(
        self,
        predicate: impl Fn(&Arguments<V>, &Context<V>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.guard(move |arguments, context| {
            if predicate(arguments, context) { Guard::Continue } else { Guard::Skip(Ok(V::nil())) }
        })
    }
    /// Changes all arguments at once before the step gets them.
    pub fn transform<E: Into<BoxError>>(
        mut self,
        f: impl Fn(Arguments<V>) -> Result<Arguments<V>, E> + Send + Sync + 'static,
    ) -> Self {
        self.transform = Some(Arc::new(move |all| f(all).map_err(|e| StepError::new(e))));
        self
    }
    pub fn max_retries(mut self, max_retries: usize) -> Self {
        self.max_retries = Some(max_retries);
        self
    }
    /// `false` runs the step in the thread that runs the reactor.
    pub fn run_async(mut self, async_: bool) -> Self {
        self.async_ = async_;
        self
    }
    /// Adds a value to the context that the step gets.
    pub fn with_context(mut self, name: impl Into<Name>, value: V) -> Self {
        self.context.push((name.into(), value));
        self
    }
    /// Sets what happens when the step fails.
    pub fn compensate<R: Into<Compensation<V>>, E: Into<BoxError>>(
        mut self,
        f: impl Fn(&StepError, &Arguments<V>, &Context<V>) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        self.compensate = Some(Arc::new(move |error, arguments, context| {
            f(error, arguments, context).map(Into::into).map_err(|e| StepError::new(e))
        }));
        self
    }
    /// Sets what reverts the effects of the step. The function gets the result of the step.
    pub fn undo<R: Into<Undone>, E: Into<BoxError>>(
        mut self,
        f: impl Fn(&V, &Arguments<V>, &Context<V>) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        self.undo = Some(Arc::new(move |value, arguments, context| {
            f(value, arguments, context).map(Into::into).map_err(|e| StepError::new(e))
        }));
        self
    }
    /// Sets how long to wait before the step is retried. See [`Context::current_try`].
    pub fn backoff(
        mut self,
        f: impl Fn(Option<&StepError>, &Arguments<V>, &Context<V>) -> Option<Duration>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.backoff = Some(Arc::new(f));
        self
    }

    /// The names of the steps that have to run first.
    pub fn dependencies(&self) -> impl Iterator<Item = &Name> {
        let results =
            self.arguments.iter().filter_map(|argument| match &argument.template.source {
                Source::Result(name) => Some(name),
                _ => None,
            });
        results.chain(&self.wait_for)
    }
    /// The name in the definition.
    pub(crate) fn declared_name(&self) -> &Name {
        self.declared.as_ref().unwrap_or(&self.name)
    }
    /// The step without the functions that change its arguments, which become steps that run before
    /// it. The step itself is the last one.
    pub(crate) fn expand(mut self) -> Vec<Step<V>> {
        let mut steps = vec![];
        let name = self.name.clone();
        let step_name = |parts: &[&Name]| {
            let parts = parts.iter().map(|name| Part::from(*name));
            let own = [Part::from("__reactor__"), "transform".into()];
            Name::composite(own.into_iter().chain(parts).collect::<Vec<_>>())
        };
        for argument in &mut self.arguments {
            if let Some(transform) = argument.transform.take() {
                let transform_name = step_name(&[&argument.name, &name]);
                let source = Template::new(Source::Result(transform_name.clone()));
                let source = std::mem::replace(&mut argument.template, source);
                steps.push(transform_step(transform_name, source, transform));
            }
        }
        if let Some(transform) = self.transform.take() {
            let transform_name = step_name(&[&name]);
            let mut all = Step::with_impl(transform_name.clone(), TransformAll(transform));
            all.arguments = std::mem::take(&mut self.arguments);
            all.wait_for = std::mem::take(&mut self.wait_for);
            all.is_transform = true;
            steps.push(all.max_retries(0).run_async(false));
            self.unpacks_arguments = true;
            self.arguments
                .push(Argument::new("value", Template::new(Source::Result(transform_name))));
        }
        steps.push(self);
        steps
    }
    /// Whether it handles its own failure.
    pub fn can_compensate(&self) -> bool {
        self.compensate.is_some() || self.implementation.can_compensate(self)
    }
    /// Whether it can revert its effects when a later step fails.
    pub fn can_undo(&self) -> bool {
        self.undo.is_some() || self.implementation.can_undo(self)
    }
    /// Whether the effects are undone when a later step fails, also when other steps do that.
    pub fn is_undone(&self) -> bool {
        self.undo.is_some() || self.implementation.is_undone(self)
    }
    pub(crate) fn is_async(&self) -> bool {
        self.implementation.is_async(self)
    }
}
impl<V: Value> fmt::Debug for Step<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("name", &self.name)
            .field("kind", &self.implementation.describe())
            .field("arguments", &self.arguments)
            .field("wait_for", &self.wait_for)
            .finish_non_exhaustive()
    }
}

/// A step that changes its argument `value`.
pub(crate) fn transform_step<V: Value>(
    name: Name,
    source: Template<V>,
    transform: TransformFn<V>,
) -> Step<V> {
    let mut step = Step::with_impl(name, Transform(transform)).argument("value", source);
    step.is_transform = true;
    step.max_retries(0).run_async(false)
}
struct Transform<V>(TransformFn<V>);
impl<V: Value> StepImpl<V> for Transform<V> {
    fn run(&self, arguments: &Arguments<V>, _: &Context<V>) -> Result<Outcome<V>, StepError> {
        let value = arguments.value("value");
        let result = crate::executor::guarded(|| (self.0)(value.clone()));
        let failed = |error| TransformError { input: value.inspect(), error };
        Ok(Outcome::done(result.map_err(failed)?))
    }
    fn describe(&self) -> String {
        "Reactor.Step.Transform".into()
    }
}
struct TransformAll<V>(TransformAllFn<V>);
impl<V: Value> StepImpl<V> for TransformAll<V> {
    fn run(&self, arguments: &Arguments<V>, _: &Context<V>) -> Result<Outcome<V>, StepError> {
        let result = crate::executor::guarded(|| (self.0)(arguments.clone()));
        let failed = |error| TransformError { input: arguments.to_value().inspect(), error };
        // The changed arguments and the step are described like that, both of them
        let result = result.map_err(|error| failed(failed(error).into()));
        Ok(Outcome::done(result?.to_value()))
    }
    fn describe(&self) -> String {
        "Reactor.Step.TransformAll".into()
    }
}

/// Anything that can be added to a reactor as steps.
pub trait IntoSteps<V> {
    /// The steps, or what is wrong with their definition. The last one has the result.
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError>;
}
impl<V> IntoSteps<V> for Step<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        Ok(vec![self])
    }
}
impl<V, T: IntoSteps<V>> IntoSteps<V> for Vec<T> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let steps: Vec<Vec<Step<V>>> =
            self.into_iter().map(T::into_steps).collect::<Result<_, _>>()?;
        Ok(steps.into_iter().flatten().collect())
    }
}
