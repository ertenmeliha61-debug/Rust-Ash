//! Changes and validations of a batch, and their batch callbacks.

use super::{Bulk, Collected, Halt, Kind, Outcome, check_transaction};
use crate::actions::helpers::AppliesTo;
use crate::changeset::Phase;
use crate::expr::Expr;
use crate::notifier::Notification;
use crate::resource::change::{BatchItem, Change};
use crate::resource::validation::Validation;
use crate::resource::{ActionStep, ChangeDef, ValidationDef};
use crate::subject::SubjectRef;
use crate::{AshError, Changeset, Context, ErrorKind, Record, Result, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Which changesets a change was applied to, by the index of the change.
pub(crate) type ChangeMap = HashMap<usize, AppliesTo>;

pub(super) struct Applied {
    pub batch: Vec<Changeset>,
    pub changes: ChangeMap,
    /// A change needs the written records.
    pub returns_records: bool,
    pub in_order: bool,
}

/// Runs the changes and validations of an action on a batch.
pub(super) fn run_action_changes(bulk: &Bulk, mut batch: Vec<Changeset>) -> Applied {
    let context = bulk.context(batch.first().map(|c| c.context.clone()).unwrap_or_default());
    let mut changes = ChangeMap::new();
    let mut returns_records = false;
    let mut in_order = true;
    for (index, step) in bulk.steps.iter().enumerate() {
        match step {
            ActionStep::Validation(def) => batch = validate(bulk, def, batch, &context),
            ActionStep::Change(def) => {
                let (matches, others) = split_applicable(def, batch, &context);
                if matches.is_empty() {
                    batch = others;
                    continue;
                }
                let applies = if others.is_empty() {
                    AppliesTo::All
                } else {
                    in_order = false;
                    AppliesTo::Positions(positions(bulk, &matches))
                };
                batch = run_change(bulk, def, matches, &context);
                returns_records |= batch.iter().any(needs_record)
                    || (def.change.has_after_batch()
                        && has_batch_callbacks(&*def.change, &batch, &context));
                batch.extend(others);
                changes.insert(index, applies);
            }
            ActionStep::Preparation(_) | ActionStep::PipeThrough(_) | ActionStep::Emit(_) => {}
        }
    }
    Applied { batch, changes, returns_records, in_order }
}
fn needs_record(changeset: &Changeset) -> bool {
    !changeset.relationships.is_empty()
        || !changeset.after_action.is_empty()
        || !changeset.authorize_results.is_empty()
}
fn positions(bulk: &Bulk, batch: &[Changeset]) -> HashSet<usize> {
    batch.iter().filter_map(|changeset| bulk.position(changeset)).map(|p| p.index).collect()
}
fn has_batch_callbacks(change: &dyn Change, batch: &[Changeset], context: &Context) -> bool {
    change.has_batch_change() && change.batch_callbacks(batch, context)
}

/// Whether all conditions that can be checked right now are met.
fn conditions_met(
    conditions: &[Arc<dyn Validation>],
    changeset: &Changeset,
    context: &Context,
) -> bool {
    conditions
        .iter()
        .filter(|condition| condition.has_validate())
        .all(|condition| condition.validate(SubjectRef::Changeset(changeset), context).is_ok())
}
fn split_applicable(
    def: &ChangeDef,
    batch: Vec<Changeset>,
    context: &Context,
) -> (Vec<Changeset>, Vec<Changeset>) {
    if def.where_.is_empty() && !def.only_when_valid {
        return (batch, vec![]);
    }
    batch.into_iter().partition(|changeset| {
        (!def.only_when_valid || changeset.valid) && conditions_met(&def.where_, changeset, context)
    })
}

fn run_change(
    bulk: &Bulk,
    def: &ChangeDef,
    batch: Vec<Changeset>,
    context: &Context,
) -> Vec<Changeset> {
    let change = &def.change;
    let safe = crate::resource::change::assert_temporal_safe(&**change, &batch[0]);
    if let Err(error) = safe {
        return add_error_to_all(batch, &error);
    }
    // Creates have no atomic form of conditions, so they always run the change itself.
    let atomic_conditions = def.where_.iter().any(|condition| !condition.has_validate());
    if !atomic_conditions {
        // A create that only has a batch version uses it in any case.
        let no_other_way = bulk.kind == Kind::Create && !change.has_change();
        let uses_batch =
            change.has_batch_change() && (no_other_way || change.batch_callbacks(&batch, context));
        if uses_batch {
            return change.batch_change(batch, context);
        }
        if change.has_change() {
            return batch.into_iter().map(|c| change.change(c, context)).collect();
        }
    }
    if change.is_atomic() {
        let mut def = def.clone();
        def.where_.retain(|condition| condition.is_atomic());
        return batch
            .into_iter()
            .map(|changeset| {
                let result = changeset.clone().run_atomic_change(&def, context);
                atomic_or_error(changeset, result)
            })
            .collect();
    }
    let error = if atomic_conditions {
        format!(
            "{} cannot be paired with atomic conditions, as it does not implement `atomic`",
            change.name()
        )
    } else {
        format!(
            "{} must define at least one of `atomic`, `change` or `batch_change`",
            change.name()
        )
    };
    add_error_to_all(batch, &AshError::framework(error))
}
fn add_error_to_all(batch: Vec<Changeset>, error: &AshError) -> Vec<Changeset> {
    batch.into_iter().map(|changeset| changeset.add_error(error.clone())).collect()
}
fn atomic_or_error(changeset: Changeset, result: Result<Changeset, String>) -> Changeset {
    result.unwrap_or_else(|reason| {
        let message = format!("Could not be made atomic: {reason:?}");
        changeset.add_error(AshError::invalid_changes(&[], message))
    })
}

fn validate(
    bulk: &Bulk,
    def: &ValidationDef,
    batch: Vec<Changeset>,
    context: &Context,
) -> Vec<Changeset> {
    let validation = &def.validation;
    let context = Context { message: def.message.clone(), ..context.clone() };
    let usable = match batch.first() {
        Some(changeset) => {
            crate::resource::validation::assert_usable(&**validation, changeset.into())
        }
        None => return batch,
    };
    if let Err(error) = usable {
        return add_error_to_all(batch, &error);
    }
    if validation.has_batch_validate() && validation.batch_callbacks(&batch, &context) {
        let (matches, others): (Vec<_>, Vec<_>) =
            batch.into_iter().partition(|changeset| applies(def, changeset, &context));
        if matches.is_empty() {
            return others;
        }
        let mut validated = validation.batch_validate(matches, &context);
        validated.extend(others);
        validated.sort_by_key(|changeset| bulk.position(changeset).map(|p| p.index));
        return validated;
    }
    let needs_atomic = !validation.has_validate() || def.where_.iter().any(|c| !c.has_validate());
    if !needs_atomic {
        let validate = |changeset: Changeset| {
            if !def.before_action {
                return validate_one(def, changeset, &context);
            }
            let (def, context) = (def.clone(), context.clone());
            changeset.before_action(move |changeset| validate_one(&def, changeset, &context))
        };
        return batch.into_iter().map(validate).collect();
    }
    if bulk.kind == Kind::Create {
        let conditions = def.where_.iter().find(|condition| !condition.has_validate());
        let cause = if validation.has_validate() { conditions } else { None };
        let error = AshError::new(ErrorKind::CanNotBeAtomic)
            .resource(bulk.resource)
            .with("change", cause.unwrap_or(validation).name())
            .with("reason", "Create actions cannot be made atomic");
        return add_error_to_all(batch, &error);
    }
    batch
        .into_iter()
        .map(|changeset| {
            let result = changeset.clone().run_atomic_validation(def, &context);
            atomic_or_error(changeset, result)
        })
        .collect()
}
fn applies(def: &ValidationDef, changeset: &Changeset, context: &Context) -> bool {
    (!def.only_when_valid || changeset.valid) && conditions_met(&def.where_, changeset, context)
}
fn validate_one(def: &ValidationDef, changeset: Changeset, context: &Context) -> Changeset {
    if !applies(def, &changeset, context) {
        return changeset;
    }
    match def.validation.validate(SubjectRef::Changeset(&changeset), context) {
        Ok(()) => changeset,
        Err(error) => changeset.add_validation_error(error, def.message.as_deref()),
    }
}

/// The changes with a batch callback, and which changesets each was applied to.
fn applied_changes<'a>(
    bulk: &'a Bulk,
    changes: &'a ChangeMap,
) -> impl Iterator<Item = (&'a Arc<dyn Change>, &'a AppliesTo)> {
    bulk.steps.iter().enumerate().filter_map(|(index, step)| match step {
        ActionStep::Change(def) => Some((&def.change, changes.get(&index)?)),
        _ => None,
    })
}
fn at_phase(mut changeset: Changeset, phase: Phase) -> Changeset {
    changeset.phase = phase;
    changeset
}

/// Whether changes do something before a batch is written.
pub(super) fn has_before_batch(bulk: &Bulk, changes: &ChangeMap) -> bool {
    applied_changes(bulk, changes).any(|(change, _)| change.has_before_batch())
}
/// Runs the `before_batch` callbacks.
pub(super) fn before_batch(
    bulk: &Bulk,
    batch: Vec<Changeset>,
    changes: &ChangeMap,
    out: &mut Collected,
) -> Result<Vec<Changeset>, Halt> {
    let applied = applied_changes(bulk, changes).filter(|(change, _)| change.has_before_batch());
    let mut applied = applied.peekable();
    if batch.is_empty() || applied.peek().is_none() {
        return Ok(batch);
    }
    let mut batch: Vec<Changeset> =
        batch.into_iter().map(|c| at_phase(c, Phase::BeforeAction)).collect();
    for (change, applies) in applied {
        let context = bulk.context(batch.first().map(|c| c.context.clone()).unwrap_or_default());
        // A change without conditions also gets those that an earlier callback made invalid.
        let (matches, others): (Vec<_>, Vec<_>) = batch.into_iter().partition(|changeset| {
            matches!(applies, AppliesTo::All)
                || changeset.valid
                    && bulk.position(changeset).is_some_and(|p| applies.contains(p.index))
        });
        if matches.is_empty() || !has_batch_callbacks(&**change, &matches, &context) {
            batch = matches;
            batch.extend(others);
            continue;
        }
        let expected = matches.clone();
        let mut errors = vec![];
        batch = vec![];
        let returned = change.before_batch(matches, &context);
        check_transaction()?;
        for item in returned {
            match item {
                BatchItem::Ok(changeset) => batch.push(changeset),
                BatchItem::Notification(notification) => out.notify([notification]),
                BatchItem::Error(error) => errors.push(error),
            }
        }
        if let Some(error) = errors.first() {
            // An error does not say which changeset it is about.
            let returned = positions(bulk, &batch);
            let missing = expected.into_iter().filter(|changeset| {
                bulk.position(changeset).is_some_and(|p| !returned.contains(&p.index))
            });
            batch.extend(missing.map(|changeset| changeset.add_error(error.clone())));
        }
        batch.extend(others);
    }
    batch.sort_by_key(|changeset| bulk.position(changeset).map(|p| p.index));
    Ok(batch.into_iter().map(|c| at_phase(c, Phase::Pending)).collect())
}

/// Runs the `after_batch` callbacks on what was written.
pub(super) fn after_batch(
    bulk: &Bulk,
    mut outcomes: Vec<Outcome>,
    changes: &ChangeMap,
    out: &mut Collected,
) -> Result<Vec<Outcome>, Halt> {
    let applied = applied_changes(bulk, changes).filter(|(change, _)| change.has_after_batch());
    let mut applied = applied.peekable();
    if applied.peek().is_none() {
        // Errors come last, so that one of them only stops the action after the successes.
        outcomes.sort_by_key(|outcome| outcome.result.is_err());
        return Ok(outcomes);
    }
    let source_context = outcomes.first().map(|o| o.changeset.context.clone());
    let context = bulk.context(source_context.unwrap_or_default());
    let (mut written, mut others): (Vec<Outcome>, Vec<Outcome>) =
        outcomes.into_iter().partition(|outcome| outcome.result.is_ok());
    for (change, applies) in applied {
        let (matches, rest): (Vec<Outcome>, Vec<Outcome>) =
            written.into_iter().partition(|outcome| {
                bulk.position(&outcome.changeset)
                    .is_some_and(|position| applies.contains(position.index))
            });
        written = rest;
        let mut changesets = Vec::with_capacity(matches.len());
        let mut records = Vec::with_capacity(matches.len());
        for outcome in matches {
            if let Ok(record) = outcome.result {
                changesets.push(at_phase(outcome.changeset, Phase::AfterAction));
                records.push(record);
            }
        }
        if changesets.is_empty() {
            continue;
        }
        let mut returned = vec![];
        if has_batch_callbacks(&**change, &changesets, &context) {
            let given = changesets.iter().cloned().zip(records.iter().cloned()).collect();
            returned = change.after_batch(given, &context);
            check_transaction()?;
        }
        // Results belong to the records in the same position.
        let is_result = |item: &BatchItem<Record>| !matches!(item, BatchItem::Notification(_));
        let is_unchanged = !returned.iter().any(is_result);
        let mut unchanged = changesets.into_iter().zip(records);
        for item in returned {
            match item {
                BatchItem::Notification(notification) => out.notify([notification]),
                BatchItem::Ok(record) => {
                    let Some((changeset, _)) = unchanged.next() else { continue };
                    written.push(Outcome::new(Ok(record), at_phase(changeset, Phase::Pending)));
                }
                BatchItem::Error(error) => {
                    let Some((changeset, _)) = unchanged.next() else { continue };
                    let error = bulk.fail(error)?;
                    others.push(Outcome::new(Err(error), at_phase(changeset, Phase::Pending)));
                }
            }
        }
        if is_unchanged {
            written.extend(unchanged.map(|(changeset, record)| {
                Outcome::new(Ok(record), at_phase(changeset, Phase::Pending))
            }));
        }
    }
    written.sort_by_key(|outcome| bulk.position(&outcome.changeset).map(|p| p.index));
    written.extend(others);
    Ok(written)
}

// --------------------------------------------------------------------------------- Atomic writes

/// The changes with an `after_batch` callback that an atomic write has to run, each with the
/// condition for the records that it applies to.
pub(crate) fn after_batch_hooks(
    changeset: &Changeset,
    steps: &[ActionStep],
    context: &Context,
) -> Result<Vec<(Expr, Arc<dyn Change>)>, String> {
    let mut hooks = vec![];
    for step in steps {
        let ActionStep::Change(def) = step else { continue };
        let representative = std::slice::from_ref(changeset);
        if !def.change.has_after_batch() || !def.change.batch_callbacks(representative, context) {
            continue;
        }
        let condition = changeset.atomic_condition(&def.where_, context)?;
        hooks.push((condition, def.change.clone()));
    }
    Ok(hooks)
}
/// The name of the calculation that tells whether a hook applies to a record.
pub(crate) fn hook_condition_key(condition: &Expr) -> Value {
    Value::tuple([Value::atom("run_after_batch"), Value::str(format!("{condition:?}"))])
}

/// Runs `after_batch` callbacks on records that were written by a single statement. The latest
/// notification comes first.
pub(crate) fn after_atomic_write(
    written: Vec<(Changeset, Record)>,
    hooks: &[(Expr, Arc<dyn Change>)],
    context: &Context,
    notifications: &mut Vec<Notification>,
    errors: &mut Vec<AshError>,
) -> Vec<(Changeset, Record)> {
    let mut written: Vec<(usize, Changeset, Record)> = written
        .into_iter()
        .enumerate()
        .map(|(at, (changeset, record))| (at, at_phase(changeset, Phase::AfterAction), record))
        .collect();
    let mut returned_notifications = vec![];
    for (condition, change) in hooks {
        let key = hook_condition_key(condition);
        let (matches, others): (Vec<_>, Vec<_>) =
            written.into_iter().partition(|(_, _, record)| match condition {
                Expr::Value(value) => value.is_truthy(),
                _ => record.calculations.get(&key).is_some_and(Value::is_truthy),
            });
        written = others;
        if matches.is_empty() {
            continue;
        }
        let given =
            matches.iter().map(|(_, changeset, record)| (changeset.clone(), record.clone()));
        let returned = change.after_batch(given.collect(), context);
        let is_result = |item: &BatchItem<Record>| !matches!(item, BatchItem::Notification(_));
        let is_unchanged = !returned.iter().any(is_result);
        let mut unchanged = matches.into_iter();
        for item in returned {
            match item {
                BatchItem::Notification(notification) => returned_notifications.push(notification),
                BatchItem::Ok(record) => {
                    written
                        .extend(unchanged.next().map(|(at, changeset, _)| (at, changeset, record)));
                }
                BatchItem::Error(error) => errors.extend(unchanged.next().map(|_| error)),
            }
        }
        if is_unchanged {
            written.extend(unchanged);
        }
    }
    notifications.extend(returned_notifications.into_iter().rev());
    written.sort_by_key(|(at, _, _)| *at);
    written
        .into_iter()
        .map(|(_, changeset, mut record)| {
            for (condition, _) in hooks {
                record.calculations.remove(&hook_condition_key(condition));
            }
            (at_phase(changeset, Phase::Pending), record)
        })
        .collect()
}
