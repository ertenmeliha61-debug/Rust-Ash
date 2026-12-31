//! Reactors that work with resources (`Ash.Reactor`).
//!
//! A [`Reactor`] orchestrates steps that depend on each other, runs them concurrently, and undoes
//! them when something fails; see the crate [`::reactor`] for the engine. This module adds steps for
//! every kind of action, and lets a generic action be implemented by a reactor.
//!
//! Usually they are defined with [`reactor!`](crate::reactor!):
//!
//! ```
//! use ash::prelude::*;
//! # resource! {
//! #     pub User, domain: Accounts, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :email, :string, public?: true }
//! #     actions {
//! #         defaults [:read, :destroy]
//! #         create :register { accept [:email] }
//! #         destroy :unregister { argument :changeset, :term }
//! #     }
//! # }
//! # resource! {
//! #     pub Membership, domain: Accounts, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :user_id, :uuid, public?: true
//! #         attribute :organisation_id, :uuid, public?: true
//! #     }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Accounts; resources { resource User  resource Membership } }
//!
//! reactor! {
//!     pub Register;
//!     input :email
//!     input :organisation_id
//!     create :user, User, :register {
//!         inputs %{email: input(:email)}
//!         undo :outside_transaction
//!         undo_action :unregister
//!     }
//!     create :membership, Membership {
//!         inputs %{user_id: result(:user, [:id]), organisation_id: input(:organisation_id)}
//!     }
//!     return :user
//! }
//!
//! # fn main() -> ash::Result<()> {
//! # let (admin, id) = (Value::Nil, ash::uuid::generate());
//! let inputs = map! { email: "a@example.com", organisation_id: id };
//! let user = Register::run(inputs, opts! { actor: admin })?;
//! # assert_eq!(user.field("email"), "a@example.com".into());
//! # Ok(())
//! # }
//! ```
//!
//! The same with the functions that the macro calls, for reactors that are built at runtime:
//!
//! ```
//! use ash::prelude::*;
//! use ash::reactor::{self, Undo, create, input, result};
//! # resource! {
//! #     pub User, domain: Accounts, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :email, :string, public?: true }
//! #     actions {
//! #         defaults [:read, :destroy]
//! #         create :register { accept [:email] }
//! #         destroy :unregister { argument :changeset, :term }
//! #     }
//! # }
//! # resource! {
//! #     pub Membership, domain: Accounts, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :user_id, :uuid, public?: true
//! #         attribute :organisation_id, :uuid, public?: true
//! #     }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Accounts; resources { resource User  resource Membership } }
//!
//! # fn main() -> ash::Result<()> {
//! let register = reactor::builder("register_user")
//!     .input("email")
//!     .input("organisation_id")
//!     .step(
//!         create("user", User)
//!             .action("register")
//!             .input("email", input("email"))
//!             .undo(Undo::OutsideTransaction, "unregister"),
//!     )
//!     .step(
//!         create("membership", Membership)
//!             .input("user_id", result("user").at("id"))
//!             .input("organisation_id", input("organisation_id")),
//!     )
//!     .returns("user")
//!     .build()?;
//! # let (admin, id) = (Value::Nil, ash::uuid::generate());
//! let inputs = map! { email: "a@example.com", organisation_id: id };
//! let user = reactor::run(&register, inputs, opts! { actor: admin })?;
//! # assert_eq!(user.field("email"), "a@example.com".into());
//! # Ok(())
//! # }
//! ```
//!
//! # Steps
//!
//! * [`create`], [`update`], [`destroy`], [`action`]: run an action on one record.
//! * [`read`], [`read_one`], [`get`], [`load`]: get data.
//! * [`bulk_create`], [`bulk_update`], [`bulk_destroy`]: run an action on many records.
//! * [`change`]: applies a change to a changeset, for a later step.
//! * [`transaction`]: runs steps in a transaction.
//! * [`ash_step`]: runs a function that can return notifications.
//!
//! The actor, tenant, tracer and authorization setting that the reactor runs with are used by every
//! step, unless it says otherwise.
//!
//! # Undo
//!
//! Steps that write are only undone when they say how: [`Undo::Always`], or
//! [`Undo::OutsideTransaction`] when a transaction that is rolled back does not need it. The undo
//! action of an update or destroy gets the changeset or record as its only argument, the one of a
//! create gets the changeset if it has an argument for it.
//!
//! # Notifications
//!
//! The notifications of all steps are sent when the reactor is complete, and dropped when it fails.

mod ash_step;
mod bulk;
mod change;
mod load;
#[doc(hidden)]
pub mod macro_support;
mod module;
mod notifications;
mod read;
mod run_reactor;
mod step;
mod telemetry;
mod tracer;
mod transaction;
mod value;
mod write;

pub use ::reactor::{
    Argument, Arguments, Completion, Direction, Event, Execution, Failure, FailureClass, Guard,
    GuardResult, Input, IntoOutcome, IntoSteps, MermaidOptions, Middleware, Options, Outcome,
    ReactorError, State, Step, StepError, StepImpl, TransformError, Undone, collect, debug,
    element, flunk, input, result, value,
};
pub use ash_step::{AshStep, IntoStepResult, StepResult, ash_step, ash_step_with};
pub use bulk::{
    BulkCreate, BulkDestroy, BulkUpdate, SuccessState, bulk_create, bulk_destroy, bulk_update,
};
pub use change::{ChangeStep, change};
pub use load::{LoadStep, load};
pub use module::{ReactorModule, ReactorRef};
pub use notifications::{Notifications, enqueue_notifications};
pub use read::{Get, Read, ReadOne, get, read, read_one};
pub use run_reactor::{RunReactor, run_reactor};
pub use step::{ActionStep, Source, StepUses, TemplateExt, Undo};
pub use telemetry::Telemetry;
pub use tracer::TraceThreads;
pub use transaction::{Transaction, transaction};
pub use write::{Create, Destroy, GenericAction, Update, action, create, destroy, update};

use crate::error::{ErrorClass, ErrorKind, to_error_class};
use crate::{AshError, Atom, Domain, Map, Opts, Result, Value};

pub type Reactor = ::reactor::Reactor<Value>;
pub type Builder = ::reactor::Builder<Value>;
pub type Context = ::reactor::Context<Value>;
pub type Template = ::reactor::Template<Value>;
pub type Compensation = ::reactor::Compensation<Value>;
/// Runs steps for every item of a list.
pub type ForEach = ::reactor::Map<Value>;
pub type Switch = ::reactor::Switch<Value>;
pub type Group = ::reactor::Group<Value>;
pub type Around = ::reactor::Around<Value>;
pub type Compose = ::reactor::Compose<Value>;
pub type Recurse = ::reactor::Recurse<Value>;
pub type Nested = ::reactor::Nested<Value>;
pub type Flunk = ::reactor::Flunk<Value>;
/// The error of a [`flunk`] step.
pub type ForcedFailure = ::reactor::ForcedFailure<Value>;

/// Starts the definition of a reactor that sends the notifications of its steps, and traces them.
pub fn builder(name: impl Into<::reactor::Name>) -> Builder {
    ::reactor::on_warning(|message| crate::config::log(crate::config::LogLevel::Warn, message));
    Reactor::builder(name).middleware(TraceThreads).middleware(Notifications)
}
/// A step that fills its arguments into a text such as `Hello {user.name}`.
pub fn template(
    name: impl Into<::reactor::Name>,
    text: impl Into<::reactor::TextTemplate>,
) -> Step<Value> {
    ::reactor::template(name, text, Value::from)
}

/// The domain for steps whose resource does not have one, and that do not say which to use.
struct DefaultDomain(Domain);
impl Middleware<Value> for DefaultDomain {
    fn init(&self, context: Context) -> Result<Context, StepError> {
        Ok(context.with_data(DefaultDomain(self.0)))
    }
}
/// Additions to [`Builder`].
pub trait BuilderExt {
    /// The domain of steps whose resource does not have one, and that do not say which to use.
    fn default_domain(self, domain: Domain) -> Self;
}
impl BuilderExt for Builder {
    fn default_domain(self, domain: Domain) -> Self {
        self.middleware(DefaultDomain(domain))
    }
}

/// Runs a reactor. The options provide the actor, tenant, tracer, context and authorization
/// setting for its steps.
pub fn run(reactor: &Reactor, inputs: impl Into<Map>, opts: impl Into<Opts>) -> Result<Value> {
    run_with(reactor, inputs, opts, &Options::new())
}
/// [`run`] with options for the engine, such as the number of threads. Inside of a transaction, one
/// step runs after the other in the current thread.
pub fn run_with(
    reactor: &Reactor,
    inputs: impl Into<Map>,
    opts: impl Into<Opts>,
    options: &Options,
) -> Result<Value> {
    let options = options_here(options);
    Ok(reactor.run(arguments_from(inputs.into()), context_from(opts), &options)?)
}
/// Prepares an execution, which can be resumed when it halts, and undone when it completed. The
/// options are the ones of [`run`].
pub fn start(
    reactor: &Reactor,
    inputs: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<Execution<Value>> {
    Ok(reactor.start(arguments_from(inputs.into()), context_from(opts))?)
}
/// Work inside of a transaction stays in its thread.
fn options_here(options: &Options) -> Options {
    let options = options.clone();
    if crate::process::in_transaction() { options.max_concurrency(0) } else { options }
}
/// The inputs for a reactor. Keys can be atoms or strings.
pub fn arguments_from(inputs: Map) -> Arguments<Value> {
    let named = |(key, value): (Value, Value)| Some((::reactor::Name::from(key.as_text()?), value));
    inputs.into_iter().filter_map(named).collect()
}
/// The context to run a reactor with, for [`Reactor::start`] and [`Reactor::run`]. The entries of
/// the `context` option are also available by name.
pub fn context_from(opts: impl Into<Opts>) -> Context {
    let opts = opts.into().apply_scope();
    let values = opts.context.clone().unwrap_or_default();
    let mut context = Context::new();
    for (key, value) in &values {
        if let Some(name) = key.as_text() {
            context.insert(name, value.clone());
        }
    }
    context.with_data(crate::Context {
        actor: opts.actor,
        tenant: opts.tenant,
        as_of: opts.as_of,
        authorize: opts.authorize,
        tracer: opts.tracer,
        domain: opts.domain,
        source_context: values,
        bulk: false,
        message: None,
    })
}
/// Additions to the [`Context`] of steps.
pub trait ContextExt {
    /// Who runs the reactor, and how.
    fn ash(&self) -> crate::Context;
    /// Options for running actions with the actor, tenant and so on of the reactor.
    fn to_opts(&self) -> Opts {
        self.ash().to_opts()
    }
}
impl ContextExt for Context {
    fn ash(&self) -> crate::Context {
        self.data::<crate::Context>().cloned().unwrap_or_default()
    }
}

/// An error with a name in Reactor, and the error that caused it.
fn reactor_error(name: &'static str, message: String, cause: Option<AshError>) -> AshError {
    let class = match name.starts_with("Reactor.Error.Invalid") {
        true => ErrorClass::Invalid,
        false => ErrorClass::Unknown,
    };
    let mut error = AshError::new(ErrorKind::Custom(name, class)).message(message);
    error.data_mut().errors = cause.into_iter().collect();
    error
}
/// The errors of the steps, each of them with the error that made it fail. [`AshError::find`] and
/// [`AshError::find_source`] look for the original errors.
impl From<ReactorError> for AshError {
    fn from(error: ReactorError) -> Self {
        let to_error = |failure: Failure| match &failure {
            Failure::Middleware(error) => error.clone().into(),
            Failure::Definition { message, .. } => {
                AshError::new(ErrorKind::InvalidDsl).message(message)
            }
            Failure::MissingInputs(_) | Failure::State { .. } | Failure::Halted => {
                AshError::framework(failure.to_string())
            }
            _ => {
                let cause = failure.error().cloned().map(AshError::from);
                let mut error = reactor_error(failure.name(), failure.to_string(), cause);
                if let Some(step) = failure.step() {
                    error = error.with("step", Atom::new(step.as_str()));
                }
                error.source(failure)
            }
        };
        let is_plain = matches!(
            error.failures.as_slice(),
            [Failure::Middleware(_)
                | Failure::Definition { .. }
                | Failure::MissingInputs(_)
                | Failure::State { .. }
                | Failure::Halted]
        );
        let mut errors: Vec<AshError> = error.failures.into_iter().map(to_error).collect();
        if is_plain { errors.remove(0) } else { to_error_class(errors) }
    }
}
impl From<StepError> for AshError {
    fn from(error: StepError) -> Self {
        if let Some(error) = error.downcast_ref::<AshError>() {
            return error.clone();
        }
        if let Some(error) = error.downcast_ref::<ReactorError>() {
            return error.clone().into();
        }
        if let Some(failure) = error.downcast_ref::<TransformError>() {
            let name = "Reactor.Error.Invalid.TransformError";
            return reactor_error(name, error.to_string(), Some(failure.error.clone().into()));
        }
        if let Some(failure) = error.downcast_ref::<ForcedFailure>() {
            let name = "Reactor.Error.Invalid.ForcedFailureError";
            return reactor_error(name, failure.message.clone(), None)
                .with("arguments", failure.arguments.to_value())
                .source(failure.clone());
        }
        AshError::unknown(error.to_string()).source(error)
    }
}
impl From<AshError> for StepError {
    fn from(error: AshError) -> Self {
        StepError::new(error)
    }
}
