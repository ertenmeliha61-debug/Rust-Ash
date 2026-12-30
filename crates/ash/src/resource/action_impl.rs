//! Implementations of generic actions.

use crate::notifier::Notification;
use crate::{ActionInput, Atom, Context, Keyword, Result, Value};
use std::sync::Arc;

/// The result of a generic action.
#[derive(Clone, Debug, Default)]
pub struct ActionResult {
    pub value: Value,
    pub notifications: Vec<Notification>,
}
impl<T: Into<Value>> From<T> for ActionResult {
    fn from(value: T) -> Self {
        ActionResult { value: value.into(), notifications: vec![] }
    }
}

/// Runs a generic action.
pub trait ActionImpl: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    fn run(&self, input: &ActionInput, context: &Context) -> Result<ActionResult>;
    /// The arguments that the action has to have, such as the inputs of a reactor.
    fn required_inputs(&self) -> Vec<Atom> {
        vec![]
    }
    /// Finds mistakes in the implementation itself, when the resource is verified.
    fn verify(&self) -> Result<()> {
        Ok(())
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

struct FunctionImpl<F>(F);
impl<F, R> ActionImpl for FunctionImpl<F>
where
    F: Fn(&ActionInput, &Context) -> Result<R> + Send + Sync + 'static,
    R: Into<ActionResult> + 'static,
{
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Action.ImplementationFunction")
    }
    fn run(&self, input: &ActionInput, context: &Context) -> Result<ActionResult> {
        (self.0)(input, context).map(Into::into)
    }
}
/// Makes an implementation from a function.
pub fn action_fn<F, R>(f: F) -> Arc<dyn ActionImpl>
where
    F: Fn(&ActionInput, &Context) -> Result<R> + Send + Sync + 'static,
    R: Into<ActionResult> + 'static,
{
    Arc::new(FunctionImpl(f))
}

/// Conversion into an implementation.
pub trait IntoActionImpl {
    fn into_action_impl(self) -> Arc<dyn ActionImpl>;
}
impl<T: ActionImpl> IntoActionImpl for T {
    fn into_action_impl(self) -> Arc<dyn ActionImpl> {
        Arc::new(self)
    }
}
impl IntoActionImpl for Arc<dyn ActionImpl> {
    fn into_action_impl(self) -> Arc<dyn ActionImpl> {
        self
    }
}
