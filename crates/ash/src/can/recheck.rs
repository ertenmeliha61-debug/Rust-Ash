//! Whether an actor may still change a record when it is written.
//!
//! The policies of an update or destroy are evaluated by reading the record. Until it is written,
//! somebody else can change it, so that the actor may not write it any more: give it to another owner,
//! for example. So the write has to ask again, in one of two ways:
//!
//! * The filter that found the record becomes a part of the filter of the write, which then finds
//!   nothing. That does not work for checks that run on records, nor when hooks run before the write,
//!   since they may change the record themselves.
//! * The record is locked while the policies are evaluated, by the transaction that also writes it.
//!
//! What the data layer supports decides how it is done. A data layer without either of them, or
//! without locks when hooks run before the write, does what upstream does: it trusts the first answer.
//! That a *related* record changes in the meantime is no problem. It is as if the write came first.
//!
//! Hooks that run before the transaction can not be protected by a lock of it. There the last answer
//! is the one right before the first of them.

use super::*;
use crate::actions::read::scope::add_calc_context_to_filter;
use crate::data_layer::{DlError, DlResult, LockType, TransactionReason};
use crate::expr::BoolOp;
use std::fmt;

/// How the record of an update or destroy was authorized.
pub(crate) struct Recheck {
    /// The changeset at that time. Its values are in the filter and in what the checks see.
    pub(super) subject: Arc<Subject>,
    pub(super) query: Query,
    pub(super) actor: Value,
    pub(super) opts: Opts,
    pub(super) domain: Domain,
    pub(super) consulted: Vec<Consulted>,
}
impl fmt::Debug for Recheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("#Recheck<..>")
    }
}
impl Recheck {
    fn changeset(&self) -> Result<&Changeset> {
        let changeset = self.subject.as_ref().as_ref().as_changeset();
        changeset.ok_or_else(|| AshError::framework("only changesets are authorized twice"))
    }
    /// The filter that the record has to match, when nothing else matters.
    fn filter(&self) -> Result<Option<Filter>> {
        let changeset = self.changeset()?;
        if !self.query.authorize_results.is_empty() || changeset.resource.is_temporal() {
            return Ok(None);
        }
        let Some(filter) = &self.query.filter else { return Ok(None) };
        let expression = filter.expression.as_ref();
        let filled = expression.map(|e| fill_from_changeset(e, &self.actor, changeset));
        let filter = Filter { resource: filter.resource, expression: filled.transpose()? };
        let mut query = self.query.clone().set_tenant(changeset.tenant.clone());
        query.domain = query.domain.or(Some(self.domain));
        let scope = calc_scope(&self.actor, &query, &changeset.context, &self.opts);
        add_calc_context_to_filter(&filter, &scope).map(Some)
    }
    /// Fails when the actor may not change the record. When it is part of a transaction that can, it also
    /// locks the record until that ends.
    fn ask_again(&self) -> Result<()> {
        let changeset = self.changeset()?;
        let query = locked(self.query.clone(), changeset);
        match find_record(changeset, query, &self.actor, &self.opts, Some(self.domain))? {
            Some(Ok(true)) => Ok(()),
            Some(Err(error)) => Err(error),
            Some(Ok(false)) | None => Err(forbidden(&self.consulted)),
        }
    }
}
/// Locks the records of a query for the write of a changeset, when it is part of a transaction that can.
pub(super) fn locked(mut query: Query, changeset: &Changeset) -> Query {
    if data_layer::can_lock(query.resource) && data_layer::in_transaction(query.resource) {
        query.lock = Some(lock_for(changeset));
    }
    query
}
/// The lock that the write needs itself. An update that leaves the keys alone does not keep others from
/// referring to the record. With a stronger lock, two transactions that refer to a record, and then
/// update it, would wait for each other.
fn lock_for(changeset: &Changeset) -> LockType {
    let resource = changeset.resource;
    let is_key = |name: &Atom| {
        resource.primary_key().contains(name)
            || resource.identities().iter().any(|identity| identity.keys.contains(name))
    };
    let changes_keys = changeset.attributes.keys().any(is_key)
        || changeset.atomics.iter().any(|(name, _)| is_key(name));
    let weaker = LockType::Custom("FOR NO KEY UPDATE".into());
    match changeset.action_type == ActionType::Update
        && !changes_keys
        && data_layer::can(resource, Feature::Lock(&weaker))
    {
        true => weaker,
        false => LockType::ForUpdate,
    }
}

/// Asks again before the first hook that runs outside of the transaction. What such hooks change is a
/// part of the action, so nobody asks after that.
pub(crate) fn before_transaction_hooks(mut changeset: Changeset) -> Changeset {
    match changeset.private.recheck.take().map(|recheck| recheck.ask_again()) {
        Some(Err(error)) => changeset.add_error(error),
        _ => changeset,
    }
}

/// Whether something may change the record before it is written, or writes it instead of the data layer.
fn has_hooks(changeset: &Changeset) -> bool {
    !changeset.around_action.is_empty()
        || !changeset.before_action.is_empty()
        || !changeset.relationships.is_empty()
        || changeset.private.action_result.is_some()
        || changeset.action.as_ref().is_some_and(|action| action.manual.is_some())
}
/// Asks again before hooks run that may change the record. The first thing that happens in the
/// transaction of an action. Without such hooks, [`write`] does it. `of_batch` says that there are
/// hooks for a whole batch.
pub(crate) fn before_hooks(mut changeset: Changeset, of_batch: bool) -> Changeset {
    if changeset.private.recheck.is_none() || !of_batch && !has_hooks(&changeset) {
        return changeset;
    }
    let resource = changeset.resource;
    if data_layer::can_lock(resource) && !data_layer::in_transaction(resource) {
        // The action does not want one, so the record can only be locked for the write itself.
        return changeset;
    }
    match changeset.private.recheck.take() {
        Some(recheck) if data_layer::can_lock(resource) => match recheck.ask_again() {
            Ok(()) => changeset,
            Err(error) => changeset.add_error(error),
        },
        _ => changeset,
    }
}

/// Asks again before a manual action writes the record itself, when [`before_hooks`] could not do that
/// because there is no transaction.
pub(crate) fn before_manual(changeset: &Changeset) -> Result<()> {
    changeset.private.recheck.as_ref().map_or(Ok(()), |recheck| recheck.ask_again())
}

/// Asks again when an update has nothing to write. What runs after it still needs the permission. Fails
/// like [`write`].
pub(crate) fn nothing_to_write(changeset: &Changeset) -> DlResult<()> {
    let Some(recheck) = &changeset.private.recheck else { return Ok(()) };
    let resource = changeset.resource;
    match recheck.ask_again() {
        Err(error)
            if error.class() == ErrorClass::Forbidden
                && data_layer::can(resource, Feature::ChangesetFilter)
                && recheck.filter()?.is_some() =>
        {
            let own = changeset.filter.as_ref();
            Err(data_layer::memory::stale_record(resource, own).into())
        }
        result => Ok(result?),
    }
}

/// Writes the record of a changeset with the data layer, if the actor may still do that.
pub(crate) fn write<T>(
    changeset: &Changeset,
    write: impl Fn(&Changeset) -> DlResult<T>,
) -> DlResult<T> {
    let Some(recheck) = &changeset.private.recheck else { return write(changeset) };
    let resource = changeset.resource;
    if data_layer::can(resource, Feature::ChangesetFilter)
        && let Some(allowed) = recheck.filter()?
    {
        let mut restricted = changeset.clone();
        restricted.filter = Some(match restricted.filter.take() {
            Some(own) => own.merge(allowed, BoolOp::And),
            None => allowed,
        });
        return write(&restricted).map_err(|failed| match failed.error.kind() {
            // What the policies say is nothing that the caller has to know.
            ErrorKind::StaleRecord => {
                let own = changeset.filter.as_ref();
                DlError { error: data_layer::memory::stale_record(resource, own), ..failed }
            }
            _ => failed,
        });
    }
    if !data_layer::can_lock(resource) {
        return write(changeset);
    }
    data_layer::transaction(&[resource], None, &TransactionReason::custom(), || {
        recheck.ask_again()?;
        write(changeset)
    })
}
