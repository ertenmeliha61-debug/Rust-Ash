use crate::{Arguments, Context, Outcome, ReactorError, Step, StepError, Value};

/// Something that happened to a step.
#[non_exhaustive]
pub enum Event<'a, V: Value> {
    /// The step starts in a thread of its own.
    ThreadStart,
    /// The step is done with its thread.
    ThreadStop,
    /// A guard is about to decide whether the step runs.
    GuardStart {
        arguments: &'a Arguments<V>,
    },
    GuardPass,
    /// A guard decided to skip the step.
    GuardFail {
        result: GuardResult<'a, V>,
    },
    RunStart {
        arguments: &'a Arguments<V>,
    },
    RunComplete {
        value: &'a V,
    },
    RunError {
        error: &'a StepError,
    },
    /// The reactor stops. Without a value, the step runs again when the reactor is resumed.
    RunHalt {
        value: Option<&'a V>,
    },
    RunRetry {
        reason: Option<&'a StepError>,
    },
    CompensateStart {
        reason: &'a StepError,
    },
    /// Compensation did not help.
    CompensateComplete,
    CompensateContinue {
        value: &'a V,
    },
    CompensateRetry {
        reason: Option<&'a StepError>,
    },
    CompensateError {
        error: &'a StepError,
    },
    UndoStart {
        value: &'a V,
    },
    UndoComplete,
    UndoRetry {
        reason: Option<&'a StepError>,
    },
    /// The step can not be undone. Without an error, it was retried too often.
    UndoError {
        error: Option<&'a StepError>,
    },
}
/// What a guard decided to use in place of running the step.
pub type GuardResult<'a, V> = Result<&'a Outcome<V>, &'a StepError>;

/// Follows, and influences, how a reactor runs.
///
/// The middleware that was added last is called first. It does not hear of the steps of other
/// reactors that run inside of a step, which includes the ones in a [`Group`](crate::Group) or
/// [`Around`](crate::Around).
#[allow(unused_variables)]
pub trait Middleware<V: Value>: Send + Sync + 'static {
    /// Called when the reactor starts or is resumed. Can add to the context.
    fn init(&self, context: Context<V>) -> Result<Context<V>, StepError> {
        Ok(context)
    }
    /// Called when every step is done. Can change the result. An error is the result of the run
    /// then; nothing is undone.
    fn complete(&self, result: V, context: &Context<V>) -> Result<V, StepError> {
        Ok(result)
    }
    /// Called when the reactor halts. The context is kept until it is resumed.
    fn halt(&self, context: Context<V>) -> Result<Context<V>, StepError> {
        Ok(context)
    }
    /// Called when the reactor failed, after everything was undone. Can return another error to
    /// use in place of this one.
    fn error(&self, error: &ReactorError, context: &Context<V>) -> Option<ReactorError> {
        None
    }
    /// Called for everything that happens to a step, in the thread that runs it.
    fn event(&self, event: &Event<'_, V>, step: &Step<V>, context: &Context<V>) {}
    /// Called in the thread that runs the reactor before a step is started in another thread. The
    /// result is called in the new thread. Use it to transfer thread local state. This is also done
    /// for steps of reactors that run inside of a step.
    fn thread_context(&self, context: &Context<V>) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }
}
