//! The functions of the crate root that read: they choose the domain and the action, and check the
//! options.

use super::calculations::dependencies::is_dependency;
use super::{DataLayerRead, ReadOptions, ReadOutcome, run, unpaginated_read};
use crate::actions::helpers::maybe_embedded_domain;
use crate::actions::writing::action_to_run;
use crate::data_layer::{self, Feature};
use crate::load::LoadStatement;
use crate::page::{Page, PageOpts, PageRequest, PageType, Results};
use crate::resource::{Action, ActionType};
use crate::temporal::AsOf;
use crate::{
    AshError, Atom, Domain, ErrorKind, Expr, Opts, Query, Record, Resource, Result, Value, atom,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The domain to run an action of a resource in.
pub(crate) fn domain_of(resource: Resource, given: Option<Domain>, opts: &Opts) -> Result<Domain> {
    let domain = given
        .or_else(|| resource.domain())
        .or_else(|| maybe_embedded_domain(resource))
        .or(opts.domain)
        .ok_or_else(|| {
            AshError::framework(format!(
                "Could not determine domain for {resource:?}. Please specify the `:domain` option."
            ))
        })?;
    domain.resource(resource)?;
    Ok(domain)
}

/// The query with its domain, and the action to run.
fn prepare(query: Query, opts: &Opts) -> Result<(Query, Arc<Action>)> {
    let domain = domain_of(query.resource, query.domain, opts)?;
    let action =
        action_to_run(query.resource, opts.action, query.action.as_ref(), ActionType::Read)?;
    if let Some(page) = opts.page.as_ref().filter(|page| page.validate().is_err()) {
        return Err(AshError::new(ErrorKind::InvalidPage).with("page", page.to_value()));
    }
    let mut query = match &opts.lock {
        Some(lock) => query.lock(lock.clone()),
        None => query,
    };
    query.domain = Some(domain);
    Ok((query, action))
}
pub(super) fn check_pagination(action: &Action, query: &Query, opts: &Opts) -> Result<()> {
    let page = query.page.as_ref().filter(|page| !page.disabled).or(opts.page.as_ref());
    let is_paginated = page.is_some_and(|page| !page.disabled && *page != PageOpts::default());
    if is_paginated && action.pagination.is_none() {
        return Err(AshError::new(ErrorKind::ActionRequiresPagination)
            .resource(query.resource)
            .with("action", action.name));
    }
    Ok(())
}

/// Prepares a read up to the query of the data layer.
pub(crate) fn data_layer_query(query: Query, opts: Opts) -> Result<DataLayerRead> {
    let (query, action) = prepare(query, &opts)?;
    check_pagination(&action, &query, &opts)?;
    super::entry::prepare(query, Some(action), opts.into())
}
/// Reads all records of a query, whatever its action says about pagination.
pub(crate) fn unpaginated(query: Query, opts: Opts) -> Result<Vec<Record>> {
    if opts.page.is_some() {
        return Err(AshError::framework("unknown options [:page]"));
    }
    let (query, action) = prepare(query, &opts)?;
    unpaginated_read(query, Some(action), opts)
}
pub(crate) fn read(query: Query, opts: Opts) -> Result<(Results, Query)> {
    let (query, action) = prepare(query, &opts)?;
    check_pagination(&action, &query, &opts)?;
    let (outcome, mut query) = run(query, Some(action), opts)?;
    // They would be taken for something that was asked for when the query runs again.
    query.calculations.retain(|name, _| !is_dependency(name));
    query.aggregates.retain(|name, _| !is_dependency(name));
    let results = match outcome {
        ReadOutcome::Page(page) => Results::Page(page),
        outcome => Results::List(outcome.into_records()),
    };
    Ok((results, query))
}

pub(crate) fn read_one(query: Query, opts: Opts) -> Result<Option<Record>> {
    let (query, action) = prepare(query, &opts)?;
    check_pagination(&action, &query, &opts)?;
    let resource = query.resource;
    let not_found_error = opts.not_found_error == Some(true);
    let mut records = unpaginated_read(query, Some(action), opts)?;
    if records.len() > 1 {
        return Err(AshError::new(ErrorKind::MultipleResults)
            .with("count", records.len())
            .with("at_least?", true));
    }
    match records.pop() {
        None if not_found_error => Err(AshError::new(ErrorKind::NotFound).resource(resource)),
        record => Ok(record),
    }
}

pub(crate) fn get(resource: Resource, id: Value, opts: Opts) -> Result<Option<Record>> {
    get_from(Query::new(resource), id, opts)
}
/// Finds a record for Ash itself, which domains allow without an actor and authorization.
pub(crate) fn get_internally(resource: Resource, id: Value, opts: Opts) -> Result<Option<Record>> {
    let mut query = Query::new(resource);
    query.private.internal = true;
    get_from(query, id, opts.authorize(false))
}
fn get_from(query: Query, id: Value, opts: Opts) -> Result<Option<Record>> {
    let resource = query.resource;
    let domain = domain_of(resource, None, &opts)?;
    let filter = crate::filter::get_filter(resource, &id)?;
    let action = action_to_run(resource, opts.action, None, ActionType::Read)?;
    let mut query = query.set_domain(domain);
    if let Some(tenant) = &opts.tenant {
        query = query.set_tenant(tenant.clone());
    }
    if let Some(as_of) = &opts.as_of {
        query = query.as_of(as_of.clone());
    }
    query = query.filter(filter.clone());
    if let Some(lock) = &opts.lock {
        query = query.lock(lock.clone());
    }
    if data_layer::can(resource, Feature::Limit) {
        query = query.limit(2);
    }
    let not_found_error = opts.not_found_error != Some(false);
    let mut records = unpaginated_read(query, Some(action), opts)?;
    if records.len() > 1 {
        return Err(AshError::new(ErrorKind::MultipleResults)
            .with("count", records.len())
            .with("at_least?", true));
    }
    match records.pop() {
        None if not_found_error => {
            Err(AshError::new(ErrorKind::NotFound).resource(resource).with("primary_key", filter))
        }
        record => Ok(record),
    }
}

/// The identifier and options to read a record again.
pub(crate) fn reload(record: &Record, opts: Opts) -> Result<Option<Record>> {
    let id = Value::map(record.primary_key());
    get(record.resource, id, with_read_metadata(record, opts))
}
/// Uses the tenant and instant that a record was read with, unless others are given.
fn with_read_metadata(record: &Record, mut opts: Opts) -> Opts {
    let metadata = |key: Atom| record.get_metadata(key).filter(|value| !value.is_nil()).cloned();
    if opts.tenant.is_none() {
        opts.tenant = metadata(atom!("tenant"));
    }
    if opts.as_of.is_none() {
        opts.as_of = metadata(atom!("as_of")).map(AsOf::from);
    }
    opts
}

// --------------------------------------------------------------------------------------- Loading

/// What to load on records.
pub(crate) enum Load {
    Statement(LoadStatement),
    Query(Box<Query>),
}

pub(crate) fn load(records: Vec<Record>, load: &Load, opts: &Opts) -> Result<Vec<Record>> {
    load_after(records, load, opts, None)
}
/// Loads on records that were written by an action, which also stands in for the primary read action
/// if there is none.
pub(crate) fn load_after(
    records: Vec<Record>,
    load: &Load,
    opts: &Opts,
    written_by: Option<&Arc<Action>>,
) -> Result<Vec<Record>> {
    let nothing = match load {
        Load::Statement(statement) => statement.is_empty(),
        Load::Query(query) => {
            query.load.is_empty()
                && query.calculations.is_empty()
                && query.aggregates.is_empty()
                && query.select.as_ref().is_none_or(Vec::is_empty)
        }
    };
    let Some(first) = records.first().filter(|_| !nothing) else { return Ok(records) };
    let resource = opts.resource.unwrap_or(first.resource);

    // Records of a temporal resource are loaded as of the instant that each one was read at.
    let has_instant = opts.as_of.is_some()
        || matches!(load, Load::Query(query) if query.as_of.is_some())
        || opts.scope.is_some();
    let instant = |record: &Record| record.get_metadata(atom!("as_of")).cloned();
    if !has_instant && resource.is_temporal() {
        let mut groups: BTreeMap<Option<Value>, Vec<usize>> = BTreeMap::new();
        for (position, record) in records.iter().enumerate() {
            groups.entry(instant(record)).or_default().push(position);
        }
        if groups.len() > 1 {
            let mut records: Vec<Option<Record>> = records.into_iter().map(Some).collect();
            for (_, positions) in groups {
                let group = positions.iter().filter_map(|p| records[*p].take()).collect();
                let loaded = load_together(group, resource, load, opts, written_by)?;
                for (position, record) in positions.into_iter().zip(loaded) {
                    records[position] = Some(record);
                }
            }
            return Ok(records.into_iter().flatten().collect());
        }
    }
    load_together(records, resource, load, opts, written_by)
}
fn load_together(
    records: Vec<Record>,
    resource: Resource,
    load: &Load,
    opts: &Opts,
    written_by: Option<&Arc<Action>>,
) -> Result<Vec<Record>> {
    let mut opts = opts.clone().apply_scope();
    let (query, statement) = match load {
        Load::Query(query) => ((**query).clone(), None),
        Load::Statement(statement) => (Query::new(resource), Some(statement)),
    };
    opts.tenant = opts.tenant.take().or_else(|| query.tenant.clone());
    opts.as_of = opts.as_of.take().or_else(|| query.as_of.clone());
    opts = with_read_metadata(&records[0], opts);
    let mut query = query.set_tenant(opts.tenant.clone());
    if let Some(as_of) = &opts.as_of {
        query = query.as_of(as_of.clone());
    }
    if let Some(statement) = statement {
        query = query.load_with(statement.clone(), opts.strict == Some(true));
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let action = match written_by {
        Some(action) => resource.primary_action(ActionType::Read).unwrap_or(action).clone(),
        None => action_to_run(resource, opts.action, query.action.as_ref(), ActionType::Read)?,
    };
    query.domain = Some(domain_of(resource, query.domain, &opts)?);
    let options = ReadOptions {
        opts,
        initial_data: Some(records),
        skip_pagination: true,
        ..Default::default()
    };
    run(query, Some(action), options).map(|(outcome, _)| outcome.into_records())
}

// ----------------------------------------------------------------------------------------- Pages

pub(crate) fn page(page: &Page, request: PageRequest) -> Result<Page> {
    let Some((query, opts)) = page.rerun.as_deref() else {
        return Err(AshError::framework("the page does not know the query that produced it"));
    };
    let current = query.page.clone().unwrap_or_default();
    let next = match page.type_ {
        PageType::Keyset => match keyset_page(page, &current, request)? {
            Some(next) => next,
            None => return Ok(page.clone()),
        },
        PageType::Offset => offset_page(page, &current, request)?,
    };
    let mut query = query.clone();
    query.page = Some(next);
    let (results, _) = read(query, opts.clone())?;
    results.into_page().ok_or_else(|| AshError::framework("the query is not paginated any more"))
}
fn keyset_page(page: &Page, current: &PageOpts, request: PageRequest) -> Result<Option<PageOpts>> {
    let keyset = |record: Option<&Record>| {
        let keyset = record.and_then(|record| record.get_metadata(atom!("keyset")));
        keyset
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| AshError::framework("the records of the page have no keyset"))
    };
    Ok(Some(match request {
        PageRequest::Next if page.results.is_empty() => return Ok(None),
        PageRequest::Next => {
            PageOpts { before: None, after: Some(keyset(page.results.last())?), ..current.clone() }
        }
        PageRequest::Prev if page.before.is_none() && page.after.is_none() => return Ok(None),
        PageRequest::Prev if page.results.is_empty() => match &page.before {
            Some(before) => {
                PageOpts { before: None, after: Some(before.clone()), ..current.clone() }
            }
            None => return Ok(None),
        },
        PageRequest::Prev => {
            PageOpts { before: Some(keyset(page.results.first())?), after: None, ..current.clone() }
        }
        PageRequest::First => PageOpts {
            limit: current.limit,
            count: current.count.filter(|count| *count),
            ..Default::default()
        },
        PageRequest::Current => current.clone(),
        PageRequest::Last | PageRequest::Number(_) => {
            return Err(AshError::unknown(
                "Cannot seek to a specific page with keyset based pagination",
            ));
        }
    }))
}
fn offset_page(page: &Page, current: &PageOpts, request: PageRequest) -> Result<PageOpts> {
    let limit = page.limit.unwrap_or_default();
    let offset = match request {
        PageRequest::Next => page.offset + limit,
        PageRequest::Prev => page.offset.saturating_sub(limit),
        PageRequest::First => 0,
        PageRequest::Last => match page.count {
            Some(count) => count.saturating_sub(limit),
            None => {
                return Err(AshError::unknown("Cannot fetch last page without counting"));
            }
        },
        PageRequest::Current => return Ok(current.clone()),
        PageRequest::Number(number) => number.saturating_sub(1) * limit,
    };
    Ok(PageOpts {
        offset: Some(offset),
        limit: page.limit,
        count: current.count.filter(|count| *count),
        ..Default::default()
    })
}

// ------------------------------------------------------------------------------- Values of fields

/// The query for the values of one field.
fn select_field(query: Query, field: Atom) -> Query {
    query.select_only(&[]).load(field)
}
fn field_value(record: &Record, field: Atom) -> Value {
    record.get(field).or_else(|| record.calculations.get_atom(field)).cloned().unwrap_or(Value::Nil)
}
pub(crate) fn first(query: Query, field: &str, mut opts: Opts) -> Result<Value> {
    let field = Atom::new(field);
    let query = select_field(query, field);
    let default = opts.default_value.take().unwrap_or(Value::Nil);
    let record = read_one(query.limit(1), opts)?;
    let value = record.map(|record| field_value(&record, field));
    Ok(value.filter(|value| !value.is_nil()).unwrap_or(default))
}
pub(crate) fn list(query: Query, field: &str, opts: Opts) -> Result<Vec<Value>> {
    let field = Atom::new(field);
    let mut query = select_field(query, field);
    if opts.uniq == Some(true) {
        query = query.distinct(field);
    }
    if opts.include_nil != Some(true) {
        let is_nil = Expr::call(atom!("is_nil"), vec![Expr::field(field)]);
        query = query.filter(is_nil.not());
    }
    let (query, action) = prepare(query, &opts)?;
    let records = unpaginated_read(query, Some(action), opts)?;
    Ok(records.iter().map(|record| field_value(record, field)).collect())
}
