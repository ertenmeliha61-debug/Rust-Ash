use super::{step_options, unfinished};
use crate::scope::Scope;
use crate::{
    Argument, Arguments, Context, IntoSteps, Name, Nested, Outcome, Source, Step, StepError,
    StepImpl, Template, Value,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Runs steps for every item of a collection. The steps refer to the current item with
/// [`element`](crate::element). The result is a list with one result per item, in the same order.
///
/// The arguments of the map step are passed on to every step inside of it.
pub struct Map<V> {
    step: Step<V>,
    source: Template<V>,
    nested: Nested<V>,
    batch_size: usize,
    allow_async: bool,
}
impl<V: Value> Map<V> {
    pub fn new(name: impl Into<Name>, source: impl Into<Template<V>>) -> Self {
        Map {
            step: unfinished(name),
            source: source.into(),
            nested: Nested::new(),
            batch_size: 100,
            allow_async: false,
        }
    }
    /// Adds a step to run for every item.
    pub fn step(mut self, step: impl IntoSteps<V>) -> Self {
        self.nested = self.nested.step(step);
        self
    }
    /// The step whose result is the result for an item. Defaults to the last one.
    pub fn returns(mut self, step: impl Into<Name>) -> Self {
        self.nested = self.nested.returns(step);
        self
    }
    /// The steps for how many items are added to the reactor at once, 100 by default.
    pub fn batch_size(mut self, batch_size: usize) -> Self {
        self.batch_size = batch_size.max(1);
        self
    }
    /// Whether the steps may run in other threads. They may not by default.
    pub fn allow_async(mut self, allow_async: bool) -> Self {
        self.allow_async = allow_async;
        self
    }
}
step_options!(Map);

const SOURCE: &str = "source";
const ELEMENT: &str = "element";

#[derive(Clone)]
struct MapImpl<V> {
    nested: Nested<V>,
    returns: Name,
    batch_size: usize,
    allow_async: bool,
}
impl<V: Value> StepImpl<V> for MapImpl<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let items = arguments.value(SOURCE).items();
        let items = items.ok_or("the source of a map step has to be a collection")?;
        let mut arguments = arguments.clone();
        arguments.remove(SOURCE);
        let progress = Progress { items: items.into_iter(), started: 0, results: vec![] };
        next_batch(Arc::new((self.clone(), arguments)), progress, context)
    }
    fn nested_steps(&self) -> Vec<Arc<Step<V>>> {
        self.nested.steps().to_vec()
    }
    fn is_map(&self) -> bool {
        true
    }
    fn returned_step(&self) -> Option<&Name> {
        Some(&self.returns)
    }
    fn describe(&self) -> String {
        "Reactor.Step.Map".into()
    }
}

struct Progress<V> {
    items: std::vec::IntoIter<V>,
    started: usize,
    results: Vec<V>,
}
/// A map step while its items are handled. The arguments are the results of the last batch.
struct Iterating<V> {
    /// What to do, and the arguments for every step.
    map: Arc<(MapImpl<V>, Arguments<V>)>,
    progress: Mutex<Option<Progress<V>>>,
}
impl<V: Value> StepImpl<V> for Iterating<V> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let progress = self.progress.lock().ok().and_then(|mut progress| progress.take());
        let mut progress = progress.ok_or("the map step ran already")?;
        progress.results.extend(arguments.iter().map(|(_, value)| value.clone()));
        next_batch(self.map.clone(), progress, context)
    }
    fn describe(&self) -> String {
        "Reactor.Step.Map".into()
    }
}

/// Adds the steps for some of the items, and the map step again to go on after them.
fn next_batch<V: Value>(
    map: Arc<(MapImpl<V>, Arguments<V>)>,
    mut progress: Progress<V>,
    context: &Context<V>,
) -> Result<Outcome<V>, StepError> {
    let (map_impl, extra) = &*map;
    let batch: Vec<V> = progress.items.by_ref().take(map_impl.batch_size).collect();
    if batch.is_empty() {
        return Ok(Outcome::done(V::from_items(progress.results)));
    }
    let surroundings = context.surroundings.as_deref();
    let current = &surroundings.ok_or("the map step does not belong to a reactor")?.step;
    let mut again = Step::clone(current);
    again.arguments = vec![];
    again.guards = vec![];
    again.wait_for = vec![];
    again.max_retries = None;
    again.unpacks_arguments = false;
    again.is_placed = true;
    let mut steps = vec![];
    for item in batch {
        let index = progress.started;
        progress.started += 1;
        let returns = Name::map_step(&current.name, &map_impl.returns, index);
        let returns = Template::new(Source::Result(returns));
        let name = Name::map_step(&current.name, &ELEMENT.into(), index);
        again.arguments.push(Argument::new(name, returns));
        steps.extend(item_steps(map_impl, extra, current, item, index));
    }
    again.implementation = Arc::new(Iterating { map, progress: Mutex::new(Some(progress)) });
    steps.push(again);
    Ok(Outcome::done(V::nil()).with_steps(steps))
}
/// The steps for one item.
fn item_steps<V: Value>(
    map: &MapImpl<V>,
    extra: &Arguments<V>,
    current: &Step<V>,
    item: V,
    index: usize,
) -> Vec<Step<V>> {
    let name = |step: &Arc<Step<V>>| Name::map_step(&current.name, &step.name, index);
    let nested = map.nested.steps();
    let names: HashMap<Name, Name> =
        nested.iter().map(|step| (step.name.clone(), name(step))).collect();
    let element = Some((current.declared_name().clone(), item));
    let scope = Scope::new(current.scope.clone(), names, element);
    let place = |step: &Arc<Step<V>>| {
        let mut step = Step::clone(step);
        // Not for the steps that prepare what others get as a single argument
        if (map.nested.names().contains(&step.name) && !step.unpacks_arguments) || step.is_transform
        {
            step.arguments.retain(|argument| extra.get(argument.name.as_str()).is_none());
            step.arguments
                .extend(extra.iter().map(|(name, value)| Argument::new(name, value.clone())));
        }
        let name = Name::map_step(&current.name, &step.name, index);
        step.declared = Some(std::mem::replace(&mut step.name, name));
        step.scope = Some(scope.clone());
        step.async_ = map.allow_async;
        step.is_placed = true;
        step
    };
    nested.iter().map(place).collect()
}

impl<V: Value> IntoSteps<V> for Map<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Map { step, source, nested, batch_size, allow_async } = self;
        nested.check(&step.name)?;
        let returns = nested.result_step().cloned();
        let returns = returns.ok_or("You must provide at least one child step to execute.")?;
        let mut step = step.argument(SOURCE, source);
        step.implementation = Arc::new(MapImpl { nested, returns, batch_size, allow_async });
        Ok(vec![step])
    }
}
