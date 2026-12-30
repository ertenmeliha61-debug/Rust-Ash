//! Changesets: the input, changes and hooks of a create, update or destroy action.
//!
//! [`Changeset::for_create`], [`Changeset::for_update`] and [`Changeset::for_destroy`] cast the
//! input, and run the changes and validations of the action. The changeset that they return knows
//! everything that is wrong, and [`crate::create`], [`crate::update`] or [`crate::destroy`] run it:
//! ```
//! use ash::prelude::*;
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :title, :string, public?: true, allow_nil?: false
//! #         attribute :score, :integer, public?: true, default: 0
//! #     }
//! #     relationships { has_many :comments, Comment, public?: true }
//! #     actions {
//! #         defaults [:read, :destroy, create: :*, update: :*]
//! #         read :search {
//! #             argument :text, :string
//! #             filter expr(contains(title, ^arg(:text)))
//! #         }
//! #         action :publish_all, :integer {
//! #             argument :limit, :integer, constraints: [min: 1]
//! #             run |input, _| Ok(input.get_argument("limit"))
//! #         }
//! #     }
//! # }
//! # resource! {
//! #     pub Comment, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
//! #     relationships { belongs_to :post, Post, public?: true }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Blog; resources { resource Post  resource Comment } }
//!
//! # fn main() -> ash::Result<()> {
//! let changeset = Changeset::for_create(Post, "create", map! { title: "Hello", score: "x" }, ());
//! assert!(!changeset.valid);
//! assert_eq!(changeset.errors[0].get_field(), Some(atom!("score")));
//!
//! let changeset = Changeset::for_create(Post, "create", map! { title: "Hello" }, ());
//! let post = ash::create(changeset, ())?;
//!
//! let changeset = Changeset::for_update(&post, "update", map! { score: 10 }, ())
//!     .after_action(|_changeset, post| Ok(post.with("title", "Changed by a hook")));
//! let post = ash::update(changeset, ())?;
//! assert_eq!((&post["score"], &post["title"]), (&10.into(), &"Changed by a hook".into()));
//! # Ok(())
//! # }
//! ```
//!
//! # Changing a changeset
//!
//! Changes, which are functions of a changeset, use these methods. So can the code that builds one.
//!
//! * [`Changeset::change_attribute`] and its siblings set attributes. Input that the action does not
//!   accept needs [`Changeset::force_change_attribute`].
//! * [`Changeset::set_argument`] and [`Changeset::set_context`] add information. Everything that is
//!   set before the changeset is built for its action is seen by the changes of the action.
//! * [`Changeset::atomic_update`] sets an attribute to an expression that the data layer evaluates.
//! * [`Changeset::manage_relationship`] creates, updates and relates other records.
//! * [`Changeset::add_error`] makes the changeset invalid.
//!
//! # Hooks
//!
//! The hooks run in this order. Everything between the start and the end of the transaction is undone
//! when one of them fails:
//!
//! 1. [`Changeset::around_transaction`], up to the point where it calls the function that it is given
//! 2. [`Changeset::before_transaction`]
//! 3. the transaction starts, [`Changeset::around_action`], [`Changeset::before_action`]
//! 4. the data layer is called, and relationships are managed
//! 5. [`Changeset::after_action`], the end of [`Changeset::around_action`], the transaction ends
//! 6. [`Changeset::after_transaction`], also after errors, and the end of
//!    [`Changeset::around_transaction`]

mod api;
mod atomic;
mod attributes;
mod build;
mod errors;
mod hooks;
mod inspect;
pub mod managed;
mod relationships;
mod upsert;

use crate::error::AshError;
use crate::expr::Expr;
use crate::filter::Filter;
use crate::load::LoadStatement;
use crate::notifier::Notification;
use crate::resource::change::{AtomicValidation, AtomicValue};
use crate::resource::{Action, ActionType, UpsertFields};
use crate::temporal::AsOf;
use crate::{Atom, Domain, Map, Record, Resource, Result, Value};
use chrono::{DateTime, Utc};
use indexmap::IndexMap;
use std::collections::HashSet;
use std::sync::Arc;

pub use api::Initial;
pub(crate) use atomic::{FullyAtomicOpts, if_else};
pub(crate) use attributes::no_such_input;
pub(crate) use build::is_ignored_input;
pub(crate) use errors::override_validation_message;
pub(crate) use hooks::{ActionBody, HookOpts, SpanInfo};
pub(crate) use inspect::redact;
pub use managed::{
    JoinParams, LookupOpts, ManageOpts, ManageType, ManagedInput, OnLookup, OnMatch, OnMissing,
    OnNoMatch,
};

/// Where a changeset is in its lifecycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Not running yet.
    #[default]
    Pending,
    Atomic,
    Validate,
    BeforeAction,
    AfterAction,
    BeforeTransaction,
    AfterTransaction,
    AroundAction,
    AroundTransaction,
}

/// The result of a before action hook.
#[derive(Clone)]
pub struct BeforeAction<T> {
    /// The changeset, query or input to go on with.
    pub subject: T,
    /// Sent when the action is complete.
    pub notifications: Vec<Notification>,
}
impl<T> From<T> for BeforeAction<T> {
    fn from(subject: T) -> Self {
        BeforeAction { subject, notifications: vec![] }
    }
}
impl<T> BeforeAction<T> {
    /// Goes on with the subject, and sends notifications.
    pub fn with_notifications(subject: T, notifications: Vec<Notification>) -> Self {
        BeforeAction { subject, notifications }
    }
}
/// The result of an after action hook.
#[derive(Clone, Debug)]
pub struct AfterAction<T = Record> {
    /// The result to go on with.
    pub value: T,
    /// Sent when the action is complete.
    pub notifications: Vec<Notification>,
}
impl<T> From<T> for AfterAction<T> {
    fn from(value: T) -> Self {
        AfterAction { value, notifications: vec![] }
    }
}
impl<T> AfterAction<T> {
    /// Goes on with the result, and sends notifications.
    pub fn with_notifications(value: T, notifications: Vec<Notification>) -> Self {
        AfterAction { value, notifications }
    }
}

/// See [`Changeset::before_action`].
pub type BeforeActionFn = Arc<dyn Fn(Changeset) -> BeforeAction<Changeset> + Send + Sync>;
/// See [`Changeset::after_action`].
pub type AfterActionFn = Arc<dyn Fn(&Changeset, Record) -> Result<AfterAction> + Send + Sync>;
/// See [`Changeset::before_transaction`].
pub type BeforeTransactionFn = Arc<dyn Fn(Changeset) -> Result<Changeset> + Send + Sync>;
/// See [`Changeset::after_transaction`].
pub type AfterTransactionFn =
    Arc<dyn Fn(&Changeset, Result<Record>) -> Result<Record> + Send + Sync>;
/// The result of running an action inside of around hooks.
#[derive(Clone, Debug)]
pub struct AroundActionOk {
    pub record: Record,
    pub changeset: Changeset,
    pub notifications: Vec<Notification>,
}
/// See [`Changeset::around_action`].
pub type AroundActionFn = Arc<
    dyn Fn(Changeset, &mut dyn FnMut(Changeset) -> Result<AroundActionOk>) -> Result<AroundActionOk>
        + Send
        + Sync,
>;
/// See [`Changeset::around_transaction`].
pub type AroundTransactionFn = Arc<
    dyn Fn(Changeset, &mut dyn FnMut(Changeset) -> Result<Record>) -> Result<Record> + Send + Sync,
>;
/// Checks the records that an action returns.
pub type AuthorizeResultsFn =
    Arc<dyn Fn(&Changeset, Vec<Record>) -> Result<Vec<Record>> + Send + Sync>;
/// Transforms errors. An empty list ignores the error.
pub type HandleErrorsFn = Arc<dyn Fn(&Changeset, AshError) -> Vec<AshError> + Send + Sync>;

/// The data that a changeset changes.
#[derive(Clone, Debug, PartialEq)]
pub enum ChangesetData {
    Record(Box<Record>),
    /// An atomic update through a query: there is no original data (`Ash.Changeset.OriginalDataNotAvailable`).
    NotAvailable,
}

/// See the [module documentation](self).
///
/// Methods take and return the changeset by value, so they can be chained. Errors are collected in
/// `errors` and make the changeset invalid.
#[derive(Clone)]
pub struct Changeset {
    pub resource: Resource,
    pub domain: Option<Domain>,
    /// The action that the changeset is for, once it was built for one.
    pub action: Option<Arc<Action>>,
    pub action_type: ActionType,
    /// What is updated or destroyed.
    pub data: ChangesetData,
    /// Changed attributes, cast.
    pub attributes: IndexMap<Atom, Value>,
    /// Cast arguments.
    pub arguments: IndexMap<Atom, Value>,
    /// The raw input.
    pub params: Map,
    /// The attributes that were changed by a default.
    pub defaults: Vec<Atom>,
    /// Attributes set to an expression in an update.
    pub atomics: Vec<(Atom, Expr)>,
    /// Attributes set to an expression in a create.
    pub create_atomics: Vec<(Atom, Expr)>,
    /// Conditions that the data layer checks while it updates.
    pub atomic_validations: Vec<AtomicValidation>,
    /// Attributes whose atomic value is used as it is, without applying constraints.
    pub no_atomic_constraints: Vec<Atom>,
    /// Uncast attribute values, remembered for error messages.
    pub casted_attributes: Map,
    pub casted_arguments: Map,
    /// Input for managed relationships, in order. Each input is a map, or a record of the
    /// destination.
    pub relationships: IndexMap<Atom, Vec<(Vec<Value>, ManageOpts)>>,
    /// Applied to updates and destroys: the record must still match.
    pub filter: Option<Filter>,
    /// The part of `filter` that was not added by the changes of the action.
    pub added_filter: Option<Filter>,

    // What was done to the changeset outside of the changes of its action. An update that turns out
    // to be possible atomically is built again from the action, and then needs this.
    /// Attributes changed outside of the changes of the action.
    pub attribute_changes: IndexMap<Atom, Value>,
    pub atomic_changes: Vec<(Atom, AtomicValue)>,
    pub context_changes: Map,
    /// Hooks that run before the ones of the action.
    pub atomic_after_action_prepend: Vec<AfterActionFn>,
    /// Hooks that run after the ones of the action.
    pub atomic_after_action: Vec<AfterActionFn>,
    pub atomic_after_transaction_prepend: Vec<AfterTransactionFn>,
    pub atomic_after_transaction: Vec<AfterTransactionFn>,

    /// Information for changes, validations, checks and so on. See [`Changeset::set_context`].
    pub context: Map,
    /// The part of the context that Ash manages: the actor, and whether to authorize, for example.
    pub private: Box<PrivateContext>,
    /// The tenant as it was given.
    pub tenant: Option<Value>,
    /// The tenant after [`crate::tenant::to_tenant`].
    pub to_tenant: Option<Value>,
    /// When a change to a [temporal](crate::temporal) resource becomes effective.
    pub as_of: Option<AsOf>,
    /// Milliseconds.
    pub timeout: Option<u64>,

    /// The attributes that the action returns. `None` for all of them.
    pub select: Option<Vec<Atom>>,
    /// The attributes that the data layer has to return, for `select` and for hooks.
    pub action_select: Vec<Atom>,
    /// What is loaded on the result.
    pub load: LoadStatement,

    /// Everything that is wrong so far.
    pub errors: Vec<AshError>,
    /// Whether there are no errors.
    pub valid: bool,
    /// The input that has an error.
    pub invalid_keys: HashSet<Atom>,
    /// See [`Changeset::handle_errors`].
    pub handle_errors: Option<HandleErrorsFn>,
    pub action_failed: bool,

    /// Which hooks run at the moment.
    pub phase: Phase,
    /// The name of the action whose changes and validations ran.
    pub validated_for_action: Option<Atom>,

    /// The hooks that run right before the data layer is called, in order.
    pub before_action: Vec<BeforeActionFn>,
    /// The hooks that run after the data layer was called, inside of the transaction, in order.
    pub after_action: Vec<AfterActionFn>,
    /// The hooks that run around the call of the data layer.
    pub around_action: Vec<AroundActionFn>,
    /// The hooks that run before the transaction starts, in order.
    pub before_transaction: Vec<BeforeTransactionFn>,
    /// The hooks that run after the transaction, whether it succeeded or not, in order.
    pub after_transaction: Vec<AfterTransactionFn>,
    /// The hooks that run around the transaction.
    pub around_transaction: Vec<AroundTransactionFn>,
    /// Checks of the written record, inside of the transaction.
    pub authorize_results: Vec<AuthorizeResultsFn>,
    /// The kinds of hooks that were added outside of the changes of the action, and
    /// `manage_relationships`. They decide whether an update can be done atomically.
    pub dirty_hooks: Vec<&'static str>,
}

/// The part of the context that is managed by Ash (`context.private`).
#[derive(Clone, Default, Debug)]
pub struct PrivateContext {
    /// Who performs the action. `Some(Value::Nil)` when nobody was given explicitly.
    pub actor: Option<Value>,
    /// Whether to authorize. `None` leaves it to the domain.
    pub authorize: Option<bool>,
    /// Who receives the spans.
    pub tracer: Vec<crate::tracer::TracerRef>,
    /// An action that was already authorized.
    pub pre_flight_authorization: bool,
    /// Whether authorization already happened for this subject.
    pub authorized: bool,
    /// How the record was authorized, when that has to be true as well when it is written.
    pub(crate) recheck: Option<Arc<crate::can::recheck::Recheck>>,
    /// The action does not run in a transaction, whatever its definition says.
    pub(crate) without_transaction: bool,
    /// Log the outcome of policies, whatever the configuration says.
    pub authorizer_log: bool,
    /// Overrides whether failed policies are logged.
    pub log_policy_breakdown: Option<bool>,
    /// The state of the authorizers whose filter became an `error(..)` expression, to build the
    /// real error from. See [`crate::can::replace_placeholder`].
    pub authorizer_states: Vec<(Atom, crate::authorizer::AuthorizerState)>,
    pub upsert: bool,
    pub upsert_identity: Option<Atom>,
    pub upsert_fields: Option<Vec<Atom>>,
    /// The unexpanded upsert fields, when they depend on the upsert keys.
    pub upsert_fields_spec: Option<UpsertFields>,
    /// What `upsert_fields_spec` was expanded to when the changeset was built.
    pub upsert_fields_initial: Option<Vec<Atom>>,
    pub upsert_condition: Option<Expr>,
    pub return_skipped_upsert: bool,
    pub touch_update_defaults: Option<bool>,
    /// Set while relationships are managed: the relationship and its source.
    pub accessing_from: Option<(Resource, Atom)>,
    /// Set together with `accessing_from` when a record is being unrelated.
    pub unrelating: bool,
    /// Set together with `accessing_from`: the `order_is_key` option of the managed relationship.
    pub order_is_key: Option<Atom>,
    /// Ash runs the action for itself, so it does not have to be authorized.
    pub internal: bool,
    /// Set by `set_result`: returned by the action in place of calling the data layer.
    pub action_result: Option<Result<Vec<Record>>>,
    /// The `as_of` of a write, which may be a range.
    pub as_of: Option<AsOf>,
    pub multitenancy: Option<crate::resource::MultitenancyMode>,
    pub in_before_action: bool,
    /// Do not raise when the domain requires an actor and there is none.
    pub skip_requiring_actor: bool,
    /// The one `now` of a bulk write to a temporal resource.
    pub temporal_now: Option<DateTime<Utc>>,
    /// The `now` a temporal write was pinned to, stored in its `recorded_at` attribute.
    pub temporal_recorded_at: Option<DateTime<Utc>>,
    /// The create action that produced the records that are loaded on.
    pub just_created_by_action: Option<Atom>,
    pub bulk_create: Option<BulkPosition>,
    pub bulk_update: Option<BulkPosition>,
    pub bulk_destroy: Option<BulkPosition>,
    /// What a running read keeps on its query.
    pub read: crate::actions::read::ReadState,
    /// Anything else, by name.
    pub extra: Map,
}
/// The position of a changeset in a bulk action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BulkPosition {
    pub index: usize,
    /// Unique for the changeset, to match results to it.
    pub reference: u64,
}
