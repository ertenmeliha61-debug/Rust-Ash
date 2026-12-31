//! Reading.

mod lateral;
mod page;
#[cfg(test)]
mod tests;

pub(crate) use lateral::can_join_laterally;

use crate::Postgres;
use crate::error::{Subject, unsupported};
use crate::expr::{ALIAS, Translated, Translator, attribute_column};
use crate::param::Param;
use crate::solve::filter_in_memory;
use crate::table::{not_storable, qualified};
use crate::transaction::{MAX_PARAMS, Statement};
use crate::types::{SqlType, quote};
use ash::data_layer::LockType;
use ash::data_layer::memory::{self, Reader, Row};
use ash::error::Result;
use ash::expr::{BoolOp, RefField};
use ash::filter::other_data_layers::run_other_data_layer_filters_as;
use ash::filter::relationship_paths;
use ash::query::{Aggregate, QueryCalculation};
use ash::resource::{AggregateKind, Attribute};
use ash::sort::Sort;
use ash::value::{RecordState, decimal};
use ash::{Atom, Domain, Expr, Filter, Map, Record, Resource, Value, types};
use std::sync::Arc;

/// A query of the PostgreSQL data layer. Everything is translated as soon as it is known, so that
/// a query with something that has no counterpart in SQL fails before it runs.
#[derive(Clone)]
pub(crate) struct PostgresQuery {
    pub resource: Resource,
    domain: Option<Domain>,
    /// Who it runs for, once that is known.
    reader: Option<Reader>,
    pub params: Vec<Param>,
    conditions: Vec<String>,
    /// The conditions that can end in an error of Ash, which SQL can not raise.
    raising: Vec<Filter>,
    order: String,
    limit: Option<usize>,
    offset: usize,
    select: Option<Vec<Atom>>,
    calculations: Vec<(QueryCalculation, Expr)>,
    lock: Option<&'static str>,
    can_fail: bool,
    given: page::Given,
}

/// The attributes of a resource that a statement returns.
pub(crate) struct Columns {
    resource: Resource,
    attributes: Vec<(&'static Attribute, SqlType)>,
}
impl Columns {
    pub fn all(resource: Resource) -> Result<Self> {
        Columns::where_(resource, |_| true)
    }
    fn selected(resource: Resource, select: &[Atom]) -> Result<Self> {
        Columns::where_(resource, |a| a.primary_key || a.always_select || select.contains(&a.name))
    }
    fn where_(resource: Resource, is_wanted: impl Fn(&Attribute) -> bool) -> Result<Self> {
        let typed = |attribute: &'static Attribute| match SqlType::of(attribute) {
            Some(type_) => Ok((attribute, type_)),
            None => Err(not_storable(resource, attribute)),
        };
        let wanted = resource.attributes().iter().filter(|attribute| is_wanted(attribute));
        Ok(Columns { resource, attributes: wanted.map(typed).collect::<Result<_>>()? })
    }
    /// The list for `SELECT` or `RETURNING`. The columns may have other types than the ones that
    /// their values are read as.
    pub fn list(&self) -> String {
        self.list_from(&format!("{ALIAS}."))
    }
    /// The same for a table with another name.
    fn list_from(&self, prefix: &str) -> String {
        let column = |(attribute, type_): &(&Attribute, SqlType)| {
            let type_ = if type_.is_ci() { type_.wire_name() } else { type_.name() };
            format!("{prefix}{}::{type_}", quote(&attribute.source))
        };
        self.attributes.iter().map(column).collect::<Vec<_>>().join(", ")
    }
    pub fn types(&self) -> Vec<SqlType> {
        self.attributes.iter().map(|(_, type_)| type_.clone()).collect()
    }
    /// The record in a row. Values after the columns are ignored.
    pub fn read(&self, values: Vec<Value>) -> Result<Record> {
        let names = self.attributes.iter().map(|(attribute, _)| attribute.name);
        let row: Row = names.zip(values).collect();
        let mut record = Record::new(self.resource);
        for (attribute, _) in &self.attributes {
            let value = memory::cast_field(&row, attribute, self.resource)?;
            record.fields.insert(attribute.name, value);
        }
        record.state = RecordState::Loaded;
        Ok(record)
    }
}

/// Whether a condition is about the record that a path leads to. All conditions about a path have to
/// hold for the same one.
fn follows_path(expr: &Expr) -> bool {
    relationship_paths(expr, false).iter().any(|path| !path.is_empty())
}
fn is_about_related(expr: &Expr) -> bool {
    expr.any(&mut |expr| match expr {
        Expr::Ref(reference) => !reference.relationship_path.is_empty(),
        Expr::Exists(exists) => exists.related(),
        _ => false,
    })
}

/// The clause for a lock, if it is one that PostgreSQL has.
pub(crate) fn lock_clause(lock: &LockType) -> Option<&'static str> {
    const LOCKS: [&str; 12] = [
        "FOR UPDATE",
        "FOR UPDATE NOWAIT",
        "FOR UPDATE SKIP LOCKED",
        "FOR NO KEY UPDATE",
        "FOR NO KEY UPDATE NOWAIT",
        "FOR NO KEY UPDATE SKIP LOCKED",
        "FOR SHARE",
        "FOR SHARE NOWAIT",
        "FOR SHARE SKIP LOCKED",
        "FOR KEY SHARE",
        "FOR KEY SHARE NOWAIT",
        "FOR KEY SHARE SKIP LOCKED",
    ];
    match lock {
        LockType::ForUpdate => Some(LOCKS[0]),
        LockType::Custom(lock) => LOCKS.into_iter().find(|known| *known == lock),
    }
}

impl PostgresQuery {
    pub fn new(resource: Resource, domain: Option<Domain>) -> Self {
        PostgresQuery {
            resource,
            domain,
            reader: None,
            params: vec![],
            conditions: vec![],
            raising: vec![],
            order: String::new(),
            limit: None,
            offset: 0,
            select: None,
            calculations: vec![],
            lock: None,
            can_fail: false,
            given: page::Given::default(),
        }
    }
    fn translate<T>(&mut self, f: impl FnOnce(&mut Translator<'_>) -> Translated<T>) -> Result<T> {
        f(&mut translator(self.resource, &mut self.params, self.reader.as_ref()))
            .map_err(|reason| unsupported(self.resource, &reason))
    }
    /// Says who the query runs for. The context of a read tells that as well.
    pub fn read_for(&mut self, reader: Reader) {
        self.reader = Some(reader);
    }
    fn reader(&self) -> Reader {
        let unknown = || Reader { domain: self.domain, ..Reader::default() };
        self.reader.clone().unwrap_or_else(unknown)
    }
    /// Adds a condition. The parts of it that can raise an error are checked in memory, on the
    /// records that match the others. What is about records in other data layers or databases is
    /// read first, unless Ash did that already, which it only does for reads.
    pub fn filter(&mut self, filter: &Filter) -> Result<()> {
        let conditions = filter.expression.iter().flat_map(|expr| expr.operands(BoolOp::And));
        let conditions: Vec<&Expr> = conditions.collect();
        let raises_about_path =
            conditions.iter().any(|condition| memory::raises(condition) && follows_path(condition));
        let (raising, others): (Vec<&Expr>, Vec<&Expr>) =
            conditions.into_iter().partition(|condition| {
                memory::raises(condition) || raises_about_path && follows_path(condition)
            });
        let filter_of = |conditions: Vec<&Expr>| Filter {
            resource: self.resource,
            expression: conditions.into_iter().cloned().reduce(Expr::and),
        };
        let (raising, others) = (filter_of(raising), filter_of(others));
        if raising.expression.is_some() {
            self.raising.push(raising);
        }
        let others = if others.expression.as_ref().is_some_and(is_about_related) {
            let Reader { tenant, actor, .. } = self.reader();
            run_other_data_layer_filters_as(self.domain, &others, tenant.as_ref(), actor.as_ref())?
        } else {
            others
        };
        if self.is_about_source(&others) {
            return Ok(());
        }
        if let Some((condition, can_fail)) = self.translate(|t| t.filter(&others))? {
            self.conditions.push(condition);
            self.can_fail |= can_fail;
        }
        Ok(())
    }
    /// Whether a part of the filter is checked in memory.
    pub fn can_raise(&self) -> bool {
        !self.raising.is_empty()
    }
    pub fn sort(&mut self, sort: &Sort) -> Result<()> {
        if self.is_sorted_by_source(sort) {
            return Ok(());
        }
        let (order, can_fail) = self.translate(|t| t.sort(sort))?;
        self.order = order.clause();
        self.given.order = order;
        self.can_fail |= can_fail;
        Ok(())
    }
    pub fn limit(&mut self, limit: usize) {
        self.limit = Some(limit);
    }
    pub fn offset(&mut self, offset: usize) {
        self.offset = offset;
    }
    pub fn select(&mut self, select: &[Atom]) {
        self.select = Some(select.to_vec());
    }
    /// The values of calculations are computed in memory, from what is read anyway.
    pub fn calculate(&mut self, calculations: Vec<(QueryCalculation, Expr)>) {
        self.calculations.extend(calculations);
    }
    pub fn lock(&mut self, lock: &LockType) -> Result<()> {
        let clause = lock_clause(lock);
        self.lock = Some(clause.ok_or_else(|| unsupported(self.resource, "an unknown lock"))?);
        Ok(())
    }
    /// Locks the records for a write, which can need all of their attributes. When it `removes_keys`,
    /// because it destroys the records or changes their keys, nobody may refer to them any more. Other
    /// updates let new references in, like the `UPDATE` does itself: a foreign key that is checked
    /// would wait otherwise, and end in a deadlock when both transactions update the record.
    ///
    /// A lock that the query already has can be stronger, and says how to wait for others.
    pub fn lock_for_write(&mut self, removes_keys: bool) {
        self.select = None;
        let given = self.lock.unwrap_or_default();
        let excludes_keys = removes_keys || given.starts_with("FOR UPDATE");
        let is = |waits: &str| given.ends_with(waits);
        self.lock = Some(match excludes_keys {
            true if is("NOWAIT") => "FOR UPDATE NOWAIT",
            true if is("SKIP LOCKED") => "FOR UPDATE SKIP LOCKED",
            true => "FOR UPDATE",
            false if is("NOWAIT") => "FOR NO KEY UPDATE NOWAIT",
            false if is("SKIP LOCKED") => "FOR NO KEY UPDATE SKIP LOCKED",
            false => "FOR NO KEY UPDATE",
        });
    }
    pub fn set_context(&mut self, context: &Map) {
        self.reader = Some(Reader::from_context(self.domain, context));
    }

    /// Whether the query is about all records that match, so that their order does not matter.
    pub fn is_only_filtered(&self) -> bool {
        self.limit.is_none() && self.offset == 0 && !self.is_distinct()
    }
    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }
    pub fn where_clause(&self) -> String {
        match &self.conditions[..] {
            [] => String::new(),
            conditions => format!(" WHERE {}", conditions.join(" AND ")),
        }
    }
    /// The query for some columns or expressions, and its parameters.
    pub fn statement(&self, columns: &str, types: Vec<SqlType>) -> Result<Statement> {
        if self.is_distinct() {
            return self.distinct_statement(columns, types);
        }
        let mut params = self.params.clone();
        let table = qualified(self.resource)?;
        let mut text = format!("SELECT {columns} FROM {table} AS {ALIAS}{}", self.where_clause());
        if !self.order.is_empty() {
            text.push_str(&format!(" ORDER BY {}", self.order));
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
        if let Some(lock) = self.lock {
            text.push_str(&format!(" {lock}"));
        }
        if params.len() > MAX_PARAMS {
            let reason = format!("more than {MAX_PARAMS} values in a statement");
            return Err(unsupported(self.resource, &reason));
        }
        Ok(Statement { text, params, columns: types, can_fail: self.can_fail })
    }
    pub fn run(&self) -> Result<Vec<Record>> {
        if self.is_more_than_a_table() {
            return self.run_page();
        }
        let columns = match &self.select {
            Some(select) if self.calculations.is_empty() && !self.can_raise() => {
                Columns::selected(self.resource, select)?
            }
            _ => Columns::all(self.resource)?,
        };
        let statement = match self.can_raise() {
            true => PostgresQuery { limit: None, offset: 0, ..self.clone() },
            false => self.clone(),
        };
        let statement = statement.statement(&columns.list(), columns.types())?;
        let rows = statement.run(Postgres::repo(self.resource), &Subject::read(self.resource))?;
        let read = rows.into_iter().map(|row| columns.read(row));
        let mut records = read.collect::<Result<Vec<Record>>>()?;
        if self.can_raise() {
            let reader = self.reader();
            for filter in &self.raising {
                records = filter_in_memory(&reader, records, filter, &[])?;
            }
            records.drain(..self.offset.min(records.len()));
            records.truncate(self.limit.unwrap_or(usize::MAX));
        }
        memory::add_calculations(records, &self.calculations, self.resource, self.domain, &[])
    }

    // ------------------------------------------------------------------------------ Aggregates

    /// Computes aggregates in one statement. The ones that need more than SQL can do are computed in
    /// memory, over the records of the query.
    pub fn aggregate(&self, aggregates: &[Aggregate]) -> Result<Map> {
        let mut query = PostgresQuery { select: None, lock: None, ..self.clone().of_itself()? };
        let mut computed: Vec<(&Aggregate, Computed)> = vec![];
        let mut in_memory = vec![];
        let mut values = Map::new();
        for aggregate in aggregates {
            if self.can_raise() {
                in_memory.push(aggregate.clone());
                continue;
            }
            if let Some(first) = query.first(aggregate)? {
                values.insert(aggregate.name.clone(), first);
                continue;
            }
            let params = query.params.len();
            match query.computed(aggregate) {
                Some(expression) => computed.push((aggregate, expression)),
                None => {
                    query.params.truncate(params);
                    in_memory.push(aggregate.clone());
                }
            }
        }
        if !computed.is_empty() {
            let columns: Vec<&str> = computed
                .iter()
                .flat_map(|(_, c)| c.columns.iter().map(|(sql, _)| &**sql))
                .collect();
            let types =
                computed.iter().flat_map(|(_, c)| c.columns.iter().map(|(_, type_)| type_.clone()));
            let mut statement = query.records_as_subquery(&columns.join(", "))?;
            statement.columns = types.collect();
            let rows =
                statement.run(Postgres::repo(self.resource), &Subject::read(self.resource))?;
            let mut row = rows.into_iter().next().unwrap_or_default().into_iter();
            for (aggregate, computed) in computed {
                let own = row.by_ref().take(computed.columns.len()).collect();
                values.insert(aggregate.name.clone(), computed.finish(aggregate, own)?);
            }
        }
        if !in_memory.is_empty() {
            let records = PostgresQuery { select: None, lock: None, ..self.clone() }.run()?;
            let as_of = self.reader().as_of;
            let resource = self.resource;
            let others =
                memory::aggregate_records(&records, &in_memory, resource, self.domain, as_of)?;
            values = values.merge(others);
        }
        Ok(values)
    }
    /// The value of a `first` aggregate, for which only one record has to be read. `None` when it has
    /// to be found in another way.
    fn first(&self, aggregate: &Aggregate) -> Result<Option<Value>> {
        if aggregate.kind != AggregateKind::First || !self.is_only_filtered() {
            return Ok(None);
        }
        let attribute = match &aggregate.field {
            Some(RefField::Attribute(attribute)) => attribute.clone(),
            Some(RefField::Name(name)) => match self.resource.attribute(*name) {
                Some(attribute) => attribute.clone(),
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        let mut query = PostgresQuery { select: Some(vec![attribute.name]), ..self.clone() };
        let filter = aggregate.query.as_ref().and_then(|query| query.filter.as_ref());
        if filter.is_some_and(|filter| query.filter(filter).is_err()) || query.can_raise() {
            return Ok(None);
        }
        if !aggregate.include_nil {
            let column = attribute_column(&attribute);
            let column = column.map_err(|reason| unsupported(self.resource, &reason))?;
            query.conditions.push(format!("{column} IS NOT NULL"));
        }
        query.limit(1);
        let value = query.run()?.first().map(|record| record.value(attribute.name));
        Ok(value.unwrap_or_default().into_option().or(Some(aggregate.default_value.clone())))
    }
    /// Selects from the records of the query, under the name that they always have.
    fn records_as_subquery(&self, columns: &str) -> Result<Statement> {
        if self.is_only_filtered() {
            let unsorted = PostgresQuery { order: String::new(), ..self.clone() };
            return unsorted.statement(columns, vec![]);
        }
        let inner = self.statement(&format!("{ALIAS}.*"), vec![])?;
        let text = format!("SELECT {columns} FROM ({}) AS {ALIAS}", inner.text);
        Ok(Statement { text, ..inner })
    }
    /// The columns that an aggregate is computed from. `None` when it has to be done in memory.
    fn computed(&mut self, aggregate: &Aggregate) -> Option<Computed> {
        let resource = self.resource;
        let attribute = match &aggregate.field {
            None => match resource.primary_key().first() {
                Some(key) => resource.attribute(*key),
                None => None,
            },
            Some(RefField::Attribute(attribute)) => Some(attribute),
            Some(RefField::Name(name)) => Some(resource.attribute(*name)?),
            Some(RefField::Calculation(_) | RefField::Aggregate(_)) => return None,
        };
        let filter = aggregate.query.as_ref().and_then(|query| query.filter.as_ref());
        let mut conditions = vec![];
        if let Some(filter) = filter {
            let translated =
                translator(resource, &mut self.params, self.reader.as_ref()).filter(filter).ok()?;
            if let Some((condition, can_fail)) = translated {
                self.can_fail |= can_fail;
                conditions.push(condition);
            }
        }
        let count = |conditions: &[String]| {
            let filter = match conditions {
                [] => String::new(),
                conditions => format!(" FILTER (WHERE {})", conditions.join(" AND ")),
            };
            (format!("(count(*){filter})::bigint"), SqlType::Int)
        };
        if aggregate.kind == AggregateKind::Exists {
            return Some(Computed { columns: vec![count(&conditions)], field: None });
        }
        let Some(attribute) = attribute else {
            // Without a primary key, all records count.
            let is_count = aggregate.kind == AggregateKind::Count;
            return is_count.then(|| Computed { columns: vec![count(&conditions)], field: None });
        };
        let type_ = SqlType::of(attribute)?;
        let column = attribute_column(attribute).ok()?;
        conditions.push(format!("{column} IS NOT NULL"));
        let over = |function: &str, type_: SqlType| {
            let distinct = if aggregate.uniq { "DISTINCT " } else { "" };
            let (filter, name) = (conditions.join(" AND "), type_.name());
            (format!("({function}({distinct}{column}) FILTER (WHERE {filter}))::{name}"), type_)
        };
        let is_stable = types::storage_stability(&attribute.type_, &attribute.constraints)
            == types::StorageStability::Stable;
        let total = match type_ {
            SqlType::Int => Some(SqlType::WideInt),
            SqlType::Float | SqlType::Decimal => Some(type_.clone()),
            _ => None,
        };
        let columns = match &aggregate.kind {
            AggregateKind::Count if !aggregate.uniq => vec![over("count", SqlType::Int)],
            // In intervals, a month is the same as 30 days.
            AggregateKind::Count
                if is_stable && type_.is_ordered() && type_ != SqlType::Interval =>
            {
                vec![over("count", SqlType::Int)]
            }
            AggregateKind::Sum => vec![over("sum", total?)],
            AggregateKind::Avg => vec![over("sum", total?), over("count", SqlType::Int)],
            AggregateKind::Max | AggregateKind::Min
                if matches!(
                    type_,
                    SqlType::Int
                        | SqlType::Float
                        | SqlType::Decimal
                        | SqlType::Text
                        | SqlType::Date
                        | SqlType::Time
                        | SqlType::Naive
                        | SqlType::Utc
                ) && is_stable =>
            {
                let function = if aggregate.kind == AggregateKind::Max { "max" } else { "min" };
                vec![over(function, type_)]
            }
            _ => return None,
        };
        Some(Computed { columns, field: Some(attribute.clone()) })
    }
}

fn translator<'a>(
    resource: Resource,
    params: &'a mut Vec<Param>,
    reader: Option<&Reader>,
) -> Translator<'a> {
    let translator = Translator::new(resource, params);
    match reader {
        Some(reader) => translator.for_reader(reader.clone()),
        None => translator,
    }
}

/// An aggregate in SQL: its columns, and the attribute that it is about.
struct Computed {
    columns: Vec<(String, SqlType)>,
    field: Option<Arc<Attribute>>,
}
impl Computed {
    fn finish(self, aggregate: &Aggregate, columns: Vec<Value>) -> Result<Value> {
        let mut columns = columns.into_iter();
        let first = columns.next().unwrap_or_default();
        let value = match &aggregate.kind {
            AggregateKind::Exists => Value::Bool(first != Value::Int(0)),
            AggregateKind::Avg => average(first, columns.next().unwrap_or_default()),
            AggregateKind::Sum => rounded(first),
            AggregateKind::Max | AggregateKind::Min => match (self.field, first) {
                (Some(field), first) if !first.is_nil() => {
                    types::cast_stored(&field.type_, first, &field.constraints)?
                }
                (_, first) => first,
            },
            _ => first,
        };
        Ok(if value.is_nil() { aggregate.default_value.clone() } else { value })
    }
}
/// Decimals in Ash have 34 significant digits.
fn rounded(value: Value) -> Value {
    match value {
        Value::Decimal(value) => decimal::round_to_context(Arc::unwrap_or_clone(value)).into(),
        value => value,
    }
}
fn average(total: Value, count: Value) -> Value {
    let Some(count) = count.as_int().filter(|count| *count > 0) else { return Value::Nil };
    match rounded(total) {
        Value::Decimal(total) => decimal::divide(&total, &count.into()).into(),
        total => total.as_f64().map(|total| total / count as f64).into(),
    }
}
