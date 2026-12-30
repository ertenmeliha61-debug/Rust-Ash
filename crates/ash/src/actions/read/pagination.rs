//! Pagination of reads: limits, keysets, counts, and building of pages.

use super::scope::{CalcScope, add_calc_context};
use super::state::LateralJoin;
use crate::data_layer::{self, Feature};
use crate::expr::RefField;
use crate::page::keyset::{self, Direction};
use crate::page::{Page, PageOpts, PageType};
use crate::process::{self, Task};
use crate::query::{Aggregate, AggregateOpts};
use crate::resource::{Action, ActionType, AggregateKind, Countable, Pagination};
use crate::sort::runtime::sorting_on_identity;
use crate::{AshError, Atom, ErrorKind, FromValue, Opts, Query, Record, Resource, Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// The metadata of a related record that says which source record it was read for.
pub(super) fn lateral_join_source(record: &Record) -> Option<&Value> {
    record.get_metadata(crate::atom!("__lateral_join_source__"))
}

/// The page to read, with the defaults of the action. Relationships are only paginated on demand.
pub(super) fn page_opts(
    action: &Action,
    page: Option<PageOpts>,
    relationship: bool,
) -> Option<PageOpts> {
    if action.type_ != ActionType::Read {
        return None;
    }
    let pagination = action.pagination.as_ref()?;
    match page {
        Some(mut page) => {
            if !page.disabled {
                page.limit = page.limit.or(pagination.default_limit);
            }
            Some(page)
        }
        None if (pagination.required || pagination.paginate_by_default) && !relationship => {
            pagination.default_limit.map(|limit| PageOpts::new().limit(limit))
        }
        None => None,
    }
}
/// Reduces the limit to the maximum page size.
pub(super) fn clamp_page_limit(
    mut page: Option<PageOpts>,
    action: &Action,
    query: &Query,
) -> Option<PageOpts> {
    let max = action.pagination.as_ref().and_then(|p| p.max_page_size);
    if let (Some(page), Some(max)) = (&mut page, max)
        && !query.private.read.bypass_max_page_size
    {
        page.limit = page.limit.map(|limit| limit.min(max));
    }
    page
}

/// Whether the result of a read is a page.
pub(super) fn is_paginated(query: &Query, action: &Action, skip: bool) -> bool {
    !skip
        && action.pagination.is_some()
        && query.page.as_ref().is_some_and(|page| !page.disabled && page.limit.is_some())
}

/// How the page of a query is read.
pub(super) fn page_type(
    page: Option<&PageOpts>,
    pagination: Option<&Pagination>,
) -> Option<PageType> {
    let (page, pagination) = (page.filter(|p| !p.disabled)?, pagination?);
    if page.before.is_some() || page.after.is_some() {
        Some(PageType::Keyset)
    } else if page.offset.is_some() {
        Some(PageType::Offset)
    } else if pagination.keyset {
        Some(PageType::Keyset)
    } else {
        pagination.offset.then_some(PageType::Offset)
    }
}

/// Whether the data layer implements keysets for this action, instead of Ash.
pub(super) fn uses_data_layer_keyset(resource: Resource, pagination: &Pagination) -> bool {
    data_layer::can(resource, Feature::Keyset)
        && pagination
            .via_data_layer
            .unwrap_or_else(|| data_layer::data_layer_keyset_by_default(resource))
}

/// Restricts a query to its page, and to one more record that tells whether there is another page.
pub(super) fn paginate(query: Query, action: &Action, skip: bool) -> Result<Query> {
    let (false, Some(pagination)) = (skip, &action.pagination) else {
        return Ok(query);
    };
    let page = match query.page.clone() {
        Some(page) if page.disabled => {
            return match pagination.required {
                true => Err(AshError::new(ErrorKind::PaginationRequired)),
                false => Ok(query),
            };
        }
        page => page.unwrap_or_default(),
    };
    if page.count == Some(true) && pagination.countable == Countable::No {
        return Err(AshError::new(ErrorKind::NonCountableAction)
            .resource(query.resource)
            .with("action", action.name));
    }
    let Some(limit) = page.limit else {
        return match pagination.required {
            true => Err(AshError::new(ErrorKind::LimitRequired)),
            false => Ok(query),
        };
    };

    let query = if sorting_on_identity(&query) {
        query
    } else {
        match &pagination.stable_sort {
            Some(sort) => query.sort(sort.clone()),
            None => {
                let primary_key = query.resource.primary_key().to_vec();
                query.sort(primary_key)
            }
        }
    };
    let type_ = page_type(Some(&page), Some(pagination));
    // A page after or before a keyset does not know how many records precede it, so the limit of
    // the query then applies to the page itself.
    let is_positioned = page.before.is_some() || page.after.is_some();
    let offset = page.offset.filter(|_| type_ != Some(PageType::Keyset)).unwrap_or(0);
    let available = match query.limit {
        Some(total) if !is_positioned => Some(total.saturating_sub(offset)),
        limit => limit,
    };
    let limit = page_size(&query, limit, available, pagination);
    // One more record tells whether there is another page.
    let extra = usize::from(is_positioned || available.is_none_or(|available| available > limit));
    let mut query = match type_ {
        Some(PageType::Keyset) => keyset_page(query, pagination, &page, limit, extra)?,
        _ => {
            let offset = query.offset + offset;
            query.limit(limit + extra).offset(offset)
        }
    };
    query.private.read.page_size = Some(limit);
    if let Some(filter) = page.filter {
        query = query.filter(filter);
    }
    query.to_error().map_or(Ok(query), Err)
}
/// The most records that the page can have. `available` are the ones that the limit of the query
/// leaves for it.
fn page_size(
    query: &Query,
    limit: usize,
    available: Option<usize>,
    pagination: &Pagination,
) -> usize {
    let max = pagination.max_page_size.filter(|_| !query.private.read.bypass_max_page_size);
    [available, max].into_iter().flatten().fold(limit, usize::min)
}
fn keyset_page(
    mut query: Query,
    pagination: &Pagination,
    page: &PageOpts,
    limit: usize,
    extra: usize,
) -> Result<Query> {
    if uses_data_layer_keyset(query.resource, pagination) {
        query = query.limit(limit);
        query.private.read.keyset_opts = Some(page.clone());
        return Ok(query);
    }
    if let Some(position) = query.private.read.stream_position.take() {
        let filter = keyset::after_position(&query, &position);
        return Ok(query.limit(limit + extra).offset(0).filter(filter));
    }
    let (keyset, direction) = match (&page.before, &page.after) {
        (Some(before), _) => (before, Direction::Before),
        (None, Some(after)) => (after, Direction::After),
        (None, None) => return Ok(query.limit(limit + extra)),
    };
    let filter = keyset::filter(&query, keyset, &query.sort, direction)?;
    if direction == Direction::Before {
        // Reading backwards from the keyset: the records are put in order again afterwards.
        query.sort = crate::sort::reverse(&query.sort);
        query.private.read.reversed = true;
    }
    // What the query skips is before the first page already.
    Ok(query.limit(limit + extra).offset(0).filter(filter))
}

// ----------------------------------------------------------------------------------------- Count

/// How to get the total count of a paginated read.
#[derive(Clone)]
pub(super) enum Count {
    Known(Option<usize>),
    /// Counts the records of a query.
    Query(Box<Query>),
}
impl Count {
    pub fn get(&self) -> Result<Option<usize>> {
        match self {
            Count::Known(count) => Ok(*count),
            Count::Query(query) => count(query).map(Some),
        }
    }
    /// Starts to count at the same time as the read, if that is possible.
    pub fn start(self, opts: &Opts) -> RunningCount {
        match self {
            Count::Query(query)
                if data_layer::can(query.resource, Feature::AsyncEngine)
                    && !process::in_transaction()
                    && !crate::config::get().disable_async =>
            {
                RunningCount::Task(process::spawn(&opts.tracer, move || count(&query)))
            }
            count => RunningCount::Later(count),
        }
    }
}
pub(super) enum RunningCount {
    Task(Task<Result<usize>>),
    Later(Count),
}
impl RunningCount {
    pub fn wait(self, timeout: Option<u64>, name: &str) -> Result<Option<usize>> {
        match (self, timeout) {
            (RunningCount::Later(count), _) => count.get(),
            (RunningCount::Task(task), None) => task.join().map(Some),
            (RunningCount::Task(task), Some(timeout)) => task
                .join_timeout(std::time::Duration::from_millis(timeout))
                .unwrap_or_else(|| {
                    Err(AshError::new(ErrorKind::Timeout)
                        .with("timeout", timeout)
                        .with("name", name))
                })
                .map(Some),
        }
    }
}

/// Counts all records of a paginated query. `unpaginated` is the query before the page was applied.
pub(super) fn total_count(query: &Query, unpaginated: &Query) -> Count {
    if let Some(count) = query.context.get_atom("full_count").and_then(Value::as_int) {
        return Count::Known(usize::try_from(count).ok());
    }
    if !counts_all(query) {
        return Count::Known(None);
    }
    if query.filter.as_ref().is_some_and(|f| f.is_false()) {
        return Count::Known(Some(0));
    }
    // The count of related records is loaded with the source records. A count is taken in the data
    // layer, so it would include records that a check on the records removes from the page.
    if query.private.accessing_from.is_some() || !query.authorize_results.is_empty() {
        return Count::Known(None);
    }
    let mut query = query.clone();
    query.sort.clear();
    query.sort_input_indices.clear();
    query.distinct_sort.clear();
    query.lock = None;
    query.load.clear();
    query.page = None;
    query.limit = unpaginated.limit;
    query.offset = unpaginated.offset;
    Count::Query(Box::new(query))
}
/// Whether the page of a query has the number of all records.
pub(crate) fn counts_all(query: &Query) -> bool {
    if query.action.as_ref().is_some_and(|action| action.is_manual()) {
        return false;
    }
    let pagination = query.action.as_ref().and_then(|a| a.pagination.as_ref());
    let page = query.page.as_ref().filter(|page| !page.disabled);
    match (pagination, page) {
        (Some(pagination), Some(page)) => {
            page.count.unwrap_or(pagination.countable == Countable::ByDefault)
        }
        _ => false,
    }
}
fn count(query: &Query) -> Result<usize> {
    let options = AggregateOpts { tenant: query.tenant.clone(), ..Default::default() };
    let aggregate = Aggregate::new(
        query.resource,
        crate::atom!("count"),
        AggregateKind::Count,
        vec![],
        options,
    )?;
    let data_layer_query = query.data_layer_query()?;
    let result = data_layer::run_aggregate_query(data_layer_query, &[aggregate], query.resource)?;
    usize::from_value(result.get_atom("count").cloned().unwrap_or(Value::Int(0)))
}

/// The aggregate that counts the related records of a paginated relationship.
pub(super) fn relationship_count_name(relationship: Atom) -> Value {
    Value::str(format!("__paginated_{relationship}_count__"))
}
/// Counts the related records of paginated relationships that asked for it.
pub(super) fn add_relationship_counts(mut query: Query) -> Query {
    let paginated: Vec<(Atom, Query)> = query
        .load
        .iter()
        .filter_map(|(name, related)| Some((*name, related.as_deref()?)))
        .filter(|(_, related)| related.page.as_ref().is_some_and(|p| p.count == Some(true)))
        .map(|(name, related)| (name, related.clone()))
        .collect();
    for (name, mut related) in paginated {
        related.sort.clear();
        related.sort_input_indices.clear();
        related.distinct = None;
        related.distinct_sort.clear();
        related.lock = None;
        related.load.clear();
        related.page = None;
        related.aggregates.clear();
        let options = AggregateOpts {
            query: Some(Box::new(related)),
            default: Some(Value::Int(0)),
            ..Default::default()
        };
        query = query.aggregate(
            relationship_count_name(name),
            AggregateKind::Count,
            &[name.as_str()],
            options,
        );
    }
    query
}

// ----------------------------------------------------------------------------------------- Pages

/// Loads what the keysets of the records are made of.
pub(super) fn load_sort_for_keysets(
    query: Query,
    page: Option<&PageOpts>,
    scope: &CalcScope,
) -> Query {
    let needed = if crate::config::get().show_keysets_for_all_actions {
        any_keyset_action(query.resource).is_some()
    } else {
        let pagination = query.action.as_ref().and_then(|a| a.pagination.as_ref());
        page_type(page, pagination) == Some(PageType::Keyset)
    };
    if !needed {
        return query;
    }
    let fields: Vec<RefField> = query.sort.iter().map(|item| item.field.clone()).collect();
    fields.into_iter().fold(query, |query, field| match field {
        RefField::Name(name) => query.load(name),
        RefField::Attribute(attribute) => query.load(attribute.name),
        RefField::Calculation(calculation) => {
            query.load(add_calc_context(Arc::unwrap_or_clone(calculation), scope))
        }
        RefField::Aggregate(aggregate) => query.load(Arc::unwrap_or_clone(aggregate)),
    })
}
fn any_keyset_action(resource: Resource) -> Option<&'static Pagination> {
    resource
        .actions()
        .iter()
        .filter(|a| a.type_ == ActionType::Read)
        .filter_map(|a| a.pagination.as_ref())
        .find(|p| p.keyset)
}

/// Adds keysets to the metadata of the records. For a stream, the query remembers where it continues.
pub(super) fn add_keysets(query: &mut Query, records: &mut [Record]) -> Result<()> {
    let pagination = if crate::config::get().show_keysets_for_all_actions {
        any_keyset_action(query.resource)
    } else {
        let pagination = query.action.as_ref().and_then(|a| a.pagination.as_ref());
        pagination.filter(|p| page_type(query.page.as_ref(), Some(p)) == Some(PageType::Keyset))
    };
    if pagination.is_some_and(|p| !uses_data_layer_keyset(query.resource, p)) {
        let sorted_by = keyset::with_sort_values(records, query)?;
        keyset::add_keysets_of_query(records, sorted_by.as_deref(), query);
        if query.private.read.streaming_by_keyset {
            let last = sorted_by.as_deref().unwrap_or(records).last();
            let last = last.map(|record| keyset::position(record, &query.sort));
            query.private.read.last_position = last;
        }
    }
    Ok(())
}

/// Removes the additional record that was read to find out whether there is another page, and
/// remembers the answer on the query. A lateral join reads one more for every source record.
pub(super) fn drop_extra(query: &mut Query, mut records: Vec<Record>, skip: bool) -> Vec<Record> {
    let paginated = query.action.as_ref().is_some_and(|a| is_paginated(query, a, skip));
    let limit = query.private.read.page_size.or(query.page.as_ref().and_then(|page| page.limit));
    let Some(limit) = limit.filter(|_| paginated) else { return records };
    if query.private.read.lateral_join.is_none() {
        query.private.read.more = Some(records.len() > limit);
        records.truncate(limit);
        return records;
    }
    let mut seen: HashMap<Value, usize> = HashMap::new();
    records.retain(|record| {
        let source = lateral_join_source(record).cloned().unwrap_or(Value::Nil);
        let count = seen.entry(source).or_default();
        *count += 1;
        *count <= limit
    });
    let more = seen.into_iter().map(|(source, count)| (source, count > limit)).collect();
    query.private.read.more_by_source = Some(Arc::new(more));
    records
}

/// Builds the page. `original` is the query that produces the same page when it is run again, and
/// `ran` the one that was run.
pub(super) fn to_page(
    mut records: Vec<Record>,
    action: &Action,
    count: Option<usize>,
    original: &Query,
    ran: &Query,
    opts: &Opts,
) -> Result<Page> {
    let pagination = action.pagination.as_ref().ok_or_else(|| {
        AshError::framework(format!("the action {} is not paginated", action.name))
    })?;
    let page = original.page.clone().unwrap_or_default();
    let full_count = ran.context.get_atom("full_count").and_then(Value::as_int);
    let count = count.or_else(|| full_count.and_then(|count| usize::try_from(count).ok()));
    let resource = original.resource;

    let limit = ran.private.read.page_size.or(page.limit);
    let extra = limit.is_some_and(|limit| records.len() > limit);
    if let Some(limit) = limit {
        records.truncate(limit);
    }
    if page.before.is_some() {
        records.reverse();
    }
    let data_layer_keyset = uses_data_layer_keyset(resource, pagination);
    let read = &ran.private.read;
    let more = if data_layer_keyset {
        let keyset = records.last().and_then(|r| r.get_metadata("keyset"));
        keyset.is_some_and(|keyset| !keyset.is_nil())
    } else {
        match (&read.more, &read.more_by_source) {
            (Some(more), _) => *more,
            (None, Some(more)) => records
                .first()
                .and_then(lateral_join_source)
                .and_then(|source| more.get(source))
                .copied()
                .unwrap_or(false),
            (None, None) => extra,
        }
    };
    // A stream continues from the keyset of the last record, whatever type of page it is given.
    // Without one it would read its first batch again and again.
    if more
        && original.private.read.streaming_by_keyset
        && let Some(last) = records.last()
    {
        keyset::ensure_keysets(std::slice::from_ref(last), resource, &ran.sort)?;
    }

    let by_keyset = pagination.keyset && (page.after.is_some() || page.before.is_some());
    let type_ = if page.offset.is_some() {
        PageType::Offset
    } else if by_keyset {
        PageType::Keyset
    } else {
        match (pagination.offset, pagination.keyset) {
            (true, true) => crate::config::get().default_page_type,
            (true, false) => PageType::Offset,
            _ => PageType::Keyset,
        }
    };
    if type_ == PageType::Keyset && !data_layer_keyset {
        // Records whose sort values could not be encoded have no keyset.
        keyset::ensure_keysets(&records, resource, &ran.sort)?;
    }
    Ok(new_page(type_, records, count, original, more, opts))
}

pub(super) fn new_page(
    type_: PageType,
    results: Vec<Record>,
    count: Option<usize>,
    original: &Query,
    more: bool,
    opts: &Opts,
) -> Page {
    let page = original.page.clone().unwrap_or_default();
    let keyset = type_ == PageType::Keyset;
    let mut opts = opts.clone();
    opts.page = None;
    Page {
        type_,
        results,
        limit: page.limit,
        count,
        more,
        offset: page.offset.unwrap_or(0),
        before: page.before.filter(|_| keyset),
        after: page.after.filter(|_| keyset),
        rerun: Some(Box::new((original.clone(), opts))),
    }
}

/// The query of a page of related records, for one source record only.
pub(super) fn for_source(query: &Query, record: &Record) -> Query {
    let mut query = query.clone();
    if let Some(join) = &query.private.read.lateral_join {
        query.private.read.lateral_join = Some(Arc::new(LateralJoin {
            root_data: vec![record.clone()],
            path: join.path.clone(),
        }));
    }
    query
}
