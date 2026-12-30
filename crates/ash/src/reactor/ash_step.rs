//! Steps made from functions that can return notifications.

use super::{
    Arguments, Compensation, Context, Outcome, Step, StepError, StepImpl, Undone,
    enqueue_notifications,
};
use crate::notifier::Notification;
use crate::{AshError, Result, Value};
use ::reactor::{BoxError, Name};

/// What the function of an [`ash_step`] returned.
pub struct StepResult {
    pub outcome: Outcome<Value>,
    pub notifications: Vec<Notification>,
}
impl From<Outcome<Value>> for StepResult {
    fn from(outcome: Outcome<Value>) -> Self {
        StepResult { outcome, notifications: vec![] }
    }
}
impl StepResult {
    pub fn with_notifications(mut self, notifications: Vec<Notification>) -> Self {
        self.notifications.extend(notifications);
        self
    }
}
/// What the function of an [`ash_step`] can return: anything that can be the result of a step, or
/// a tuple of that and notifications.
pub trait IntoStepResult {
    fn into_step_result(self) -> StepResult;
}
impl IntoStepResult for StepResult {
    fn into_step_result(self) -> StepResult {
        self
    }
}

/// A step that calls a function. Notifications it returns are sent when the reactor is complete.
///
/// ```
/// use ash::prelude::*;
/// use ash::reactor::{self, ContextExt, ash_step, read_one, result};
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
/// #     actions { defaults [:read, :destroy, create: :*, update: :*] }
/// # }
/// # domain! {
/// #     pub Blog;
/// #     resources { resource Post { define :list_posts, action: :read } }
/// # }
///
/// # fn main() -> ash::Result<()> {
/// # ash::create_input(Post, map! { title: "Old" }, ())?;
/// let rename = reactor::builder("rename")
///     .step(read_one("post", Post))
///     .step(
///         ash_step("rename", |arguments, context| {
///             let post = arguments.value("post").into_record().unwrap();
///             let input = map! { title: "New" };
///             let changeset = Changeset::for_update(&post, "update", input, context.to_opts());
///             let opts = opts! { return_notifications: true };
///             ash::update_returning_notifications(changeset, opts)
///         })
///         .argument("post", result("post")),
///     )
///     .build()?;
/// assert_eq!(reactor::run(&rename, (), ())?.field("title"), "New".into());
/// # Ok(())
/// # }
/// ```
pub fn ash_step<R: IntoStepResult, E: Into<BoxError>>(
    name: impl Into<Name>,
    run: impl Fn(&Arguments<Value>, &Context) -> Result<R, E> + Send + Sync + 'static,
) -> Step<Value> {
    Step::new(name, move |arguments, context| {
        let result = run(arguments, context).map_err(|error| StepError::new(error))?;
        let StepResult { outcome, notifications } = result.into_step_result();
        enqueue_notifications(context, notifications)?;
        Ok::<_, StepError>(outcome)
    })
}

/// A step that is implemented by a type, and can return notifications (`Ash.Reactor.Step`).
#[allow(unused_variables)]
pub trait AshStep: Send + Sync + 'static {
    fn run(&self, arguments: &Arguments<Value>, context: &Context) -> Result<StepResult>;
    /// Called when [`AshStep::run`] fails. It can clean up, and decide how to go on.
    fn compensate(
        &self,
        error: &AshError,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Compensation> {
        Ok(Compensation::Fail)
    }
    /// Reverts the effects of a successful run, because a later step failed.
    fn undo(
        &self,
        value: &Value,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Undone> {
        Ok(Undone::Done)
    }
}
struct Implemented<S>(S);
impl<S: AshStep> StepImpl<Value> for Implemented<S> {
    fn run(
        &self,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Outcome<Value>, StepError> {
        let StepResult { outcome, notifications } = self.0.run(arguments, context)?;
        enqueue_notifications(context, notifications)?;
        Ok(outcome)
    }
    fn can_compensate(&self, _: &Step<Value>) -> bool {
        true
    }
    fn compensate(
        &self,
        error: &StepError,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Compensation, StepError> {
        Ok(self.0.compensate(&error.clone().into(), arguments, context)?)
    }
    fn can_undo(&self, _: &Step<Value>) -> bool {
        true
    }
    fn undo(
        &self,
        value: &Value,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Undone, StepError> {
        Ok(self.0.undo(value, arguments, context)?)
    }
    fn describe(&self) -> String {
        let name = std::any::type_name::<S>();
        name.rsplit("::").next().unwrap_or(name).to_owned()
    }
}
/// [`ash_step`] for a type that implements [`AshStep`].
pub fn ash_step_with(name: impl Into<Name>, implementation: impl AshStep) -> Step<Value> {
    Step::with_impl(name, Implemented(implementation))
}
