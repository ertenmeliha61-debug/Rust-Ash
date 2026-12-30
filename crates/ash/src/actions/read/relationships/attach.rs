//! Storing related records in their source records.

use super::fetch::{Linked, Request, Response};
use super::parents::{load_for_related, resolve_loaded_parent};
use crate::actions::read::keys::FieldIndex;
use crate::actions::read::pagination::{
    for_source, lateral_join_source, new_page, page_type, relationship_count_name, to_page,
};
use crate::can::pkey_filter;
use crate::config::LogLevel;
use crate::expr::EvalOpts;
use crate::filter::has_parent_expr;
use crate::filter::runtime::filter_matches;
use crate::page::keyset::{self, Direction};
use crate::page::{Page, PageType};
use crate::resource::{Relationship, RelationshipType};
use crate::{Expr, FromValue, Opts, Query, Record, Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn attach(records: &mut [Record], request: &Request, response: Response) -> Result<()> {
    let relationship = request.relationship();
    let lazy = matches!(request, Request::Lazy { .. });
    match response {
        Response::Exact(linked) => {
            for (record, related) in records.iter_mut().zip(share(linked)) {
                if lazy {
                    replace_loaded(record, relationship, related);
                } else {
                    put(record, relationship, related);
                }
            }
        }
        Response::Unlimited(linked) => {
            attach_limited(records, relationship, request.query(), linked)?
        }
        Response::LateralJoin { records: related, more } => {
            attach_by_source(records, relationship, request.query(), related, more)?;
        }
    }
    // A count that was asked for, but has no page to be in.
    for record in records.iter_mut().filter(|record| !record.aggregates.is_empty()) {
        take_count(record, relationship);
    }
    Ok(())
}

/// The related values of each source record. Records with several sources are shared by them.
fn share(linked: Linked) -> Vec<Vec<Value>> {
    let values: Vec<Value> = linked.records.into_iter().map(Value::from).collect();
    linked
        .by_source
        .into_iter()
        .map(|positions| positions.into_iter().map(|position| values[position].clone()).collect())
        .collect()
}

fn put(record: &mut Record, relationship: &Relationship, related: Vec<Value>) {
    let value = if relationship.is_many() {
        Value::list(related)
    } else {
        if related.len() > 1 {
            crate::config::log(
                LogLevel::Warn,
                &format!(
                    "Got more than one result while loading relationship `{:?}.{}`.\n\n\
                     In the future this will be an error. If you have a `has_one` relationship \
                     that could produce multiple\nrelated records, you must specify `from_many? \
                     true` on the relationship, *or* specify a `sort` (which\nimplicitly sets \
                     `from_many?` to `true`.\n",
                    relationship.source(),
                    relationship.name
                ),
            );
        }
        related.into_iter().next().unwrap_or(Value::Nil)
    };
    record.fields.insert(relationship.name, value);
}
/// Puts records back in the place where they were loaded before.
fn replace_loaded(record: &mut Record, relationship: &Relationship, related: Vec<Value>) {
    match record.fields.get(&relationship.name) {
        Some(Value::NotLoaded(_) | Value::ForbiddenField(_)) | None => {}
        Some(Value::Opaque(opaque)) => {
            if let Some(page) = opaque.downcast_ref::<Page>() {
                let mut page = page.clone();
                page.results = related.into_iter().filter_map(Value::into_record).collect();
                record.fields.insert(relationship.name, Value::opaque(page));
            }
        }
        Some(_) => put(record, relationship, related),
    }
}

// ---------------------------------------------------------------------------------- Lateral joins

/// Finds the source record of each related record by the metadata that the data layer added: the
/// primary key of the source record, or the value of the source attribute.
fn attach_by_source(
    records: &mut [Record],
    relationship: &Relationship,
    query: &Query,
    related: Vec<Record>,
    more: Option<HashMap<Value, bool>>,
) -> Result<()> {
    let source = relationship.source();
    let attribute = (!relationship.no_attributes).then(|| relationship.source_attribute());
    let mut by_key = FieldIndex::by_primary_key(source);
    let mut by_attribute = attribute.map(|attribute| FieldIndex::new(source, &[attribute]));
    let mut related: Vec<Option<Record>> = related.into_iter().map(Some).collect();
    for (position, record) in related.iter().flatten().enumerate() {
        match lateral_join_source(record) {
            Some(Value::Map(key)) => {
                let values = by_key.values_in(key);
                by_key.insert(&values, position);
            }
            Some(value) => {
                if let Some(index) = &mut by_attribute {
                    index.insert(std::slice::from_ref(value), position);
                }
            }
            None => {}
        }
    }
    let positions: Vec<Vec<usize>> = records
        .iter()
        .map(|record| match (by_key.get_record(record), &by_attribute) {
            ([], Some(index)) => index.get_record(record).to_vec(),
            (positions, _) => positions.to_vec(),
        })
        .collect();
    // Related records are shared by source records with the same value, and by ones that are there
    // several times.
    let mut uses = vec![0_usize; related.len()];
    positions.iter().flatten().for_each(|position| uses[*position] += 1);
    let more = more.map(Arc::new);
    for (record, positions) in records.iter_mut().zip(positions) {
        let own: Vec<Record> = positions
            .into_iter()
            .filter_map(|position| {
                uses[position] -= 1;
                if uses[position] == 0 {
                    related[position].take()
                } else {
                    related[position].clone()
                }
            })
            .collect();
        match (&more, relationship.is_many()) {
            (Some(more), true) => {
                let count = take_count(record, relationship);
                let mut query = for_source(query, record);
                let mut ran = query.clone();
                ran.private.read.more = None;
                ran.private.read.more_by_source = Some(more.clone());
                query.private.read.more_by_source = None;
                let action = query.action.clone().expect("the query was built for an action");
                let page = to_page(own, &action, count, &query, &ran, &Opts::new())?;
                record.fields.insert(relationship.name, Value::opaque(page));
            }
            _ => put(record, relationship, own.into_iter().map(Value::from).collect()),
        }
    }
    Ok(())
}
/// Takes the total number of related records, if it was asked for.
fn take_count(record: &mut Record, relationship: &Relationship) -> Option<usize> {
    let count = record.aggregates.remove(&relationship_count_name(relationship.name))?;
    usize::from_value(count).ok()
}

// -------------------------------------------------------------------------------------- In memory

/// Applies the offset, limit and page of the query to the records of each source record.
fn attach_limited(
    records: &mut [Record],
    relationship: &Relationship,
    query: &Query,
    linked: Linked,
) -> Result<()> {
    let page = query.page.as_ref().filter(|page| !page.disabled);
    if page.is_none() && query.offset == 0 && query.limit.is_none() {
        for (record, related) in records.iter_mut().zip(share(linked)) {
            put(record, relationship, related);
        }
        return Ok(());
    }
    for (record, related) in records.iter_mut().zip(share(linked)) {
        let limit = query.limit.unwrap_or(usize::MAX);
        let related: Vec<Value> = related.into_iter().skip(query.offset).take(limit).collect();
        if page.is_none() {
            put(record, relationship, related);
            continue;
        }
        let count = take_count(record, relationship);
        let related = related.into_iter().filter_map(Value::into_record).collect();
        let page = page_in_memory(related, record, relationship, query, count)?;
        if relationship.is_many() {
            record.fields.insert(relationship.name, Value::opaque(page));
        } else {
            put(record, relationship, page.results.into_iter().map(Value::from).collect());
        }
    }
    Ok(())
}

fn page_in_memory(
    mut related: Vec<Record>,
    record: &Record,
    relationship: &Relationship,
    query: &Query,
    count: Option<usize>,
) -> Result<Page> {
    let page = query.page.clone().unwrap_or_default();
    let pagination = query.action.as_ref().and_then(|action| action.pagination.clone());
    let pagination = pagination.unwrap_or_default();
    let by_keyset = pagination.keyset && (page.before.is_some() || page.after.is_some());
    let type_ = match page_type(Some(&page), Some(&pagination)) {
        _ if by_keyset => PageType::Keyset,
        _ if page.offset.is_some() || pagination.offset => PageType::Offset,
        type_ => type_.unwrap_or(PageType::Keyset),
    };
    let limit = page.limit.or(pagination.default_limit).or(pagination.max_page_size).unwrap_or(250);

    // Another page only has the records of the same source record.
    let mut rerun = query.clone();
    let is_direct = relationship.type_ != RelationshipType::ManyToMany
        && relationship.through_path.is_none()
        && !relationship.no_attributes;
    let own = if is_direct {
        let destination = Expr::field(relationship.destination_attribute());
        destination.eq(record.value(relationship.source_attribute()))
    } else {
        // The limit and offset were applied to these records already.
        rerun.limit = None;
        rerun.offset = 0;
        pkey_filter(&related, query.resource.primary_key())
    };
    if let Some(filter) = rerun
        .filter
        .as_ref()
        .filter(|filter| filter.expression.as_ref().is_some_and(has_parent_expr))
    {
        let parent = load_for_related(vec![record.clone()], &rerun, relationship)?;
        let resolved = resolve_loaded_parent(filter, &parent[0], relationship.source())?;
        rerun.filter = Some(resolved);
    }
    rerun = rerun.filter(own);
    rerun.page = Some(page.clone());

    let keyset = match (&page.before, &page.after) {
        (Some(before), _) => Some((before, Direction::Before)),
        (None, Some(after)) => Some((after, Direction::After)),
        (None, None) => None,
    };
    if let Some((keyset, direction)) = keyset.filter(|_| by_keyset) {
        let filter = keyset::filter(query, keyset, &query.sort, direction)?;
        let restricted = Query::new(query.resource).filter(filter);
        if let Some(error) = restricted.to_error() {
            return Err(error);
        }
        let opts = EvalOpts {
            resource: Some(query.resource),
            domain: query.domain,
            actor: query.private.actor.clone(),
            tenant: query.tenant.clone(),
            ..Default::default()
        };
        let filter = restricted.filter.and_then(|filter| filter.expression);
        related = filter_matches(related, filter.as_ref(), &opts)?;
        if direction == Direction::Before {
            let more = related.len() > limit;
            let start = related.len().saturating_sub(limit);
            let related = related.split_off(start);
            return Ok(new_page(type_, related, count, &rerun, more, &Opts::new()));
        }
    }
    let mut related: Vec<Record> = related.into_iter().skip(page.offset.unwrap_or(0)).collect();
    let more = related.len() > limit;
    related.truncate(limit);
    Ok(new_page(type_, related, count, &rerun, more, &Opts::new()))
}
