//! Reads that are more than one `SELECT` from a table: with aggregates, or with distinct records.
//!
//! The records are chosen first, with their filter, sort and limit. Around that, aggregates are joined,
//! so that they are only computed for the records that are returned:
//!
//! ```sql
//! SELECT t0."id"::uuid, a0.c0
//! FROM (SELECT t0.*, t0."title" AS "ash_postgres.order_0" FROM "posts" AS t0
//!       WHERE .. ORDER BY t0."title" ASC NULLS LAST LIMIT 10) AS t0
//! LEFT JOIN LATERAL (SELECT (count(*))::bigint AS c0 FROM ..) AS a0 ON TRUE
//! ORDER BY t0."ash_postgres.order_0" ASC NULLS LAST
//! ```

use super::{Columns, PostgresQuery, average, rounded};
use crate::Postgres;
use crate::error::{Subject, unsupported};
use crate::expr::{ALIAS, Computed, Loads, compute_calculation, load_aggregates, uses_sql};
use crate::order::Order;
use crate::param::Param;
use crate::solve::filter_in_memory;
use crate::table::qualified;
use crate::transaction::Statement;
use crate::types::SqlType;
use ash::data_layer::memory;
use ash::error::Result;
use ash::expr::RefField;
use ash::filter::{field_has_parent_expr, has_parent_expr};
use ash::query::{Aggregate, QueryCalculation};
use ash::resource::AggregateKind;
use ash::sort::Sort;
use ash::types::{self, StorageType, TypeRef};
use ash::{AshError, ErrorKind, Expr, Filter, Keyword, Record, Resource, Value};
use std::collections::HashSet;

/// What was given for a query. A lateral join translates it again, for a table with another name.
#[derive(Clone, Default)]
pub(super) struct Given {
    pub filters: Vec<Filter>,
    pub sort: Sort,
    pub distinct: Sort,
    pub distinct_sort: Sort,
    pub aggregates: Vec<Aggregate>,
    /// The translated sort.
    pub order: Order,
    /// The translated `distinct`, with the order that decides which of the records is kept.
    pub kept: Option<(Order, Order)>,
    /// Whether something refers to the source record of a lateral join. Then the query says nothing
    /// without one.
    needs_source: bool,
}

/// Records that are chosen from a table, or from several that are joined.
pub(super) struct Chosen<'a> {
    pub from: String,
    pub condition: String,
    /// What comes before the names of their columns.
    pub prefix: &'a str,
    pub order: &'a Order,
    pub kept: Option<(&'a Order, &'a Order)>,
    pub limit: Option<usize>,
    pub offset: usize,
    pub lock: Option<&'static str>,
}
impl Chosen<'_> {
    /// A subquery with all columns of the records, and the ones for their order.
    pub fn select(&self, resource: Resource, params: &mut Vec<Param>) -> Result<String> {
        let Chosen { from, condition, prefix, order, .. } = self;
        let is_cut = self.limit.is_some() || self.offset > 0;
        let columns = format!("{prefix}*{}", order.columns());
        let mut text = match self.kept {
            None => format!("SELECT {columns} FROM {from}"),
            Some((distinct, first)) => {
                let on: Vec<&str> = distinct.0.iter().map(|(sql, _)| sql.as_str()).collect();
                // All records are the same when none of their fields is looked at.
                let on = if on.is_empty() { "TRUE".to_owned() } else { on.join(", ") };
                format!("SELECT DISTINCT ON ({on}) {columns} FROM {from}")
                    + &where_(condition)
                    + &order_by([distinct.clause(), first.clause()])
            }
        };
        let order = match self.kept {
            None => {
                text.push_str(&where_(condition));
                order.clause()
            }
            Some(_) => {
                text = format!("SELECT {ALIAS}.* FROM ({text}) AS {ALIAS}");
                order.by_columns(&format!("{ALIAS}."))
            }
        };
        if is_cut {
            text.push_str(&order_by([order]));
        }
        let mut count = |word: &str, count: usize| {
            params.push(Param::int(i64::try_from(count).unwrap_or(i64::MAX)));
            text.push_str(&format!(" {word} ${}", params.len()));
        };
        if let Some(limit) = self.limit {
            count("LIMIT", limit);
        }
        if self.offset > 0 {
            count("OFFSET", self.offset);
        }
        match self.lock {
            Some(_) if self.kept.is_some() => {
                return Err(unsupported(resource, "a lock of records that are `distinct`"));
            }
            Some(lock) => text.push_str(&format!(" {lock}")),
            None => {}
        }
        Ok(text)
    }
}
fn where_(condition: &str) -> String {
    if condition.is_empty() { String::new() } else { format!(" WHERE {condition}") }
}
pub(super) fn order_by<const N: usize>(parts: [String; N]) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    if parts.is_empty() { String::new() } else { format!(" ORDER BY {}", parts.join(", ")) }
}

/// What a statement returns for each record, and what is added to the records afterwards.
pub(super) struct Loading {
    columns: Columns,
    aggregates: Vec<Aggregate>,
    loads: Loads,
    /// The calculations that only the database can compute, which come last in a row.
    computed: Vec<(QueryCalculation, Computed)>,
    /// The other ones.
    calculations: Vec<(QueryCalculation, Expr)>,
}
impl Loading {
    /// The attributes and aggregates of a query. With `in_memory`, no aggregate is part of the
    /// statement.
    pub fn new(query: &PostgresQuery, params: &mut Vec<Param>, in_memory: bool) -> Result<Self> {
        let aggregates = query.given.aggregates.clone();
        let loads = match in_memory {
            true => Loads { others: (0..aggregates.len()).collect(), ..Loads::default() },
            false => load_aggregates(query.resource, params, &query.reader(), &aggregates),
        };
        let (in_sql, calculations): (Vec<_>, Vec<_>) =
            query.calculations.iter().cloned().partition(|(_, expr)| uses_sql(expr));
        let mut computed = vec![];
        for (calculation, expr) in in_sql {
            let value =
                compute_calculation(query.resource, params, &calculation, &expr, query.domain)
                    .map_err(|reason| unsupported(query.resource, &reason))?;
            computed.push((calculation, value));
        }
        let needs_all = in_memory || !loads.others.is_empty() || !calculations.is_empty();
        let columns = match &query.select {
            Some(select) if !needs_all => Columns::selected(query.resource, select)?,
            _ => Columns::all(query.resource)?,
        };
        Ok(Loading { columns, aggregates, loads, computed, calculations })
    }
    pub fn list(&self) -> String {
        let aggregates = self.loads.aggregated.iter().flat_map(|loaded| &loaded.columns);
        let aggregates = aggregates.map(|(sql, _)| sql.clone());
        let computed = self.computed.iter().map(|(_, computed)| computed.sql.clone());
        let columns = std::iter::once(self.columns.list());
        columns.chain(aggregates).chain(computed).collect::<Vec<_>>().join(", ")
    }
    pub fn types(&self) -> Vec<SqlType> {
        let aggregates = self.loads.aggregated.iter().flat_map(|loaded| &loaded.columns);
        let aggregates = aggregates.map(|(_, type_)| type_.clone());
        let computed = self.computed.iter().map(|(_, computed)| computed.type_.clone());
        self.columns.types().into_iter().chain(aggregates).chain(computed).collect()
    }
    pub fn joins(&self) -> &str {
        &self.loads.joins
    }
    pub fn can_fail(&self) -> bool {
        self.loads.can_fail || self.computed.iter().any(|(_, computed)| computed.can_fail)
    }
    /// The record in a row, with its aggregates.
    pub fn read(&self, mut row: Vec<Value>) -> Result<Record> {
        let mut values = row.split_off(self.columns.attributes.len().min(row.len())).into_iter();
        let mut record = self.columns.read(row)?;
        for loaded in &self.loads.aggregated {
            let aggregate = &self.aggregates[loaded.index];
            let own = values.by_ref().take(loaded.columns.len()).collect();
            let value = value_of(aggregate, own, loaded.type_.as_ref())?;
            match aggregate.load {
                Some(field) => record.fields.insert(field, value),
                None => record.aggregates.insert(aggregate.name.clone(), value),
            };
        }
        for ((calculation, computed), value) in self.computed.iter().zip(values) {
            let value = (computed.cast)(value)?;
            match calculation.load {
                Some(field) => record.fields.insert(field, value),
                None => record.calculations.insert(calculation.name.clone(), value),
            };
        }
        Ok(record)
    }
    /// The calculations that are not part of the statement.
    pub fn calculations(&self) -> &[(QueryCalculation, Expr)] {
        &self.calculations
    }
    /// Adds the aggregates that are not part of the statement.
    pub fn add_others(&self, records: Vec<Record>, query: &PostgresQuery) -> Result<Vec<Record>> {
        let others: Vec<Aggregate> =
            self.loads.others.iter().map(|index| self.aggregates[*index].clone()).collect();
        memory::add_aggregates(records, &others, query.domain)
    }
}
/// The value of an aggregate, from the columns that it is made of.
fn value_of(
    aggregate: &Aggregate,
    columns: Vec<Value>,
    type_: Option<&(TypeRef, Keyword)>,
) -> Result<Value> {
    let mut columns = columns.into_iter();
    let first = columns.next().unwrap_or_default();
    let read = |value: Value| match type_ {
        Some((type_, constraints)) if !value.is_nil() => {
            types::cast_stored(type_, value, constraints).map_err(|_| {
                AshError::new(ErrorKind::InvalidStoredData)
                    .resource(aggregate.related_resource())
                    .with("aggregate", aggregate.name.clone())
            })
        }
        _ => Ok(value),
    };
    let value = match &aggregate.kind {
        AggregateKind::Avg => average(first, columns.next().unwrap_or_default()),
        AggregateKind::Sum => rounded(first),
        AggregateKind::First | AggregateKind::Max | AggregateKind::Min => read(first)?,
        AggregateKind::List => {
            let items = first.into_list().unwrap_or_default().into_iter().map(read);
            let mut items = items.collect::<Result<Vec<Value>>>()?;
            if aggregate.uniq {
                let mut seen = HashSet::with_capacity(items.len());
                items.retain(|item| seen.insert(item.clone()));
            }
            return Ok(items.into());
        }
        _ => first,
    };
    Ok(if value.is_nil() { aggregate.default_value.clone() } else { value })
}

impl PostgresQuery {
    /// Remembers a filter. Returns whether it refers to the source record of a lateral join, in which
    /// case it can not be translated yet.
    pub(super) fn is_about_source(&mut self, filter: &Filter) -> bool {
        self.given.filters.push(filter.clone());
        let needs_source = filter.expression.as_ref().is_some_and(has_parent_expr);
        self.needs_source(needs_source)
    }
    /// The same for the sort.
    pub(super) fn is_sorted_by_source(&mut self, sort: &Sort) -> bool {
        self.given.sort = sort.clone();
        self.needs_source(sort.iter().any(|item| field_has_parent_expr(&item.field)))
    }
    fn needs_source(&mut self, needs_source: bool) -> bool {
        if needs_source {
            self.given.needs_source = true;
            // Whatever happens to this query, it does not find more than it may.
            self.conditions.push("FALSE".to_owned());
        }
        needs_source
    }
    /// The query, if it can run without a lateral join.
    pub fn of_itself(self) -> Result<Self> {
        match self.given.needs_source {
            true => Err(unsupported(
                self.resource,
                "`parent` outside of `exists` and the filter of a relationship",
            )),
            false => Ok(self),
        }
    }
    /// Only keeps the first of the records with the same values.
    pub fn distinct(&mut self, distinct: &Sort) -> Result<()> {
        for item in distinct {
            let type_ = match &item.field {
                RefField::Name(name) => self.resource.attribute(*name).map(|a| a.type_.clone()),
                RefField::Attribute(attribute) => Some(attribute.type_.clone()),
                RefField::Calculation(calculation) => calculation.type_.clone(),
                RefField::Aggregate(aggregate) => aggregate.type_.clone(),
            };
            let storage = type_.map(|type_| types::storage_type(&type_, &Keyword::default()));
            // In an interval, a month is the same as 30 days.
            if storage == Some(StorageType::Duration) {
                return Err(unsupported(self.resource, "`distinct` by a duration"));
            }
        }
        self.given.distinct = distinct.clone();
        let first = match self.given.distinct_sort.is_empty() {
            true => self.given.sort.clone(),
            false => self.given.distinct_sort.clone(),
        };
        let mut sorts = distinct.iter().chain(&first);
        let needs_source = sorts.any(|item| field_has_parent_expr(&item.field));
        if self.needs_source(needs_source) || self.given.needs_source {
            return Ok(());
        }
        let (distinct, distinct_can_fail) = self.translate(|t| t.sort(distinct))?;
        let (first, first_can_fail) = self.translate(|t| t.sort(&first))?;
        self.can_fail |= distinct_can_fail || first_can_fail;
        self.given.kept = Some((distinct, first));
        Ok(())
    }
    /// Decides which record is the first. This has to be known before `distinct`.
    pub fn distinct_sort(&mut self, sort: &Sort) {
        self.given.distinct_sort = sort.clone();
    }
    pub(super) fn is_distinct(&self) -> bool {
        self.given.kept.is_some() || !self.given.distinct.is_empty()
    }
    pub fn load_aggregates(&mut self, aggregates: Vec<Aggregate>) {
        self.given.aggregates.extend(aggregates);
    }

    /// Whether the query needs more than a plain `SELECT`.
    pub(super) fn is_more_than_a_table(&self) -> bool {
        self.given.needs_source
            || !self.given.aggregates.is_empty()
            || self.given.kept.is_some()
            || self.calculations.iter().any(|(_, expr)| uses_sql(expr))
    }
    fn chosen(&self) -> Result<Chosen<'_>> {
        Ok(Chosen {
            from: format!("{} AS {ALIAS}", qualified(self.resource)?),
            condition: self.conditions.join(" AND "),
            prefix: "t0.",
            order: &self.given.order,
            kept: self.given.kept.as_ref().map(|(distinct, first)| (distinct, first)),
            limit: self.limit,
            offset: self.offset,
            lock: self.lock,
        })
    }
    /// [`PostgresQuery::statement`] for distinct records.
    pub(super) fn distinct_statement(
        &self,
        columns: &str,
        types: Vec<SqlType>,
    ) -> Result<Statement> {
        let mut params = self.params.clone();
        let chosen = self.chosen()?.select(self.resource, &mut params)?;
        let order = match self.order.is_empty() {
            true => String::new(),
            false => self.given.order.by_columns(&format!("{ALIAS}.")),
        };
        let text = format!("SELECT {columns} FROM ({chosen}) AS {ALIAS}{}", order_by([order]));
        Ok(Statement { text, params, columns: types, can_fail: self.can_fail })
    }
    /// Reads the records with their aggregates.
    pub(super) fn run_page(&self) -> Result<Vec<Record>> {
        let (statement, loading) = self.page()?;
        let rows = statement.run(Postgres::repo(self.resource), &Subject::read(self.resource))?;
        let read = rows.into_iter().map(|row| loading.read(row));
        let mut records = read.collect::<Result<Vec<Record>>>()?;
        if self.can_raise() {
            records = self.check_in_memory(records, &[])?;
        }
        let records = loading.add_others(records, self)?;
        memory::add_calculations(records, loading.calculations(), self.resource, self.domain, &[])
    }
    pub(super) fn page(&self) -> Result<(Statement, Loading)> {
        let mut query = self.clone().of_itself()?;
        // What can raise an error is checked in memory, and the limit only applies after that.
        let raises = self.can_raise();
        if raises {
            self.check_raising()?;
            (query.limit, query.offset) = (None, 0);
        }
        let mut params = std::mem::take(&mut query.params);
        let loading = Loading::new(&query, &mut params, raises)?;
        let chosen = query.chosen()?.select(self.resource, &mut params)?;
        let order = query.given.order.by_columns(&format!("{ALIAS}."));
        let text = format!(
            "SELECT {} FROM ({chosen}) AS {ALIAS}{}{}",
            loading.list(),
            loading.joins(),
            order_by([order])
        );
        let can_fail = self.can_fail || loading.can_fail();
        Ok((Statement { text, params, columns: loading.types(), can_fail }, loading))
    }
    /// Refuses what has to happen after a filter that is checked in memory.
    pub(super) fn check_raising(&self) -> Result<()> {
        match self.is_distinct() {
            true => Err(unsupported(self.resource, "`distinct` with a filter that raises errors")),
            false => Ok(()),
        }
    }
    /// Applies the filters that can raise an error, and then the limit.
    pub(super) fn check_in_memory(
        &self,
        mut records: Vec<Record>,
        parents: &[Record],
    ) -> Result<Vec<Record>> {
        let reader = self.reader();
        for filter in &self.raising {
            records = filter_in_memory(&reader, records, filter, parents)?;
        }
        records.drain(..self.offset.min(records.len()));
        records.truncate(self.limit.unwrap_or(usize::MAX));
        Ok(records)
    }
}
