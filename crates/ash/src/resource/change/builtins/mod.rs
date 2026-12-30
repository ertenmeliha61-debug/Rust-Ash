//! The changes that come with Ash. Definitions use them by name:
//! `change set_attribute(:status, :published)`.

mod attributes;
mod cascade;
mod hooks;
mod relationships;
mod settings;

pub use attributes::{
    AtomicSet, AtomicUpdate, Increment, OptimisticLock, PreventChange, SetAttribute, UpdateChange,
};
pub use cascade::{CascadeDestroy, CascadeUpdate};
pub use hooks::{
    AfterActionChange, AfterTransactionChange, BeforeActionChange, BeforeTransactionChange,
    DebugLog,
};
use relationships::InvalidManageRelationship;
pub use relationships::{ManageRelationship, RelateActor};
pub(in crate::resource) use settings::context_map;
pub use settings::{Filter, GetAndLock, Load, Select, SetContext, SetContextWith};

use super::Change;
use crate::changeset::{AfterAction, BeforeAction};
use crate::data_layer::LockType;
use crate::load::LoadStatement;
use crate::resource::options::Options;
use crate::{AshError, Atom, Changeset, Context, Expr, Keyword, Map, Record, Result, Value};
use std::sync::Arc;

/// The change for a built in, or one that reports wrong options when the resource is built.
fn checked<C: Change>(name: &str, change: Result<C>) -> Arc<dyn Change> {
    match change {
        Ok(change) => Arc::new(change),
        Err(error) => Arc::new(Invalid { name: Atom::new(name), error }),
    }
}
struct Invalid {
    name: Atom,
    error: AshError,
}
impl Change for Invalid {
    fn name(&self) -> Atom {
        self.name
    }
    fn init(&self) -> Result<()> {
        Err(self.error.clone())
    }
    fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
        changeset.add_error(self.error.clone())
    }
}

// Attributes
/// Sets an attribute to a value, which can be a template such as `^arg(:status)`, or a function
/// that produces it. Expressions that depend on more than templates are evaluated by the data layer,
/// like in [`atomic_update`] and [`atomic_set`].
///
/// Options: `set_when_nil?` (true) to also set `nil` values, and `new?` (false) to only set the
/// attribute when it is not already changing.
pub fn set_attribute(
    attribute: impl Into<Atom>,
    value: impl Into<Expr>,
    opts: Keyword,
) -> Arc<dyn Change> {
    let (attribute, value) = (attribute.into(), value.into());
    checked("Ash.Resource.Change.SetAttribute", SetAttribute::from_options(attribute, value, opts))
}
/// Sets an attribute unless it is already changing.
pub fn set_new_attribute(attribute: impl Into<Atom>, value: impl Into<Expr>) -> Arc<dyn Change> {
    set_attribute(attribute, value, Keyword::new().with("new?", true))
}
/// Applies a function to the new value of an attribute, right before the action. Nothing happens
/// when the attribute does not change.
pub fn update_change<V: Into<Value>>(
    attribute: impl Into<Atom>,
    f: impl Fn(Value) -> V + Send + Sync + 'static,
) -> Arc<dyn Change> {
    let function = Arc::new(move |value| f(value).into());
    Arc::new(UpdateChange { attribute: attribute.into(), function })
}
/// Forgets the change of an attribute or relationship before the action.
pub fn prevent_change(field: impl Into<Atom>) -> Arc<dyn Change> {
    Arc::new(PreventChange { field: field.into() })
}
/// Adds to a number.
///
/// Options: `amount` (1), and `overflow_limit`: when the result is greater, the attribute starts
/// over with the amount.
pub fn increment(attribute: impl Into<Atom>, opts: Keyword) -> Arc<dyn Change> {
    checked("Ash.Resource.Change.Increment", Increment::from_options(attribute.into(), opts))
}
/// Sets an attribute to an expression that the data layer evaluates.
///
/// Refs are values before the update, `^atomic_ref(:field)` is the value after the changes so far.
/// With `cast_atomic?: false`, casting and constraints of the type are skipped.
pub fn atomic_update(
    attribute: impl Into<Atom>,
    expr: impl Into<Expr>,
    opts: Keyword,
) -> Arc<dyn Change> {
    let change = Options::new(opts, &["cast_atomic?"])
        .and_then(|opts| opts.bool("cast_atomic?", true))
        .map(|cast| AtomicUpdate { attribute: attribute.into(), expr: expr.into(), cast });
    checked("Ash.Resource.Change.Atomic", change)
}
/// Sets an attribute of a new record to an expression that the data layer evaluates. In updates it
/// is the same as [`atomic_update`].
pub fn atomic_set(
    attribute: impl Into<Atom>,
    expr: impl Into<Expr>,
    opts: Keyword,
) -> Arc<dyn Change> {
    let change = Options::new(opts, &["cast_atomic?"])
        .and_then(|opts| opts.bool("cast_atomic?", true))
        .map(|cast| AtomicSet { attribute: attribute.into(), expr: expr.into(), cast });
    checked("Ash.Resource.Change.AtomicSet", change)
}

// Locking
/// Fails with a `StaleRecord` error when the record was changed since it was read, and increments
/// `attribute`, which holds the version.
pub fn optimistic_lock(attribute: impl Into<Atom>) -> Arc<dyn Change> {
    Arc::new(OptimisticLock { attribute: attribute.into() })
}
/// Reads and locks the record again before the action, so that it works with the latest data.
///
/// This can not be done atomically. Use the option `skip_atomic?: true` when no lock is needed then.
pub fn get_and_lock(lock: impl Into<LockType>, opts: Keyword) -> Arc<dyn Change> {
    let change = Options::new(opts, &["skip_atomic?"])
        .and_then(|opts| opts.bool("skip_atomic?", false))
        .map(|skip_atomic| GetAndLock { lock: lock.into(), skip_atomic });
    checked("Ash.Resource.Change.GetAndLock", change)
}
/// [`get_and_lock`] with the lock `:for_update`.
pub fn get_and_lock_for_update(opts: Keyword) -> Arc<dyn Change> {
    get_and_lock(LockType::ForUpdate, opts)
}

// Relationships
/// Relates the actor: a `belongs_to` or `has_one` relationship.
///
/// Options: `allow_nil?` (false) to accept that there is no actor, and `field` to relate a field of
/// the actor.
pub fn relate_actor(relationship: impl Into<Atom>, opts: Keyword) -> Arc<dyn Change> {
    checked("Ash.Resource.Change.RelateActor", RelateActor::from_options(relationship.into(), opts))
}
/// Manages related records with the value of an argument. The relationship has the name of the
/// argument unless it is given. See [`Changeset::manage_relationship`] for what it does, and
/// [`crate::changeset::ManageOpts`] for the options.
pub fn manage_relationship(
    argument: impl Into<Atom>,
    relationship: Option<Atom>,
    opts: Keyword,
) -> Arc<dyn Change> {
    let argument = argument.into();
    let relationship = relationship.unwrap_or(argument);
    match ManageRelationship::from_options(argument, relationship, opts.clone()) {
        Ok(change) => Arc::new(change),
        // A verifier reports the error, together with other problems of the relationship.
        Err(error) => Arc::new(InvalidManageRelationship { argument, relationship, opts, error }),
    }
}
/// Destroys the related records after the action.
///
/// Options: `action` and `read_action` of the related resource, `return_notifications?` (false), and
/// `after_action?` (true), which runs it before the action when it is false.
pub fn cascade_destroy(relationship: impl Into<Atom>, opts: Keyword) -> Arc<dyn Change> {
    checked(
        "Ash.Resource.Change.CascadeDestroy",
        CascadeDestroy::from_options(relationship.into(), opts),
    )
}
/// Updates the related records after the action.
///
/// Options: `action` and `read_action` of the related resource, `copy_inputs`: names of input to pass
/// on, and `return_notifications?` (false).
pub fn cascade_update(relationship: impl Into<Atom>, opts: Keyword) -> Arc<dyn Change> {
    checked(
        "Ash.Resource.Change.CascadeUpdate",
        CascadeUpdate::from_options(relationship.into(), opts),
    )
}

// Settings
/// Requires the record to match when it is updated or destroyed.
pub fn filter(filter: impl Into<Expr>) -> Arc<dyn Change> {
    Arc::new(Filter { filter: filter.into() })
}
/// Loads on the result.
pub fn load(load: impl Into<LoadStatement>) -> Arc<dyn Change> {
    Arc::new(Load { load: load.into() })
}
/// Selects attributes to be returned.
pub fn select(fields: Vec<Atom>) -> Arc<dyn Change> {
    Arc::new(Select { fields, ensure: false })
}
/// Selects attributes in addition to the ones that are returned anyway.
pub fn ensure_selected(fields: Vec<Atom>) -> Arc<dyn Change> {
    Arc::new(Select { fields, ensure: true })
}
/// Merges a map into the context. It can contain templates.
pub fn set_context(context: impl Into<Expr>) -> Arc<dyn Change> {
    Arc::new(SetContext { context: context.into() })
}
/// [`set_context`] with a function that computes the context.
pub fn set_context_with(
    f: impl Fn(&Changeset) -> Result<Map> + Send + Sync + 'static,
) -> Arc<dyn Change> {
    Arc::new(SetContextWith { function: Arc::new(f) })
}
/// Logs the changeset and the result of the action at the debug level.
pub fn debug_log(label: Option<Atom>) -> Arc<dyn Change> {
    Arc::new(DebugLog { label })
}

// Hooks
/// Adds a hook that runs before the action. See [`Changeset::before_action`]. With `prepend?: true` it
/// runs before the hooks that were already added.
pub fn before_action<R: Into<BeforeAction<Changeset>>>(
    callback: impl Fn(Changeset, &Context) -> R + Send + Sync + 'static,
    opts: Keyword,
) -> Arc<dyn Change> {
    let callback =
        Arc::new(move |changeset, context: &Context| callback(changeset, context).into());
    let change = prepend(opts).map(|prepend| BeforeActionChange { callback, prepend });
    checked("Ash.Resource.Change.BeforeAction", change)
}
/// Adds a hook that runs after the action. See [`Changeset::after_action`]. With `prepend?: true` it
/// runs before the hooks that were already added.
pub fn after_action<R: Into<AfterAction>>(
    callback: impl Fn(&Changeset, Record, &Context) -> Result<R> + Send + Sync + 'static,
    opts: Keyword,
) -> Arc<dyn Change> {
    let callback = Arc::new(move |changeset: &Changeset, record, context: &Context| {
        callback(changeset, record, context).map(Into::into)
    });
    let change = prepend(opts).map(|prepend| AfterActionChange { callback, prepend });
    checked("Ash.Resource.Change.AfterAction", change)
}
/// Adds a hook that runs before the transaction. See [`Changeset::before_transaction`]. With
/// `prepend?: true` it runs before the hooks that were already added.
pub fn before_transaction(
    callback: impl Fn(Changeset, &Context) -> Result<Changeset> + Send + Sync + 'static,
    opts: Keyword,
) -> Arc<dyn Change> {
    let callback = Arc::new(callback);
    let change = prepend(opts).map(|prepend| BeforeTransactionChange { callback, prepend });
    checked("Ash.Resource.Change.BeforeTransaction", change)
}
/// Adds a hook that runs after the transaction, whether it succeeded or not. See
/// [`Changeset::after_transaction`]. With `prepend?: true` it runs before the hooks that were already
/// added.
pub fn after_transaction(
    callback: impl Fn(&Changeset, Result<Record>, &Context) -> Result<Record> + Send + Sync + 'static,
    opts: Keyword,
) -> Arc<dyn Change> {
    let callback = Arc::new(callback);
    let change = prepend(opts).map(|prepend| AfterTransactionChange { callback, prepend });
    checked("Ash.Resource.Change.AfterTransaction", change)
}
fn prepend(opts: Keyword) -> Result<bool> {
    Options::new(opts, &["prepend?"])?.bool("prepend?", false)
}
