//! The values of fragments of SQL, where the expression around them is evaluated in memory.
//!
//! That happens when a validation can end an action with an error of Ash, which SQL can not raise, and for
//! records that are not stored yet. PostgreSQL computes the fragments, from the values of the record as one row:
//!
//! ```sql
//! SELECT (length(t0."title") < 3)::boolean FROM (SELECT $1::text AS "title") AS t0
//! ```

use crate::Postgres;
use crate::error::{Subject, unsupported};
use crate::expr::{ALIAS, Computed, compute, uses_sql};
use crate::param::Param;
use crate::transaction::Statement;
use crate::types::{SqlType, quote};
use ash::data_layer::memory::{self, Reader};
use ash::error::Result;
use ash::{Atom, Changeset, Expr, Filter, Record, Resource, Value};

/// The expressions of a changeset with the values of their fragments, for one record.
pub(crate) fn without_sql(
    changeset: &Changeset,
    atomics: &[(Atom, Expr)],
    record: &Record,
) -> Result<Vec<(Atom, Expr)>> {
    let mut solver = Solver {
        resource: changeset.resource,
        record: Some(record),
        reader: Reader::from_changeset(changeset),
        solved: vec![],
    };
    let solve = |(name, expr): &(Atom, Expr)| Ok((*name, solver.solve(expr, Some(*name))?));
    atomics.iter().map(solve).collect()
}
/// The records that match a filter which can end in an error.
pub(crate) fn filter_in_memory(
    reader: &Reader,
    records: Vec<Record>,
    filter: &Filter,
    parents: &[Record],
) -> Result<Vec<Record>> {
    let Some(expr) = filter.expression.as_ref().filter(|expr| uses_sql(expr)) else {
        return reader.filter_with_parents(records, Some(filter), parents);
    };
    let mut matching = vec![];
    for record in records {
        let mut solver = Solver {
            resource: filter.resource,
            record: Some(&record),
            reader: reader.clone(),
            solved: vec![],
        };
        let known = Filter { expression: Some(solver.solve(expr, None)?), ..filter.clone() };
        matching.extend(reader.filter_with_parents(vec![record], Some(&known), parents)?);
    }
    Ok(matching)
}
/// The values of expressions that do not depend on a record.
pub(crate) fn calculate(resource: Resource, exprs: &[Expr], reader: Reader) -> Result<Vec<Value>> {
    let mut solver = Solver { resource, record: None, reader, solved: vec![] };
    exprs.iter().map(|expr| solver.value(expr, Wanted::Value)).collect()
}

struct Solver<'a> {
    resource: Resource,
    record: Option<&'a Record>,
    reader: Reader,
    /// The same condition is often there several times.
    solved: Vec<(Expr, Value)>,
}
/// What a fragment is for, which tells its type.
#[derive(Clone, Copy)]
pub(crate) enum Wanted {
    Condition,
    Attribute(Atom),
    Value,
}
impl Solver<'_> {
    /// `attribute` is the one that the expression is the value of.
    fn solve(&mut self, expr: &Expr, attribute: Option<Atom>) -> Result<Expr> {
        if !uses_sql(expr) {
            return Ok(expr.clone());
        }
        if !memory::raises(expr) {
            let wanted = attribute.map_or(Wanted::Value, Wanted::Attribute);
            return Ok(Expr::Value(self.value(expr, wanted)?));
        }
        let is_if = matches!(expr, Expr::Function(call) if call.func.name() == "if");
        let is_condition = matches!(expr, Expr::Bool(..) | Expr::Not(_));
        let mut index = 0;
        expr.try_map_children(&mut |child| {
            index += 1;
            match uses_sql(child) && !memory::raises(child) && (is_condition || is_if && index == 1)
            {
                true => Ok(Expr::Value(self.value(child, Wanted::Condition)?)),
                false => self.solve(child, attribute.filter(|_| is_if)),
            }
        })
    }
    fn value(&mut self, expr: &Expr, wanted: Wanted) -> Result<Value> {
        if let Some((_, value)) = self.solved.iter().find(|(solved, _)| solved == expr) {
            return Ok(value.clone());
        }
        let mut params = vec![];
        let Computed { sql, type_, can_fail, cast } =
            compute(self.resource, &mut params, expr, wanted, self.reader.clone())
                .map_err(|reason| unsupported(self.resource, &reason))?;
        let mut text = format!("SELECT {sql}");
        if let Some(record) = self.record {
            text.push_str(&format!(" FROM ({}) AS {ALIAS}", self.row(record, &mut params)?));
        }
        let statement = Statement { text, params, columns: vec![type_], can_fail };
        let rows = statement.run(Postgres::repo(self.resource), &Subject::read(self.resource))?;
        let value = rows.into_iter().flatten().next().unwrap_or(Value::Nil);
        let value = cast(value)?;
        self.solved.push((expr.clone(), value.clone()));
        Ok(value)
    }
    /// The record as a row, with the types that its columns have.
    fn row(&self, record: &Record, params: &mut Vec<Param>) -> Result<String> {
        let mut columns = vec![];
        for (name, value) in memory::dump_row(&record.fields, self.resource)? {
            let Some(attribute) = self.resource.attribute(name) else { continue };
            // One without a type in SQL can not be stored either, which is an error of its own.
            let Some(type_) = SqlType::of(attribute) else { continue };
            params.push(crate::write::param(self.resource, name, &value)?);
            let column = quote(&attribute.source);
            columns.push(format!("${}::{} AS {column}", params.len(), type_.name()));
        }
        Ok(format!("SELECT {}", columns.join(", ")))
    }
}
