//! The steps of a read, in order.

use super::authorize::{
    DataLayerCalculations, authorize_aggregate_on, authorize_calculations, authorize_query,
    authorize_related,
};
use super::calculations::dependencies::{is_dependency, remove_dependencies};
use super::calculations::forbidden::deselect_forbidden_fields;
use super::calculations::requirements::{Split, split_and_load};
use super::calculations::run as run_calculations;
use super::fields::{Attached, cleanup_nested, load_through};
use super::hooks::{
    in_transaction, run_after_action, run_after_transaction, run_authorize_results,
    run_before_action, run_before_transaction,
};
use super::hydrate::{
    hydrate_calculations, hydrate_combinations, hydrate_sorts, validate_sort_input,
};
use super::pagination::{
    Count, add_keysets, add_relationship_counts, clamp_page_limit, drop_extra, is_paginated,
    load_sort_for_keysets, page_opts, paginate, to_page, total_count,
};
use super::scope::{
    CalcScope, add_calc_context, add_calc_context_to_filter, add_calc_context_to_query,
    add_calc_context_to_sorts, is_internal, with_expression,
};
use super::{ReadOptions, ReadOutcome, handle_multitenancy, relationships};
use crate::actions::helpers::{
    decide_visibility, is_selected, load_runtime_types, notify_or_store, restrict_field_access,
    select,
};
use crate::can::{add_field_level_auth, pkey_filter, replace_placeholder};
use crate::config::LogLevel;
use crate::data_layer::cache::FinalRead;
use crate::data_layer::{self, DlError, DlQuery};
use crate::filter::authorization::{AuthorizationScope, RelationshipFilters, relationship_filters};
use crate::notifier::Notification;
use crate::page::binding::Origins;
use crate::query::{DataLayerQueryOpts, QueryCalculation, QueryPhase};
use crate::resource::{Action, ActionType, Manual};
use crate::{
    AshError, Atom, ErrorKind, Expr, Map, Opts, Query, Record, Resource, Result, Value, atom,
};
use std::collections::HashSet;
use std::sync::Arc;

/// The query of a read after everything it needs was added to it.
#[derive(Clone)]
pub(super) struct Plan {
    pub query: Query,
    /// The query as it was asked for, before anything was added for calculations.
    pub requested: Query,
    /// The calculations that run in memory.
    pub at_runtime: Vec<QueryCalculation>,
    /// The calculations that the data layer does.
    pub in_query: Vec<QueryCalculation>,
    /// Attributes that are needed to load relationships.
    pub source_fields: Vec<Atom>,
    pub opts: Opts,
    pub skip_pagination: bool,
    pub missing_primary_keys: bool,
}
/// A read right before the data layer runs it.
#[derive(Clone)]
pub(super) struct Prepared {
    pub query: Query,
    pub data_layer_query: DlQuery,
    pub at_runtime: Vec<QueryCalculation>,
    pub in_query: Vec<QueryCalculation>,
    /// The notifications of the before action hooks.
    pub notifications: Vec<Notification>,
    pub skip_pagination: bool,
    /// What the data layer calculates, if the resource has a cache, which needs to know.
    pub calculations: Option<DataLayerCalculations>,
}
/// What came back from the data layer.
pub(super) struct Loaded {
    pub records: Vec<Record>,
    pub count: Option<usize>,
    pub at_runtime: Vec<QueryCalculation>,
    pub in_query: Vec<QueryCalculation>,
    /// The query that ran.
    pub query: Query,
}

/// Adds everything to a query that it needs, and decides which calculations the data layer does.
pub(super) fn plan(mut query: Query, action: Arc<Action>, options: &ReadOptions) -> Result<Plan> {
    let ReadOptions { initial_data, skip_pagination, unsafe_no_authorize, .. } = options;
    let mut opts = options.opts.clone();
    if *unsafe_no_authorize {
        query.private.authorize = Some(false);
        opts.authorize = Some(false);
    }
    let resource = query.resource;
    let action = query.action.clone().unwrap_or(action);
    let mut query = if action.type_ == ActionType::Read {
        for_read(query, &action, Map::new(), &opts, initial_data.is_some())
    } else {
        query
    };
    if query.action.is_none() {
        query.action = Some(action.clone());
    }
    let requested = query.clone();
    let query_scope = |query: &Query, opts: &Opts| CalcScope::of(query, opts);

    let related = query.private.accessing_from.is_some();
    let page = match opts.page.take() {
        _ if *skip_pagination => None,
        Some(page) => page_opts(&action, Some(page), related),
        None => page_opts(&action, query.page.clone(), related),
    };
    query.page = clamp_page_limit(page, &action, &query);
    if initial_data.is_none() {
        let page = query.page.clone();
        let scope = query_scope(&query, &opts);
        query = load_sort_for_keysets(query, page.as_ref(), &scope);
    }
    // What records are sorted by is on them as well, so it has to be hidden like everything else.
    if opts.authorize == Some(true) {
        query = add_field_level_auth(query, opts.actor.as_ref());
    }
    let selected = query.select.clone();
    query.timeout = opts
        .timeout
        .or(query.timeout)
        .or(action.timeout)
        .or(query.domain.and_then(|d| d.dsl.timeout));
    query = add_calc_context_to_query(query.clone(), &query_scope(&query, &opts))?;
    query = add_relationship_counts(query);

    let primary_key = resource.primary_key();
    let missing_primary_keys = primary_key.is_empty()
        || initial_data.iter().flatten().any(|r| primary_key.iter().any(|k| r.value(*k).is_nil()));
    let reuse_values = opts.reuse_values == Some(true);
    let lazy = opts.lazy == Some(true);
    if let (true, Some(records)) = (lazy, initial_data) {
        unload_loaded(&mut query, records);
    }

    let mut split = split_and_load(
        query,
        missing_primary_keys,
        initial_data.as_deref(),
        reuse_values,
        opts.authorize == Some(true),
    )?;
    // Records that are loaded on only get what was asked for. Upstream hides the attributes that are
    // not selected by default, unless the query says what to select.
    let hides = selected.is_none() || !crate::config::get().show_hidden_dependencies;
    if initial_data.is_none() && !resource.authorizers().is_empty() && hides {
        if opts.authorize == Some(true) {
            split = hide_dependencies(split, selected, missing_primary_keys, &opts)?;
        } else if let Some(actor) = split.query.private.read.hides_dependencies_from.clone() {
            // Somebody else authorized the query for this actor.
            let opts = Opts { actor: Some(actor), authorize: Some(true), ..opts.clone() };
            split = hide_dependencies(split, selected, missing_primary_keys, &opts)?;
        }
    }
    let Split { mut query, mut at_runtime, mut in_query } = split;
    query = add_calc_context_to_query(query.clone(), &query_scope(&query, &opts))?;
    let scope = query_scope(&query, &opts);
    for calculation in at_runtime.iter_mut().chain(&mut in_query) {
        *calculation = add_calc_context(calculation.clone(), &scope);
    }

    let mut source_fields = source_fields(&query, initial_data.as_deref().filter(|_| lazy));
    if let Some(records) = initial_data {
        let selected = query.select.take().unwrap_or_default();
        source_fields.extend(selected);
        if reuse_values {
            source_fields.retain(|f| !records.iter().all(|record| is_selected(record, *f, false)));
        }
        dedup(&mut source_fields);
        query.select = Some(std::mem::take(&mut source_fields));
    } else {
        query = query.ensure_selected_fields(&source_fields);
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }

    Ok(Plan {
        query,
        requested,
        at_runtime,
        in_query,
        source_fields,
        opts,
        skip_pagination: *skip_pagination,
        missing_primary_keys,
    })
}

/// The attributes that calculations and relationships need stay on the records. This finds out on
/// which ones the actor may see them, like for the ones in `selected`, which are asked for.
fn hide_dependencies(
    mut split: Split,
    selected: Option<Vec<Atom>>,
    missing_primary_keys: bool,
    opts: &Opts,
) -> Result<Split> {
    let resource = split.query.resource;
    let mut known = selected.unwrap_or_else(|| resource.selected_by_default_attribute_names());
    known.extend(resource.primary_key());
    loop {
        let mut added = split.query.select.clone().unwrap_or_default();
        added.extend(source_fields(&split.query, None));
        added.retain(|name| !known.contains(name));
        if added.is_empty() {
            return Ok(split);
        }
        dedup(&mut added);
        known.extend(&added);

        let mut checked = split.query.clone();
        checked.select = Some(added);
        checked.load.clear();
        checked.load_through = Default::default();
        checked.aggregates.clear();
        let all = std::mem::take(&mut checked.calculations);
        let mut checked = add_field_level_auth(checked, opts.actor.as_ref());
        if let Some(error) = checked.to_error() {
            return Err(error);
        }
        let scope = CalcScope::of(&split.query, opts);
        for calculation in checked.calculations.values_mut() {
            *calculation = add_calc_context(calculation.clone(), &scope);
        }
        split.query.calculations = checked.calculations;
        // What these need is checked as well.
        let mut more = split_and_load(split.query, missing_primary_keys, None, false, true)?;
        let own = std::mem::replace(&mut more.query.calculations, all);
        more.query.calculations.extend(own);
        split.query = more.query;
        split.at_runtime.extend(more.at_runtime);
        split.in_query.extend(more.in_query);
    }
}

pub(super) fn run(
    query: Query,
    action: Arc<Action>,
    options: ReadOptions,
) -> Result<(ReadOutcome, Query)> {
    let plan = plan(query, action, &options)?;
    let loaded = match &options.initial_data {
        Some(records) => load_on(records.clone(), plan.clone())?,
        None => read(plan.clone())?,
    };
    let (count, ran) = (loaded.count, loaded.query.clone());
    let (records, mut query) = finish(loaded, &plan, options.initial_data)?;

    let action = query.action.clone().expect("the query was built for an action");
    let outcome = if !is_paginated(&query, &action, plan.skip_pagination) {
        ReadOutcome::Records(records)
    } else if options.return_unpaged {
        let more = ran.private.read.more_by_source.clone().unwrap_or_default();
        ReadOutcome::Unpaged { records, more_by_source: Arc::unwrap_or_clone(more) }
    } else {
        let page = to_page(records, &action, count, &query, &ran, &plan.opts)?;
        ReadOutcome::Page(Box::new(page))
    };
    query.private.read.last_position = ran.private.read.last_position;
    Ok((outcome, query))
}

/// Everything that happens to records after the data layer returned them, except for pages. Returns
/// `initial_data` with what was loaded, if there is some.
pub(super) fn finish(
    loaded: Loaded,
    plan: &Plan,
    initial_data: Option<Vec<Record>>,
) -> Result<(Vec<Record>, Query)> {
    let Loaded { mut records, at_runtime, in_query, query: ran, .. } = loaded;
    let mut query = plan.query.clone();
    // Hooks may have changed what is shared with nested actions.
    if let Some(shared) = ran.context.get_atom(atom!("shared")) {
        query = query.set_context(Map::new().with(atom!("shared"), shared.clone()));
    }
    add_read_metadata(&mut records, &ran);
    let records = finish_records(records, &query, &ran, &at_runtime, &in_query, &plan.opts)?;
    let records = decide_visibility(records, &query, &plan.opts)?;
    let mut records = restrict_field_access(records, &query);
    add_read_metadata(&mut records, &ran);
    let records = match initial_data {
        Some(mut data) => {
            let attached = Attached::of(&plan.requested, &query, true);
            attached.attach(query.resource, &records, &mut data, plan.missing_primary_keys);
            data
        }
        None => records,
    };
    let records = cleanup_nested(records, &query);
    Ok((remove_dependencies(records, &query, &plan.requested), query))
}

/// Loads everything on records that the data layer does not: on the values of attributes and
/// calculations, relationships, and calculations in memory.
fn finish_records(
    records: Vec<Record>,
    query: &Query,
    ran: &Query,
    at_runtime: &[QueryCalculation],
    in_query: &[QueryCalculation],
    opts: &Opts,
) -> Result<Vec<Record>> {
    let records = load_through(records, ran, in_query, true, opts)?;
    let records = load_relationships(records, query, opts)?;
    let mut remaining = at_runtime.to_vec();
    let records = run_calculations(
        records,
        query,
        at_runtime,
        in_query,
        opts,
        &mut |records, calculation| {
            remaining.retain(|other| other.name != calculation.name);
            load_through(records, query, std::slice::from_ref(calculation), false, opts)
        },
    )?;
    load_through(records, query, &remaining, false, opts)
}

fn load_relationships(records: Vec<Record>, query: &Query, opts: &Opts) -> Result<Vec<Record>> {
    if query.load.is_empty() || records.is_empty() {
        return Ok(records);
    }
    let lazy = opts.lazy == Some(true);
    if let Some(Manual::Read(manual)) = query.action.as_ref().and_then(|a| a.manual.as_ref())
        && let Some(result) =
            manual.load_relationships(query, records.clone(), &query.build_context(), lazy)
    {
        return Ok(result?.records);
    }
    relationships::load(records, query, lazy, opts.reuse_values == Some(true), opts.max_concurrency)
}

/// Builds the query for the action, unless that was already done. What the caller asked to load
/// wins over what the action loads.
pub(super) fn for_read(
    query: Query,
    action: &Action,
    args: Map,
    opts: &Opts,
    loading: bool,
) -> Query {
    if query.validated_for_action == Some(action.name) {
        return query;
    }
    let load = query.load.clone();
    let aggregates = query.aggregates.clone();
    let calculations = query.calculations.clone();
    let through = query.load_through.clone();
    let mut read_opts = Opts::new();
    read_opts.domain = opts.domain;
    read_opts.actor = opts.actor.clone();
    read_opts.authorize = opts.authorize;
    read_opts.timeout = opts.timeout;
    read_opts.tenant = opts.tenant.clone();
    read_opts.tracer = opts.tracer.clone();
    let mut query = query.for_read(action.name, args, read_opts);
    if loading && !crate::config::get().keep_read_action_loads_when_loading {
        query.load = load;
        query.aggregates = aggregates;
        query.calculations = calculations;
        query.load_through = through;
    } else {
        query.load.extend(load);
        query.aggregates.extend(aggregates);
        query.calculations.extend(calculations);
        query.load_through.attribute.extend(through.attribute);
        query.load_through.calculation.extend(through.calculation);
        query.load_through.aggregate.extend(through.aggregate);
    }
    query
}

/// Drops the calculations and aggregates that all records have already.
fn unload_loaded(query: &mut Query, records: &[Record]) {
    let is_loaded = |name: &Value, load: Option<Atom>, map: fn(&Record) -> &Map| {
        records.iter().all(|record| {
            let value = match load {
                Some(field) => record.get(field),
                None => map(record).get(name),
            };
            value.is_some_and(|value| !value.is_not_loaded())
        })
    };
    query.calculations.retain(|key, calculation| {
        is_dependency(key) || !is_loaded(&calculation.name, calculation.load, |r| &r.calculations)
    });
    query
        .aggregates
        .retain(|_, aggregate| !is_loaded(&aggregate.name, aggregate.load, |r| &r.aggregates));
    let (calculations, aggregates) = (&query.calculations, &query.aggregates);
    query.load_through.calculation.retain(|name, _| calculations.contains_key(name));
    query.load_through.aggregate.retain(|name, _| aggregates.contains_key(name));
}

/// The attributes that are needed to load the relationships of a query.
fn source_fields(query: &Query, lazy_for: Option<&[Record]>) -> Vec<Atom> {
    let resource = query.resource;
    let mut fields = vec![];
    for name in query.load.keys() {
        let loaded = |record: &Record| record.get(*name).is_some_and(|v| !v.is_not_loaded());
        if lazy_for.is_some_and(|records| records.iter().any(loaded)) {
            continue;
        }
        let Some(relationship) = resource.relationship(*name) else { continue };
        match &relationship.manual {
            Some(manual) => {
                fields.extend(manual.select().unwrap_or_else(|| resource.attribute_names()))
            }
            None if relationship.no_attributes => {}
            None => fields.push(relationship.source_attribute()),
        }
    }
    dedup(&mut fields);
    fields
}

fn dedup(names: &mut Vec<Atom>) {
    let mut seen = HashSet::new();
    names.retain(|name| seen.insert(*name));
}

/// Remembers the tenant and instant of the read in the metadata of the records, for later loads.
pub(super) fn add_read_metadata(records: &mut [Record], query: &Query) {
    let resource = query.resource;
    let tenant =
        resource.multitenancy_strategy().map(|_| query.tenant.clone().unwrap_or(Value::Nil));
    let as_of = query.as_of.clone().filter(|_| resource.is_temporal()).map(Value::from);
    for (key, value) in [(atom!("tenant"), tenant), (atom!("as_of"), as_of)] {
        let Some(value) = value else { continue };
        for record in records.iter_mut() {
            record.metadata.0.entry(Value::Atom(key)).or_insert_with(|| value.clone());
        }
    }
}

// --------------------------------------------------------------------------- Reading new records

pub(super) fn invalid(query: &Query, error: AshError) -> AshError {
    let error = replace_placeholder(error, query);
    if error.is_class() {
        return error;
    }
    query.clone().add_error(error.clone()).to_error().unwrap_or(error)
}

fn read(mut plan: Plan) -> Result<Loaded> {
    let failed = |plan: Plan, error: AshError| {
        let error = invalid(&plan.query, error);
        let records = run_after_transaction(&plan.query, Err(error))?;
        Ok(Loaded {
            records,
            count: None,
            at_runtime: plan.at_runtime,
            in_query: plan.in_query,
            query: plan.query,
        })
    };
    let original = match prepare(&plan) {
        Ok((query, original)) => {
            plan.query = query;
            original
        }
        Err(error) => return failed(plan, error),
    };
    if !plan.query.before_transaction.is_empty() {
        match run_before_transaction(plan.query.clone()) {
            Ok(query) => plan.query = query,
            Err(error) => return failed(plan, error),
        }
        let scope = CalcScope::of(&plan.query, &plan.opts);
        plan.query = add_calc_context_to_query(plan.query, &scope)?;
        for calculation in plan.at_runtime.iter_mut().chain(&mut plan.in_query) {
            *calculation = add_calc_context(calculation.clone(), &scope);
        }
    }

    let (query, opts) = (plan.query.clone(), plan.opts.clone());
    in_transaction(&query, &opts, move |send| {
        let mut ran = plan.query.clone();
        match read_from_data_layer(plan.clone(), &original, send, &mut ran) {
            Ok(mut loaded) => {
                loaded.records = run_after_transaction(&loaded.query, Ok(loaded.records))?;
                Ok(loaded)
            }
            Err(error) => {
                let records = run_after_transaction(&ran, Err(invalid(&ran, error)))?;
                Ok(Loaded {
                    records,
                    count: None,
                    at_runtime: plan.at_runtime.clone(),
                    in_query: plan.in_query.clone(),
                    query: ran,
                })
            }
        }
    })
}

/// Restricts the query to the tenant and to what the actor may see. Also returns the query as it
/// was before it was authorized.
pub(super) fn prepare(plan: &Plan) -> Result<(Query, Query)> {
    let mut query = handle_multitenancy(plan.query.clone())?;
    if query.select.is_none() {
        query.select = Some(query.resource.selected_by_default_attribute_names());
    }
    let original = query.clone();
    validate_sort_input(&query, &CalcScope::of(&query, &plan.opts))?;
    let mut query = authorize_query(query, &plan.opts)?;
    let scope = CalcScope::of(&query, &plan.opts);
    add_calc_context_to_sorts(&mut query, &scope.clone().expand())?;
    query.filter = query.filter.map(|f| add_calc_context_to_filter(&f, &scope)).transpose()?;
    Origins::remember(&original, &mut query);
    Ok((query, original))
}

/// Everything from the before action hooks to the after action hooks. `ran` is kept up to date with
/// the query, so that hooks and errors see the latest one when something fails.
fn read_from_data_layer(
    plan: Plan,
    original: &Query,
    send: bool,
    ran: &mut Query,
) -> Result<Loaded> {
    let opts = plan.opts.clone();
    let (prepared, count) = prepare_for_data_layer(plan, original, send, ran)?;
    let count = count.start(&opts);
    let mut loaded = run_or_use_cache(prepared, send, ran)?;
    let timeout = loaded.query.timeout;
    let action = loaded.query.action.as_ref().map(|action| action.name);
    let name = format!("{:?}.{}", loaded.query.resource, action.unwrap_or(atom!("read")));
    loaded.count = count.wait(timeout, &name)?;
    Ok(loaded)
}

/// Authorizes everything that the query uses, runs the before action hooks and applies the page.
pub(super) fn prepare_for_data_layer(
    plan: Plan,
    original: &Query,
    send: bool,
    ran: &mut Query,
) -> Result<(Prepared, Count)> {
    let Plan { query, at_runtime, in_query, source_fields, opts, skip_pagination, .. } = plan;
    let action = query.action.clone().expect("the query was built for an action");
    let unpaginated = query.clone();
    let (query, at_runtime, in_query) =
        deselect_forbidden_fields(query, at_runtime, in_query, &source_fields);

    let scope = CalcScope::of(&query, &opts);
    let calculations = hydrate_calculations(&query, &in_query, &scope)?;
    let query = hydrate_aggregates(query)?;
    let query = hydrate_sorts(query, &scope)?;
    let query = hydrate_combinations(query, &scope)?;
    let (mut query, calculations, _) = authorize_related(query, original, calculations, &opts)?;
    Origins::remember(&unpaginated, &mut query);
    query.calculations.clear();

    let (query, notifications) = run_before_action(query);
    *ran = query.clone();
    if let Some(error) = query.to_error() {
        notify_or_store(notifications, send);
        return Err(error);
    }
    let count = total_count(&query, &unpaginated);
    let mut query = paginate(query, &action, skip_pagination)?;
    validate_combinations(&query, &at_runtime)?;
    let for_cache = data_layer::cache::of(query.resource).map(|_| calculations.clone());
    let data_layer_query = query.data_layer_query_with(DataLayerQueryOpts {
        calculations,
        runs_authorize_results: true,
        ..Default::default()
    })?;
    query.phase = QueryPhase::Executing;
    *ran = query.clone();
    let prepared = Prepared {
        query,
        data_layer_query,
        at_runtime,
        in_query,
        notifications,
        skip_pagination,
        calculations: for_cache,
    };
    Ok((prepared, count))
}
/// Runs the query of the data layer, which may have been changed, and the after action hooks.
pub(super) fn run_in_data_layer(prepared: Prepared, send: bool, ran: &mut Query) -> Result<Loaded> {
    run_or_use_cache(Prepared { calculations: None, ..prepared }, send, ran)
}
fn run_or_use_cache(prepared: Prepared, send: bool, ran: &mut Query) -> Result<Loaded> {
    let Prepared {
        mut query,
        data_layer_query,
        at_runtime,
        in_query,
        mut notifications,
        skip_pagination,
        calculations,
    } = prepared;
    let records = run_query(&mut query, data_layer_query, true, calculations.as_deref())
        .map_err(|error| roll_back(query.resource, error))?;
    if query.action.as_ref().is_some_and(|action| action.get) && records.len() > 1 {
        return Err(AshError::new(ErrorKind::MultipleResults)
            .with("count", records.len())
            .with("at_least?", true)
            .with("query", format!("{query:?}")));
    }
    let mut records = drop_extra(&mut query, records, skip_pagination);
    add_keysets(&mut query, &mut records)?;
    crate::sort::runtime::forget_sort_values(&mut records);
    *ran = query.clone();
    let records = run_authorize_results(&query, records)?;
    let (records, after) = run_after_action(&query, records)?;
    notifications.extend(after);
    notify_or_store(notifications, send);
    Ok(Loaded { records, count: None, at_runtime, in_query, query })
}

/// Fills in the templates of the filters of aggregates, and resolves their sorts and fields.
fn hydrate_aggregates(mut query: Query) -> Result<Query> {
    let can_calculate = data_layer::can(query.resource, data_layer::Feature::ExpressionCalculation);
    let scope = CalcScope {
        actor: query.private.actor.clone(),
        authorize: query.private.authorize == Some(true),
        tenant: query.to_tenant.clone(),
        tracer: query.private.tracer.clone(),
        domain: query.domain,
        parent_stack: super::parent_stack(&query),
        source_context: query.context.clone(),
        internal: is_internal(&query),
        ..Default::default()
    };
    let tenant = query.tenant.clone();
    for aggregate in query.aggregates.values_mut() {
        let Some(mut inner) = aggregate.query.take() else { continue };
        if let Some(filter) = &mut inner.filter
            && let Some(expr) = &filter.expression
        {
            filter.expression = Some(scope.fill(expr, &Map::new())?);
        }
        let sort_scope = CalcScope { tenant: tenant.clone(), ..scope.clone() };
        let inner = hydrate_sorts(*inner, &sort_scope)?;
        if let Some(crate::expr::RefField::Calculation(calculation)) = &aggregate.field
            && calculation.module.has_expression()
            && can_calculate
        {
            let expr = calculation.module.expression(&calculation.context);
            let expr = scope.fill(&expr, &calculation.context.arguments)?;
            let expr = scope.hydrate(&expr, inner.resource)?;
            let (calculation, expr) = super::related_authorization::authorize_calculation(
                (**calculation).clone(),
                expr,
                inner.resource,
                &scope.parent_stack,
                scope.domain,
            )?;
            let calculation = with_expression(calculation, expr);
            aggregate.field = Some(crate::expr::RefField::Calculation(Arc::new(calculation)));
        }
        aggregate.query = Some(Box::new(inner));
    }
    Ok(query)
}

fn validate_combinations(query: &Query, at_runtime: &[QueryCalculation]) -> Result<()> {
    let Some(first) = query.combination_of.first() else { return Ok(()) };
    if first.type_ != crate::query::CombinationType::Base {
        return Err(AshError::unknown(
            "Invalid combinations. The first combination must have type `:base`.",
        ));
    }
    let default_select = query.resource.selected_by_default_attribute_names();
    let mut fieldsets = query.combination_of.iter().map(|combination| {
        let mut fields = combination.select.clone().unwrap_or_else(|| default_select.clone());
        fields.extend(combination.calculations.keys());
        fields.sort();
        fields.dedup();
        fields
    });
    let fieldset = fieldsets.next().unwrap_or_default();
    if fieldsets.any(|other| other != fieldset) {
        return Err(AshError::unknown(format!(
            "Invalid combinations. All fieldsets must be the same, got the following:\n\n{:?}\n",
            query.combination_of
        )));
    }
    let has = |fields: &[Atom]| fields.iter().all(|field| fieldset.contains(field));
    if has(query.select.as_deref().unwrap_or(&default_select))
        || (at_runtime.is_empty() && query.load.is_empty())
        || has(query.resource.primary_key())
    {
        return Ok(());
    }
    Err(AshError::unknown(
        "When runtime calculations, loads, or more attributes in the parent select but not the \
         combination fieldsets are present, all fieldsets must contain the primary key of the \
         resource.",
    ))
}

/// An error of a read does not end the transaction around it, unless the data layer has already given it
/// up.
fn roll_back(resource: Resource, error: DlError) -> AshError {
    match resource.data_layer().transaction_failure(resource) {
        Some(_) => data_layer::rollback(resource, error.error),
        None => error.error,
    }
}

fn run_query(
    query: &mut Query,
    data_layer_query: DlQuery,
    attributes: bool,
    for_cache: Option<&[(QueryCalculation, Expr)]>,
) -> Result<Vec<Record>, DlError> {
    let resource = query.resource;
    let is_manual =
        matches!(query.action.as_ref().and_then(|a| a.manual.as_ref()), Some(Manual::Read(_)));
    let has_result = query.private.read.result.is_some();
    if (has_result || !is_manual || query.private.read.lateral_join.is_some())
        && (query.limit == Some(0) || query.filter.as_ref().is_some_and(|f| f.is_false()))
    {
        if query.limit != Some(0) {
            crate::config::log(
                LogLevel::Debug,
                &format!(
                    "{resource:?}.{}: skipped query run due to filter being false",
                    query.action.as_ref().map_or("", |a| a.name.as_str())
                ),
            );
        }
        return Ok(vec![]);
    }
    let mut records = if let Some(result) = query.private.read.result.take() {
        let mut records = result?;
        select(&mut records, resource, query.select.as_deref());
        let records = load_runtime_types(records, query, attributes)?;
        let mut opts = Opts::new();
        opts.domain = query.domain;
        opts.reuse_values = Some(true);
        return Ok(crate::load_query(records, query.clone(), opts)?);
    } else if let Some(join) = &query.private.read.lateral_join {
        data_layer::run_query_with_lateral_join(
            data_layer_query,
            &join.root_data,
            resource,
            &join.path,
        )?
    } else if let Some(Manual::Read(manual)) = query.action.as_ref().and_then(|a| a.manual.clone())
    {
        let result = manual.read(query, data_layer_query, &query.build_context())?;
        if let Some(count) = result.full_count {
            query.context.put(atom!("full_count"), count);
        }
        result.records
    } else {
        let run = || data_layer::run_query(data_layer_query, resource);
        match (data_layer::cache::of(resource), for_cache) {
            (Some(cache), Some(calculations)) => {
                cache.read(FinalRead { query, calculations }, Box::new(run))?
            }
            _ => run()?,
        }
    };
    select(&mut records, resource, query.select.as_deref());
    Ok(load_runtime_types(records, query, attributes)?)
}

// ------------------------------------------------------------------------- Loading on records

fn load_on(records: Vec<Record>, plan: Plan) -> Result<Loaded> {
    let Plan { query, at_runtime, in_query, opts, missing_primary_keys, .. } = plan;
    let resource = query.resource;
    let mut reselect: Vec<Atom> = query.select.clone().unwrap_or_default();
    reselect.retain(|name| !resource.primary_key().contains(name));
    if opts.reuse_values == Some(true) && !missing_primary_keys {
        // What is hidden on a record is read again when a relationship or calculation needs it.
        reselect.retain(|name| !records.iter().all(|record| is_selected(record, *name, false)));
    }
    let (query, at_runtime, in_query) = deselect_forbidden_fields(query, at_runtime, in_query, &[]);
    if missing_primary_keys
        || (reselect.is_empty() && query.aggregates.is_empty() && in_query.is_empty())
    {
        return Ok(Loaded { records, count: None, at_runtime, in_query, query });
    }
    reselect_and_load(records, query, &reselect, at_runtime, in_query, &opts)
}

/// Reads what is missing on records from the data layer.
fn reselect_and_load(
    mut records: Vec<Record>,
    query: Query,
    reselect: &[Atom],
    at_runtime: Vec<QueryCalculation>,
    in_query: Vec<QueryCalculation>,
    opts: &Opts,
) -> Result<Loaded> {
    let mut query = query;
    query.filter = None;
    query.sort.clear();
    query.sort_input_indices.clear();
    query.limit = None;
    query.offset = 0;
    query.distinct = None;
    query.calculations = in_query
        .iter()
        .map(|calculation| (calculation.name.clone(), calculation.clone()))
        .collect();
    query.select = Some(resource_fields(query.resource, reselect));
    query = crate::data_layer::simple::set_data(query, records.clone());
    query = query.clone().filter(pkey_filter(&records, query.resource.primary_key()));
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let query = handle_multitenancy(query)?;
    let scope = CalcScope::of(&query, opts);
    let mut calculations = hydrate_calculations(&query, &in_query, &scope)?;
    let mut query = hydrate_aggregates(query)?;
    if scope.authorize {
        let mut unfiltered = query.clone();
        unfiltered.filter = None;
        let filters = relationship_filters(
            &unfiltered,
            &super::authorize::used_aggregates(&query, &calculations, None, &scope),
            &AuthorizationScope {
                domain: scope.domain,
                actor: scope.actor.clone(),
                tenant: scope.tenant.clone(),
            },
            RelationshipFilters::default(),
        )?;
        authorize_calculations(&mut calculations, query.resource, &filters, &scope)?;
        for aggregate in query.aggregates.values_mut() {
            authorize_aggregate_on(aggregate, query.resource, &filters, &scope)?;
        }
    }
    let data_layer_query = query.data_layer_query_with(DataLayerQueryOpts {
        calculations: calculations.clone(),
        runs_authorize_results: true,
        ..Default::default()
    })?;
    let results = run_query(&mut query, data_layer_query, true, None)
        .map_err(|error| roll_back(query.resource, error))?;

    let attached = Attached::of(&query, &query, false);
    let missing = attached.attach(query.resource, &results, &mut records, false);
    let records = cleanup_nested(records, &query);
    let records = calculate_for_missing(records, &missing, &query, calculations, opts)?;
    Ok(Loaded { records, count: None, at_runtime, in_query, query })
}
/// The attributes to select, with the ones that are always selected.
fn resource_fields(resource: Resource, names: &[Atom]) -> Vec<Atom> {
    let mut fields = resource.primary_key().to_vec();
    fields.extend(resource.always_selected_attribute_names());
    fields.extend(names);
    dedup(&mut fields);
    fields
}
/// Records that the data layer did not return, because they are not persisted, or were deleted or
/// filtered out, have no row to calculate anything for. Their expressions are evaluated in memory,
/// as far as that is possible.
fn calculate_for_missing(
    records: Vec<Record>,
    missing: &[usize],
    query: &Query,
    calculations: DataLayerCalculations,
    opts: &Opts,
) -> Result<Vec<Record>> {
    if missing.is_empty() || calculations.is_empty() {
        return Ok(records);
    }
    let calculations: Vec<QueryCalculation> = calculations
        .into_iter()
        .map(|(calculation, expr)| with_expression(calculation, expr))
        .collect();
    let mut records: Vec<Option<Record>> = records.into_iter().map(Some).collect();
    let taken = missing.iter().filter_map(|position| records[*position].take()).collect();
    // What they are loaded on for is part of the read that this belongs to.
    let calculated =
        run_calculations(taken, query, &calculations, &[], opts, &mut |records, _| Ok(records))?;
    for (position, record) in missing.iter().zip(calculated) {
        records[*position] = Some(record);
    }
    Ok(records.into_iter().flatten().collect())
}
