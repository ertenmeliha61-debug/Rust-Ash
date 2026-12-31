//! Reading the records that belong to each of many source records with one statement.
//!
//! ```sql
//! SELECT r1."id"::uuid, t0."id"::uuid, t0."text"::text
//! FROM "posts" AS r1
//! CROSS JOIN LATERAL (SELECT r2.*, r2."at" AS "ash_postgres.order_0" FROM "comments" AS r2
//!                     WHERE (r2."post_id" = r1."id") ORDER BY r2."at" DESC NULLS FIRST LIMIT 3) AS t0
//! WHERE r1."id" = ANY($1::uuid[])
//! ORDER BY t0."ash_postgres.order_0" DESC NULLS FIRST
//! ```
//!
//! The source records are read again, like Ets does it: the ones that were given do not always have
//! every attribute, and filters can refer to any with `parent(..)`.

use super::page::{Chosen, Loading, order_by};
use super::{Columns, PostgresQuery, translator};
use crate::Postgres;
use crate::error::{Subject, not_storable, unsupported};
use crate::expr::{ALIAS, Wanted, can_join};
use crate::param::Param;
use crate::transaction::Statement;
use crate::types::SqlType;
use ash::data_layer::LateralJoinLink;
use ash::data_layer::memory;
use ash::error::Result;
use ash::filter::has_parent_expr;
use ash::resource::{MultitenancyStrategy, RelationshipType};
use ash::{AshError, Atom, Expr, Filter, Record, Resource, Value};
use indexmap::IndexMap;
use std::collections::HashMap;

/// Whether a statement can go from source records over other resources to the destination. The first
/// one is the source, whose records have to be told apart.
pub(crate) fn can_join_laterally(resource: Resource, resources: &[Resource]) -> bool {
    let is_joined = |other: &Resource| {
        can_join(resource, *other)
            && !other.is_temporal()
            && other.multitenancy_strategy() != Some(MultitenancyStrategy::Context)
    };
    resources.first().is_some_and(|source| !source.primary_key().is_empty())
        && resources.iter().all(is_joined)
}

/// The statement for a lateral join, and what its rows consist of.
pub(super) struct Joined {
    pub statement: Statement,
    /// The primary key of the source record, which comes first.
    key: Columns,
    loading: Loading,
}

impl PostgresQuery {
    /// Runs the query for each source record. The results say which one they belong to.
    pub fn run_with_lateral_join(
        &self,
        sources: &[Record],
        path: &[LateralJoinLink],
    ) -> Result<Vec<Record>> {
        let Some(link) = path.first() else {
            return Err(AshError::framework("a lateral join without a path"));
        };
        let raises = self.can_raise();
        if raises {
            self.check_raising()?;
            // In memory, nobody knows which join record leads to a record.
            let filters = self.raising.iter().filter_map(|filter| filter.expression.as_ref());
            let is_joined = link.relationship.type_ == RelationshipType::ManyToMany;
            if is_joined && filters.into_iter().any(has_parent_expr) {
                let reason =
                    "`parent` in a filter that raises errors, for a many to many relationship";
                return Err(unsupported(self.resource, reason));
            }
        }
        let source = link.query.resource;
        let Some(keys) = keys_of(source, sources)? else { return Ok(vec![]) };
        let Joined { statement, key, loading } = match self.joined(path, keys)? {
            Ok(joined) => joined,
            Err(reason) => {
                let results = self.run_one_by_one(sources, path)?;
                return results.ok_or_else(|| unsupported(self.resource, &reason));
            }
        };
        let rows = statement.run(Postgres::repo(self.resource), &Subject::read(self.resource))?;

        let mut related: IndexMap<Vec<Value>, Vec<Record>> = IndexMap::new();
        let key_length = key.attributes.len();
        for mut row in rows {
            let record = loading.read(row.split_off(key_length.min(row.len())))?;
            related.entry(row).or_default().push(record);
        }
        let calculations = loading.calculations();
        let refers_to_source = calculations.iter().any(|(_, expr)| has_parent_expr(expr));
        let parents = match raises || refers_to_source {
            true => self.read_sources(source, sources)?,
            false => HashMap::new(),
        };
        let calculate = |records: Vec<Record>, parents: &[Record]| {
            memory::add_calculations(records, calculations, self.resource, self.domain, parents)
        };
        let mut results = vec![];
        for (values, mut records) in related {
            let key = Value::map(key.read(values)?.primary_key());
            let parents = parents.get(&key).map(std::slice::from_ref).unwrap_or_default();
            if raises {
                records = self.check_in_memory(records, parents)?;
            }
            if refers_to_source {
                records = calculate(records, parents)?;
            }
            for record in &mut records {
                record.put_metadata("__lateral_join_source__", key.clone());
            }
            results.extend(records);
        }
        let results = loading.add_others(results, self)?;
        if refers_to_source { Ok(results) } else { calculate(results, &[]) }
    }
    /// The statement for the source records with one of the `keys`, or why there is none.
    pub(super) fn joined(
        &self,
        path: &[LateralJoinLink],
        keys: Vec<(Atom, Param)>,
    ) -> Result<Result<Joined, String>> {
        let given = &self.given;
        let wanted = Wanted {
            filters: &given.filters,
            sort: &given.sort,
            distinct: &given.distinct,
            distinct_sort: match given.distinct_sort.is_empty() {
                true => &given.sort,
                false => &given.distinct_sort,
            },
        };
        let mut params = vec![];
        let reader = self.reader();
        let translator = translator(self.resource, &mut params, Some(&reader));
        let lateral = match translator.lateral(path, keys, &wanted) {
            Ok(lateral) => lateral,
            Err(reason) => return Ok(Err(reason)),
        };

        // What can raise an error is checked in memory, and the limit only applies after that.
        let raises = self.can_raise();
        let loading = Loading::new(self, &mut params, raises)?;
        let is_distinct = !given.distinct.is_empty();
        let chosen = Chosen {
            from: lateral.from,
            condition: lateral.condition,
            prefix: &lateral.prefix,
            order: &lateral.order,
            kept: is_distinct.then_some((&lateral.distinct, &lateral.distinct_order)),
            limit: self.limit.filter(|_| !raises),
            offset: if raises { 0 } else { self.offset },
            lock: self.lock,
        };
        let chosen = chosen.select(self.resource, &mut params)?;
        let source = path.first().map_or(self.resource, |link| link.query.resource);
        let key = Columns::where_(source, |attribute| attribute.primary_key)?;
        let text = format!(
            "SELECT {}, {} FROM {} CROSS JOIN LATERAL ({chosen}) AS {ALIAS}{} WHERE {}{}",
            key.list_from(&lateral.source_prefix),
            loading.list(),
            lateral.source,
            loading.joins(),
            lateral.is_source,
            order_by([lateral.order.by_columns(&format!("{ALIAS}."))])
        );
        let columns = [key.types(), loading.types()].concat();
        let can_fail = lateral.can_fail || loading.can_fail();
        let statement = Statement { text, params, columns, can_fail };
        Ok(Ok(Joined { statement, key, loading }))
    }
    /// Runs the query for one source record after the other, with the values that its filter takes
    /// from them. That way, what is done with these values does not have to be known in SQL. `None`
    /// when it does not help.
    fn run_one_by_one(
        &self,
        sources: &[Record],
        path: &[LateralJoinLink],
    ) -> Result<Option<Vec<Record>>> {
        let refers_to_source =
            |filter: &Filter| filter.expression.as_ref().is_some_and(has_parent_expr);
        if !self.given.filters.iter().any(refers_to_source) {
            return Ok(None);
        }
        let mut results = vec![];
        for (_, source) in self.read_sources(path[0].query.resource, sources)? {
            let mut query = self.clone();
            for filter in &mut query.given.filters {
                let Some(expression) = &filter.expression else { continue };
                match memory::resolve_parent_in(expression, &source, &[], true) {
                    Ok(resolved) if !has_parent_expr(&resolved) => {
                        filter.expression = Some(resolved);
                    }
                    _ => return Ok(None),
                }
            }
            results.extend(query.run_with_lateral_join(&[source], path)?);
        }
        Ok(Some(results))
    }
    /// The source records with all of their attributes, by their keys.
    fn read_sources(
        &self,
        resource: Resource,
        sources: &[Record],
    ) -> Result<HashMap<Value, Record>> {
        let key_is = |record: &Record| {
            let keys = resource.primary_key().iter();
            keys.map(|key| Expr::field(*key).eq(record.value(*key))).reduce(Expr::and)
        };
        let is_source = match resource.primary_key() {
            [key] => {
                let values: Vec<Value> = sources.iter().map(|record| record.value(*key)).collect();
                Some(Expr::field(*key).is_in(Value::list(values)))
            }
            _ => sources.iter().filter_map(key_is).reduce(Expr::or),
        };
        let mut query = PostgresQuery::new(resource, self.domain);
        query.read_for(self.reader());
        query.filter(&Filter::parse(resource, is_source.unwrap_or(false.into()))?)?;
        let records = query.run()?.into_iter();
        Ok(records.map(|record| (Value::map(record.primary_key()), record)).collect())
    }
}

/// The values of each attribute of the primary key. `None` when no record can be stored.
pub(super) fn keys_of(
    resource: Resource,
    sources: &[Record],
) -> Result<Option<Vec<(Atom, Param)>>> {
    let mut keys = vec![];
    for name in resource.primary_key() {
        let attribute = resource.attribute(*name).filter(|a| SqlType::of(a).is_some());
        let attribute = attribute
            .ok_or_else(|| unsupported(resource, &format!("the key `{name}` has no column")))?;
        let type_ = SqlType::of(attribute).unwrap_or(SqlType::Text);
        keys.push((*name, attribute, type_, vec![]));
    }
    for record in sources {
        let key: IndexMap<Atom, Value> =
            resource.primary_key().iter().map(|name| (*name, record.value(*name))).collect();
        if key.values().any(Value::is_nil) {
            continue;
        }
        let row = memory::dump_row(&key, resource)?;
        for (name, attribute, type_, values) in &mut keys {
            let value = row.get(name).cloned().unwrap_or_default();
            let param = Param::new(&value, type_);
            values.push(param.map_err(|reason| not_storable(attribute, reason))?);
        }
    }
    if keys.iter().all(|(.., values)| values.is_empty()) {
        return Ok(None);
    }
    let arrays =
        keys.into_iter().map(|(name, _, type_, values)| (name, Param::array(type_, values)));
    Ok(Some(arrays.collect()))
}
