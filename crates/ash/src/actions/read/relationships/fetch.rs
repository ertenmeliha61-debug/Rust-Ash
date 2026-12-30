//! Reading related records.

use super::parents::{
    join_relationship, load_for_related, needs_parent, resolve_loaded_parent, sort_has_parent_expr,
};
use super::query::{
    action_name, add_filter, apply_sort, domain_for, options_of, read_action, related_query,
    shared_context,
};
use super::{find_relationship, manual_module};
use crate::actions::read::keys::FieldIndex;
use crate::actions::read::related_authorization::trusted_filter;
use crate::actions::read::scope::{is_internal, parent_stack};
use crate::actions::read::{ReadOptions, ReadOutcome, run, unpaginated_read};
use crate::can::pkey_filter;
use crate::expr::EvalOpts;
use crate::filter::uses_relationship_of_parent;
use crate::load::LoadStatement;
use crate::page::Page;
use crate::resource::manual::{ManualRelationshipContext, RelatedByKey, RelatedRecords};
use crate::resource::{Relationship, RelationshipType, Resource};
use crate::sort::runtime::{runtime_sort_keeping_values, sort_by_kept_values, sorting_on_identity};
use crate::{AshError, Atom, Context, Expr, Opts, Query, Record, Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// A relationship to load.
pub(super) enum Request {
    /// It is loaded already, and only things on the related records may be missing.
    Lazy {
        relationship: Arc<Relationship>,
        query: Query,
        related: Linked,
    },
    Read {
        relationship: Arc<Relationship>,
        query: Query,
    },
}

/// Related records, with the ones that belong to each source record in order.
#[derive(Default)]
pub(super) struct Linked {
    pub records: Vec<Record>,
    pub by_source: Vec<Vec<usize>>,
}
impl Linked {
    fn new(sources: usize) -> Self {
        Linked { records: vec![], by_source: vec![vec![]; sources] }
    }
}

/// What was read for a relationship.
pub(super) enum Response {
    /// The related records without the limits of the query, which have to be applied to the ones of
    /// each source record.
    Unlimited(Linked),
    /// Exactly the records that are related.
    Exact(Linked),
    /// Read with a lateral join, with whether each source record has more of them than the page.
    LateralJoin { records: Vec<Record>, more: Option<HashMap<Value, bool>> },
}

impl Request {
    pub fn relationship(&self) -> &Arc<Relationship> {
        match self {
            Request::Lazy { relationship, .. } | Request::Read { relationship, .. } => relationship,
        }
    }
    pub fn query(&self) -> &Query {
        match self {
            Request::Lazy { query, .. } | Request::Read { query, .. } => query,
        }
    }

    pub fn prepare(
        name: Atom,
        related: Option<&Query>,
        query: &Query,
        records: &[Record],
        lazy: bool,
    ) -> Result<Self> {
        let lazy = lazy || related.is_some_and(|related| related.private.read.lazy);
        let is_loaded =
            |record: &Record| record.get(name).is_some_and(|value| !value.is_not_loaded());
        if !lazy || !records.iter().any(is_loaded) {
            let at_name = |error: AshError| error.at_path(&[Value::Atom(name)]);
            let (relationship, query) =
                related_query(name, Some(records), related.cloned(), query).map_err(at_name)?;
            if let Some(error) = query.to_error() {
                return Err(at_name(error));
            }
            // Modules of manual relationships get the sort as it was given.
            let query = match query.private.read.lateral_join {
                None if relationship.manual.is_none() => sort_for_pages(query),
                _ => query,
            };
            return Ok(Request::Read { relationship, query });
        }

        let relationship = find_relationship(query.resource, name)?;
        let destination = relationship.destination();
        let related = related.cloned().unwrap_or_else(|| Query::new(destination));
        let (action, arguments) = read_action(&related, &relationship, destination)?;
        let domain = domain_for(&related, &relationship, query);
        let mut related =
            related.set_tenant(query.tenant.clone()).set_context(shared_context(query));
        related.domain = domain;
        let related = related.for_read(action.name, arguments, options_of(query, domain, None));
        if let Some(error) = related.to_error() {
            return Err(error.at_path(&[Value::Atom(name)]));
        }
        let linked = loaded_records(records, name, destination);
        Ok(Request::Lazy { relationship, query: related, related: linked })
    }

    /// Reads the related records. Runs in another thread when there are several relationships.
    pub fn fetch(&self, query: &Query, records: &[Record], reuse_values: bool) -> Result<Response> {
        let (relationship, related) = match self {
            Request::Lazy { query, related, .. } => {
                let mut opts = nested_options(query);
                opts.lazy = Some(true);
                opts.reuse_values = Some(reuse_values || query.private.read.reuse_values);
                let loaded = crate::load_query(related.records.clone(), query.clone(), opts)?;
                let by_source = related.by_source.clone();
                return Ok(Response::Exact(Linked { records: loaded, by_source }));
            }
            Request::Read { relationship, query } => (relationship, query),
        };
        let mut related = related.clone();
        let mut stack = vec![query.resource];
        stack.extend(parent_stack(query));
        related.private.read.parent_stack = stack;

        if relationship.manual.is_some() {
            return fetch_manual(relationship, related, query, records).map(Response::Exact);
        }
        if related.private.read.lateral_join.is_some() {
            return fetch_with_lateral_join(relationship, related);
        }
        if let Some(path) = &relationship.through_path {
            return fetch_through_path(relationship, path, related, query, records)
                .map(Response::Unlimited);
        }
        if relationship.no_attributes {
            return fetch_without_attributes(relationship, related, records);
        }
        if relationship.type_ == RelationshipType::ManyToMany {
            return fetch_many_to_many(relationship, related, query, records)
                .map(Response::Unlimited);
        }
        fetch_by_attribute(relationship, related, records).map(Response::Unlimited)
    }
}

/// The options for a read of related records.
fn read_options(relationship: &Relationship) -> Opts {
    let mut opts = Opts::new();
    opts.authorize_with = Some(relationship.authorize_read_with);
    opts
}
/// The options for loading on related records.
fn nested_options(query: &Query) -> Opts {
    options_of(query, query.domain, query.tenant.clone())
}

/// Collects the related records that are loaded already, each one once.
fn loaded_records(records: &[Record], name: Atom, destination: Resource) -> Linked {
    let mut linked = Linked::new(records.len());
    let mut index = FieldIndex::by_primary_key(destination);
    for (source, record) in records.iter().enumerate() {
        for related in values_of(record.get(name)) {
            let position = match index.get_record(related).first() {
                Some(position) => *position,
                None => {
                    linked.records.push(related.clone());
                    index.insert_record(related, linked.records.len() - 1);
                    linked.records.len() - 1
                }
            };
            linked.by_source[source].push(position);
        }
    }
    linked
}
fn values_of(value: Option<&Value>) -> Vec<&Record> {
    match value {
        Some(Value::Record(record)) => vec![record],
        Some(Value::List(items)) => items.iter().filter_map(Value::as_record).collect(),
        Some(Value::Opaque(opaque)) => opaque
            .downcast_ref::<Page>()
            .map(|page| page.results.iter().collect())
            .unwrap_or_default(),
        _ => vec![],
    }
}

fn select_destination_attribute(query: Query, relationship: &Relationship) -> Query {
    let attribute = relationship.destination_attribute();
    if relationship.no_attributes || query.resource.attribute(attribute).is_none() {
        query
    } else {
        query.ensure_selected_fields(&[attribute])
    }
}
/// The parts of a query that apply to the records of each source record on their own.
fn without_limits(mut query: Query) -> Query {
    query.limit = None;
    query.offset = 0;
    query.distinct = None;
    query.distinct_sort.clear();
    query.page = None;
    query
}

fn fetch_by_attribute(
    relationship: &Relationship,
    related: Query,
    records: &[Record],
) -> Result<Linked> {
    let source = relationship.source_attribute();
    let destination = relationship.destination_attribute();
    let related = select_destination_attribute(without_limits(related), relationship);
    if needs_parent(relationship, &related)? {
        return fetch_one_by_one(relationship, related, records, |_, record| {
            vec![(record.clone(), Some(Expr::field(destination).eq(record.value(source))))]
        });
    }
    let values = distinct_values(records.iter().map(|record| record.value(source)));
    let related = related.filter(Expr::field(destination).is_in(Value::list(values)));
    let found = unpaginated_read(related, None, read_options(relationship))?;

    let mut linked = Linked::new(records.len());
    // Compared the way the type of the source attribute does.
    let mut index = FieldIndex::new(relationship.source(), &[source]);
    for (position, record) in found.iter().enumerate() {
        index.insert(&[record.value(destination)], position);
    }
    for (record, positions) in records.iter().zip(&mut linked.by_source) {
        positions.extend(index.get(&[record.value(source)]));
    }
    linked.records = found;
    Ok(linked)
}
fn distinct_values(values: impl Iterator<Item = Value>) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    values.filter(|value| !value.is_nil() && seen.insert(value.clone())).collect()
}
/// Pages need a sort without ties.
fn sort_for_pages(related: Query) -> Query {
    if related.page.is_none() || sorting_on_identity(&related) {
        return related;
    }
    let primary_key = related.resource.primary_key().to_vec();
    related.sort(primary_key)
}

fn fetch_many_to_many(
    relationship: &Arc<Relationship>,
    related: Query,
    query: &Query,
    records: &[Record],
) -> Result<Linked> {
    let join = join_relationship(relationship)?;
    let through = relationship.through();
    let to_source = relationship.source_attribute_on_join_resource();
    let to_destination = relationship.destination_attribute_on_join_resource();
    let source = relationship.source_attribute();
    let destination = relationship.destination_attribute();

    let values = distinct_values(records.iter().map(|record| record.value(source)));
    let mut join_query =
        Query::new(through).filter(Expr::field(to_source).is_in(Value::list(values)));
    if let Some(filter) = &join.filter {
        let parents = vec![relationship.source()];
        join_query = add_filter(join_query, trusted_filter(through, filter, &parents), parents);
    }
    join_query.private.accessing_from = Some((relationship.source(), join.name));
    join_query.private.internal = is_internal(&related);
    join_query.private.read.parent_stack = related.private.read.parent_stack.clone();
    // `parent(join.field)` is about the join record that leads to the related record.
    let uses_join_records = {
        let uses = |expr: &Expr| uses_relationship_of_parent(expr, join.name);
        related.filter.as_ref().and_then(|filter| filter.expression.as_ref()).is_some_and(uses)
            || related.sort.iter().any(|item| item.expression().is_some_and(|expr| uses(&expr)))
    };
    if !uses_join_records {
        join_query = join_query.select_fields(&[to_source, to_destination]);
    }
    let join_query = join_query.set_context(shared_context(query)).for_read(
        action_name(&join)?,
        join.read_action_arguments.clone(),
        options_of(&related, domain_for(&related, &join, query), related.tenant.clone()),
    );
    let join_query = apply_sort(join_query, &join)?.set_context(join.context.clone());
    let join_query = match join.limit {
        Some(limit) => join_query.limit(limit),
        None => join_query,
    };
    let join_records = unpaginated_read(join_query, None, Opts::new())?;

    let related = select_destination_attribute(without_limits(related), relationship);
    if needs_parent(relationship, &related)? {
        let mut joined: FieldIndex<&Record> = FieldIndex::new(relationship.source(), &[source]);
        for record in &join_records {
            joined.insert(&[record.value(to_source)], record);
        }
        return fetch_one_by_one(relationship, related, records, |_, record| {
            let joined = joined.get(&[record.value(source)]).iter();
            if !uses_join_records {
                let keys = distinct_values(joined.map(|joined| joined.value(to_destination)));
                let filter = Expr::field(destination).is_in(Value::list(keys));
                return vec![(record.clone(), Some(filter))];
            }
            let by_join_record = |joined: &&Record| {
                let parent = record.clone().with(join.name, vec![(*joined).clone()]);
                (parent, Some(Expr::field(destination).eq(joined.value(to_destination))))
            };
            joined.map(by_join_record).collect()
        });
    }
    let values = distinct_values(join_records.iter().map(|record| record.value(to_destination)));
    let related = related.filter(Expr::field(destination).is_in(Value::list(values)));
    let found = unpaginated_read(related, None, read_options(relationship))?;

    // Source values lead to source records, and join records from there to related records.
    let mut sources = FieldIndex::new(relationship.source(), &[source]);
    for (position, record) in records.iter().enumerate() {
        sources.insert_record(record, position);
    }
    let mut joined = FieldIndex::new(relationship.destination(), &[destination]);
    for record in &join_records {
        joined.insert(&[record.value(to_destination)], record.value(to_source));
    }
    let mut linked = Linked::new(records.len());
    for (position, record) in found.iter().enumerate() {
        for value in joined.get(&[record.value(destination)]) {
            for source in sources.get(std::slice::from_ref(value)) {
                linked.by_source[*source].push(position);
            }
        }
    }
    linked.records = found;
    Ok(linked)
}

fn fetch_with_lateral_join(relationship: &Relationship, related: Query) -> Result<Response> {
    let related = select_destination_attribute(related, relationship);
    // Without attributes, an action that requires pagination is no reason to refuse the load.
    let is_paginated = related.page.as_ref().is_some_and(|page| !page.disabled);
    let options = ReadOptions {
        opts: read_options(relationship),
        return_unpaged: true,
        skip_pagination: relationship.no_attributes && !is_paginated,
        ..Default::default()
    };
    Ok(match run(related, None, options)?.0 {
        ReadOutcome::Unpaged { records, more_by_source } => {
            Response::LateralJoin { records, more: Some(more_by_source) }
        }
        outcome => Response::LateralJoin { records: outcome.into_records(), more: None },
    })
}

fn fetch_without_attributes(
    relationship: &Relationship,
    related: Query,
    records: &[Record],
) -> Result<Response> {
    // Pages are made for each source record, otherwise the data layer can apply the limits.
    let is_paginated = related.page.as_ref().is_some_and(|page| !page.disabled);
    let related = if is_paginated { without_limits(related) } else { related };
    let linked = if needs_parent(relationship, &related)? {
        fetch_one_by_one(relationship, related, records, |_, record| vec![(record.clone(), None)])?
    } else {
        let found = unpaginated_read(related, None, read_options(relationship))?;
        Linked { by_source: vec![(0..found.len()).collect(); records.len()], records: found }
    };
    Ok(if is_paginated { Response::Unlimited(linked) } else { Response::Exact(linked) })
}

/// Follows a path one relationship after the other, and then reads what is at its end.
fn fetch_through_path(
    relationship: &Relationship,
    path: &[Atom],
    related: Query,
    query: &Query,
    records: &[Record],
) -> Result<Linked> {
    let destination = relationship.destination();
    let related = without_limits(related);
    let mut statement = LoadStatement::new();
    for name in path.iter().rev() {
        statement = LoadStatement::from((name.as_str(), statement));
    }
    let loaded = crate::load(records.to_vec(), statement, nested_options(query))?;
    let ends: Vec<Vec<Record>> = loaded
        .into_iter()
        .map(|record| {
            path.iter().fold(vec![record], |records, name| {
                records.iter().flat_map(|record| record.related_list(*name)).collect()
            })
        })
        .collect();
    let at_end = |records: &[Record]| pkey_filter(records, destination.primary_key());
    if needs_parent(relationship, &related)? {
        return fetch_one_by_one(relationship, related, records, |position, record| {
            vec![(record.clone(), Some(at_end(&ends[position])))]
        });
    }
    let found =
        unpaginated_read(related.filter(at_end(&ends.concat())), None, read_options(relationship))?;
    let mut linked = Linked::new(records.len());
    for (ends, positions) in ends.iter().zip(&mut linked.by_source) {
        let mut index = FieldIndex::by_primary_key(destination);
        ends.iter().for_each(|record| index.insert_record(record, ()));
        let is_end = |(_, record): &(usize, &Record)| !index.get_record(record).is_empty();
        positions.extend(found.iter().enumerate().filter(is_end).map(|(position, _)| position));
    }
    linked.records = found;
    Ok(linked)
}

/// Reads the related records of each source record on their own, since what `parent(..)` refers to is
/// different for each. `parts` are the parents for a source record, with the rest of the filter for
/// the records that are related through them.
fn fetch_one_by_one(
    relationship: &Relationship,
    related: Query,
    records: &[Record],
    parts: impl Fn(usize, &Record) -> Vec<(Record, Option<Expr>)>,
) -> Result<Linked> {
    const POSITION: &str = "__position__";
    let parts: Vec<_> =
        records.iter().enumerate().map(|(source, record)| parts(source, record)).collect();
    let parents = parts.iter().flatten().map(|(parent, _)| parent.clone()).collect();
    let mut parents = load_for_related(parents, &related, relationship)?.into_iter();
    let mut linked = Linked::new(records.len());
    for (parts, positions) in parts.into_iter().zip(&mut linked.by_source) {
        let mut found = vec![];
        let mut with_sort_values = vec![];
        // Otherwise the data layer has sorted the records.
        let needs_sort = parts.len() > 1 || sort_has_parent_expr(&related.sort);
        for ((_, restriction), parent) in parts.into_iter().zip(&mut parents) {
            let mut related = related.clone();
            if let Some(filter) = &related.filter {
                let filter = resolve_loaded_parent(filter, &parent, relationship.source())?;
                related.filter = Some(filter);
            }
            if let Some(restriction) = restriction {
                related = related.filter(restriction);
            }
            let sort = related.sort.clone();
            let opts = EvalOpts {
                parent: vec![parent],
                resource: Some(related.resource),
                domain: related.domain,
                actor: related.private.actor.clone(),
                tenant: related.tenant.clone(),
                ..Default::default()
            };
            let records = unpaginated_read(related, None, read_options(relationship))?;
            if needs_sort {
                let mut copies = records.clone();
                for (position, copy) in (found.len()..).zip(&mut copies) {
                    copy.put_metadata(POSITION, position);
                }
                with_sort_values.extend(runtime_sort_keeping_values(copies, &sort, &opts)?);
            }
            found.extend(records);
        }
        if needs_sort {
            let mut records: Vec<Option<Record>> = found.into_iter().map(Some).collect();
            let sorted = sort_by_kept_values(with_sort_values, &related.sort);
            let positions = sorted.iter().filter_map(|copy| copy.get_metadata(POSITION)?.as_int());
            found = positions.filter_map(|position| records[position as usize].take()).collect();
        }
        positions.extend(linked.records.len()..linked.records.len() + found.len());
        linked.records.extend(found);
    }
    Ok(linked)
}
fn fetch_manual(
    relationship: &Arc<Relationship>,
    related: Query,
    query: &Query,
    records: &[Record],
) -> Result<Linked> {
    let manual = manual_module(relationship)
        .ok_or_else(|| AshError::framework("the relationship is not manual"))?;
    let mut destination_query = related.clone();
    destination_query.load.clear();
    let context = ManualRelationshipContext {
        base: Context {
            source_context: query.context.clone(),
            tenant: related.tenant.clone(),
            ..related.build_context()
        },
        relationship: relationship.clone(),
        query: destination_query,
    };
    let mut linked = match manual.load(records, &context)? {
        RelatedRecords::InOrder(related) => link_in_order(records, related),
        RelatedRecords::ByKey(related) => link_by_key(relationship.source(), records, related),
    };
    let opts = nested_options(&related);
    linked.records = crate::load_query(linked.records, related, opts)?;
    Ok(linked)
}
/// Gives each source record the result at its position. Missing results are empty ones.
fn link_in_order(records: &[Record], result: Vec<Vec<Record>>) -> Linked {
    let mut linked = Linked::new(records.len());
    for (positions, related) in linked.by_source.iter_mut().zip(result) {
        positions.extend(linked.records.len()..linked.records.len() + related.len());
        linked.records.extend(related);
    }
    linked
}
/// Finds the result for each source record. Keys are the value of the primary key, or a map with all
/// of its fields.
fn link_by_key(source: Resource, records: &[Record], result: RelatedByKey) -> Linked {
    let mut index = FieldIndex::by_primary_key(source);
    let mut linked = Linked::new(records.len());
    for (key, related) in result {
        let start = linked.records.len();
        linked.records.extend(related);
        let positions = start..linked.records.len();
        match &key {
            Value::Map(map) => {
                let values = index.values_in(map);
                index.insert(&values, positions);
            }
            value => index.insert(std::slice::from_ref(value), positions),
        }
    }
    for (record, positions) in records.iter().zip(&mut linked.by_source) {
        if let Some(found) = index.get_record(record).first() {
            positions.extend(found.clone());
        }
    }
    linked
}
