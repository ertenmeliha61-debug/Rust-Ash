//! A concurrent, dependency resolving saga orchestrator.
//!
//! A [`Reactor`] is made of steps that declare what they need: inputs of the reactor, or results
//! of other steps. From that follows the order in which they run, and which of them can run at the
//! same time. When a step fails, the effects of the steps before it are reverted, which gives
//! transaction like behaviour to work that spans several systems.
//!
//! ```
//! use reactor::{AnyValue, Options, Reactor, Step, input, result};
//!
//! let text = |value: &AnyValue| value.get_as::<String>();
//! let reactor = Reactor::<AnyValue>::builder("greeting")
//!     .input("name")
//!     .step(
//!         Step::new("greet", move |arguments, _| {
//!             Ok::<_, String>(AnyValue::new(format!("Hello {}", text(&arguments["name"]))))
//!         })
//!         .argument("name", result("trim")),
//!     )
//!     .step(
//!         Step::new("trim", move |arguments, _| {
//!             Ok::<_, String>(AnyValue::new(text(&arguments["name"]).trim().to_string()))
//!         })
//!         .argument("name", input("name")),
//!     )
//!     .returns("greet")
//!     .build()?;
//!
//! let greeting = reactor.run([("name", AnyValue::new(" Ada ".to_string()))], (), &Options::new())?;
//! assert_eq!(text(&greeting), "Hello Ada");
//! # Ok::<(), reactor::ReactorError>(())
//! ```
//!
//! # Steps
//!
//! * [`Step`]: runs a function, or anything that implements [`StepImpl`].
//! * [`Compose`]: runs another reactor.
//! * [`Map`]: runs steps for every item of a collection.
//! * [`Switch`]: chooses which steps to run.
//! * [`Group`] and [`Around`]: run functions before, after, or around steps.
//! * [`Recurse`]: runs a reactor again with its own result, until a condition is met.
//! * [`collect`], [`debug`], [`template`] and [`flunk`]: small helpers.
//!
//! # Errors
//!
//! When a step fails, its [`Step::compensate`] function decides how to go on: fail, retry, or use
//! another result. If the reactor fails, no new steps are started, and [`Step::undo`] is called
//! for every step that succeeded, in reverse order.
//!
//! # Halting
//!
//! A step can return [`Outcome::Halt`], or [`Outcome::Pause`] to run again later. The reactor stops
//! when the running steps are done, and [`Execution::run`] goes on where it stopped. The same
//! happens when a timeout or a maximum number of iterations is reached.

mod argument;
mod check;
mod context;
mod error;
mod executor;
mod graph;
mod job;
mod location;
mod mermaid;
mod middleware;
mod name;
mod nested;
mod reactor;
mod scope;
mod step;
mod steps;
mod value;

pub use argument::{
    Argument, Arguments, Guard, GuardFn, Source, Template, TransformFn, element, input, result,
    value,
};
pub use context::Context;
pub use error::{
    BoxError, Failure, FailureClass, ForcedFailure, ReactorError, StepError, TransformError,
};
pub use executor::{Completion, Execution, Options, State, on_warning};
pub use location::Location;
pub use mermaid::{Direction, MermaidOptions};
pub use middleware::{Event, GuardResult, Middleware};
#[doc(hidden)]
pub use name::Part;
pub use name::{Key, Name};
pub use nested::Nested;
pub use reactor::{Builder, Input, Reactor};
pub use step::{
    Compensation, IntoOutcome, IntoSteps, Outcome, Step, StepImpl, TransformAllFn, UndoFn, Undone,
};
pub use steps::{
    Around, Compose, Flunk, Group, Map, Recurse, RunSteps, RunTheseSteps, Switch, TextTemplate,
    collect, debug, flunk, template,
};
pub use value::{AnyValue, Value};
