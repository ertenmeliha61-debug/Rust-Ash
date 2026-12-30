use crate::graph::{Graph, input_step};
use crate::job::{Attempt, Job, Next, Reason, undo_step};
use crate::name::Part;
use crate::scope::{Scope, Surroundings};
use crate::{
    Arguments, Context, Failure, Key, Name, Outcome, Reactor, ReactorError, Source, Step,
    StepError, UndoFn, Value,
};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// How to run a reactor.
#[derive(Clone, Debug)]
pub struct Options {
    /// How many steps can run in other threads at the same time. Defaults to the number of CPUs.
    /// 0 runs everything in the current thread. Reactors inside of steps share the limit.
    pub max_concurrency: Option<usize>,
    /// Halt when the reactor runs for longer than this. It stops when the first step completes
    /// after that time.
    pub timeout: Option<Duration>,
    /// Halt after this many iterations: every step takes one, also when it is retried, and so does
    /// adding steps to the running reactor.
    pub max_iterations: Option<usize>,
    /// How long to wait for the steps in other threads when the reactor halts, 5 seconds by default.
    /// Steps that take longer are abandoned: they go on, but nobody gets their result. When the
    /// reactor is resumed, they run again. `None` for no limit.
    pub halt_timeout: Option<Duration>,
    /// How long to wait for the steps in other threads when the reactor failed, 5 seconds by
    /// default. Steps that take longer are abandoned, and not undone. `None` for no limit.
    pub undo_timeout: Option<Duration>,
}
impl Default for Options {
    fn default() -> Self {
        let five_seconds = Some(Duration::from_secs(5));
        Options {
            max_concurrency: None,
            timeout: None,
            max_iterations: None,
            halt_timeout: five_seconds,
            undo_timeout: five_seconds,
        }
    }
}
impl Options {
    pub fn new() -> Self {
        Options::default()
    }
    /// Runs one step after the other, in the current thread.
    pub fn sync() -> Self {
        Options::new().max_concurrency(0)
    }
    pub fn max_concurrency(mut self, max_concurrency: usize) -> Self {
        self.max_concurrency = Some(max_concurrency);
        self
    }
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
    pub fn max_iterations(mut self, max_iterations: usize) -> Self {
        self.max_iterations = Some(max_iterations);
        self
    }
    pub fn halt_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.halt_timeout = timeout;
        self
    }
    pub fn undo_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.undo_timeout = timeout;
        self
    }
}

static WARN: OnceLock<fn(&str)> = OnceLock::new();
/// Sets what happens to warnings, which are printed otherwise. Only the first call has an effect.
pub fn on_warning(warn: fn(&str)) {
    let _ = WARN.set(warn);
}
fn warn(message: &str) {
    match WARN.get() {
        Some(warn) => warn(message),
        None => eprintln!("{message}"),
    }
}

/// Counts the threads used by a reactor and the ones inside of its steps.
#[derive(Clone)]
pub(crate) struct Limiter {
    max: usize,
    used: Arc<AtomicUsize>,
}
impl Limiter {
    fn new(max: Option<usize>) -> Self {
        let max =
            max.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
        Limiter { max, used: Arc::default() }
    }
    fn acquire(&self) -> Option<Permit> {
        let permit = Permit(self.used.clone());
        // Dropping the permit gives it back, also when there was none left.
        (self.used.fetch_add(1, Ordering::AcqRel) < self.max).then_some(permit)
    }
}
struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// How a run ended when nothing failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion<V> {
    /// Every step is done. Contains the result of the reactor.
    Complete(V),
    /// The reactor stopped early. Call [`Execution::run`] again to go on.
    Halted,
}
/// What an [`Execution`] did so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It did not run yet.
    Pending,
    Halted,
    /// A step failed, and the others were undone.
    Failed,
    Successful,
    /// It was successful, and undone later.
    Undone,
}
impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            State::Pending => ":pending",
            State::Halted => ":halted",
            State::Failed => ":failed",
            State::Successful => ":successful",
            State::Undone => ":undone",
        })
    }
}

/// A step that finished, and can be undone.
pub(crate) struct Undoable<V> {
    pub(crate) step: Arc<Step<V>>,
    pub(crate) value: V,
    pub(crate) arguments: Arguments<V>,
    pub(crate) undo: Option<UndoFn<V>>,
}

/// The state of a reactor while it runs.
pub struct Execution<V> {
    reactor: Reactor<V>,
    context: Context<V>,
    inputs: Arguments<V>,
    results: HashMap<Name, V>,
    graph: Graph<V>,
    /// Steps that were added by other steps, and are not part of the graph yet.
    unplanned: Vec<Step<V>>,
    tries: HashMap<Name, usize>,
    paused: HashMap<Name, Arc<dyn Any + Send + Sync>>,
    undo_stack: Vec<Undoable<V>>,
    state: State,
}

/// How a run of the steps ended.
enum End {
    Complete,
    Halt,
    /// Contains everything that went wrong, in the order in which it did.
    Failed(Vec<Failure>),
}
/// What only matters until the reactor stops.
struct Run<V> {
    limiter: Limiter,
    deadline: Option<Instant>,
    iterations: Option<usize>,
    /// The steps in other threads.
    running: HashSet<Name>,
    sender: Sender<Attempt<V>>,
    receiver: Receiver<Attempt<V>>,
    failures: Vec<Failure>,
}
impl<V> Run<V> {
    fn count(&mut self) {
        if let Some(iterations) = &mut self.iterations {
            *iterations = iterations.saturating_sub(1);
        }
    }
    /// Waits for a step that runs in another thread.
    fn receive(&self, until: Option<Instant>) -> Option<Attempt<V>> {
        match until {
            None => self.receiver.recv().ok(),
            Some(at) => {
                self.receiver.recv_timeout(at.saturating_duration_since(Instant::now())).ok()
            }
        }
    }
}

impl<V: Value> Execution<V> {
    pub(crate) fn new(reactor: Reactor<V>, inputs: Arguments<V>, context: Context<V>) -> Self {
        let graph = reactor.graph().clone();
        Execution {
            reactor,
            context,
            inputs,
            results: HashMap::new(),
            graph,
            unplanned: vec![],
            tries: HashMap::new(),
            paused: HashMap::new(),
            undo_stack: vec![],
            state: State::Pending,
        }
    }
    pub(crate) fn inherit(&mut self, outer: &Context<V>) {
        self.context.inherit(outer);
    }
    /// Makes a result of the surrounding reactor available.
    pub(crate) fn provide_result(&mut self, name: Name, value: V) {
        self.results.insert(name, value);
    }
    pub fn reactor(&self) -> &Reactor<V> {
        &self.reactor
    }
    pub fn state(&self) -> State {
        self.state
    }
    /// The result of a step that is done.
    pub fn result(&self, step: &str) -> Option<&V> {
        self.results.get(step)
    }
    /// The results of all steps that are done.
    pub fn results(&self) -> impl Iterator<Item = (&Name, &V)> {
        self.results.iter()
    }
    pub fn context(&self) -> &Context<V> {
        &self.context
    }
    /// The context, to change it before the reactor is resumed or undone.
    pub fn context_mut(&mut self) -> &mut Context<V> {
        &mut self.context
    }
    /// The inputs, to change them before the reactor is resumed.
    pub fn inputs_mut(&mut self) -> &mut Arguments<V> {
        &mut self.inputs
    }
    fn expect_state(&self, expected: &'static [State]) -> Result<(), ReactorError> {
        if expected.contains(&self.state) {
            return Ok(());
        }
        Err(Failure::State { state: self.state, expected }.into())
    }

    /// Runs the steps that are not done yet. After an error everything is undone, and there is
    /// nothing left to resume.
    pub fn run(&mut self, options: &Options) -> Result<Completion<V>, ReactorError> {
        self.expect_state(&[State::Pending, State::Halted])?;
        self.context.start_run();
        let middleware = self.reactor.middleware().to_vec();
        let refused = |error| ReactorError::from(Failure::Middleware(error));
        let mut context = self.context.clone();
        for middleware in &middleware {
            context = middleware.init(context).map_err(refused)?;
        }
        self.context = context;
        self.tries.clear();
        match self.drive(options) {
            End::Complete => {
                self.state = State::Successful;
                let value = self.reactor.returns().and_then(|name| self.results.get(name));
                let mut value = value.cloned().unwrap_or_else(V::nil);
                for middleware in &middleware {
                    value = middleware.complete(value, &self.context).map_err(refused)?;
                }
                Ok(Completion::Complete(value))
            }
            End::Halt => {
                self.state = State::Halted;
                for middleware in &middleware {
                    self.context =
                        middleware.halt(std::mem::take(&mut self.context)).map_err(refused)?;
                }
                Ok(Completion::Halted)
            }
            End::Failed(mut failures) => {
                self.state = State::Failed;
                failures.extend(self.undo_steps());
                Err(self.failed(failures))
            }
        }
    }
    /// The error for failures, after middleware could change it.
    fn failed(&self, mut failures: Vec<Failure>) -> ReactorError {
        failures.reverse();
        // A step that ran several times is only mentioned once
        let mut exceeded = HashSet::new();
        failures.retain(|failure| match failure {
            Failure::UndoRetriesExceeded { step, .. } => exceeded.insert(step.clone()),
            _ => true,
        });
        self.reactor.middleware().iter().fold(ReactorError::new(failures), |error, middleware| {
            middleware.error(&error, &self.context).unwrap_or(error)
        })
    }
    /// Reverts the effects of the steps, the last one first. The reactor has to be complete.
    pub fn undo(&mut self) -> Result<(), ReactorError> {
        self.expect_state(&[State::Successful])?;
        self.state = State::Undone;
        self.revert()
    }
    /// Reverts the effects of the steps that are done.
    pub(crate) fn revert(&mut self) -> Result<(), ReactorError> {
        self.tries.clear();
        let failures = self.undo_steps();
        if failures.is_empty() { Ok(()) } else { Err(self.failed(failures)) }
    }
    /// Whether there is anything to undo.
    pub(crate) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    fn undo_steps(&mut self) -> Vec<Failure> {
        let stack = std::mem::take(&mut self.undo_stack);
        let undone = stack.into_iter().rev().map(|undoable| {
            let context = self.context_for(&undoable.step);
            undo_step(&undoable, context, self.reactor.middleware())
        });
        undone.filter_map(Result::err).collect()
    }

    fn drive(&mut self, options: &Options) -> End {
        let outer_limiter = self.context.limiter.clone();
        let limiter = match (&outer_limiter, options.max_concurrency) {
            (Some(shared), max) if max != Some(0) => shared.clone(),
            (_, max) => Limiter::new(max),
        };
        self.context.limiter = Some(limiter.clone());
        let (sender, receiver) = channel();
        let mut run = Run {
            limiter,
            deadline: options.timeout.map(|timeout| Instant::now() + timeout),
            iterations: options.max_iterations,
            running: HashSet::new(),
            sender,
            receiver,
            failures: vec![],
        };
        let next = self.iterate(&mut run);
        if next != Next::Complete {
            let timeout =
                if next == Next::Halt { options.halt_timeout } else { options.undo_timeout };
            self.collect(&mut run, timeout, next);
        }
        self.context.limiter = outer_limiter;
        match next {
            Next::Complete => End::Complete,
            // An error is not forgotten because another step halted at the same time.
            _ if !run.failures.is_empty() => End::Failed(run.failures),
            _ => End::Halt,
        }
    }
    /// Runs steps until all are done, one fails, or the reactor halts.
    fn iterate(&mut self, run: &mut Run<V>) -> Next {
        // A step that finished while the loop waited for one.
        let mut finished: Option<Attempt<V>> = None;
        loop {
            if run.iterations == Some(0) || run.deadline.is_some_and(|at| at <= Instant::now()) {
                if let Some(attempt) = finished {
                    // It is collected with the ones that are still running.
                    let _ = run.sender.send(attempt);
                }
                return Next::Halt;
            }
            if !self.unplanned.is_empty() {
                let failures = self.plan();
                if !failures.is_empty() {
                    run.failures.extend(failures);
                    return Next::Undo;
                }
                run.count();
                continue;
            }

            let attempts: Vec<_> =
                finished.take().into_iter().chain(run.receiver.try_iter()).collect();
            if !attempts.is_empty() {
                let next = attempts.into_iter().map(|attempt| self.finish(attempt, run)).max();
                match next {
                    Some(Next::Go) | None => {
                        run.count();
                        continue;
                    }
                    Some(next) => return next,
                }
            }

            let ready: Vec<Arc<Step<V>>> =
                self.graph.ready().take(run.limiter.max.max(1)).cloned().collect();
            // There is no need for another thread when nothing else could happen meanwhile.
            let is_alone = ready.len() == 1 && run.running.is_empty();
            let is_sync = run.limiter.max == 0 || is_alone;
            let stays_here = |step: &Step<V>| is_sync || !step.is_async();
            if self.start_threads(&ready, &stays_here, run) {
                run.count();
                continue;
            }
            // Without any free threads, one step runs here so that nobody waits forever.
            let here = ready.iter().find(|step| stays_here(step));
            let here = here.or_else(|| ready.first().filter(|_| run.running.is_empty()));
            if let Some(step) = here {
                let attempt = self.prepare(step).attempt();
                match self.finish(attempt, run) {
                    Next::Go => run.count(),
                    next => return next,
                }
                continue;
            }
            if self.graph.end_backoffs(Instant::now()) {
                run.count();
                continue;
            }
            if self.graph.is_empty() && run.running.is_empty() {
                return Next::Complete;
            }

            let backoff = self.graph.next_backoff();
            let until = [backoff, run.deadline].into_iter().flatten().min();
            if run.running.is_empty() {
                // The last iteration would only find out that the time is over.
                if run.iterations == Some(1) {
                    return Next::Halt;
                }
                let until = until.expect("the graph has no cycles");
                std::thread::sleep(until.saturating_duration_since(Instant::now()));
                continue;
            }
            // Other reactors may give back the threads that the ready steps wait for.
            let poll = (!ready.is_empty()).then(|| Instant::now() + Duration::from_millis(100));
            finished = run.receive([until, poll].into_iter().flatten().min());
        }
    }
    /// Starts as many of the steps as possible in other threads.
    fn start_threads(
        &mut self,
        ready: &[Arc<Step<V>>],
        stays_here: &dyn Fn(&Step<V>) -> bool,
        run: &mut Run<V>,
    ) -> bool {
        let mut some = false;
        for step in ready.iter().filter(|step| !stays_here(step)) {
            let Some(permit) = run.limiter.acquire() else { break };
            let job = self.prepare(step);
            let sender = run.sender.clone();
            let outer = self.context.outer_middleware.iter().chain(self.reactor.middleware());
            let setups: Vec<_> =
                outer.filter_map(|middleware| middleware.thread_context(&self.context)).collect();
            self.graph.start(&step.name);
            run.running.insert(step.name.clone());
            std::thread::spawn(move || {
                let attempt = job.attempt_in_thread(setups);
                drop(permit);
                // Nobody listens any more when the reactor gave up on the step.
                let _ = sender.send(attempt);
            });
            some = true;
        }
        some
    }
    /// Waits for the steps that are still running, and keeps their results.
    fn collect(&mut self, run: &mut Run<V>, timeout: Option<Duration>, next: Next) {
        let until = timeout.map(|timeout| Instant::now() + timeout);
        while !run.running.is_empty()
            && let Some(attempt) = run.receive(until)
        {
            let Attempt { step, arguments, was_skipped, result } = attempt;
            run.running.remove(&step.name);
            self.graph.stop(&step.name);
            // A step that did not succeed runs again when the reactor is resumed.
            match result {
                Ok(Outcome::Halt(value)) if !was_skipped => {
                    self.remember(&step, value.clone(), arguments, None);
                    self.store(&step.name, value);
                    self.graph.complete(&step.name);
                }
                Ok(Outcome::Done { value, undo, steps }) if !was_skipped => {
                    self.remember(&step, value.clone(), arguments, undo);
                    self.store(&step.name, value);
                    self.add_steps(&step, steps);
                }
                Ok(Outcome::Pause(state)) => {
                    self.paused.insert(step.name.clone(), state);
                }
                Err(Reason::Failed(failure)) if next == Next::Undo => run.failures.push(failure),
                _ => {}
            }
        }
        if !run.running.is_empty() {
            let mut steps: Vec<&Name> = run.running.iter().collect();
            steps.sort();
            let steps: String =
                steps.iter().map(|name| format!("\n  * {}", name.inspect())).collect();
            warn(&format!(
                "Waited {}ms for async steps to complete, however {} are still running, will be \
                 abandoned and cannot be undone.\n{steps}\n",
                timeout.unwrap_or_default().as_millis(),
                run.running.len(),
            ));
            run.running.iter().for_each(|name| self.graph.stop(name));
        }
    }

    /// Makes the added steps part of the graph.
    fn plan(&mut self) -> Vec<Failure> {
        let steps = std::mem::take(&mut self.unplanned).into_iter().map(Arc::new).collect();
        let results = &self.results;
        self.graph.plan(steps, self.reactor.transforms(), |name| results.contains_key(name))
    }
    /// The context for running or undoing a step.
    fn context_for(&self, step: &Arc<Step<V>>) -> Context<V> {
        let mut context = self.context.nested();
        let tries = self.tries.get(&step.name).copied().unwrap_or(0);
        context.current_step = Some(step.name.clone());
        context.current_try = tries;
        context.retries_remaining = step.max_retries.map(|max| max.saturating_sub(tries));
        for (name, value) in &step.context {
            if context.get(name.as_str()).is_none() {
                context.insert(name.clone(), value.clone());
            }
        }
        context.outer_middleware.extend(self.reactor.middleware().iter().cloned());
        context
    }
    /// Collects everything a step needs to run in any thread.
    fn prepare(&mut self, step: &Arc<Step<V>>) -> Job<V> {
        let mut context = self.context_for(step);
        context.paused = self.paused.remove(&step.name);
        let nested = self.graph.needs(&step.name).map(|needs| {
            let value = |name: &Name| Some((name.clone(), self.results.get(name)?.clone()));
            needs.nested.iter().filter_map(value).collect()
        });
        let mut inputs = Arguments::new();
        if !step.implementation.nested_steps().is_empty() {
            for (name, raw) in self.inputs.iter() {
                let changed = self.reactor.transforms().contains(name).then(|| input_step(name));
                let value = changed.and_then(|name| self.results.get(&name)).unwrap_or(raw);
                inputs.insert(name.clone(), value.clone());
            }
        }
        let results = nested.unwrap_or_default();
        let surroundings = Surroundings { inputs, results, step: step.clone() };
        context.surroundings = Some(Arc::new(surroundings));
        Job {
            step: step.clone(),
            arguments: self.arguments(step),
            context,
            middleware: self.reactor.middleware().to_vec(),
        }
    }
    fn arguments(&self, step: &Step<V>) -> Result<Arguments<V>, Failure> {
        let mut arguments = Vec::with_capacity(step.arguments.len());
        // Of several errors, the one of the last argument is reported.
        for argument in step.arguments.iter().rev() {
            let template = &argument.template;
            let missing = |what: String| Failure::Path {
                step: step.name.clone(),
                argument: argument.name.clone(),
                path: template.path.clone(),
                message: what,
            };
            let value = match &template.source {
                Source::Value(value) => value.clone(),
                Source::Element(map) => {
                    Scope::element(&step.scope, map).cloned().ok_or_else(|| {
                        missing(format!("there is no element of `{}`.", map.inspect()))
                    })?
                }
                Source::Result(name) => {
                    self.result_of(Scope::resolve(&step.scope, name), step)?.clone()
                }
                Source::Input(name) => {
                    let changed = (self.reactor.transforms().contains(name))
                        .then(|| input_step(name))
                        .filter(|changed| *changed != step.name);
                    match changed {
                        Some(changed) => self.result_of(&changed, step)?.clone(),
                        None => self.inputs.value(name.as_str()),
                    }
                }
            };
            let value = follow(value, &template.path).map_err(missing)?;
            arguments.push((argument.name.clone(), value));
        }
        arguments.reverse();
        if step.unpacks_arguments {
            let fields = arguments.pop().and_then(|(_, value)| value.fields());
            return Ok(fields.unwrap_or_default().into_iter().collect());
        }
        Ok(Arguments(arguments))
    }
    fn result_of(&self, name: &Name, step: &Step<V>) -> Result<&V, Failure> {
        self.results.get(name).ok_or_else(|| {
            let message = format!(
                "The step `{}` is expecting the Reactor to have an existing result named `{}` \
                 however it is not present.",
                step.name.inspect(),
                name.inspect()
            );
            Failure::Plan { step: step.name.clone(), message }
        })
    }

    /// Takes over what happened when a step ran.
    fn finish(&mut self, attempt: Attempt<V>, run: &mut Run<V>) -> Next {
        let Attempt { step, arguments, was_skipped, result } = attempt;
        let name = &step.name;
        run.running.remove(name);
        self.graph.stop(name);
        match result {
            Ok(Outcome::Done { value, undo, steps }) => {
                if !was_skipped {
                    self.remember(&step, value.clone(), arguments, undo);
                }
                self.store(name, value);
                self.add_steps(&step, steps);
                Next::Go
            }
            Ok(Outcome::Halt(value)) => {
                self.graph.complete(name);
                self.store(name, value);
                Next::Halt
            }
            Ok(Outcome::Pause(state)) => {
                self.paused.insert(name.clone(), state);
                Next::Halt
            }
            Ok(Outcome::Retry(reason)) => self.retry(&step, reason.map(Reason::Given), None, run),
            Err(Reason::Retry(reason, backoff)) => {
                self.retry(&step, reason.map(|reason| *reason), backoff, run)
            }
            Err(Reason::Given(error)) => {
                run.failures.push(Failure::Guard { step: name.clone(), error });
                Next::Undo
            }
            Err(Reason::Failed(failure)) => {
                self.graph.complete(name);
                run.failures.push(failure);
                Next::Undo
            }
        }
    }
    fn retry(
        &mut self,
        step: &Arc<Step<V>>,
        reason: Option<Reason>,
        backoff: Option<Duration>,
        run: &mut Run<V>,
    ) -> Next {
        let name = step.name.clone();
        let tries = self.tries.entry(name.clone()).or_default();
        *tries += 1;
        let retries = *tries;
        if step.max_retries.is_some_and(|max| retries > max) {
            run.failures.push(match reason {
                Some(Reason::Failed(failure)) => failure,
                Some(Reason::Given(reason)) => Failure::GaveUp { step: name, retries, reason },
                _ => Failure::RetriesExceeded { step: name, retries },
            });
            return Next::Undo;
        }
        if let Some(backoff) = backoff.filter(|backoff| !backoff.is_zero()) {
            self.graph.back_off(&name, Instant::now() + backoff);
        }
        Next::Go
    }
    fn store(&mut self, name: &Name, value: V) {
        self.results.insert(name.clone(), value);
    }
    fn remember(
        &mut self,
        step: &Arc<Step<V>>,
        value: V,
        arguments: Arguments<V>,
        undo: Option<UndoFn<V>>,
    ) {
        if undo.is_some() || step.can_undo() {
            self.undo_stack.push(Undoable { step: step.clone(), value, arguments, undo });
        }
    }
    /// Adds the steps that a step returned. The step is done, unless one of them has its name.
    fn add_steps(&mut self, by: &Arc<Step<V>>, steps: Vec<Step<V>>) {
        let own_name = by.declared_name();
        let is_replacement =
            |step: &Step<V>| step.name == by.name || (!step.is_placed && step.name == *own_name);
        let is_replaced = steps.iter().any(&is_replacement);
        if !is_replaced {
            self.graph.complete(&by.name);
        }
        let mut steps: Vec<Step<V>> = steps.into_iter().flat_map(Step::expand).collect();
        for (index, step) in steps.iter_mut().enumerate() {
            step.position = by.position.clone();
            if !is_replacement(step) {
                step.position.push(index);
            }
        }
        let mut names = HashMap::new();
        for step in steps.iter().filter(|step| !step.is_placed) {
            let actual = match is_replacement(step) {
                true => by.name.clone(),
                false => self.free_name(by, &step.name),
            };
            names.insert(step.name.clone(), actual);
        }
        // Most steps are not renamed, and have nothing to look up.
        let is_renamed = by.scope.is_some() || names.iter().any(|(name, actual)| name != actual);
        let scope = match names.is_empty() || !is_renamed {
            true => by.scope.clone(),
            false => Some(Scope::new(by.scope.clone(), names.clone(), None)),
        };
        let place = |mut step: Step<V>| {
            if !step.is_placed {
                let name = names[&step.name].clone();
                step.declared = Some(std::mem::replace(&mut step.name, name));
                step.scope = scope.clone();
                step.is_placed = true;
            }
            step
        };
        self.unplanned.extend(steps.into_iter().map(place));
    }
    /// The name for a step that another step added.
    fn free_name(&self, by: &Step<V>, name: &Name) -> Name {
        // The steps for the items of a map have a name for each item, and so have the ones they add
        let actual = match by.name.map_item() {
            Some((map, index)) => Name::map_step(map, name, index),
            None => name.clone(),
        };
        let is_taken = |name: &Name| {
            self.graph.contains(name)
                || self.reactor.graph().contains(name)
                || self.unplanned.iter().any(|step| step.name == *name)
        };
        if !is_taken(&actual) {
            return actual;
        }
        let numbered = |number: usize| {
            Name::composite([Part::from(&by.name), Part::from(&actual), Part::from(number)])
        };
        (0..).map(numbered).find(|name| !is_taken(name)).expect("there are enough numbers")
    }
}
/// Goes to the end of a path.
fn follow<V: Value>(mut value: V, path: &[Key]) -> Result<V, String> {
    for (index, key) in path.iter().enumerate() {
        value = value.get(key).ok_or_else(|| value.explain_missing(key, &path[..index]))?;
    }
    Ok(value)
}

/// Runs a callback, and turns a panic into an error.
pub(crate) fn guarded<T>(f: impl FnOnce() -> Result<T, StepError>) -> Result<T, StepError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|message| message.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned());
        Err(message.map_or_else(|| "panicked".into(), |m| format!("panicked: {m}").into()))
    })
}
