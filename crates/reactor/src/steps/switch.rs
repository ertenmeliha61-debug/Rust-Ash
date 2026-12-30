use super::{ReturnArgument, step_options, unfinished};
use crate::{
    Arguments, Context, IntoSteps, Name, Nested, Outcome, Step, StepError, StepImpl, Template,
    Value, result,
};
use std::sync::Arc;

type Predicate<V> = Arc<dyn Fn(&V) -> bool + Send + Sync>;

/// Chooses steps by looking at a value, and adds them to the reactor.
///
/// The result is the one of the step that a branch chose with [`Nested::returns`]. Without that, or
/// when no branch matches and there is no default, it is nil.
pub struct Switch<V> {
    step: Step<V>,
    on: Template<V>,
    branches: Vec<(Predicate<V>, Nested<V>)>,
    default: Option<Nested<V>>,
    allow_async: bool,
}
impl<V: Value> Switch<V> {
    pub fn new(name: impl Into<Name>, on: impl Into<Template<V>>) -> Self {
        Switch {
            step: unfinished(name),
            on: on.into(),
            branches: vec![],
            default: None,
            allow_async: true,
        }
    }
    /// Runs the steps when the predicate is true, and none of the ones before it is.
    pub fn matches(
        mut self,
        predicate: impl Fn(&V) -> bool + Send + Sync + 'static,
        steps: Nested<V>,
    ) -> Self {
        self.branches.push((Arc::new(predicate), steps));
        self
    }
    /// Runs the steps when nothing else matches.
    pub fn default(mut self, steps: Nested<V>) -> Self {
        self.default = Some(steps);
        self
    }
    /// Whether the predicates and the steps may run in other threads. They may by default.
    pub fn allow_async(mut self, allow_async: bool) -> Self {
        self.allow_async = allow_async;
        self
    }
}
step_options!(Switch);

const VALUE: &str = "value";

struct SwitchImpl<V> {
    branches: Vec<(Predicate<V>, Nested<V>)>,
    default: Option<Nested<V>>,
    allow_async: bool,
}
impl<V: Value> StepImpl<V> for SwitchImpl<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let on = arguments.value(VALUE);
        let branch = self.branches.iter().find(|(matches, _)| matches(&on)).map(|(_, steps)| steps);
        let Some(branch) = branch.or(self.default.as_ref()) else {
            return Ok(Outcome::done(V::nil()));
        };
        let allow_async = self.allow_async && branch.allow_async;
        let mut steps: Vec<Step<V>> = branch.steps().iter().map(|step| Step::clone(step)).collect();
        if !allow_async {
            steps.iter_mut().for_each(|step| step.async_ = false);
        }
        if let Some(returns) = branch.chosen() {
            let surroundings = context.surroundings.as_ref();
            let name = surroundings.map(|surroundings| surroundings.step.declared_name().clone());
            let name = name.unwrap_or_else(|| "switch".into());
            let step = Step::with_impl(name, ReturnArgument(VALUE))
                .argument(VALUE, result(returns))
                .run_async(allow_async)
                .max_retries(0);
            steps.push(step);
        }
        Ok(Outcome::done(V::nil()).with_steps(steps))
    }
    fn nested_steps(&self) -> Vec<Arc<Step<V>>> {
        self.nested_branches().into_iter().flatten().collect()
    }
    fn nested_branches(&self) -> Vec<Vec<Arc<Step<V>>>> {
        let branches = self.branches.iter().map(|(_, steps)| steps).chain(&self.default);
        branches.map(|steps| steps.steps().to_vec()).collect()
    }
    fn returned_from(&self, branch: usize) -> Option<&Name> {
        let mut branches = self.branches.iter().map(|(_, steps)| steps).chain(&self.default);
        branches.nth(branch)?.chosen()
    }
    fn describe_branch(&self, index: usize) -> String {
        if index < self.branches.len() { "match" } else { "default" }.into()
    }
    fn describe(&self) -> String {
        "Reactor.Step.Switch".into()
    }
}
impl<V: Value> IntoSteps<V> for Switch<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Switch { step, on, branches, default, allow_async } = self;
        if branches.is_empty() {
            return Err("No match branches provided for switch".into());
        }
        let mut all = branches.iter().map(|(_, steps)| steps).chain(&default);
        all.try_for_each(|steps| steps.check(&step.name))?;
        // Whether it may run in another thread is not a question of the nested steps only.
        let is_async = step.async_ && allow_async;
        let mut step = step.argument(VALUE, on).run_async(is_async);
        step.implementation = Arc::new(SwitchImpl { branches, default, allow_async });
        Ok(vec![step])
    }
}
