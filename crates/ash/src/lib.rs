//! Ash: a declarative, extensible framework for building applications, in Rust.
//!
//! Model your domain once, as *resources* with attributes, relationships and actions, and derive
//! everything else from it: validated inputs, filtering, sorting, pagination, calculations,
//! aggregates, authorization, notifications and more.
//!
//! # Defining resources
//!
//! A [`resource!`] describes what something is (attributes, relationships, calculations,
//! aggregates), what can be done with it (actions), and who may do it (policies). A [`domain!`]
//! groups resources, and defines the functions that the rest of the application calls.
//!
//! ```
//! use ash::prelude::*;
//!
//! domain! {
//!     pub Support;
//!     resources {
//!         resource Ticket {
//!             define :open_ticket, action: :open, type: :create, args: [:subject]
//!             define :close_ticket, action: :close, type: :update
//!             define :list_tickets, action: :read
//!         }
//!         resource Representative
//!     }
//! }
//! enum_type! { pub Status { :open, :closed } }
//!
//! resource! {
//!     /// Something that a customer needs help with.
//!     pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer];
//!
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, allow_nil?: false, public?: true
//!         attribute :status, Status, allow_nil?: false, default: :open, public?: true
//!     }
//!     relationships { belongs_to :representative, Representative, public?: true }
//!     calculations { calculate :shout, :string, expr(subject <> "!") }
//!     actions {
//!         defaults [:read]
//!         create :open {
//!             accept [:subject]
//!             change relate_actor(:representative)
//!         }
//!         update :close {
//!             accept []
//!             validate attribute_does_not_equal(:status, :closed) { message "is already closed" }
//!             change set_attribute(:status, :closed)
//!         }
//!     }
//!     policies {
//!         policy action_type(:read) { authorize_if always() }
//!         policy action(:open) { authorize_if actor_present() }
//!         policy action(:close) { authorize_if relates_to_actor_via(:representative) }
//!     }
//! }
//! resource! {
//!     pub Representative, domain: Support, data_layer: Ets;
//!     attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
//!     relationships { has_many :tickets, Ticket, public?: true }
//!     aggregates {
//!         count :open_tickets, :tickets { filter expr(status == :open) }
//!     }
//!     actions { defaults [:read, create: :*] }
//! }
//!
//! # fn main() -> ash::Result<()> {
//! let ada = ash::create_input(Representative, map! { name: "Ada" }, ())?;
//! let bob = ash::create_input(Representative, map! { name: "Bob" }, ())?;
//!
//! // The functions of the domain take the arguments, more input, and options.
//! let printer = Support::open_ticket("The printer is on fire", (), opts! { actor: &ada })?;
//! Support::open_ticket("No coffee", (), opts! { actor: &bob })?;
//! assert_eq!(printer["status"], atom!("open").into());
//!
//! // Policies and validations are part of the action, whoever calls it.
//! let error = Support::close_ticket(&printer, (), opts! { actor: &bob }).unwrap_err();
//! assert_eq!(error.class(), ErrorClass::Forbidden);
//! let printer = Support::close_ticket(&printer, (), opts! { actor: &ada })?;
//! let error = Support::close_ticket(&printer, (), opts! { actor: &ada }).unwrap_err();
//! assert!(error.to_string().contains("is already closed"));
//!
//! // Queries can use everything that the resource describes.
//! let query = Query::new(Ticket)
//!     .filter(expr!(representative.name == "Bob" and status == :open))
//!     .sort("subject")
//!     .load(["shout", "representative"]);
//! let tickets = ash::read(query, ())?;
//! assert_eq!(tickets[0]["shout"], "No coffee!".into());
//! assert_eq!(tickets[0]["representative"].field("name"), "Bob".into());
//!
//! let ada = ash::load(ada, "open_tickets", ())?;
//! assert_eq!(ada["open_tickets"], 0.into());
//! # Ok(())
//! # }
//! ```
//!
//! # Running actions
//!
//! Everything that a program does with its data is an action. There are three ways to run them:
//!
//! * the functions that code interfaces define, as `Support::open_ticket` above;
//! * the functions of this module with a resource or record and its input: [`read`], [`get`],
//!   [`create_input`], [`update_input`], [`destroy`], and [`bulk_create`] and its siblings;
//! * the same functions with a [`Query`], [`Changeset`] or [`ActionInput`] that was built for an
//!   action before, for example to show its errors in a form.
//!
//! All of them take [`Opts`], such as the actor and the tenant, written with [`opts!`]. `()` stands
//! for no options.
//!
//! # Async programs
//!
//! The API is synchronous: a call blocks its thread until it is done. In async programs, make the calls
//! in a thread for blocking code. With tokio, this is:
//!
//! ```ignore
//! let tickets = tokio::task::spawn_blocking(|| ash::read(Ticket, ())).await??;
//! ```
//!
//! The first `?` is for a panic in the closure, the second one for the [`AshError`]. Put calls that
//! belong together into one closure, above all a transaction ([`transact`]). Directly in async code, the
//! data layers in memory hold up the other tasks, and the one for PostgreSQL panics. The guide
//! `docs/async.md` has complete programs, and explains how hooks can call async code.
//!
//! # Values
//!
//! A [`Record`] is what actions return. Its fields are [`Value`]s, which can hold everything that a
//! type can, and are converted with [`Record::get_as`] and [`from_value`]. Input is a [`Map`],
//! written with [`map!`], and cast to the types of the attributes and arguments. Names are
//! [`Atom`]s, which are made from strings.
//!
//! # Errors
//!
//! Actions fail with an [`AshError`] that groups everything that went wrong by its most severe
//! [`ErrorClass`]. See the module [`error`].
//!
//! # Where to go from here
//!
//! * [`resource!`] and the guide `docs/dsl.md` describe the syntax of definitions.
//! * [`types`] has the types of attributes, and how to define more of them.
//! * [`policy`] is about who may do what, [`mod@expr`] and [`filter`] about expressions.
//! * [`changeset`], [`query`] and [`action_input`] explain the life of an action, with its hooks.
//! * [`notifier`], [`mod@signals`] and [`mod@reactor`] let actions trigger others.
//! * [`data_layer`] stores records. [`Ets`](data_layer::ets::Ets) keeps them in memory.
//! * [`testing`], [`generator`] and [`seed`] help to write tests.
//! * [`config`] has the settings, [`info`] and [`manifest`] tell what is defined, and
//!   [`resource::Extension`] extends the definitions.
//! * `docs/async.md` is about programs that use tokio.
//! * `docs/porting.md` compares this crate with Ash for Elixir.

pub mod action_input;
pub mod actions;
mod api;
mod atom;
pub mod authorizer;
pub mod bulk;
pub mod can;
pub mod changeset;
pub mod code_interface;
pub mod comparable;
pub mod config;
pub mod context;
pub mod data_layer;
pub mod describe;
pub mod domain;
pub mod error;
pub mod expr;
pub mod filter;
pub mod generator;
pub mod gettext;
#[cfg(feature = "http")]
pub mod http;
pub mod info;
mod keyword;
mod labels;
pub mod later;
pub mod load;
mod macro_support;
pub mod manifest;
mod nesting;
pub mod notifier;
pub mod opts;
pub mod page;
pub mod policy;
pub mod process;
pub mod query;
pub mod reactor;
pub mod resource;
pub mod seed;
pub mod signals;
pub mod sort;
pub mod subject;
pub mod tasks;
pub mod temporal;
pub mod tenant;
pub mod testing;
pub mod tracer;
pub mod types;
pub mod uuid;
pub mod value;
pub mod writes;

pub use ::reactor::Location;
pub use action_input::ActionInput;
pub use api::*;
pub use ash_macros::*;
pub use atom::Atom;
pub use bulk::{BulkResult, BulkStatus, BulkStream};
pub use changeset::Changeset;
pub use context::{CalculationContext, Context, Scope};
pub use domain::{Domain, DomainModule, DomainRef};
pub use error::{AshError, ErrorClass, ErrorKind, Result};
pub use expr::Expr;
pub use filter::Filter;
pub use keyword::Keyword;
pub use labels::Labels;
pub use load::LoadStatement;
pub use opts::Opts;
pub use query::Query;
pub use resource::{Action, Resource, ResourceModule, ResourceRef};
pub use subject::{Subject, SubjectRef};
pub use temporal::AsOf;
pub use types::{Type, TypeRef};
pub use value::{FromValue, Map, Record, UtcDateTime, Value, from_value, to_value};

/// Everything that is commonly needed to define and use resources.
pub mod prelude {
    pub use crate::data_layer::ets::Ets;
    pub use crate::notifier::pub_sub::PubSub;
    pub use crate::policy::PolicyAuthorizer;
    pub use crate::reactor::ReactorModule;
    pub use crate::signals::Inline;
    pub use crate::{
        Action, ActionInput, AshError, Atom, BulkResult, Changeset, Context, Domain, DomainModule,
        ErrorClass, ErrorKind, Expr, Filter, Keyword, LoadStatement, Map, Opts, Query, Record,
        Resource, ResourceModule, Result, SubjectRef, Type, TypeRef, Value, atom, callbacks,
        domain, domain_fragment, enum_type, expr, kw, list, load, map, new_type, opts, reactor,
        resource, resource_fragment, signals, typed_struct,
    };
}

#[doc(hidden)]
pub mod __private {
    pub use crate::macro_support::*;
    pub use crate::reactor::macro_support as reactor;
    pub use indexmap;
    pub use regex;
    pub use serde_json;
}

/// Runs the example of the readme.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
