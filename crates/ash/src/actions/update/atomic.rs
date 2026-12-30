//! Updating and destroying the records of a query with a single statement.

use super::bulk as streaming;
use super::strategy::Request;
use crate::actions::bulk::{
    self, Bulk, Collected, Halt, Kind, Nested, Outcome, after_atomic_write, after_batch_hooks,
    check_transaction, finish_transaction, hook_condition_key, results,
};
use crate::actions::read::{self, CalcScope};
use crate::actions::{helpers, writing};
use crate::can::ReadAuthorization;
use crate::changeset::ChangesetData;
use crate::config::{LogLevel, log};
use crate::data_layer::{self, BulkUpdateOptions, BulkWrite, DlError};
use crate::error::to_error_class;
use crate::notifier::Notification;
use crate::opts::{BulkTransaction, StreamStrategy};
use crate::query::QueryCalculation;
use crate::resource::BulkStrategy;
use crate::resource::change::Change;
use crate::value::RecordState;
use crate::{
    AshError, BulkResult, Changeset, Context, ErrorKind, Expr, Keyword, Opts, Query, Record,
    Result, Value, atom,
};
use std::sync::Arc;

type Hooks = Vec<(Expr, Arc<dyn Change>)>;

/// What a statement did.
enum Written {
    Outcomes(Vec<Outcome>, Vec<Notification>),
    /// It was not possible after all, and the records were written in another way.
    Elsewhere(BulkResult),
}

/// Runs a request with an atomic changeset.
pub(super) fn run(
    mut request: Request,
    query: Query,
    mut changeset: Changeset,
) -> Result<BulkResult> {
    if let Some(filter) = &request.opts.filter {
        changeset = changeset.filter(filter.clone());
    }
    let opts = std::mem::take(&mut request.opts);
    let (mut changeset, opts) =
        helpers::set_context_and_get_opts(Some(request.domain), changeset, opts)?;
    request.opts = opts;
    changeset = helpers::apply_opts_load(changeset, &request.opts);
    changeset = helpers::refuse_load_over_range(changeset);
    if let Some(select) = &request.opts.select {
        changeset = changeset.select_names(select.iter().copied());
    }
    changeset.domain = Some(request.domain);

    let mut bulk =
        streaming::prepare(Some(request.domain), request.resource, &request.action, &request.opts);
    bulk.base = changeset.clone();
    if request.atomic_changeset.is_none() {
        warn_on_aggregates(&bulk, BulkStrategy::Atomic);
    }
    let context = bulk.context(changeset.context.clone());
    let hooks =
        after_batch_hooks(&changeset, &bulk.steps, &context).map_err(AshError::framework)?;
    let resource = request.resource;
    let timeout = request.opts.timeout.or(changeset.timeout);
    let has_deadline = timeout.is_some()
        && data_layer::has_deadlines(resource)
        && !crate::process::in_transaction();
    // The records stay locked between the checks and the write.
    let checks_records = request.opts.authorize == Some(true)
        && data_layer::can_lock(resource)
        && (resource.authorizers().iter())
            .any(|authorizer| authorizer.checks_records(resource, Some(request.domain)));
    let uses_transaction = !hooks.is_empty()
        || !changeset.after_action.is_empty()
        || has_deadline
        || checks_records
        || (bulk.kind != Kind::Destroy || request.action.soft)
            && data_layer::prefer_transaction_for_atomic_updates(resource);
    let uses_transaction = uses_transaction && bulk.transaction() != BulkTransaction::None;
    let statement = Statement { request: &request, bulk: &bulk, hooks: &hooks, context: &context };

    finish_transaction(resource, &request.action, &request.opts, Nested::First, || {
        let queued = helpers::peek_queued_notifications();
        let written = if uses_transaction {
            data_layer::transaction(
                &bulk.transaction_resources(),
                timeout,
                &bulk.transaction_reason(bulk::data_layer_context(Some(&changeset))),
                || statement.run(query.clone(), changeset.clone()),
            )
        } else {
            let name = format!("{resource:?}.{}", request.action.name);
            let timeout = timeout.filter(|_| has_deadline);
            crate::process::with_deadline(timeout, &name, || {
                statement.run(query, changeset.clone())
            })
        };
        let (outcomes, notifications) = match written {
            Ok(Written::Elsewhere(result)) => return Ok(result),
            Ok(Written::Outcomes(outcomes, notifications)) => (outcomes, notifications),
            Err(halt) => {
                if !crate::process::is_rolled_back() {
                    helpers::restore_queued_notifications(queued);
                }
                (vec![Outcome::new(Err(halt.into()), changeset)], vec![])
            }
        };
        let mut collected = Collected::new(&bulk.opts);
        match results::process(&bulk, outcomes, &mut collected) {
            Err(Halt::Stop(error)) => collected.stop(error),
            Err(halt) => return Err(halt),
            Ok(()) => {}
        }
        let mut result = collected.into_atomic_result(bulk.kind, &bulk.opts);
        if let Some(later) = result.notifications.take() {
            result.notifications = Some(notifications.into_iter().chain(later).collect());
        }
        Ok(result)
    })
}

struct Statement<'a> {
    request: &'a Request,
    bulk: &'a Bulk,
    hooks: &'a Hooks,
    context: &'a Context,
}
impl Statement<'_> {
    fn updates(&self) -> bool {
        self.request.action.is_update_like()
    }
    fn crumb(&self, error: AshError) -> AshError {
        let verb = if self.updates() { "update" } else { "destroy" };
        to_error_class(error).bread_crumb(format!(
            "Returned from bulk query {verb}: {:?}.{}",
            self.bulk.resource, self.bulk.action.name
        ))
    }
    /// Errors end the transaction.
    fn fail(&self, error: AshError) -> Halt {
        let error = self.crumb(error);
        Halt::RollBack(data_layer::rollback(self.bulk.resource, error))
    }

    fn run(&self, query: Query, mut changeset: Changeset) -> Result<Written, Halt> {
        let mut query = helpers::unscope_write_read_as_of(query, changeset.as_of.as_ref());
        // An update that was upgraded still knows the record.
        let known = uses_known_data(&changeset).then(|| changeset.data_record().cloned()).flatten();
        if known.is_none() {
            changeset.data = ChangesetData::NotAvailable;
        }
        let opts = &self.request.opts;
        bulk::validate_multitenancy(self.bulk.resource, &self.bulk.action, opts)
            .map_err(|error| self.fail(error))?;

        let original = query.clone();
        query = authorize_query(query, &changeset, opts).map_err(|error| self.fail(error))?;
        match authorize_changeset(query, changeset, opts) {
            Ok(authorized) => (query, changeset) = authorized,
            Err(error) if error.has_kind(ErrorKind::InitialDataRequired) => {
                let reason = error
                    .find(ErrorKind::InitialDataRequired)
                    .and_then(|error| error.get("source"))
                    .and_then(Value::as_str)
                    .unwrap_or("authorization requires initial data")
                    .to_owned();
                return self.go_through_records(original, known, reason).map(Written::Elsewhere);
            }
            Err(error) => return Err(self.fail(error)),
        }
        let returns_records = self.bulk.returns_records()
            || self.bulk.notifies()
            || !self.hooks.is_empty()
            || !changeset.after_action.is_empty()
            || !changeset.after_transaction.is_empty();
        let (query, changeset) =
            self.finish_query(query, changeset, &original).map_err(|error| self.fail(error))?;
        if !changeset.valid {
            return Err(self.fail_transaction(writing::invalid(&changeset)));
        }
        let written = self.write(&query, &changeset, returns_records)?;
        let Some(mut records) = written.records else {
            return Ok(Written::Outcomes(vec![], vec![]));
        };
        helpers::select(&mut records, self.bulk.resource, Some(&self.bulk.action_select));
        if !self.updates() {
            records.iter_mut().for_each(|record| record.state = RecordState::Deleted);
        }
        if let (Some(known), [record]) = (&known, records.as_mut_slice()) {
            let metadata = std::mem::take(&mut record.metadata);
            record.metadata = known.metadata.clone().merge(metadata);
        }
        self.run_hooks(records, &changeset)
    }

    /// Applies everything that decides which records are written to the query.
    fn finish_query(
        &self,
        mut query: Query,
        mut changeset: Changeset,
        original: &Query,
    ) -> Result<(Query, Changeset)> {
        let opts = &self.request.opts;
        if let Some(filter) = changeset.filter.take() {
            query = query.filter(filter);
        }
        let scope = CalcScope::of(&query, opts).expand();
        query = read::add_calc_context_to_query(query, &scope)?;
        if opts.authorize == Some(true) && opts.authorize_query.unwrap_or(true) {
            query = read::authorize_related_for_bulk(query, original, opts)?;
        }
        if self.updates() {
            changeset = changeset.handle_allow_nil_atomics();
            // Validations are part of the first atomic, and run before anything else.
            let primary_key = self.bulk.resource.primary_key();
            changeset.atomics.sort_by_key(|(name, _)| !primary_key.contains(name));
        }
        let query = read::handle_multitenancy(query)?;
        match query.to_error() {
            Some(error) => Err(error),
            None => Ok((query, changeset)),
        }
    }

    fn write(
        &self,
        query: &Query,
        changeset: &Changeset,
        return_records: bool,
    ) -> Result<BulkWrite, Halt> {
        let opts = &self.request.opts;
        let calculations = self.condition_calculations(changeset).map_err(|e| self.fail(e))?;
        let tenant = opts.tenant.as_ref();
        let options = BulkUpdateOptions {
            return_records,
            action_select: self.bulk.action_select.clone(),
            calculations,
            select: opts.select.clone().unwrap_or_default(),
            tenant: tenant.map(|tenant| crate::tenant::to_tenant(tenant, self.bulk.resource)),
        };
        let data_layer_query = query.data_layer_query().map_err(|error| self.fail(error))?;
        let written = if self.updates() {
            let changed =
                changeset.context.get_atom(atom!("changed?")).is_some_and(Value::is_truthy);
            // Without changes, all atomics come from validations.
            let validates = !changeset.atomics.is_empty();
            if !changed && !validates && query.filter.is_none() && !return_records {
                return Ok(BulkWrite::default());
            }
            data_layer::update_query(data_layer_query, changeset, &options)
        } else {
            data_layer::destroy_query(data_layer_query, changeset, &options)
        };
        written.map_err(|failed| self.fail_write(failed, query))
    }
    fn fail_write(&self, failed: DlError, query: &Query) -> Halt {
        let DlError { error, no_rollback } = failed;
        // Only the authorizer can explain why a check inside of the statement failed.
        let forbidden = error.has_kind(ErrorKind::Placeholder);
        let error = crate::can::replace_placeholder(error, query);
        if no_rollback || forbidden && self.updates() {
            let error = self.crumb(error);
            // Nothing else happened yet, so it makes no difference to the caller.
            return Halt::RollBack(match no_rollback {
                true => error,
                false => data_layer::rollback(self.bulk.resource, error),
            });
        }
        self.fail_transaction(error)
    }
    /// What ends a transaction is reported without saying where it happened.
    fn fail_transaction(&self, error: AshError) -> Halt {
        if data_layer::in_transaction(self.bulk.resource) {
            let error = to_error_class(error);
            return Halt::RollBack(data_layer::rollback(self.bulk.resource, error));
        }
        Halt::RollBack(self.crumb(error))
    }
    /// Calculations that tell to which records the conditional hooks apply.
    fn condition_calculations(
        &self,
        changeset: &Changeset,
    ) -> Result<Vec<(QueryCalculation, Expr)>> {
        let conditions = self.hooks.iter().filter(|(c, _)| !matches!(c, Expr::Value(_)));
        conditions
            .map(|(condition, _)| {
                let mut calculation = QueryCalculation::from_expr(
                    hook_condition_key(condition),
                    condition.clone(),
                    Some("boolean".into()),
                    Keyword::new(),
                )?;
                calculation.context.base = self.context.clone();
                calculation.context.resource = Some(self.bulk.resource);
                calculation.context.arguments = changeset
                    .arguments
                    .iter()
                    .map(|(name, value)| (*name, value.clone()))
                    .collect();
                Ok((calculation, condition.clone()))
            })
            .collect()
    }

    fn run_hooks(&self, records: Vec<Record>, changeset: &Changeset) -> Result<Written, Halt> {
        let (mut notifications, mut errors) = (vec![], vec![]);
        let mut records = records;
        if !self.hooks.is_empty() {
            let written = records.into_iter().map(|record| (changeset.clone(), record)).collect();
            let written = after_atomic_write(
                written,
                self.hooks,
                self.context,
                &mut notifications,
                &mut errors,
            );
            check_transaction()?;
            records = written.into_iter().map(|(_, record)| record).collect();
        }
        let mut outcomes = vec![];
        let mut failed = vec![];
        let failed_outcome = |error: AshError| -> Result<Outcome, Halt> {
            let rolls_back = self.request.opts.rollback_on_error.unwrap_or(true)
                && self.bulk.transaction() != BulkTransaction::None;
            if rolls_back && data_layer::in_transaction(self.bulk.resource) {
                return Err(Halt::RollBack(data_layer::rollback(self.bulk.resource, error)));
            }
            Ok(Outcome::new(Err(error), changeset.clone()))
        };
        for error in errors {
            failed.push(failed_outcome(error)?);
        }
        for record in records {
            if changeset.after_action.is_empty() && changeset.authorize_results.is_empty() {
                outcomes.push(Outcome::new(Ok(record), changeset.clone()));
                continue;
            }
            let done = changeset.clone().run_after_actions(record, vec![]);
            check_transaction()?;
            match done {
                Ok(done) => {
                    notifications.extend(done.notifications);
                    outcomes.push(Outcome::new(Ok(done.record), changeset.clone()));
                }
                Err(error) => failed.push(failed_outcome(error)?),
            }
        }
        outcomes.extend(failed);
        Ok(Written::Outcomes(outcomes, notifications))
    }

    /// Authorization needs to see the records, so they are read and written one by one.
    fn go_through_records(
        &self,
        query: Query,
        known: Option<Record>,
        reason: String,
    ) -> Result<BulkResult, Halt> {
        let requires_data = "authorization requires initial data".to_owned();
        let allowed = self.request.opts.allow_stream_with.unwrap_or(StreamStrategy::Keyset);
        let no_strategy = |more: &[(&str, String)]| {
            let mut reasons = vec![
                ("not_atomic_batches_reason", requires_data.clone()),
                ("not_atomic_reason", requires_data.clone()),
            ];
            reasons.extend(more.iter().cloned());
            self.fail(self.request.no_matching_strategy(&reasons))
        };
        if let Err(error) = read::stream::stream_strategy(&query, None, Some(allowed)) {
            return Err(no_strategy(&[
                (
                    "not_stream_reason",
                    "could not stream the query, see message below for more".into(),
                ),
                ("footer", format!("Non stream reason:\n\n{}", error.message_text())),
            ]));
        }
        if self.updates() && !self.request.allows(BulkStrategy::Stream) {
            return Err(no_strategy(&[]));
        }
        let mut request = self.request.clone();
        request.atomic_changeset = None;
        request.not_atomic_reason = Some(reason);
        request.opts.strategy = Some(vec![BulkStrategy::Stream]);
        // The notifications are handled together with those of this statement.
        request.opts.return_notifications = Some(self.bulk.notifies());
        Ok(match known {
            Some(record) => request.run_list(std::iter::once(record)),
            None => {
                let select: Vec<&str> =
                    self.bulk.action_select.iter().map(|name| name.as_str()).collect();
                request.run_query(query.ensure_selected(&select))
            }
        })
    }
}

fn uses_known_data(changeset: &Changeset) -> bool {
    changeset
        .context
        .get_atom(atom!("data_layer"))
        .is_some_and(|context| context.field(atom!("use_atomic_update_data?")).is_truthy())
}
/// Restricts a query to the records that the actor may read.
pub(super) fn authorize_query(query: Query, changeset: &Changeset, opts: &Opts) -> Result<Query> {
    if opts.authorize != Some(true) || !opts.authorize_query.unwrap_or(true) {
        return Ok(query);
    }
    let how = ReadAuthorization {
        filter_with: opts.authorize_query_with.or(opts.authorize_with),
        no_check: true,
        atomic_changeset: Some(Box::new(changeset.clone())),
    };
    crate::can::authorize_read(query, opts.actor.as_ref(), &how)?.into_result()
}
/// Restricts a query to the records that the actor may write. Fails with `InitialDataRequired`
/// when that can only be decided for each record.
pub(super) fn authorize_changeset(
    query: Query,
    changeset: Changeset,
    opts: &Opts,
) -> Result<(Query, Changeset)> {
    if opts.authorize != Some(true) {
        return Ok((query, changeset));
    }
    let filter_with = opts.authorize_changeset_with.or(opts.authorize_with);
    let actor = opts.actor.as_ref();
    let (changeset, query) =
        crate::can::authorize_atomic(query, changeset, actor, filter_with)?.into_result()?;
    Ok((query, changeset))
}

/// Atomic strategies can only load after the records were destroyed, when aggregates can not be
/// computed any more.
pub(super) fn warn_on_aggregates(bulk: &Bulk, strategy: BulkStrategy) {
    if bulk.kind != Kind::Destroy || bulk.action.soft {
        return;
    }
    let mut load = crate::LoadStatement::new();
    if bulk.returns_records() || bulk.notifies() {
        load.extend(bulk.opts.load.clone().unwrap_or_default());
    }
    if bulk.notifies() {
        for notifier in crate::notifier::notifiers_of(bulk.resource, Some(&bulk.action)) {
            load.extend(notifier.load(bulk.resource, &bulk.action));
        }
    }
    if load.is_empty() {
        return;
    }
    let query = Query::new(bulk.resource).load(load);
    if query.aggregates.is_empty() {
        return;
    }
    let aggregates = Value::list(query.aggregates.keys().cloned());
    let strategy = match strategy {
        BulkStrategy::AtomicBatches => ":atomic_batches",
        _ => ":atomic",
    };
    log(
        LogLevel::Warn,
        &format!(
            "{:?}.{} is being bulk destroyed with the {strategy} strategy, \
             which loads {aggregates:?} after the records are destroyed, so they won't be loaded. \
             Calculations that depend on aggregates or related data will be `nil` for the same reason.\n\n\
             Use `strategy: :stream` to load them before the records are destroyed.\n",
            bulk.resource, bulk.action.name
        ),
    );
}
