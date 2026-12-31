//! What happens around a read: options, spans, errors, and hooks that wrap everything.

use super::{DataLayerRead, ReadOptions, ReadOutcome, handle_multitenancy, pipeline};
use crate::actions::helpers::{apply_opts_load, maybe_embedded_domain, set_context_and_get_opts};
use crate::error::{to_error_class, to_returned_error};
use crate::page::Results;
use crate::process;
use crate::query::{QueryAroundTransactionFn, QueryPhase};
use crate::resource::ActionType;
use crate::tracer::{self, SpanType, telemetry};
use crate::{Action, AshError, Domain, ErrorClass, Map, Query, Result, Subject, atom};
use std::sync::Arc;

/// Resolves the domain, the options and the action of a read.
fn resolve(
    query: Query,
    action: Option<Arc<Action>>,
    options: &mut ReadOptions,
) -> Result<(Query, Arc<Action>, Domain)> {
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let resource = query.resource;
    let domain = query
        .domain
        .or(options.opts.domain)
        .or_else(|| resource.domain())
        .or_else(|| maybe_embedded_domain(resource))
        .ok_or_else(|| AshError::framework("got a query without a domain"))?;
    let loading = options.initial_data.is_some();
    let query = if loading { query.put_context("query_for", atom!("load")) } else { query };
    let opts = std::mem::take(&mut options.opts);
    let (query, opts) = set_context_and_get_opts(Some(domain), query, opts)?;
    let mut query = apply_opts_load(query, &opts);
    query.domain = Some(domain);
    options.opts = opts;

    let action = match action.or_else(|| query.action.clone()) {
        Some(action) => action,
        None => resource.require_primary_action(ActionType::Read)?.clone(),
    };
    Ok((query, action, domain))
}

/// Prepares a read up to the query of the data layer.
pub(super) fn prepare(
    query: Query,
    action: Option<Arc<Action>>,
    mut options: ReadOptions,
) -> Result<DataLayerRead> {
    let (query, action, _) = resolve(query, action, &mut options)?;
    let subject = query.clone();
    DataLayerRead::new(query, action.clone(), &options)
        .map_err(|error| report_error(error, &subject, &action, &options))
}

pub(super) fn run(
    query: Query,
    action: Option<Arc<Action>>,
    mut options: ReadOptions,
) -> Result<(ReadOutcome, Query)> {
    let loading = options.initial_data.is_some();
    let (query, action, domain) = resolve(query, action, &mut options)?;
    let resource = query.resource;
    let tracers = if loading { vec![] } else { options.opts.tracer.clone() };
    let action_name = action.name;
    let metadata = {
        let opts = options.opts.clone();
        move || {
            Map::new()
                .with("domain", domain)
                .with("resource", resource)
                .with("resource_short_name", resource.short_name())
                .with("actor", opts.actor.clone())
                .with("tenant", opts.tenant.clone())
                .with("action", action_name)
                .with("authorize?", opts.authorize)
        }
    };
    let short_name = domain.short_name();
    let event = ["ash", short_name.as_str(), "read"];
    tracer::span(
        &tracers,
        SpanType::Action,
        || domain.span_name(resource, action_name),
        &metadata,
        || {
            let run = || {
                let run = || run_wrapped(query, action, options);
                crate::writes::while_running(resource, action_name, run)
            };
            if loading { run() } else { telemetry::span(&event, &metadata, run) }
        },
    )
}

/// Runs the read inside of the around transaction hooks.
fn run_wrapped(
    query: Query,
    action: Arc<Action>,
    options: ReadOptions,
) -> Result<(ReadOutcome, Query)> {
    if query.around_transaction.is_empty() {
        return run_reporting_errors(query, &action, options);
    }
    if let Some(error) = forbidden_before_hooks(&query, &action, &options) {
        return match super::hooks::run_after_transaction(&query, Err(error)) {
            Ok(records) => Ok((ReadOutcome::Records(records), query)),
            Err(error) => Err(report_error(error, &query, &action, &options)),
        };
    }
    let hooks = query.around_transaction.clone();
    let mut last = Wrapped { action, options, outcome: None };
    let results = run_around(query.clone(), &hooks, &mut last)?;
    let (outcome, ran) = last.outcome.unwrap_or((ReadOutcome::Records(vec![]), query));
    // The hooks have the last word on the records.
    let outcome = match (outcome, results) {
        (ReadOutcome::Unpaged { more_by_source, .. }, results) => {
            ReadOutcome::Unpaged { records: results.into_records(), more_by_source }
        }
        (_, Results::List(records)) => ReadOutcome::Records(records),
        (_, Results::Page(page)) => ReadOutcome::Page(page),
    };
    Ok((outcome, ran))
}
struct Wrapped {
    action: Arc<Action>,
    options: ReadOptions,
    outcome: Option<(ReadOutcome, Query)>,
}
fn run_around(
    mut query: Query,
    hooks: &[QueryAroundTransactionFn],
    wrapped: &mut Wrapped,
) -> Result<Results> {
    let Some((hook, rest)) = hooks.split_first() else {
        query.around_transaction.clear();
        let (outcome, ran) = run_reporting_errors(query, &wrapped.action, wrapped.options.clone())?;
        let results = match &outcome {
            ReadOutcome::Page(page) => Results::Page(page.clone()),
            outcome => Results::List(outcome.clone().into_records()),
        };
        wrapped.outcome = Some((outcome, ran));
        return Ok(results);
    };
    query.phase = QueryPhase::Preparing;
    hook(query, &mut |query| run_around(query, rest, wrapped))
}

/// An around hook wraps the authorization of the read too. So that it does not run for a read that
/// policies forbid outright, such a read is refused before. The hooks of a query that was not
/// built for the action are the caller's own, and nothing is known about their authorization yet.
fn forbidden_before_hooks(
    query: &Query,
    action: &Action,
    options: &ReadOptions,
) -> Option<AshError> {
    if query.validated_for_action != Some(action.name) || options.unsafe_no_authorize {
        return None;
    }
    let query = handle_multitenancy(query.clone()).ok()?;
    let error = to_error_class(super::authorize::authorize_query(query, &options.opts).err()?);
    (error.class() == ErrorClass::Forbidden).then_some(error)
}

fn run_reporting_errors(
    query: Query,
    action: &Arc<Action>,
    options: ReadOptions,
) -> Result<(ReadOutcome, Query)> {
    let subject = query.clone();
    let settings = ReadOptions { opts: options.opts.clone(), ..Default::default() };
    let max_concurrency = options.opts.max_concurrency;
    process::limited(max_concurrency, || pipeline::run(query, action.clone(), options))
        .map_err(|error| report_error(error, &subject, action, &settings))
}
fn report_error(
    error: AshError,
    query: &Query,
    action: &Action,
    options: &ReadOptions,
) -> AshError {
    let crumb = format!("Error returned from: {:?}.{}", query.resource, action.name);
    let error = match error.data().subject.as_deref() {
        // What a hook of the read did failed.
        Some(Subject::Changeset(_) | Subject::ActionInput(_)) => to_error_class(error),
        _ => crate::error::to_error_class_for(error, query.clone().into()),
    };
    let error = to_returned_error(error).bread_crumb(crumb);
    for tracer in &options.opts.tracer {
        tracer.set_handled_error(&error);
    }
    error
}
