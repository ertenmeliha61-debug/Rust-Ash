//! Dispatch to the data layer of a resource (`Ash.DataLayer.*`).
//!
//! The functions for writes give the data layer the tenant after [`crate::tenant::to_tenant`]. The
//! functions for optional query features leave the query alone when the data layer does not support
//! the feature.

use super::*;
use crate::error::{ErrorKind, Result};
use crate::process::TransactionMark;
use std::borrow::Cow;

// ---------------------------------------------------------------------------------- Capabilities

/// Whether the data layer of the resource supports a feature.
pub fn can(resource: Resource, feature: Feature<'_>) -> bool {
    resource.data_layer().can(resource, feature)
}
pub fn source(resource: Resource) -> String {
    resource.data_layer().source(resource)
}
/// The functions that the data layer adds to expressions.
pub fn functions(resource: Resource) -> Vec<FunctionRef> {
    resource.data_layer().functions(resource)
}
pub fn prefer_transaction(resource: Resource) -> bool {
    resource.data_layer().prefer_transaction(resource)
}
pub fn prefer_transaction_for_atomic_updates(resource: Resource) -> bool {
    resource.data_layer().prefer_transaction_for_atomic_updates(resource)
}
pub fn prefer_lateral_join_for_many_to_many(resource: Resource) -> bool {
    resource.data_layer().prefer_lateral_join_for_many_to_many()
}
pub fn data_layer_keyset_by_default(resource: Resource) -> bool {
    resource.data_layer().data_layer_keyset_by_default()
}
/// The batch size that the data layer prefers for a bulk action. An explicit `batch_size` option
/// takes precedence.
pub fn default_bulk_batch_size(resource: Resource, action: &Action) -> Option<usize> {
    resource.data_layer().default_bulk_batch_size(resource, action)
}

// ---------------------------------------------------------------------------------- Transactions

pub fn in_transaction(resource: Resource) -> bool {
    can(resource, Feature::Transact) && resource.data_layer().in_transaction(resource)
}
/// Whether a transaction can lock the records that it reads, so that nobody else changes them.
pub(crate) fn can_lock(resource: Resource) -> bool {
    can(resource, Feature::Transact) && can(resource, Feature::Lock(&LockType::ForUpdate))
}
/// Whether nothing is written any more after the timeout of a transaction.
pub(crate) fn has_deadlines(resource: Resource) -> bool {
    can(resource, Feature::Transact) && can(resource, Feature::Timeout)
}
/// Runs a call of the data layer that is not part of a transaction before the deadline of the action.
/// The data layer ends it in time when it can.
fn in_time<T>(resource: Resource, f: impl FnOnce() -> DlResult<T>) -> DlResult<T> {
    let Some(deadline) = crate::process::deadline() else { return f() };
    if deadline.remaining().is_none() {
        return Err(deadline.error().into());
    }
    if !has_deadlines(resource) || in_transaction(resource) {
        return f();
    }
    let mut f = Some(f);
    // It gets the time that is left.
    let result = transaction(&[resource], None, &TransactionReason::custom(), || {
        f.take().expect("a transaction runs its body once")()
    });
    result.map_err(|failed: DlError| match failed.error.kind() {
        ErrorKind::Timeout => deadline.error().into(),
        _ => failed,
    })
}
/// Whether [`transaction`] would start one, and not just join others or do nothing.
pub(crate) fn opens_transaction(resources: &[Resource]) -> bool {
    resources.iter().any(|resource| can(*resource, Feature::Transact) && !in_transaction(*resource))
}
/// Runs `f` in a transaction of every resource that supports it, joining open transactions.
///
/// An `Err` rolls back the transactions that were opened by this call. A transaction that was
/// joined is left to whoever opened it: use [`rollback`] to give up on all of it.
pub fn transaction<T, E>(
    resources: &[Resource],
    timeout: Option<u64>,
    reason: &TransactionReason,
    mut f: impl FnMut() -> Result<T, E>,
) -> Result<T, E>
where
    E: From<AshError> + Clone + Into<AshError>,
{
    run_transaction(resources, timeout, reason, OnError::RollBack, &mut f).unwrap_or_else(Err)
}
/// [`transaction`] with the `rollback_on_error?` option of `Ash.DataLayer.transaction/5`.
///
/// When it is true, an `Err` also rolls back the transactions that were joined. When it is false,
/// an `Err` is returned, but everything that was written is committed, unless [`rollback`] was
/// called. The default is the setting `transaction_rollback_on_error`.
pub fn transaction_with<T, E>(
    resources: &[Resource],
    timeout: Option<u64>,
    reason: &TransactionReason,
    rollback_on_error: Option<bool>,
    mut f: impl FnMut() -> Result<T, E>,
) -> Result<T, E>
where
    E: From<AshError> + Clone + Into<AshError>,
{
    let rollback_on_error =
        rollback_on_error.unwrap_or_else(|| crate::config::get().transaction_rollback_on_error);
    let on_error = if rollback_on_error { OnError::RollBackJoined } else { OnError::Commit };
    run_transaction(resources, timeout, reason, on_error, &mut f).unwrap_or_else(Err)
}
/// Gives up on the transaction that is open for a resource: whatever its body returns, it is rolled
/// back, and nothing can be read or written in it any more. Neither are transactions of other
/// resources committed that were started inside of it and are still open. Returns the error, so that
/// it can be passed on: `return Err(rollback(resource, error))`.
pub fn rollback(resource: Resource, error: impl Into<AshError>) -> AshError {
    let error = error.into();
    if in_transaction(resource) {
        resource.data_layer().rollback(resource, &error);
        crate::process::give_up_transaction(resource, &error);
    }
    error
}

#[derive(Clone, Copy, PartialEq)]
enum OnError {
    Commit,
    RollBack,
    RollBackJoined,
}
/// The outer error is that of a transaction that was rolled back, the inner result that of `f`.
fn run_transaction<T, E>(
    resources: &[Resource],
    timeout: Option<u64>,
    reason: &TransactionReason,
    on_error: OnError,
    f: &mut dyn FnMut() -> Result<T, E>,
) -> Result<Result<T, E>, E>
where
    E: From<AshError> + Clone + Into<AshError>,
{
    let Some((&resource, rest)) = resources.split_first() else {
        return Ok(f());
    };
    if !can(resource, Feature::Transact) {
        return run_transaction(rest, timeout, reason, on_error, f);
    }
    if in_transaction(resource) {
        let result = run_transaction(rest, timeout, reason, on_error, f);
        if on_error == OnError::RollBackJoined
            && let Err(error) | Ok(Err(error)) = &result
        {
            rollback(resource, error.clone().into());
        }
        return result;
    }
    let timeout = match crate::process::deadline() {
        None => timeout,
        Some(deadline) => {
            let Some(left) = deadline.remaining() else {
                return Err(deadline.error().into());
            };
            let left = u64::try_from(left.as_millis()).unwrap_or(u64::MAX).max(1);
            Some(timeout.map_or(left, |timeout| timeout.min(left)))
        }
    };
    let mark = TransactionMark::new(Some(resource));
    let writes = super::cache::Writes::collect(resource);
    let mut result = None;
    let mut commits = false;
    let outcome = resource.data_layer().transaction(
        resource,
        &mut || {
            let inner = run_transaction(rest, timeout, reason, on_error, f);
            let outcome = match (mark.outer_failure(), &inner) {
                (Some(error), _) => TransactionOutcome::Rollback(error),
                (None, Err(error)) => TransactionOutcome::Rollback(error.clone().into()),
                (None, Ok(Err(error))) if on_error != OnError::Commit => {
                    TransactionOutcome::Rollback(error.clone().into())
                }
                (None, Ok(_)) => TransactionOutcome::Commit,
            };
            commits = matches!(outcome, TransactionOutcome::Commit);
            result = Some(inner);
            outcome
        },
        timeout,
        reason,
    );
    if commits {
        // Also when it has failed: nobody knows whether a commit without an answer has happened.
        writes.committed();
    }
    match (outcome, result) {
        (Err(_), Some(Err(error))) => Err(error),
        (Err(_), Some(Ok(Err(error)))) if on_error != OnError::Commit => Err(error),
        (Err(error), _) => Err(error.into()),
        (Ok(()), Some(result)) => result,
        (Ok(()), None) => Err(AshError::framework("the transaction did not run").into()),
    }
}

// ---------------------------------------------------------------------------------- Queries

pub fn resource_to_query(resource: Resource, domain: Option<Domain>) -> DlQuery {
    resource.data_layer().resource_to_query(resource, domain)
}
pub fn transform_query(query: Query) -> Query {
    query.resource.data_layer().transform_query(query)
}
/// Applies a filter, simplifying it for data layers that only support simple filters.
pub fn filter(query: DlQuery, filter: Option<&Filter>, resource: Resource) -> DlResult<DlQuery> {
    let Some(filter) = filter.filter(|filter| !filter.is_empty()) else {
        return Ok(query);
    };
    if !can(resource, Feature::Filter) {
        return Err(AshError::unknown("Data layer does not support filtering").into());
    }
    if can(resource, Feature::BooleanFilter) {
        return resource.data_layer().filter(query, filter, resource);
    }
    let simple = Filter {
        resource,
        expression: filter.to_simple_filter()?.predicates.into_iter().reduce(Expr::and),
    };
    resource.data_layer().filter(query, &simple, resource)
}
pub fn sort(query: DlQuery, sort: &Sort, resource: Resource) -> DlResult<DlQuery> {
    if can(resource, Feature::Sort) {
        resource.data_layer().sort(query, sort, resource)
    } else {
        Ok(query)
    }
}
pub fn distinct(query: DlQuery, distinct: Option<&Sort>, resource: Resource) -> DlResult<DlQuery> {
    match distinct {
        Some(distinct) if can(resource, Feature::Distinct) => {
            resource.data_layer().distinct(query, distinct, resource)
        }
        _ => Ok(query),
    }
}
pub fn distinct_sort(query: DlQuery, sort: Option<&Sort>, resource: Resource) -> DlResult<DlQuery> {
    match sort {
        Some(sort) if can(resource, Feature::DistinctSort) => {
            resource.data_layer().distinct_sort(query, sort, resource)
        }
        _ => Ok(query),
    }
}
pub fn limit(query: DlQuery, limit: Option<usize>, resource: Resource) -> DlResult<DlQuery> {
    match limit {
        Some(limit) if can(resource, Feature::Limit) => {
            resource.data_layer().limit(query, limit, resource)
        }
        _ => Ok(query),
    }
}
pub fn offset(query: DlQuery, offset: Option<usize>, resource: Resource) -> DlResult<DlQuery> {
    match offset {
        Some(offset) if can(resource, Feature::Offset) => {
            resource.data_layer().offset(query, offset, resource)
        }
        _ => Ok(query),
    }
}
/// Selects attributes. Without a list, the ones that are selected by default.
pub fn select(query: DlQuery, select: Option<&[Atom]>, resource: Resource) -> DlResult<DlQuery> {
    if !can(resource, Feature::Select) {
        return Ok(query);
    }
    let select = match select {
        Some(select) => Cow::Borrowed(select),
        None => Cow::Owned(resource.selected_by_default_attribute_names()),
    };
    resource.data_layer().select(query, &select, resource)
}
pub fn lock(query: DlQuery, lock: Option<&LockType>, resource: Resource) -> DlResult<DlQuery> {
    match lock {
        Some(lock) => resource.data_layer().lock(query, lock, resource),
        None => Ok(query),
    }
}
pub fn set_tenant(resource: Resource, query: DlQuery, tenant: &Value) -> DlResult<DlQuery> {
    resource.data_layer().set_tenant(resource, query, tenant)
}
pub fn set_as_of(
    resource: Resource,
    query: DlQuery,
    as_of: crate::UtcDateTime,
) -> DlResult<DlQuery> {
    resource.data_layer().set_as_of(resource, query, as_of)
}
/// Gives the context of a query to the data layer. Build it with [`query_context`].
pub fn set_context(resource: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
    resource.data_layer().set_context(resource, query, context)
}
/// The context of a query as data layers see it: `private` holds the `actor`, `tenant` and
/// `authorize?` option of the read, and the instant it is made `as_of`. Data layers need them to
/// evaluate filters that read related data. A data layer that paginates by keyset itself finds the
/// `limit`, `after`, `before` and `count` of the page in `keyset_opts` under `data_layer`.
pub fn query_context(query: &Query) -> Map {
    let as_of = query.as_of.as_ref().and_then(|as_of| as_of.read_instant().ok());
    let mut private = query.private.extra.clone();
    for (name, value) in [
        ("actor", query.private.actor.clone()),
        ("tenant", query.tenant.clone()),
        ("authorize?", query.private.authorize.map(Value::Bool)),
        ("as_of", as_of.map(Value::from)),
    ] {
        if let Some(value) = value {
            private.put(name, value);
        }
    }
    let context = query.context.clone().with("private", private);
    let Some(page) = &query.private.read.keyset_opts else {
        return context;
    };
    let mut keyset_opts = Map::new();
    for (name, value) in [
        ("limit", page.limit.map(Value::from)),
        ("after", page.after.as_ref().map(Value::from)),
        ("before", page.before.as_ref().map(Value::from)),
        ("count", page.count.map(Value::from)),
    ] {
        if let Some(value) = value {
            keyset_opts.put(name, value);
        }
    }
    context.deep_merge(Map::new().with("data_layer", Map::new().with("keyset_opts", keyset_opts)))
}
pub fn combination_of(
    parts: Vec<(CombinationType, DlQuery)>,
    resource: Resource,
    domain: Option<Domain>,
) -> DlResult<DlQuery> {
    if !can(resource, Feature::Combine) {
        return Err(AshError::unknown("Data layer does not support combining queries").into());
    }
    match parts.iter().find(|(type_, _)| !can(resource, Feature::CombineType(*type_))) {
        Some((type_, _)) => Err(AshError::unknown(format!(
            "Data layer does not support combining queries with `:{}`",
            type_.as_str()
        ))
        .into()),
        None => resource.data_layer().combination_of(parts, resource, domain),
    }
}
pub fn add_aggregates(
    query: DlQuery,
    aggregates: Vec<Aggregate>,
    resource: Resource,
) -> DlResult<DlQuery> {
    if aggregates.is_empty() {
        return Ok(query);
    }
    resource.data_layer().add_aggregates(query, aggregates, resource)
}
pub fn add_calculations(
    query: DlQuery,
    calculations: Vec<(QueryCalculation, Expr)>,
    resource: Resource,
) -> DlResult<DlQuery> {
    if calculations.is_empty() {
        return Ok(query);
    }
    resource.data_layer().add_calculations(query, calculations, resource)
}
pub fn return_query(query: DlQuery, resource: Resource) -> DlResult<DlQuery> {
    resource.data_layer().return_query(query, resource)
}
pub fn run_query(query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
    in_time(resource, || resource.data_layer().run_query(query, resource))
}
/// Never requires the surrounding transaction to be rolled back.
pub fn run_aggregate_query(
    query: DlQuery,
    aggregates: &[Aggregate],
    resource: Resource,
) -> Result<Map> {
    let run = || resource.data_layer().run_aggregate_query(query, aggregates, resource);
    Ok(in_time(resource, run)?)
}
/// Never requires the surrounding transaction to be rolled back.
pub fn run_query_with_lateral_join(
    query: DlQuery,
    root_data: &[Record],
    destination_resource: Resource,
    path: &[LateralJoinLink],
) -> Result<Vec<Record>> {
    let data_layer = destination_resource.data_layer();
    Ok(in_time(destination_resource, || {
        data_layer.run_query_with_lateral_join(query, root_data, destination_resource, path)
    })?)
}
/// Never requires the surrounding transaction to be rolled back.
pub fn run_aggregate_query_with_lateral_join(
    query: DlQuery,
    aggregates: &[Aggregate],
    root_data: &[Record],
    destination_resource: Resource,
    path: &[LateralJoinLink],
) -> Result<Vec<(Value, Map)>> {
    Ok(in_time(destination_resource, || {
        destination_resource.data_layer().run_aggregate_query_with_lateral_join(
            query,
            aggregates,
            root_data,
            destination_resource,
            path,
        )
    })?)
}
/// Evaluates expressions that do not depend on any row.
pub fn calculate(resource: Resource, exprs: &[Expr], context: &Map) -> Result<Vec<Value>> {
    Ok(resource.data_layer().calculate(resource, exprs, context)?)
}

// ---------------------------------------------------------------------------------- Writes

fn with_converted_tenant(changeset: &Changeset) -> Cow<'_, Changeset> {
    if changeset.tenant == changeset.to_tenant {
        return Cow::Borrowed(changeset);
    }
    let mut changeset = changeset.clone();
    changeset.tenant = changeset.to_tenant.clone();
    Cow::Owned(changeset)
}
/// Runs a write, and tells caches about it, and whoever records.
fn write<T>(resource: Resource, f: impl FnOnce() -> DlResult<T>) -> DlResult<T> {
    in_time(resource, || {
        let result = f();
        super::cache::wrote(resource);
        if result.is_ok() {
            crate::writes::wrote(resource);
        }
        result
    })
}
pub fn create(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    let changeset = with_converted_tenant(changeset);
    write(resource, || resource.data_layer().create(resource, &changeset))
}
pub fn upsert(
    resource: Resource,
    changeset: &Changeset,
    keys: &[Atom],
    identity: Option<&Identity>,
) -> DlResult<Upserted> {
    let changeset = with_converted_tenant(changeset);
    write(resource, || resource.data_layer().upsert(resource, &changeset, keys, identity))
}
pub fn update(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    let changeset = with_converted_tenant(changeset);
    write(resource, || resource.data_layer().update(resource, &changeset))
}
pub fn destroy(resource: Resource, changeset: &Changeset) -> DlResult<()> {
    let changeset = with_converted_tenant(changeset);
    write(resource, || resource.data_layer().destroy(resource, &changeset))
}
/// The tenant is taken from the options, and must already be converted.
pub fn bulk_create(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkCreateOptions,
) -> DlResult<BulkWrite> {
    write(resource, || resource.data_layer().bulk_create(resource, changesets, options))
}
pub fn update_query(
    query: DlQuery,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = changeset.resource;
    let changeset = with_converted_tenant(changeset);
    write(resource, || resource.data_layer().update_query(query, &changeset, resource, options))
}
pub fn destroy_query(
    query: DlQuery,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = changeset.resource;
    let changeset = with_converted_tenant(changeset);
    write(resource, || resource.data_layer().destroy_query(query, &changeset, resource, options))
}
/// Updates many records, each with its own values. Records that do not exist any more are missing
/// from the result. The tenant is taken from the options, and must already be converted.
pub fn update_many(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    write(resource, || resource.data_layer().update_many(resource, changesets, options))
}
