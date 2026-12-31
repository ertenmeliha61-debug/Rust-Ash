//! Changes: reusable modifications of changesets.

pub mod builtins;

use crate::changeset::{AfterAction, BeforeAction};
use crate::expr::Expr;
use crate::notifier::Notification;
use crate::types::Atomic;
use crate::{AshError, Atom, Changeset, Context, Keyword, Record, Result};
use std::sync::Arc;

/// A validation expressed atomically: fail with `error` when `condition` is true.
#[derive(Clone, Debug, PartialEq)]
pub struct AtomicValidation {
    /// The attributes that the condition uses; `None` for all (`:*`).
    pub fields: Option<Vec<Atom>>,
    pub condition: Expr,
    pub error: Expr,
}

/// What a change does when it is applied atomically.
#[derive(Clone, Debug, Default)]
pub struct AtomicChange {
    /// A modified changeset, if it was modified.
    pub changeset: Option<Box<Changeset>>,
    /// Attributes to set in updates (`{:atomic, ..}`).
    pub atomics: Vec<(Atom, AtomicValue)>,
    /// Attributes to set on creates (`{:atomic_set, ..}`).
    pub atomic_sets: Vec<(Atom, AtomicValue)>,
    pub validations: Vec<AtomicValidation>,
}
/// The value of an atomic change.
#[derive(Clone, Debug, PartialEq)]
pub enum AtomicValue {
    /// Goes through the casting and constraints of the type.
    Expr(Expr),
    /// Used as it is (`{:atomic, expr}`).
    Raw(Expr),
}
impl<T: Into<Expr>> From<T> for AtomicValue {
    fn from(value: T) -> Self {
        AtomicValue::Expr(value.into())
    }
}
impl AtomicChange {
    /// Nothing to do (`:ok`).
    pub fn none() -> Self {
        AtomicChange::default()
    }
    pub fn changeset(changeset: Changeset) -> Self {
        AtomicChange { changeset: Some(Box::new(changeset)), ..Default::default() }
    }
    pub fn set(field: impl Into<Atom>, value: impl Into<AtomicValue>) -> Self {
        AtomicChange { atomics: vec![(field.into(), value.into())], ..Default::default() }
    }
    /// Sets an attribute on create, and on update.
    pub fn set_on_create(field: impl Into<Atom>, value: impl Into<AtomicValue>) -> Self {
        AtomicChange { atomic_sets: vec![(field.into(), value.into())], ..Default::default() }
    }
}

/// An item produced by batch callbacks.
#[derive(Clone, Debug)]
pub enum BatchItem<T> {
    Ok(T),
    Notification(Notification),
    Error(AshError),
}

/// Modifies a changeset. Options are the fields of the implementing struct.
///
/// Implement [`Change::change`], [`Change::batch_change`], [`Change::atomic`], or several of them.
/// Which ones are implemented is reported by the `has_*` methods and `is_atomic`. Put
/// [`#[callbacks]`](macro@crate::callbacks) on the implementation to have them written for you.
#[allow(unused_variables)]
pub trait Change: Send + Sync + 'static {
    /// The name of the change, used for tracing, errors and introspection.
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// The options, for introspection.
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    /// Validates the options when the resource is built.
    fn init(&self) -> Result<()> {
        Ok(())
    }
    /// What it does, for people, when that is more than its name and options say. See
    /// [`describe`](crate::describe).
    fn features(
        &self,
        resource: crate::Resource,
        action: &crate::Action,
    ) -> Vec<crate::describe::Feature> {
        vec![]
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        changeset
    }
    fn has_change(&self) -> bool {
        true
    }
    /// The atomic version of the change.
    fn atomic(&self, changeset: &Changeset, context: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::NotAtomic(format!("{} does not implement `atomic`", self.name())))
    }
    fn is_atomic(&self) -> bool {
        false
    }

    // Bulk actions
    /// Changes a whole batch at once. Used in place of `change` when `has_batch_change` is true.
    fn batch_change(&self, changesets: Vec<Changeset>, context: &Context) -> Vec<Changeset> {
        changesets.into_iter().map(|c| self.change(c, context)).collect()
    }
    fn has_batch_change(&self) -> bool {
        false
    }
    /// Runs right before a batch is written.
    fn before_batch(
        &self,
        changesets: Vec<Changeset>,
        context: &Context,
    ) -> Vec<BatchItem<Changeset>> {
        changesets.into_iter().map(BatchItem::Ok).collect()
    }
    fn has_before_batch(&self) -> bool {
        false
    }
    /// Runs right after a batch was written. The results belong to the records in the same position,
    /// so a single error is about the first of them. The action does not return the records after the
    /// last result. Without any result, all of them stay as they are.
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        context: &Context,
    ) -> Vec<BatchItem<Record>> {
        results.into_iter().map(|(_, r)| BatchItem::Ok(r)).collect()
    }
    fn has_after_batch(&self) -> bool {
        false
    }
    /// Whether the batch callbacks have to run for these changesets. When it returns false, `change`
    /// runs for each of them, and bulk actions can be fully atomic.
    fn batch_callbacks(&self, changesets: &[Changeset], context: &Context) -> bool {
        true
    }
    /// Whether the change works on temporal resources.
    fn temporal_safe(&self) -> bool {
        false
    }
    /// For downcasting.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// Conversion into a change: any [`Change`], or a function of a changeset and a context.
pub trait IntoChange {
    fn into_change(self) -> Arc<dyn Change>;
}
impl<T: Change> IntoChange for T {
    fn into_change(self) -> Arc<dyn Change> {
        Arc::new(self)
    }
}
impl IntoChange for Arc<dyn Change> {
    fn into_change(self) -> Arc<dyn Change> {
        self
    }
}

/// The change made from an inline function. Create one with [`change_fn`].
pub struct FunctionChange<F>(pub F);
impl<F> Change for FunctionChange<F>
where
    F: Fn(Changeset, &Context) -> Changeset + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Change.Function")
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        (self.0)(changeset, context)
    }
}
/// Makes a change from a function.
pub fn change_fn<F>(f: F) -> Arc<dyn Change>
where
    F: Fn(Changeset, &Context) -> Changeset + Send + Sync + 'static,
{
    Arc::new(FunctionChange(f))
}

/// Fails when the change is about to be used on a temporal resource, but did not declare that it
/// works there.
pub(crate) fn assert_temporal_safe(change: &dyn Change, changeset: &Changeset) -> Result<()> {
    crate::temporal::assert_temporal_safe(
        "change",
        change.name(),
        || change.temporal_safe(),
        changeset.resource,
        changeset.action.as_ref(),
    )
}
/// Applies a change to a single changeset.
pub(crate) fn run(change: &Arc<dyn Change>, changeset: Changeset, context: &Context) -> Changeset {
    if let Err(error) = assert_temporal_safe(&**change, &changeset) {
        return changeset.add_error(error);
    }
    if change.has_change() {
        change.change(changeset, context)
    } else {
        run_as_batch(change, changeset, context)
    }
}
/// Applies the atomic implementation of a change.
pub(crate) fn run_atomic(
    change: &dyn Change,
    changeset: &Changeset,
    context: &Context,
) -> Result<Atomic<AtomicChange>> {
    assert_temporal_safe(change, changeset)?;
    change.atomic(changeset, context)
}

/// Runs a change that only works on batches with a batch of one.
fn run_as_batch(change: &Arc<dyn Change>, changeset: Changeset, context: &Context) -> Changeset {
    let mut changeset = changeset;
    if change.has_before_batch() {
        let (change, context) = (change.clone(), context.clone());
        changeset = changeset.before_action(move |changeset| {
            let mut subject = None;
            let mut notifications = vec![];
            let mut errors = vec![];
            for item in change.before_batch(vec![changeset.clone()], &context) {
                match item {
                    BatchItem::Ok(changeset) => subject = Some(changeset),
                    BatchItem::Notification(notification) => notifications.push(notification),
                    BatchItem::Error(error) => errors.push(error),
                }
            }
            let subject = subject.unwrap_or(changeset).add_errors(errors);
            BeforeAction { subject, notifications }
        });
    }
    let original = changeset.clone();
    let mut changeset =
        change.batch_change(vec![changeset], context).into_iter().next().unwrap_or(original);
    if change.has_after_batch() {
        let (change, context) = (change.clone(), context.clone());
        changeset = changeset.after_action(move |changeset, record: Record| {
            let unchanged = record.clone();
            let mut records = vec![];
            let mut notifications = vec![];
            let mut errors = vec![];
            for item in change.after_batch(vec![(changeset.clone(), record)], &context) {
                match item {
                    BatchItem::Ok(record) => records.push(record),
                    BatchItem::Notification(notification) => notifications.push(notification),
                    BatchItem::Error(error) => errors.push(error),
                }
            }
            if !errors.is_empty() {
                return Err(match errors.len() {
                    1 => errors.remove(0),
                    _ => crate::error::to_error_class(errors),
                });
            }
            if records.len() > 1 {
                return Err(AshError::framework(format!(
                    "Invalid return value from `after_batch/3`. Expected exactly one record: \
                     {records:?}"
                )));
            }
            Ok(AfterAction { value: records.pop().unwrap_or(unchanged), notifications })
        });
    }
    changeset
}
