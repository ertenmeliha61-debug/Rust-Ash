use crate::executor::{Undoable, guarded};
use crate::{
    Arguments, Compensation, Context, Event, Failure, Guard, Middleware, Outcome, Step, StepError,
    Undone, Value,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Duration;

/// How often undoing a step is tried.
const MAX_UNDO_COUNT: usize = 5;

/// How a reactor goes on after a step. The greatest of several wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Next {
    Go,
    Undo,
    Halt,
    Complete,
}
/// Why a step is not done.
pub(crate) enum Reason {
    /// What a guard or a step said.
    Given(StepError),
    Failed(Failure),
    /// It should run again, after a while.
    Retry(Option<Box<Reason>>, Option<Duration>),
}
/// What happened when a step ran.
pub(crate) struct Attempt<V> {
    pub(crate) step: Arc<Step<V>>,
    pub(crate) arguments: Arguments<V>,
    /// Whether a guard decided what the result is.
    pub(crate) was_skipped: bool,
    pub(crate) result: Result<Outcome<V>, Reason>,
}

/// A step with everything it needs to run.
pub(crate) struct Job<V> {
    pub(crate) step: Arc<Step<V>>,
    pub(crate) arguments: Result<Arguments<V>, Failure>,
    pub(crate) context: Context<V>,
    pub(crate) middleware: Vec<Arc<dyn Middleware<V>>>,
}
impl<V: Value> Job<V> {
    fn event(&self, event: Event<'_, V>) {
        self.middleware.iter().for_each(|m| m.event(&event, &self.step, &self.context));
    }
    pub(crate) fn attempt_in_thread(self, setups: Vec<Box<dyn FnOnce() + Send>>) -> Attempt<V> {
        let step = self.step.clone();
        let run = || {
            setups.into_iter().for_each(|setup| setup());
            self.event(Event::ThreadStart);
            let (step, context) = (self.step.clone(), self.context.clone());
            let middleware = self.middleware.clone();
            let attempt = self.attempt();
            middleware.iter().for_each(|m| m.event(&Event::ThreadStop, &step, &context));
            attempt
        };
        // Middleware could panic as well, and the reactor waits for an answer.
        catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| {
            let failure = Failure::Run { step: step.name.clone(), error: "panicked".into() };
            let result = Err(Reason::Failed(failure));
            Attempt { step, arguments: Arguments::new(), was_skipped: false, result }
        })
    }
    pub(crate) fn attempt(mut self) -> Attempt<V> {
        let arguments = match std::mem::replace(&mut self.arguments, Ok(Arguments::new())) {
            Ok(arguments) => arguments,
            Err(failure) => {
                let result = Err(Reason::Failed(failure));
                let arguments = Arguments::new();
                return Attempt { step: self.step, arguments, was_skipped: false, result };
            }
        };
        let skipped = self.ask_guards(&arguments);
        let was_skipped = skipped.is_some();
        let result = skipped.unwrap_or_else(|| self.run(&arguments));
        Attempt { step: self.step, arguments, was_skipped, result }
    }
    /// What to use in place of running the step, when a guard decides so.
    fn ask_guards(&self, arguments: &Arguments<V>) -> Option<Result<Outcome<V>, Reason>> {
        self.step.guards.iter().rev().find_map(|guard| {
            self.event(Event::GuardStart { arguments });
            let result = match guarded(|| Ok(guard(arguments, &self.context))) {
                Ok(Guard::Continue) => {
                    self.event(Event::GuardPass);
                    return None;
                }
                Ok(Guard::Skip(result)) => result.map(Outcome::done),
                Ok(Guard::Become(outcome)) => Ok(outcome),
                Err(error) => Err(error),
            };
            self.event(Event::GuardFail { result: result.as_ref() });
            Some(result.map_err(Reason::Given))
        })
    }
    fn run(&self, arguments: &Arguments<V>) -> Result<Outcome<V>, Reason> {
        self.event(Event::RunStart { arguments });
        match guarded(|| self.step.implementation.run(arguments, &self.context)) {
            Ok(Outcome::Retry(reason)) => {
                self.event(Event::RunRetry { reason: reason.as_ref() });
                let backoff = self.backoff(reason.as_ref(), arguments)?;
                Err(Reason::Retry(reason.map(|reason| Box::new(Reason::Given(reason))), backoff))
            }
            Ok(outcome) => {
                match &outcome {
                    Outcome::Done { value, .. } => self.event(Event::RunComplete { value }),
                    Outcome::Halt(value) => self.event(Event::RunHalt { value: Some(value) }),
                    _ => self.event(Event::RunHalt { value: None }),
                }
                Ok(outcome)
            }
            Err(error) => {
                self.event(Event::RunError { error: &error });
                if !self.step.can_compensate() {
                    return Err(self.failed(error));
                }
                self.compensate(error, arguments)
            }
        }
    }
    fn failed(&self, error: StepError) -> Reason {
        Reason::Failed(Failure::Run { step: self.step.name.clone(), error })
    }
    fn backoff(
        &self,
        reason: Option<&StepError>,
        arguments: &Arguments<V>,
    ) -> Result<Option<Duration>, Reason> {
        let backoff = guarded(|| {
            Ok(match &self.step.backoff {
                Some(backoff) => backoff(reason, arguments, &self.context),
                None => self.step.implementation.backoff(reason, arguments, &self.context),
            })
        });
        backoff.map_err(|error| self.failed(error))
    }
    fn compensate(
        &self,
        reason: StepError,
        arguments: &Arguments<V>,
    ) -> Result<Outcome<V>, Reason> {
        self.event(Event::CompensateStart { reason: &reason });
        let result = guarded(|| match &self.step.compensate {
            Some(compensate) => compensate(&reason, arguments, &self.context),
            None => self.step.implementation.compensate(&reason, arguments, &self.context),
        });
        match result {
            Ok(Compensation::Fail) => {
                self.event(Event::CompensateComplete);
                Err(self.failed(reason))
            }
            Ok(Compensation::Continue(value)) => {
                self.event(Event::CompensateContinue { value: &value });
                Ok(Outcome::done(value))
            }
            Ok(Compensation::Retry(new_reason)) => {
                self.event(Event::CompensateRetry { reason: new_reason.as_ref() });
                let backoff = self.backoff(new_reason.as_ref().or(Some(&reason)), arguments)?;
                let reason = new_reason.map_or_else(|| self.failed(reason), Reason::Given);
                Err(Reason::Retry(Some(Box::new(reason)), backoff))
            }
            Err(error) => {
                self.event(Event::CompensateError { error: &error });
                let step = self.step.name.clone();
                Err(Reason::Failed(Failure::Compensate { step, reason, error }))
            }
        }
    }
}

pub(crate) fn undo_step<V: Value>(
    undoable: &Undoable<V>,
    context: Context<V>,
    middleware: &[Arc<dyn Middleware<V>>],
) -> Result<(), Failure> {
    let Undoable { step, value, arguments, undo } = undoable;
    let emit = |event: Event<'_, V>| {
        middleware.iter().for_each(|m| m.event(&event, step, &context));
    };
    emit(Event::UndoStart { value });
    for _ in 0..MAX_UNDO_COUNT {
        let result = guarded(|| {
            if let Some(undo) = undo
                && let Undone::Retry(reason) = undo(&context)?
            {
                return Ok(Undone::Retry(reason));
            }
            match &step.undo {
                Some(undo) => undo(value, arguments, &context),
                None if step.implementation.can_undo(step) => {
                    step.implementation.undo(value, arguments, &context)
                }
                None => Ok(Undone::Done),
            }
        });
        match result {
            Ok(Undone::Done) => {
                emit(Event::UndoComplete);
                return Ok(());
            }
            Ok(Undone::Retry(reason)) => emit(Event::UndoRetry { reason: reason.as_ref() }),
            Err(error) => {
                emit(Event::UndoError { error: Some(&error) });
                return Err(Failure::Undo { step: step.name.clone(), error });
            }
        }
    }
    emit(Event::UndoError { error: None });
    Err(Failure::UndoRetriesExceeded { step: step.name.clone(), retries: MAX_UNDO_COUNT })
}
