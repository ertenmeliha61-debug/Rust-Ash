//! Running queries.

use super::table::primary_key;
use super::transaction::{self, TableView};
use crate::data_layer::memory::{self, Reader, Row};
use crate::data_layer::ordered::Scan;
use crate::data_layer::{LateralJoinLink, api};
use crate::error::Result;
use crate::expr::EvalOpts;
use crate::filter::Filter;
use crate::filter::runtime::as_of_matches;
use crate::filter::uses_relationship_of_parent;
use crate::query::{Aggregate, CombinationType, QueryCalculation};
use crate::resource::RelationshipType;
use crate::sort::Sort;
use crate::sort::runtime::{runtime_distinct, runtime_sort_keeping_values, sort_by_kept_values};
use crate::types::{self, TypeRef};
use crate::{AshError, Atom, Domain, Expr, Keyword, Map, Query, Record, Resource, Value};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A query of the ETS data layer.
#[derive(Clone)]
pub struct EtsQuery {
    pub resource: Resource,
    pub domain: Option<Domain>,
    pub filter: Option<Filter>,
    pub sort: Sort,
    pub distinct: Sort,
    pub distinct_sort: Sort,
    pub limit: Option<usize>,
    pub offset: usize,
    pub select: Option<Vec<Atom>>,
    pub tenant: Option<Value>,
    pub as_of: Option<DateTime<Utc>>,
    pub context: Map,
    pub aggregates: Vec<Aggregate>,
    pub calculations: Vec<(QueryCalculation, Expr)>,
    pub combination_of: Vec<(CombinationType, EtsQuery)>,
}
impl EtsQuery {
    pub fn new(resource: Resource, domain: Option<Domain>) -> Self {
        EtsQuery {
            resource,
            domain,
            filter: None,
            sort: vec![],
            distinct: vec![],
            distinct_sort: vec![],
            limit: None,
            offset: 0,
            select: None,
            tenant: None,
            as_of: None,
            context: Map::new(),
            aggregates: vec![],
            calculations: vec![],
            combination_of: vec![],
        }
    }
    /// Adds a condition to the filter.
    pub fn and_filter(&mut self, filter: &Filter) -> Result<()> {
        self.filter = Some(match self.filter.take() {
            Some(existing) => existing.and(filter.clone())?,
            None => filter.clone(),
        });
        Ok(())
    }
    pub fn reader(&self) -> Reader {
        Reader::from_context(self.domain, &self.context)
    }
    pub fn run(&self) -> Result<Vec<Record>> {
        self.run_for(&[])
    }
    /// Runs the query with the records that `parent(..)` refers to, innermost first.
    fn run_for(&self, parents: &[Record]) -> Result<Vec<Record>> {
        match self.first_records(parents)? {
            Some(records) => self.finish(records, parents),
            None => self.run_on(self.stored_records(parents)?, parents),
        }
    }
    /// Reads no more than needed when the table has the order of the query.
    fn first_records(&self, parents: &[Record]) -> Result<Option<Vec<Record>>> {
        let resource = self.resource;
        let (Some(limit), true, true, false) = (
            self.limit,
            self.combination_of.is_empty(),
            self.distinct.is_empty(),
            resource.is_temporal(),
        ) else {
            return Ok(None);
        };
        let filter = self.filter.as_ref();
        if filter.and_then(|filter| memory::exact_primary_keys(resource, filter)).is_some() {
            return Ok(None);
        }
        let Some(scan) = Scan::new(resource, &self.sort, filter) else { return Ok(None) };
        transaction::check(resource)?;
        let Some(table) = TableView::find(resource, self.tenant.as_ref()) else {
            return Ok(Some(vec![]));
        };
        let reader = self.reader();
        let records = scan.run(
            resource,
            self.offset.saturating_add(limit),
            |values| Arc::new(resource.primary_key().iter().copied().zip(values).collect()),
            |start, descending, count| table.chunk(start, descending, count),
            |records| reader.filter_with_parents(records, filter, parents),
        );
        records.map(Some)
    }

    /// The records before anything else than combinations is applied.
    fn stored_records(&self, parents: &[Record]) -> Result<Vec<Record>> {
        if self.combination_of.is_empty() {
            transaction::check(self.resource)?;
            memory::cast_rows(self.stored_rows()?, self.resource)
        } else {
            self.combine(parents)
        }
    }
    fn stored_rows(&self) -> Result<Vec<Arc<Row>>> {
        let Some(table) = TableView::find(self.resource, self.tenant.as_ref()) else {
            return Ok(vec![]);
        };
        let filter = self.filter.as_ref().filter(|_| !self.resource.is_temporal());
        match filter.and_then(|filter| memory::exact_primary_keys(self.resource, filter)) {
            Some(keys) => {
                let read = |key: Vec<(Atom, Value)>| table.get(&Arc::new(key)).transpose();
                keys.into_iter().filter_map(read).collect()
            }
            None => table.rows(),
        }
    }
    /// Applies the query to records that were already read.
    fn run_on(&self, records: Vec<Record>, parents: &[Record]) -> Result<Vec<Record>> {
        let records = as_of_matches(records, self.resource, self.as_of);
        let reader = self.reader();
        let records = reader.filter_with_parents(records, self.filter.as_ref(), parents)?;
        if records.is_empty() {
            return Ok(records);
        }
        let sort = |records: Vec<Record>, sort: &Sort| {
            runtime_sort_keeping_values(records, sort, &self.eval_opts(&reader, parents))
        };
        let records = self.distinct_and_sort(records, sort, &self.eval_opts(&reader, parents))?;
        self.finish(records, parents)
    }
    /// Applies the query to the records that a source is linked to by join records. There,
    /// `parent(..)` with the path of the join relationship refers to the join record that leads to
    /// the record, instead of any of the source.
    fn run_on_joined(
        &self,
        joined: Vec<(Record, Record)>,
        source: &Record,
        join_relationship: Atom,
    ) -> Result<Vec<Record>> {
        const JOIN_RECORD: &str = "__join_record__";
        let reader = self.reader();
        let parents = |record: &Record| {
            let join_record = record.get_metadata(JOIN_RECORD).cloned().unwrap_or(Value::Nil);
            [source.clone().with(join_relationship, join_record.wrap_list())]
        };
        let mut records = vec![];
        for (mut record, join_record) in joined {
            record.put_metadata(JOIN_RECORD, join_record);
            let parents = parents(&record);
            let candidates = as_of_matches(vec![record], self.resource, self.as_of);
            records.extend(reader.filter_with_parents(
                candidates,
                self.filter.as_ref(),
                &parents,
            )?);
        }
        let sort = |records: Vec<Record>, sort: &Sort| {
            let keep_values = |record: Record| {
                let opts = self.eval_opts(&reader, &parents(&record));
                runtime_sort_keeping_values(vec![record], sort, &opts)
            };
            let records = records.into_iter().map(keep_values).collect::<Result<Vec<_>>>()?;
            Ok(sort_by_kept_values(records.into_iter().flatten().collect(), sort))
        };
        let source = std::slice::from_ref(source);
        let records = self.distinct_and_sort(records, sort, &self.eval_opts(&reader, source))?;
        let mut records = self.finish(records, source)?;
        for record in &mut records {
            record.metadata.remove_name(JOIN_RECORD);
        }
        Ok(records)
    }
    /// Applies what comes after filtering and sorting.
    fn finish(&self, mut records: Vec<Record>, parents: &[Record]) -> Result<Vec<Record>> {
        if self.offset > 0 {
            records.drain(..self.offset.min(records.len()));
        }
        records.truncate(self.limit.unwrap_or(usize::MAX));
        let records = memory::add_aggregates(records, &self.aggregates, self.domain)?;
        let calculations = &self.calculations;
        memory::add_calculations(records, calculations, self.resource, self.domain, parents)
    }
    fn eval_opts(&self, reader: &Reader, parents: &[Record]) -> EvalOpts {
        // The parts of a combination can contribute the same record more than once, with different
        // calculations.
        let maybe_not_distinct = self.combination_of.iter().any(|(type_, part)| {
            *type_ == CombinationType::UnionAll || !part.calculations.is_empty()
        });
        EvalOpts {
            actor: None,
            maybe_not_distinct,
            parent: parents.to_vec(),
            ..reader.eval_opts(self.resource)
        }
    }
    fn distinct_and_sort(
        &self,
        records: Vec<Record>,
        sort: impl Fn(Vec<Record>, &Sort) -> Result<Vec<Record>>,
        opts: &EvalOpts,
    ) -> Result<Vec<Record>> {
        if self.distinct.is_empty() {
            return sort(records, &self.sort);
        }
        if self.distinct_sort.is_empty() {
            return runtime_distinct(sort(records, &self.sort)?, &self.distinct, opts);
        }
        let sorted = sort(records, &self.distinct_sort)?;
        sort(runtime_distinct(sorted, &self.distinct, opts)?, &self.sort)
    }
    /// Whether the filter or a sort uses `parent(relationship.field)`.
    fn uses_relationship_of_parent(&self, relationship: Atom) -> bool {
        let uses = |expr: &Expr| uses_relationship_of_parent(expr, relationship);
        let mut sorts = self.sort.iter().chain(&self.distinct_sort).chain(&self.distinct);
        self.filter.as_ref().and_then(|filter| filter.expression.as_ref()).is_some_and(uses)
            || sorts.any(|item| item.expression().is_some_and(|expr| uses(&expr)))
    }

    /// Runs the parts of a combination and combines the results.
    fn combine(&self, parents: &[Record]) -> Result<Vec<Record>> {
        let fields = CombinedFields::new(self.resource, &self.combination_of[0].1);
        let mut records: Vec<Record> = vec![];
        for (type_, part) in &self.combination_of {
            let part = EtsQuery { tenant: self.tenant.clone(), ..part.clone() };
            let mut results = part.run_for(parents)?;
            results.iter_mut().for_each(|record| fields.promote(record));
            match type_ {
                CombinationType::Base | CombinationType::UnionAll => records.append(&mut results),
                CombinationType::Union => {
                    let seen = fields.index(&records);
                    results.retain(|record| !seen.contains(record));
                    records.append(&mut results);
                }
                CombinationType::Intersect => {
                    let index = fields.index(&results);
                    records.retain(|record| index.contains(record));
                }
                CombinationType::Except => {
                    let index = fields.index(&results);
                    records.retain(|record| !index.contains(record));
                }
            }
        }
        Ok(records)
    }
}

/// The fields that decide whether the results of two parts of a combination are the same.
struct CombinedFields {
    /// Fields whose values are compared as they are.
    simple: Vec<Value>,
    /// Fields that are compared by their type.
    typed: Vec<(Value, TypeRef, Keyword)>,
    /// Calculations that take the place of a field of the resource.
    promoted: Vec<Atom>,
}
impl CombinedFields {
    fn new(resource: Resource, first: &EtsQuery) -> Self {
        let select =
            first.select.clone().unwrap_or_else(|| resource.selected_by_default_attribute_names());
        let attributes = select
            .iter()
            .filter_map(|name| resource.attribute(*name))
            .map(|a| (Value::Atom(a.name), Some(a.type_.clone()), a.constraints.clone()));
        let calculations = first
            .calculations
            .iter()
            .map(|(c, _)| (c.name.clone(), c.type_.clone(), c.constraints.clone()));
        let mut fields = CombinedFields { simple: vec![], typed: vec![], promoted: vec![] };
        let mut names = HashSet::new();
        for (name, type_, constraints) in attributes.chain(calculations) {
            if !names.insert(name.clone()) {
                continue;
            }
            match type_ {
                Some(type_) if !types::simple_equality(&type_) => {
                    fields.typed.push((name, type_, constraints))
                }
                _ => fields.simple.push(name),
            }
        }
        fields.promoted = first
            .calculations
            .iter()
            .filter_map(|(calculation, _)| calculation.name.as_atom())
            .filter(|name| {
                resource.attribute(*name).is_some()
                    || resource.calculation(*name).is_some()
                    || resource.aggregate(*name).is_some()
            })
            .collect();
        fields
    }
    fn promote(&self, record: &mut Record) {
        for name in &self.promoted {
            if let Some(value) = record.calculations.remove(&Value::Atom(*name)) {
                record.fields.insert(*name, value);
            }
        }
    }
    fn value(record: &Record, name: &Value) -> Value {
        match record.calculations.get(name) {
            Some(value) => value.clone(),
            None => name.as_atom().map_or(Value::Nil, |name| record.value(name)),
        }
    }
    fn index(&self, records: &[Record]) -> CombinedIndex<'_> {
        let mut entries: HashMap<Vec<Value>, Vec<Vec<Value>>> = HashMap::new();
        for record in records {
            let (simple, typed) = self.values(record);
            entries.entry(simple).or_default().push(typed);
        }
        CombinedIndex { fields: self, entries }
    }
    fn values(&self, record: &Record) -> (Vec<Value>, Vec<Value>) {
        let simple = self.simple.iter().map(|name| Self::value(record, name)).collect();
        let typed = self.typed.iter().map(|(name, ..)| Self::value(record, name)).collect();
        (simple, typed)
    }
}
struct CombinedIndex<'a> {
    fields: &'a CombinedFields,
    entries: HashMap<Vec<Value>, Vec<Vec<Value>>>,
}
impl CombinedIndex<'_> {
    fn contains(&self, record: &Record) -> bool {
        let (simple, typed) = self.fields.values(record);
        self.entries.get(&simple).is_some_and(|candidates| {
            candidates.iter().any(|candidate| {
                (self.fields.typed.iter().zip(candidate).zip(&typed))
                    .all(|(((_, type_, constraints), a), b)| types::equal(type_, a, b, constraints))
            })
        })
    }
}

// ---------------------------------------------------------------------------------- Lateral joins

/// Runs the query once for each source record.
pub(super) fn run_with_lateral_join(
    query: EtsQuery,
    root_data: &[Record],
    path: &[LateralJoinLink],
) -> Result<Vec<Record>> {
    let (first, steps) = path
        .split_first()
        .ok_or_else(|| AshError::framework("a lateral join needs at least one relationship"))?;
    let sources = join_sources(first, root_data, query.domain)?;
    if sources.is_empty() {
        return Ok(vec![]);
    }
    let candidates = Candidates::new(&query, first, steps)?;
    let mut results = vec![];
    for source in &sources {
        let key = Value::map(primary_key(source.resource, source).into_iter().collect());
        for mut record in candidates.run_for(source)? {
            record.put_metadata("__lateral_join_source__", key.clone());
            results.push(record);
        }
    }
    Ok(results)
}

/// Reads the source records again, since the ones that were given may not have every attribute.
fn join_sources(
    link: &LateralJoinLink,
    root_data: &[Record],
    domain: Option<Domain>,
) -> Result<Vec<Record>> {
    let resource = link.query.resource;
    let mut query = Query::new(resource);
    query.tenant = link.query.tenant.clone();
    query.to_tenant = link.query.to_tenant.clone();
    query.as_of = link.query.as_of.clone();
    query.domain = domain;
    query.private.internal = true;
    let values = |name: Atom| {
        Value::list(root_data.iter().map(|record| record.value(name)).collect::<Vec<_>>())
    };
    let filter = match resource.primary_key() {
        [] => Expr::field(link.source_attribute).is_in(values(link.source_attribute)),
        [key] => Expr::field(*key).is_in(values(*key)),
        keys => root_data
            .iter()
            .filter_map(|record| {
                keys.iter().map(|key| Expr::field(*key).eq(record.value(*key))).reduce(Expr::and)
            })
            .reduce(Expr::or)
            .unwrap_or(Expr::Value(Value::Bool(false))),
    };
    let query = query.filter(filter).data_layer_query()?;
    Ok(api::run_query(query, resource)?)
}

/// The records that can be joined with each source.
struct Candidates<'a> {
    query: &'a EtsQuery,
    first: &'a LateralJoinLink,
    steps: &'a [LateralJoinLink],
    /// The records of the destination, read once for all sources.
    records: Vec<Record>,
    /// The positions of the records by the attribute they are joined on, when its values can be
    /// compared as they are.
    by_value: Option<HashMap<Value, Vec<usize>>>,
}
impl<'a> Candidates<'a> {
    fn new(
        query: &'a EtsQuery,
        first: &'a LateralJoinLink,
        steps: &'a [LateralJoinLink],
    ) -> Result<Self> {
        let last = steps.last().unwrap_or(first);
        let records = query.stored_records(&[])?;
        let same_type = join_type(last.query.resource, last.source_attribute)
            .zip(join_type(query.resource, last.destination_attribute))
            .is_some_and(|(a, b)| a == b && types::simple_equality(&a));
        let by_value = same_type.then(|| {
            let mut index: HashMap<Value, Vec<usize>> = HashMap::new();
            for (position, record) in records.iter().enumerate() {
                index.entry(record.value(last.destination_attribute)).or_default().push(position);
            }
            index
        });
        Ok(Candidates { query, first, steps, records, by_value })
    }
    fn run_for(&self, source: &Record) -> Result<Vec<Record>> {
        let relationship = &self.first.relationship;
        if self.steps.is_empty() {
            if relationship.no_attributes {
                return self.query.run_on(self.records.clone(), std::slice::from_ref(source));
            }
            let value = source.value(self.first.source_attribute);
            return self.joined(source, self.first.destination_attribute, vec![value]);
        }
        let by_join_record = relationship.join_relationship.filter(|join| {
            relationship.type_ == RelationshipType::ManyToMany
                && self.query.uses_relationship_of_parent(*join)
        });
        let (linked, last) = self.follow(source)?;
        if let Some(join) = by_join_record {
            return self.joined_by_record(source, last, linked, join);
        }
        let values = linked.iter().map(|record| record.value(last.source_attribute));
        if relationship.type_ != RelationshipType::ManyToMany || self.steps.len() > 1 {
            let mut values: Vec<Value> = values.filter(|value| !value.is_nil()).collect();
            let mut seen = HashSet::new();
            values.retain(|value| seen.insert(value.clone()));
            return self.joined(source, last.destination_attribute, values);
        }
        // A record that is joined several times is returned several times.
        let values: Vec<Value> = values.collect();
        let results = self.joined(source, last.destination_attribute, values.clone())?;
        let destination = self.query.resource.attribute(last.destination_attribute);
        let equal = |a: &Value, b: &Value| match destination {
            Some(attribute) => types::equal(&attribute.type_, a, b, &attribute.constraints),
            None => a == b,
        };
        Ok(results
            .into_iter()
            .flat_map(|record| {
                let own = record.value(last.destination_attribute);
                let times = values.iter().filter(|value| equal(value, &own)).count();
                std::iter::repeat_n(record, times)
            })
            .collect())
    }
    /// Runs the query over the records that the join records lead to.
    fn joined_by_record(
        &self,
        source: &Record,
        link: &LateralJoinLink,
        join_records: Vec<Record>,
        join_relationship: Atom,
    ) -> Result<Vec<Record>> {
        let destination = self.query.resource.attribute(link.destination_attribute);
        let leads_to = |join_record: &Record, record: &Record| {
            let value = join_record.value(link.source_attribute);
            let own = record.value(link.destination_attribute);
            match destination {
                Some(attribute) => {
                    types::equal(&attribute.type_, &value, &own, &attribute.constraints)
                }
                None => value == own,
            }
        };
        let mut joined = vec![];
        for join_record in join_records {
            let found: Vec<&Record> = match &self.by_value {
                Some(index) => index
                    .get(&join_record.value(link.source_attribute))
                    .into_iter()
                    .flatten()
                    .map(|position| &self.records[*position])
                    .collect(),
                None => self.records.iter().filter(|r| leads_to(&join_record, r)).collect(),
            };
            joined.extend(found.into_iter().map(|record| (record.clone(), join_record.clone())));
        }
        self.query.run_on_joined(joined, source, join_relationship)
    }
    /// Runs the query over the records with one of the values.
    fn joined(&self, source: &Record, attribute: Atom, values: Vec<Value>) -> Result<Vec<Record>> {
        let parents = std::slice::from_ref(source);
        let Some(index) = &self.by_value else {
            let expr = Expr::field(attribute).is_in(Value::list(values));
            let is_joined = Filter::parse(self.query.resource, expr)?;
            let reader = self.query.reader();
            let records =
                reader.filter_with_parents(self.records.clone(), Some(&is_joined), parents)?;
            return self.query.run_on(records, parents);
        };
        let mut positions: Vec<usize> = values
            .iter()
            .filter(|value| !value.is_nil())
            .filter_map(|value| index.get(value))
            .flatten()
            .copied()
            .collect();
        positions.sort_unstable();
        positions.dedup();
        let records = positions.into_iter().map(|position| self.records[position].clone());
        self.query.run_on(records.collect(), parents)
    }
    /// Reads the records that link a source to the destination. Each step is read once per record
    /// that it is reached from, so that `parent(..)` in its query refers to that record.
    fn follow(&self, source: &Record) -> Result<(Vec<Record>, &'a LateralJoinLink)> {
        let mut link = self.first;
        let mut records = vec![source.clone()];
        for step in self.steps {
            let mut found: Vec<Record> = vec![];
            for record in &records {
                let query = memory::resolve_parent(step.query.clone(), record, true)?;
                let value = record.value(link.source_attribute);
                let mut query = query.filter(Expr::field(link.destination_attribute).eq(value));
                query.private.internal = true;
                query.domain = self.query.domain;
                found.extend(crate::read(query, crate::opts! { authorize: false })?.into_records());
            }
            if self.steps.len() > 1 && !step.query.resource.primary_key().is_empty() {
                let mut seen = HashSet::new();
                found.retain(|record| seen.insert(primary_key(record.resource, record)));
            }
            records = found;
            link = step;
        }
        Ok((records, link))
    }
}
fn join_type(resource: Resource, attribute: Atom) -> Option<TypeRef> {
    resource.attribute(attribute).map(|attribute| attribute.type_.clone())
}
