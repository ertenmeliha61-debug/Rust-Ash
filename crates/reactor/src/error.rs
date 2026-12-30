use crate::name::{inspect_path, sentence};
use crate::{Arguments, Key, Name, State, Value};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

/// What steps and other callbacks can fail with: any error, or a message.
pub type BoxError = Box<dyn Error + Send + Sync>;

/// The error of a step. Cheap to clone.
#[derive(Clone)]
pub struct StepError(Arc<dyn Error + Send + Sync>);

impl StepError {
    pub fn new(error: impl Into<BoxError>) -> Self {
        let error: BoxError = error.into();
        match error.downcast::<StepError>() {
            Ok(error) => *error,
            Err(error) => StepError(Arc::from(error)),
        }
    }
    /// The original error, if it has this type.
    pub fn downcast_ref<T: Error + 'static>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
    /// The first error of this type: the error itself, what made a [`TransformError`], or an error
    /// in a reactor that ran inside of the step.
    pub fn find<T: Error + 'static>(&self) -> Option<&T> {
        self.downcast_ref::<T>().or_else(|| {
            let transform = self.downcast_ref::<TransformError>();
            let inner = transform.and_then(|error| error.error.find());
            inner.or_else(|| self.downcast_ref::<ReactorError>()?.find())
        })
    }
}
impl From<BoxError> for StepError {
    fn from(error: BoxError) -> Self {
        StepError::new(error)
    }
}
impl From<&str> for StepError {
    fn from(message: &str) -> Self {
        StepError::new(message)
    }
}
impl From<String> for StepError {
    fn from(message: String) -> Self {
        StepError::new(message)
    }
}
macro_rules! step_errors {
    ($($type:ty),*) => {$(
        impl From<$type> for StepError {
            fn from(error: $type) -> Self {
                StepError::new(error)
            }
        }
    )*};
}
step_errors!(ReactorError, TransformError);
impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl fmt::Debug for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl Error for StepError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.0.source()
    }
}

/// A function that changes an input, an argument or all arguments of a step failed. The error of
/// the step that ran it.
#[derive(Clone, Debug)]
pub struct TransformError {
    /// The value to change, as text.
    pub input: String,
    pub error: StepError,
}
impl fmt::Display for TransformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TransformError { input, error } = self;
        write!(
            f,
            "# Transform Error\n\nAn error occurred while trying to transform a value.\n\n\
             ## `input`:\n\n`{input}`\n\n\n## `error`:\n\n{error}"
        )
    }
}
impl Error for TransformError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.error)
    }
}

/// The error of a [`flunk`](crate::flunk) step, with the arguments that the step got.
#[derive(Clone)]
pub struct ForcedFailure<V> {
    pub step: Name,
    pub message: String,
    pub arguments: Arguments<V>,
}
impl<V> fmt::Display for ForcedFailure<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl<V> fmt::Debug for ForcedFailure<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ForcedFailure({}, {:?})", self.step, self.message)
    }
}
impl<V: Value> Error for ForcedFailure<V> {}

/// Something that went wrong in a reactor.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Failure {
    /// A step failed, and nothing could be done about it.
    Run { step: Name, error: StepError },
    /// Compensating for an error failed as well. `reason` is the error of the step.
    Compensate { step: Name, reason: StepError, error: StepError },
    /// A step wanted to run again more often than allowed.
    RetriesExceeded { step: Name, retries: usize },
    /// The same, for a step that said why.
    GaveUp { step: Name, retries: usize, reason: StepError },
    /// The effects of a step could not be reverted.
    Undo { step: Name, error: StepError },
    /// A step wanted to undo its effects again more often than allowed.
    UndoRetriesExceeded { step: Name, retries: usize },
    /// There is nothing at the path of an argument.
    Path { step: Name, argument: Name, path: Vec<Key>, message: String },
    /// A guard decided that a step fails.
    Guard { step: Name, error: StepError },
    /// Inputs that were not given.
    MissingInputs(Vec<Name>),
    /// A middleware failed.
    Middleware(StepError),
    /// Steps that wait for each other.
    Cycle(Vec<Name>),
    /// The steps can not be put into an order.
    Plan { step: Name, message: String },
    /// The definition is wrong.
    Definition { step: Option<Name>, message: String },
    /// An execution can not do that any more, or not yet.
    State { state: State, expected: &'static [State] },
    /// A step asked for the reactor to halt, but there is nobody who could resume it.
    Halted,
}
/// The group of a failure in a report. In the order of the reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FailureClass {
    /// A step, or something given to it, is wrong.
    Invalid,
    /// The steps do not fit together.
    Reactor,
    /// Errors that do not say more.
    Unknown,
    /// The reactor was used in a wrong way.
    Validation,
}
impl Failure {
    pub(crate) fn definition(step: impl Into<Option<Name>>, message: impl Into<String>) -> Self {
        Failure::Definition { step: step.into(), message: message.into() }
    }
    /// The step it is about.
    pub fn step(&self) -> Option<&Name> {
        match self {
            Failure::Run { step, .. }
            | Failure::Compensate { step, .. }
            | Failure::RetriesExceeded { step, .. }
            | Failure::GaveUp { step, .. }
            | Failure::Undo { step, .. }
            | Failure::UndoRetriesExceeded { step, .. }
            | Failure::Path { step, .. }
            | Failure::Guard { step, .. }
            | Failure::Plan { step, .. } => Some(step),
            Failure::Definition { step, .. } => step.as_ref(),
            _ => None,
        }
    }
    /// The error that a step or callback returned.
    pub fn error(&self) -> Option<&StepError> {
        match self {
            Failure::Run { error, .. }
            | Failure::Compensate { error, .. }
            | Failure::Undo { error, .. }
            | Failure::Guard { error, .. }
            | Failure::GaveUp { reason: error, .. }
            | Failure::Middleware(error) => Some(error),
            _ => None,
        }
    }
    pub fn class(&self) -> FailureClass {
        match self {
            Failure::Cycle(_) | Failure::Plan { .. } => FailureClass::Reactor,
            Failure::Guard { .. } | Failure::GaveUp { .. } | Failure::Middleware(_) => {
                FailureClass::Unknown
            }
            Failure::State { .. } | Failure::Definition { .. } | Failure::Halted => {
                FailureClass::Validation
            }
            _ => FailureClass::Invalid,
        }
    }
    /// The name of the error in Reactor: `Reactor.Error.Invalid.RunStepError`.
    pub fn name(&self) -> &'static str {
        match self {
            Failure::Run { .. } => "Reactor.Error.Invalid.RunStepError",
            Failure::Compensate { .. } => "Reactor.Error.Invalid.CompensateStepError",
            Failure::RetriesExceeded { .. } => "Reactor.Error.Invalid.RetriesExceededError",
            Failure::Undo { .. } => "Reactor.Error.Invalid.UndoStepError",
            Failure::UndoRetriesExceeded { .. } => "Reactor.Error.Invalid.UndoRetriesExceededError",
            Failure::Path { .. } => "Reactor.Error.Invalid.ArgumentSubpathError",
            Failure::MissingInputs(_) => "Reactor.Error.Invalid.MissingInputError",
            Failure::GaveUp { .. } | Failure::Guard { .. } | Failure::Middleware(_) => {
                "Reactor.Error.Unknown.UnknownError"
            }
            Failure::Cycle(_) | Failure::Plan { .. } => "Reactor.Error.Internal.PlanError",
            Failure::State { .. } | Failure::Halted => "Reactor.Error.Validation.StateError",
            Failure::Definition { .. } => "Reactor.Error.Validation.DefinitionError",
        }
    }
    /// Whether it is only reported on its own.
    fn is_plain(&self) -> bool {
        matches!(
            self,
            Failure::MissingInputs(_)
                | Failure::Middleware(_)
                | Failure::Definition { .. }
                | Failure::State { .. }
                | Failure::Halted
        )
    }
}
fn plan_error(f: &mut fmt::Formatter<'_>, message: &str) -> fmt::Result {
    write!(
        f,
        "# Reactor Plan Error\n\nAn error occurred while building or updating the Reactor \
         execution graph.\n\n{message}"
    )
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Run { step, error } => write!(
                f,
                "# Run Step Error\n\nAn error occurred while attempting to run the `{}` step.\n\n\
                 ## `error`:\n\n{error}",
                step.inspect()
            ),
            Failure::Compensate { step, error, .. } => write!(
                f,
                "# Compensate Step Error\n\nAn error occurred while attempting to compensate the \
                 `{}` step.\n\n## `error`:\n\n{error}",
                step.inspect()
            ),
            Failure::RetriesExceeded { step, retries } => write!(
                f,
                "# Retries Exceeded Error\n\nMaximum number of retries exceeded executing step \
                 `{}`.\n\n## `retry_count`:\n\n{retries}",
                step.inspect()
            ),
            Failure::Undo { step, error } => write!(
                f,
                "# Undo Step Error\n\nAn error occurred while attempting to undo the step `{}`.\n\n\
                 ## `error`:\n\n{error}",
                step.inspect()
            ),
            Failure::UndoRetriesExceeded { step, retries } => write!(
                f,
                "# Undo Retries Exceeded Error\n\nMaximum number of retries exceeded while \
                 attempting to undo step `{}`.\n\n## `retry_count`:\n\n{retries}",
                step.inspect()
            ),
            Failure::Path { step, argument, path, message } => write!(
                f,
                "# Argument Subpath Error\n\nThe step `{}` is expecting the value for argument \
                 `{}` to be able to be subpathed via `{}` however {message}",
                step.inspect(),
                argument.inspect(),
                inspect_path(path)
            ),
            Failure::Guard { error, .. } | Failure::GaveUp { reason: error, .. } => {
                write!(f, "# Unknown Error\n\nAn unknown error occurred.\n\n## `error`:\n\n{error}")
            }
            Failure::MissingInputs(names) => {
                write!(f, "Reactor is missing the following inputs; {}", sentence(names))
            }
            Failure::Middleware(error) => error.fmt(f),
            Failure::Cycle(names) => {
                let waiting = sentence(names);
                let details = format!(
                    "Reactor contains cyclic dependencies.\n\nThese steps wait for each other: \
                     {waiting}."
                );
                plan_error(f, &details)
            }
            Failure::Plan { message, .. } => plan_error(f, message),
            Failure::Definition { message, .. } => f.write_str(message),
            Failure::State { state, expected } => {
                write!(f, "# Reactor State Error\n\nReactor is in an invalid state: `{state}`")?;
                match expected {
                    [expected] => write!(f, ", expected: `{expected}`"),
                    expected => {
                        f.write_str("\n\nExpected states:\n")?;
                        expected.iter().try_for_each(|state| write!(f, "\n  * `{state}`"))
                    }
                }
            }
            Failure::Halted => f.write_str(
                "The reactor was halted by a step. Use `start` in place of `run` to resume it.",
            ),
        }
    }
}

/// Everything that went wrong, the last thing first: the errors of steps that could not be undone,
/// and then the reason why the reactor failed.
#[derive(Clone, Debug)]
pub struct ReactorError {
    pub failures: Vec<Failure>,
}
impl ReactorError {
    pub fn new(failures: Vec<Failure>) -> Self {
        ReactorError { failures }
    }
    /// The class of the whole error: problems of the reactor itself are more important than the ones
    /// of steps.
    pub fn class(&self) -> FailureClass {
        let mut classes: Vec<FailureClass> = self.failures.iter().map(Failure::class).collect();
        classes.sort();
        match classes.contains(&FailureClass::Reactor) {
            true => FailureClass::Reactor,
            false => classes.first().copied().unwrap_or(FailureClass::Unknown),
        }
    }
    /// The first error returned by a step that has this type. Also looks into reactors that ran
    /// inside of a step.
    pub fn find<T: Error + 'static>(&self) -> Option<&T> {
        self.failures.iter().find_map(|failure| failure.error()?.find())
    }
    /// The failures of steps, with the ones of reactors that ran inside of a step in place of the
    /// failure of that step.
    pub fn leaves(&self) -> Vec<&Failure> {
        let leaves = |failure| match Failure::error(failure) {
            Some(error) => match error.downcast_ref::<ReactorError>() {
                Some(nested) => nested.leaves(),
                None => vec![failure],
            },
            None => vec![failure],
        };
        self.failures.iter().flat_map(leaves).collect()
    }
}
impl From<Failure> for ReactorError {
    fn from(failure: Failure) -> Self {
        ReactorError::new(vec![failure])
    }
}
impl fmt::Display for ReactorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let [failure] = self.failures.as_slice()
            && failure.is_plain()
        {
            return failure.fmt(f);
        }
        if self.failures.iter().all(|failure| matches!(failure, Failure::Definition { .. })) {
            f.write_str("The reactor is invalid:")?;
            return self.failures.iter().try_for_each(|failure| write!(f, "\n* {failure}"));
        }
        use FailureClass::*;
        let mut separator = "";
        for class in [Invalid, Reactor, Unknown, Validation] {
            let mut failures =
                self.failures.iter().filter(|failure| failure.class() == class).peekable();
            if failures.peek().is_some() {
                writeln!(f, "{separator}{class:?} Error")?;
                failures.try_for_each(|failure| write!(f, "\n* {failure}\n"))?;
                separator = "\n";
            }
        }
        Ok(())
    }
}
impl Error for ReactorError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.failures.last()?.error().map(|error| error as &(dyn Error + 'static))
    }
}
