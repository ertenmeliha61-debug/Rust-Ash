//! Aggregates over related records.
//!
//! In an expression, an aggregate is a subquery for the record in the outer statement:
//!
//! ```sql
//! (SELECT (count(*))::bigint
//!  FROM (SELECT 1 FROM "comments" AS r1 WHERE (r1."post_id" = t0."id")) AS "rows")
//! ```
//!
//! The ones that are loaded are joined to the records that a query returns. Those over the same
//! records share a join, in which a condition that only some of them have is a column:
//!
//! ```sql
//! LEFT JOIN LATERAL (
//!     SELECT (count(*))::bigint AS c0, (max("rows".f1) FILTER (WHERE "rows".w1))::bigint AS c1
//!     FROM (SELECT r1."score" AS f1, (r1."state" = $1) AS w1 FROM "comments" AS r1 WHERE ..) AS "rows"
//! ) AS a0 ON TRUE
//! ```
//!
//! What is aggregated is always a column of `"rows"`: PostgreSQL takes an aggregate whose arguments
//! and conditions only refer to an outer statement for an aggregate of that statement.
//!
//! The records are the ones that loading the relationship would show. When the aggregate is
//! authorized, Ash has put the policies into its query and its `join_filters`.

use super::{
    Join, ONE_ROW, Related, Row, Scope, Unknown, any_row, in_relationship, restricted, text,
};
use crate::expr::{
    ALIAS, Operand, Sql, Translated, Translator, all, check_case, check_nesting, column,
};
use crate::order::Order;
use crate::param::Param;
use crate::types::SqlType;
use ash::actions::read::relationships::related_query;
use ash::actions::read::{CalcScope, add_aggregate_context};
use ash::data_layer::memory::Reader;
use ash::expr::{BoolOp, Operator, Ref, RefField};
use ash::filter::{has_parent_expr, relationship_paths, used_aggregate_refs};
use ash::query::Aggregate;
use ash::resource::{AggregateKind, MultitenancyMode, Relationship};
use ash::sort::Sort;
use ash::{Atom, Expr, Keyword, Opts, Query, Resource, TypeRef, Value};
use std::borrow::Cow;

/// The name of the records that are aggregated.
const ROWS: &str = "\"rows\"";

/// An aggregate, and what it reads.
struct Reading<'a> {
    aggregate: Cow<'a, Aggregate>,
    reader: Reader,
    /// Reads the records at the end of the path, with everything that the last relationship says.
    query: Query,
    /// The filter of the aggregate when it refers to the record that has the aggregate, which is not
    /// the one that the last relationship starts at when the path is longer.
    of_parent: Option<Expr>,
}
impl Reading<'_> {
    fn conditions(&self) -> Vec<&Expr> {
        let filter = self.query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
        let filter = filter.filter(|expr| !expr.is_true());
        filter.map(|expr| expr.operands(BoolOp::And)).unwrap_or_default()
    }
    /// Whether another aggregate is about the same records, apart from the conditions of both.
    fn is_like(&self, other: &Reading<'_>) -> bool {
        let (own, others) = (&self.aggregate, &other.aggregate);
        // A limit applies to the records that fulfill all conditions.
        let is_limited = |query: &Query| query.limit.is_some() || query.offset > 0;
        own.relationship_path == others.relationship_path
            && own.related == others.related
            && own.join_filters == others.join_filters
            && self.query.resource == other.query.resource
            && self.reader == other.reader
            && self.of_parent == other.of_parent
            && !is_limited(&self.query)
            && !is_limited(&other.query)
    }
}
/// The conditions that all of the aggregates have. `None` when what is left of the others can not be
/// told apart from them: conditions about a path have to hold for the same record, and what refers to
/// a parent needs to know it.
fn common_conditions(readings: &[&Reading<'_>]) -> Option<Vec<Expr>> {
    let (first, others) = readings.split_first()?;
    let mut common = first.conditions();
    common.retain(|condition| others.iter().all(|other| other.conditions().contains(condition)));
    let stands_alone = |condition: &&Expr| {
        relationship_paths(condition, false).iter().all(|path| path.is_empty())
            && !has_parent_expr(condition)
    };
    let mut left = readings
        .iter()
        .flat_map(|reading| reading.conditions())
        .filter(|condition| !common.contains(condition));
    left.all(|condition| stands_alone(&condition)).then(|| common.into_iter().cloned().collect())
}

/// The records that aggregates are about.
struct Records {
    related: Related,
    /// The relationships before the last one: where they start, where they lead to, and in which
    /// order.
    steps: Vec<(Row, Row, Sort)>,
    /// Where the last relationship starts.
    from: Row,
}

/// Aggregates over the same records.
struct Computed {
    /// A `FROM` item.
    rows: String,
    /// For each aggregate, the expressions that its value is made of, and the field.
    values: Vec<(Vec<(String, SqlType)>, Option<Sql>)>,
    can_fail: bool,
}

/// How a value is used.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// In an expression, in which values can be equal without being the same.
    Operand,
    /// It is returned, so that it has to be the same as in memory.
    Result,
}

impl Translator<'_> {
    /// The value of an aggregate for a row.
    pub(in crate::expr) fn aggregate(
        &mut self,
        aggregate: &Aggregate,
        source: &Row,
    ) -> Translated<Sql> {
        let name = &aggregate.name;
        let reader = self.reader.clone();
        let value = if self.scope().is_index() {
            Err("in the condition of an index".to_owned())
        } else {
            self.deeper(&format!("{name}"), |t| {
                let reading = t.reading(source.resource, aggregate)?;
                let value = t.single(source, &reading, Use::Operand)?;
                t.or_default(value, &reading.aggregate)
            })
        };
        self.reader = reader;
        value.map_err(|reason| format!("the aggregate `{name}`: {reason}"))
    }
    /// The value of an aggregate of a related record. When there is no such record, it is the default,
    /// which is 0 for a `count`.
    pub(in crate::expr) fn default_unless(
        &mut self,
        exists: &str,
        value: Sql,
        aggregate: &Aggregate,
    ) -> Translated<Operand> {
        let default = match &aggregate.default_value {
            default if default.is_nil() => return self.only_when(exists, value.into()),
            Value::List(items) if items.is_empty() => {
                Sql { text: format!("'{{}}'::{}", value.type_.name()), ..value.clone() }
            }
            default => {
                let default = Operand::Value(default.clone());
                self.same_type(vec![value.clone().into(), default])?.remove(1)
            }
        };
        let text = format!("(CASE WHEN {exists} THEN {} ELSE {} END)", value.text, default.text);
        Ok(Sql { text, ..value }.into())
    }

    /// Finds out what an aggregate reads, and continues for whom it does.
    fn reading<'a>(
        &mut self,
        resource: Resource,
        aggregate: &'a Aggregate,
    ) -> Translated<Reading<'a>> {
        let own = self.reader.clone().ok_or("without knowing who the statement is for")?;
        let mut aggregate = Cow::Borrowed(aggregate);
        // A sort by an aggregate does not know yet who it is for.
        if aggregate.context.is_empty() {
            let scope = CalcScope {
                actor: own.actor.clone(),
                tenant: own.tenant.clone(),
                domain: own.domain,
                internal: true,
                parent_stack: self.parents(),
                ..CalcScope::default()
            };
            let known = add_aggregate_context(aggregate.into_owned(), Some(resource), &scope);
            aggregate = Cow::Owned(known.map_err(text)?);
        }
        let given =
            |name: &str| aggregate.context.get_atom(name).filter(|value| !value.is_nil()).cloned();
        let mut query = match &aggregate.query {
            Some(query) => (**query).clone(),
            None => return Err("without a query".into()),
        };
        let reader = Reader {
            actor: given("actor").or_else(|| query.private.actor.clone()).or(own.actor),
            tenant: query.tenant.clone().or_else(|| given("tenant")).or(own.tenant),
            ..own
        };
        self.reader = Some(reader.clone());

        query.load.clear();
        query.private.authorize = Some(false);
        let filter = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
        let of_parent = filter.filter(|expr| has_parent_expr(expr)).cloned();
        if of_parent.is_some() {
            query.filter = None;
        }
        let query = match aggregate.relationship_path.split_last() {
            _ if !aggregate.related => self.unrelated_query(query, &aggregate)?,
            Some((last, path)) => {
                let source = resource.related(path).ok_or("a path that leads nowhere")?;
                self.query_for(source, *last, Some(query))?
            }
            None => return Err("without a relationship".into()),
        };
        // In memory, some of what they use is still about the own tenant.
        if aggregate.multitenancy == Some(MultitenancyMode::Bypass)
            && uses_aggregates(&query, of_parent.as_ref(), aggregate.field.as_ref())
        {
            return Err("other aggregates in one over all tenants".into());
        }
        Ok(Reading { aggregate, reader, query, of_parent })
    }
    fn unrelated_query(&self, query: Query, aggregate: &Aggregate) -> Translated<Query> {
        let query = match (&query.validated_for_action, &query.action) {
            (None, Some(action)) => {
                let reader = self.reader.clone().unwrap_or_default();
                let opts = Opts {
                    actor: reader.actor,
                    tenant: reader.tenant,
                    domain: reader.domain,
                    authorize: Some(false),
                    ..Opts::default()
                };
                let action = action.name;
                query.for_read(action, aggregate.read_action_arguments.clone(), opts)
            }
            _ => query,
        };
        restricted(query, None)
    }
    /// The query that loads a relationship, which can have a limit.
    fn query_for(&self, source: Resource, name: Atom, query: Option<Query>) -> Translated<Query> {
        let source_query = self.internal_query(source)?;
        let query = related_query(name, None, query, &source_query);
        let (_, query) = query.map_err(|error| in_relationship(&name, &text(error)))?;
        restricted_with_limit(query, source).map_err(|reason| in_relationship(&name, &reason))
    }

    /// The records of an aggregate that fulfill some of the conditions of its query.
    fn records(
        &mut self,
        source: &Row,
        reading: &Reading<'_>,
        conditions: Vec<Expr>,
    ) -> Translated<Records> {
        let mut query = reading.query.clone();
        if let Some(filter) = &mut query.filter {
            filter.expression = conditions.into_iter().reduce(Expr::and);
        }
        let mut rows = vec![source.clone()];
        let mut steps = vec![];
        let mut from = source.clone();
        let start = Related { tables: vec![], conditions: vec![], row: source.clone() };
        let path = &reading.aggregate.relationship_path;
        let mut related = match reading.aggregate.related {
            true => start,
            false => {
                let mut rows = self.rows_of(query.resource)?;
                rows.conditions.extend(self.filtered(&rows.row, &query, None)?);
                rows
            }
        };
        for (index, name) in path.iter().enumerate() {
            from = related.row.clone();
            let relationship = from.resource.relationship(*name);
            let relationship = relationship.ok_or_else(|| format!("no relationship `{name}`"))?;
            let is_last = index + 1 == path.len();
            let query = match is_last {
                true => query.clone(),
                false => self.query_for(from.resource, *name, None)?,
            };
            let next = self.deeper(name, |t| t.records_of(&from, relationship, &query));
            related = related.then(next.map_err(|reason| in_relationship(name, &reason))?);
            rows.push(related.row.clone());
            if let Some(filter) = reading.aggregate.join_filters.get(&path[..=index]) {
                related.conditions.extend(self.matches_with_parents(&rows, filter)?);
            }
            if !is_last {
                steps.push((from.clone(), related.row.clone(), query.sort));
            }
        }
        if let Some(filter) = &reading.of_parent {
            let rows = [source.clone(), related.row.clone()];
            related.conditions.extend(self.matches_with_parents(&rows, filter)?);
        }
        Ok(Records { related, steps, from })
    }
    /// The conditions for the last of the rows, whose parents are the ones before it.
    fn matches_with_parents(&mut self, rows: &[Row], filter: &Expr) -> Translated<Vec<Sql>> {
        let last = rows.len() - 1;
        let scope = |(index, row): (usize, &Row)| Scope {
            // A field of a parent has one value.
            many: index == last,
            ..Scope::new(row.clone())
        };
        self.matches_in(rows.iter().enumerate().map(scope).collect(), filter)
    }
    /// The records that a relationship leads to, each as often as it is loaded.
    fn records_of(
        &mut self,
        source: &Row,
        relationship: &Relationship,
        query: &Query,
    ) -> Translated<Related> {
        if relationship.manual.is_some() {
            return Err("it is manual".into());
        }
        if relationship.temporal_keys.is_some() {
            return Err("it is about periods".into());
        }
        let parent = Some(Scope::new(source.clone()));
        let related = if let Some(path) = &relationship.through_path {
            let start = Related { tables: vec![], conditions: vec![], row: source.clone() };
            let way = path.iter().enumerate().try_fold(start, |way, (index, name)| {
                let next = self.step(&way.row, *name, index + 1 == path.len())?;
                Ok::<_, String>(way.then(next))
            })?;
            let mut related = self.at_end_of(way, relationship.destination())?;
            related.conditions.extend(self.filtered(&related.row, query, parent)?);
            related
        } else if relationship.no_attributes {
            let mut related = self.rows_of(relationship.destination())?;
            related.conditions.extend(self.filtered(&related.row, query, parent)?);
            related
        } else {
            self.follow_with(source, relationship, query)?
        };
        self.limited(source, related, query)
    }
    /// The records of a relationship on the way to others, with its own limit. The query for the end of
    /// the way says itself which records it reads, so that the last relationship only links them,
    /// unless it depends on the record before.
    fn step(&mut self, source: &Row, name: Atom, is_last: bool) -> Translated<Related> {
        let relationship = source.resource.relationship(name);
        let relationship = relationship.ok_or_else(|| format!("no relationship `{name}`"))?;
        let links = relationship.limit.is_none()
            && relationship.offset.is_none()
            && !relationship.from_many
            && !relationship.no_attributes
            && !relationship.filter.as_ref().is_some_and(has_parent_expr);
        let query = match is_last && links {
            true => Query::new(relationship.destination()),
            false => self.query_for(source.resource, name, None)?,
        };
        let related = self.deeper(&name, |t| t.records_of(source, relationship, &query));
        related.map_err(|reason| in_relationship(&name, &reason))
    }
    /// The records that a path leads to. However many ways there are to a record, it is only one.
    fn at_end_of(&mut self, mut way: Related, resource: Resource) -> Translated<Related> {
        let mut related = self.rows_of(resource)?;
        if resource.primary_key().is_empty() {
            return Err(format!("{resource:?} has no primary key"));
        }
        for key in resource.primary_key() {
            let attribute = resource.attribute(*key).ok_or("a missing key")?;
            let at_end = column(&way.row.prefix, attribute)?;
            let own = column(&related.row.prefix, attribute)?;
            match self.compare(Operator::Eq, at_end.into(), own.into())? {
                Operand::Sql(condition) => way.conditions.push(condition),
                Operand::Value(_) => return Err("a key without a column".into()),
            }
        }
        related.conditions.push(any_row(way.tables, way.conditions, vec![], &[], vec![]));
        Ok(related)
    }
    /// Applies the limit and offset of a query to the records of each source.
    pub(super) fn limited(
        &mut self,
        source: &Row,
        related: Related,
        query: &Query,
    ) -> Translated<Related> {
        if query.limit.is_none() && query.offset == 0 {
            return Ok(related);
        }
        let (order, order_can_fail) = self.sorted(source, &related.row, &query.sort)?;
        let condition = all(related.conditions);
        let row = related.row;
        let mut text = format!(
            "LATERAL (SELECT {}* FROM {} WHERE {}",
            row.prefix,
            related.tables.join(" CROSS JOIN "),
            condition.text
        );
        if !order.is_empty() {
            text.push_str(&format!(" ORDER BY {}", order.clause()));
        }
        let mut count = |word: &str, count: usize| {
            let count = Param::int(i64::try_from(count).unwrap_or(i64::MAX));
            text.push_str(&format!(" {word} {}", self.push(count)));
        };
        if let Some(limit) = query.limit {
            count("LIMIT", limit);
        }
        if query.offset > 0 {
            count("OFFSET", query.offset);
        }
        text.push_str(&format!(") AS {}", row.prefix.trim_end_matches('.')));
        // The table says nothing about errors, so a condition does.
        let can_fail = condition.can_fail || order_can_fail;
        let conditions = can_fail.then(|| Sql::bool("TRUE".into()).not_null().can_fail(true));
        Ok(Related { tables: vec![text], conditions: conditions.into_iter().collect(), row })
    }
    /// The order of the records that are related to a source.
    pub(super) fn sorted(
        &mut self,
        source: &Row,
        row: &Row,
        sort: &Sort,
    ) -> Translated<(Order, bool)> {
        let parent = Scope { many: false, ..Scope::new(source.clone()) };
        self.sorted_in(vec![parent, Scope::new(row.clone())], sort)
    }
    pub(super) fn sorted_in(
        &mut self,
        scopes: Vec<Scope>,
        sort: &Sort,
    ) -> Translated<(Order, bool)> {
        let outer = std::mem::replace(&mut self.scopes, scopes);
        let order = self.sort(sort);
        let scopes = std::mem::replace(&mut self.scopes, outer);
        let (mut order, mut can_fail) = order?;
        // What the sort needs of records that are related to the parent.
        let joins = scopes.into_iter().flat_map(|scope| scope.joins);
        let joins: Vec<Join> = joins.filter(|join| !join.is_given()).collect();
        if !joins.is_empty() {
            can_fail |= joins.iter().any(Join::can_fail);
            let outer: String = joins.into_iter().map(Join::outer).collect();
            for (expression, _) in &mut order.0 {
                *expression = format!("(SELECT {expression} FROM {ONE_ROW}{outer} LIMIT 1)");
            }
        }
        Ok((order, can_fail))
    }

    // ------------------------------------------------------------------------------ Values

    /// The value of an aggregate on its own, or `NULL` without records.
    fn single(&mut self, source: &Row, reading: &Reading<'_>, use_: Use) -> Translated<Sql> {
        let aggregate = &*reading.aggregate;
        let conditions = reading.conditions().into_iter().cloned().collect();
        match aggregate.kind {
            AggregateKind::Exists => {
                let Related { tables, conditions, .. } =
                    self.records(source, reading, conditions)?.related;
                return Ok(any_row(tables, conditions, vec![], &[], vec![]));
            }
            // One record is enough, which an index can find.
            AggregateKind::First => {
                let records = self.records(source, reading, conditions)?;
                let field = self.field(reading, &records.related.row, use_)?;
                let field = field.ok_or("a resource without a primary key")?;
                let (order, order_can_fail) = self.order_of(&records, reading)?;
                let columns = format!("{} AS f0{}", field.text, order.columns());
                let (rows, can_fail) = rows(records.related, &columns);
                let mut text = format!("(SELECT {ROWS}.f0 FROM {rows}");
                if !aggregate.include_nil {
                    text.push_str(&format!(" WHERE {ROWS}.f0 IS NOT NULL"));
                }
                if !order.is_empty() {
                    let order = order.by_columns(&format!("{ROWS}."));
                    text.push_str(&format!(" ORDER BY {order}"));
                }
                text.push_str(" LIMIT 1)");
                let can_fail = can_fail || order_can_fail || field.can_fail;
                return Ok(Sql { text, nullable: true, can_fail, ..field });
            }
            _ => {}
        }
        let Computed { rows, mut values, can_fail } = self.computed(source, &[reading], use_)?;
        let (columns, field) = values.pop().ok_or("nothing")?;
        let mut columns = columns.into_iter().map(|(text, type_)| Sql::new(text, type_));
        let value = columns.next().ok_or("nothing")?;
        let value = match (&aggregate.kind, columns.next()) {
            (AggregateKind::Avg, Some(count)) => {
                match self.arithmetic(Operator::Div, value.into(), count.into())? {
                    Operand::Sql(average) => average,
                    Operand::Value(_) => return Err("an average without records".into()),
                }
            }
            (AggregateKind::Count, _) => value.not_null(),
            (AggregateKind::List, _) => {
                let text = format!("COALESCE({}, '{{}}')", value.text);
                let list = Sql::new(text, value.type_).not_null();
                match field.and_then(|field| field.ash_type) {
                    Some((type_, constraints)) => {
                        let constraints = Keyword::new().with("items", constraints);
                        list.stored_as((TypeRef::array(type_), constraints))
                    }
                    None => list,
                }
            }
            (AggregateKind::Max | AggregateKind::Min, _) => match field {
                Some(field) => Sql { text: value.text, nullable: true, ..field },
                None => value,
            },
            _ => value,
        };
        let text = format!("(SELECT {} FROM {rows})", value.text);
        Ok(Sql { can_fail: can_fail || value.can_fail, text, ..value })
    }
    /// The value, or the default when that is `nil`.
    fn or_default(&mut self, value: Sql, aggregate: &Aggregate) -> Translated<Sql> {
        let default = &aggregate.default_value;
        if default.is_nil() || !value.nullable {
            return Ok(value);
        }
        let both = self.same_type(vec![value.into(), Operand::Value(default.clone())])?;
        let [value, default] = &both[..] else { return Err("the default".into()) };
        let text = format!("COALESCE({}, {})", value.text, default.text);
        Ok(Sql { text, nullable: false, ..value.clone() })
    }

    /// Computes aggregates over the same records.
    fn computed(
        &mut self,
        source: &Row,
        readings: &[&Reading<'_>],
        use_: Use,
    ) -> Translated<Computed> {
        let common = common_conditions(readings).ok_or("conditions that belong together")?;
        let first = readings.first().ok_or("nothing")?;
        let records = self.records(source, first, common.clone())?;
        let mut columns: Vec<String> = vec![];
        let mut values = vec![];
        let mut any_can_fail = false;
        for (index, reading) in readings.iter().enumerate() {
            let own = reading.conditions().into_iter().filter(|c| !common.contains(c)).cloned();
            let wanted = match own.reduce(Expr::and) {
                Some(filter) => {
                    let scopes = vec![Scope::new(records.related.row.clone())];
                    let wanted = all(self.matches_in(scopes, &filter)?);
                    any_can_fail |= wanted.can_fail;
                    columns.push(format!("{} AS w{index}", wanted.text));
                    Some(format!("{ROWS}.w{index}"))
                }
                None => None,
            };
            let field = self.field(reading, &records.related.row, use_)?;
            if let Some(field) = &field {
                any_can_fail |= field.can_fail;
                columns.push(format!("{} AS f{index}", field.text));
            }
            let mut order = String::new();
            if reading.aggregate.kind == AggregateKind::List {
                let (sorted, can_fail) = self.order_of(&records, reading)?;
                any_can_fail |= can_fail;
                let mut items = vec![];
                for (position, (expression, direction)) in sorted.0.iter().enumerate() {
                    columns.push(format!("{expression} AS o{index}_{position}"));
                    items.push(format!("{ROWS}.o{index}_{position} {direction}"));
                }
                order = items.join(", ");
            }
            let column = format!("{ROWS}.f{index}");
            let kind = Kind { aggregate: &reading.aggregate, use_, column, wanted, order };
            // A sum of floats can be too large.
            any_can_fail |=
                kind.adds() && field.as_ref().is_some_and(|f| f.type_ == SqlType::Float);
            values.push((kind.expressions(field.as_ref())?, field));
        }
        let (rows, can_fail) = rows(records.related, &columns.join(", "));
        Ok(Computed { rows, values, can_fail: can_fail || any_can_fail })
    }
    /// The value that is aggregated. `None` when only the records count.
    fn field(&mut self, reading: &Reading<'_>, row: &Row, use_: Use) -> Translated<Option<Sql>> {
        let Aggregate { kind, uniq, .. } = &*reading.aggregate;
        let is_count = *kind == AggregateKind::Count;
        let field = match (&reading.aggregate.field, row.resource.primary_key().first()) {
            (Some(field), _) => field.clone(),
            (None, Some(key)) if !is_count || *uniq => RefField::Name(*key),
            (None, _) if is_count => return Ok(None),
            (None, _) => return Err("a resource without a primary key".into()),
        };
        let is_attribute = match &field {
            RefField::Name(name) => row.resource.attribute(*name).is_some(),
            field => matches!(field, RefField::Attribute(_)),
        };
        // Values that are only returned, or that only count, do not have to be comparable.
        let keeps = matches!(kind, AggregateKind::First | AggregateKind::List);
        let is_any = !uniq && (is_count || keeps && use_ == Use::Result);
        let reference = Ref::new(field, vec![]);
        let scopes = vec![Scope::new(row.clone())];
        let outer = std::mem::replace(&mut self.scopes, scopes);
        let value = self.value(Unknown::IsRefused, |t| match is_any {
            true => t.any_reference(&reference, true),
            false => t.reference(&reference, true),
        });
        self.scopes = outer;
        let Operand::Sql(field) = value? else {
            return Err("a field with the same value for every record".into());
        };
        // The digits of decimals, and the order and case of texts, are only the ones of Ash when it
        // has computed them.
        if use_ == Use::Result && !is_attribute && !field.type_.is_integer() {
            return Err("a value that is computed from others".into());
        }
        check_case(&field)?;
        Ok(Some(field))
    }
    /// The order of the records that decides which one is the first: the sort of the aggregate, and
    /// then the order in which they are loaded.
    fn order_of(&mut self, records: &Records, reading: &Reading<'_>) -> Translated<(Order, bool)> {
        let row = &records.related.row;
        let mut parts = vec![];
        if !records.steps.is_empty() {
            let own = reading.aggregate.query.as_ref().map(|query| query.sort.clone());
            parts.push((&records.from, row, own.unwrap_or_default()));
            parts.extend(records.steps.iter().map(|(from, row, sort)| (from, row, sort.clone())));
        }
        parts.push((&records.from, row, reading.query.sort.clone()));
        let (mut order, mut any_can_fail) = (Order::default(), false);
        for (from, row, sort) in parts {
            let (part, can_fail) = self.sorted(from, row, &sort)?;
            order.0.extend(part.0);
            any_can_fail |= can_fail;
        }
        Ok((order, any_can_fail))
    }
}

/// Whether another aggregate decides about the value of an aggregate.
fn uses_aggregates(query: &Query, filter: Option<&Expr>, field: Option<&RefField>) -> bool {
    let own = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
    let mut filters = own.into_iter().chain(filter);
    let is_aggregate = |field: &RefField| {
        let reference = Expr::reference(Ref::new(field.clone(), vec![]));
        !used_aggregate_refs(&reference).is_empty()
    };
    filters.any(|filter| !used_aggregate_refs(filter).is_empty())
        || field.is_some_and(is_aggregate)
        || query.sort.iter().any(|item| is_aggregate(&item.field))
}
/// Whether a field has a value even without a record.
pub(super) fn has_default(field: &RefField) -> bool {
    matches!(field, RefField::Aggregate(aggregate) if !aggregate.default_value.is_nil())
}
/// [`restricted`] for a query that may have a limit and an offset.
pub(super) fn restricted_with_limit(mut query: Query, source: Resource) -> Translated<Query> {
    let (limit, offset) = (query.limit.take(), std::mem::take(&mut query.offset));
    if !query.authorize_results.is_empty() {
        return Err("checks that run on the records".into());
    }
    Ok(Query { limit, offset, ..restricted(query, Some(source))? })
}
/// The records as a `FROM` item with some columns, and whether that can fail.
fn rows(related: Related, columns: &str) -> (String, bool) {
    let columns = if columns.is_empty() { "1" } else { columns };
    let condition = all(related.conditions);
    let tables = related.tables.join(" CROSS JOIN ");
    let text = format!("(SELECT {columns} FROM {tables} WHERE {}) AS {ROWS}", condition.text);
    (text, condition.can_fail)
}

/// How a kind of aggregate is computed from a column of the records.
struct Kind<'a> {
    aggregate: &'a Aggregate,
    use_: Use,
    column: String,
    /// The column with the condition that only this aggregate has.
    wanted: Option<String>,
    order: String,
}
impl Kind<'_> {
    fn adds(&self) -> bool {
        matches!(self.aggregate.kind, AggregateKind::Sum | AggregateKind::Avg)
    }
    fn filter(&self, without_nil: bool) -> String {
        let known = without_nil.then(|| format!("{} IS NOT NULL", self.column));
        let conditions: Vec<String> = known.into_iter().chain(self.wanted.clone()).collect();
        match conditions.is_empty() {
            true => String::new(),
            false => format!(" FILTER (WHERE {})", conditions.join(" AND ")),
        }
    }
    /// The expressions that the value is made of.
    fn expressions(&self, field: Option<&Sql>) -> Translated<Vec<(String, SqlType)>> {
        let Kind { aggregate, column, order, .. } = self;
        let typed = |text: String, type_: SqlType| (format!("({text})::{}", type_.name()), type_);
        let count =
            |what: &str| typed(format!("count({what}){}", self.filter(false)), SqlType::Int);
        let Some(field) = field else { return Ok(vec![count("*")]) };
        let type_ = field.type_.clone();
        // In an interval, a month is the same as 30 days.
        let is_interval = type_ == SqlType::Interval;
        let refused = || Err(format!("`{}` of a {}", aggregate.kind.as_str(), type_.name()));
        let ordered = |order: &str| {
            if order.is_empty() { String::new() } else { format!(" ORDER BY {order}") }
        };
        Ok(match &aggregate.kind {
            AggregateKind::Count if !aggregate.uniq => vec![count(column)],
            AggregateKind::Count if type_.is_ordered() && !is_interval => {
                vec![count(&format!("DISTINCT {column}"))]
            }
            AggregateKind::Sum | AggregateKind::Avg => {
                let total = match &type_ {
                    type_ if type_.is_integer() => SqlType::WideInt,
                    SqlType::Float | SqlType::Decimal => type_.clone(),
                    _ => return refused(),
                };
                let sum = typed(format!("sum({column}){}", self.filter(false)), total);
                match aggregate.kind {
                    AggregateKind::Sum => vec![sum],
                    _ => vec![sum, count(column)],
                }
            }
            AggregateKind::Max | AggregateKind::Min => {
                let is_max = aggregate.kind == AggregateKind::Max;
                match type_ {
                    // Which one of several texts that only differ in their case is returned depends
                    // on their order.
                    SqlType::CiText if self.use_ == Use::Result => return refused(),
                    SqlType::Int
                    | SqlType::WideInt
                    | SqlType::Float
                    | SqlType::Decimal
                    | SqlType::Text
                    | SqlType::CiText
                    | SqlType::Date
                    | SqlType::Time
                    | SqlType::Naive
                    | SqlType::Utc => {
                        let function = if is_max { "max" } else { "min" };
                        vec![typed(format!("{function}({column}){}", self.filter(false)), type_)]
                    }
                    // PostgreSQL has an order for them, but no function.
                    SqlType::Bool | SqlType::Uuid | SqlType::Bytes => {
                        let direction = if is_max { "DESC" } else { "ASC" };
                        let list = format!("array_agg({column} ORDER BY {column} {direction})");
                        vec![typed(format!("({list}{})[1]", self.filter(true)), type_)]
                    }
                    SqlType::Interval | SqlType::Json | SqlType::Array(_) | SqlType::Unknown => {
                        return refused();
                    }
                }
            }
            // Lists of lists would have to be rectangular.
            AggregateKind::List if !matches!(type_, SqlType::Array(_)) => {
                if aggregate.uniq && self.use_ == Use::Operand {
                    return Err("`list` with `uniq?`".into());
                }
                let list = format!("array_agg({column}{})", ordered(order));
                let list = format!("{list}{}", self.filter(!aggregate.include_nil));
                vec![typed(list, SqlType::Array(Box::new(type_)))]
            }
            _ => return refused(),
        })
    }
}

// ---------------------------------------------------------------------------------- Loading

/// An aggregate that a statement returns.
pub(crate) struct Aggregated {
    /// The position in the aggregates that were asked for.
    pub index: usize,
    /// The columns that its value is made of.
    pub columns: Vec<(String, SqlType)>,
    /// The type of the field, whose stored values these are.
    pub type_: Option<(TypeRef, Keyword)>,
}
/// How a statement returns aggregates of the records under the name `t0`.
#[derive(Default)]
pub(crate) struct Loads {
    pub aggregated: Vec<Aggregated>,
    /// What the statement has to join.
    pub joins: String,
    pub can_fail: bool,
    /// The positions of the ones that have to be computed in memory.
    pub others: Vec<usize>,
}

/// Translates what it can of the aggregates of the records of a resource.
pub(crate) fn load_aggregates(
    resource: Resource,
    params: &mut Vec<Param>,
    reader: &Reader,
    aggregates: &[Aggregate],
) -> Loads {
    let source = Row::new(resource, format!("{ALIAS}."));
    let mut loads = Loads::default();
    let mut readings: Vec<(usize, Reading<'_>)> = vec![];
    for (index, aggregate) in aggregates.iter().enumerate() {
        let mut translator = Translator::new(resource, params).for_reader(reader.clone());
        match translator.reading(resource, aggregate) {
            Ok(reading) => readings.push((index, reading)),
            Err(_) => loads.others.push(index),
        }
    }
    let mut groups: Vec<Vec<&(usize, Reading<'_>)>> = vec![];
    let is_alone = |reading: &Reading<'_>| {
        matches!(reading.aggregate.kind, AggregateKind::First | AggregateKind::Exists)
    };
    for reading in &readings {
        let shares = |group: &&mut Vec<&(usize, Reading<'_>)>| {
            let mut all: Vec<&Reading<'_>> = group.iter().map(|(_, reading)| reading).collect();
            all.push(&reading.1);
            !all.iter().any(|reading| is_alone(reading))
                && all[0].is_like(&reading.1)
                && common_conditions(&all).is_some()
        };
        match groups.iter_mut().find(shares) {
            Some(group) => group.push(reading),
            None => groups.push(vec![reading]),
        }
    }
    let mut joins = 0;
    while !groups.is_empty() {
        let group = groups.remove(0);
        let count = params.len();
        let name = format!("a{joins}");
        match load(&source, params, &group, &name) {
            Ok((aggregated, join, can_fail)) => {
                loads.aggregated.extend(aggregated);
                joins += usize::from(!join.is_empty());
                loads.joins.push_str(&join);
                loads.can_fail |= can_fail;
            }
            Err(_) => {
                params.truncate(count);
                match &group[..] {
                    [(index, _)] => loads.others.push(*index),
                    // One of them may be the reason.
                    group => groups.splice(0..0, group.iter().map(|one| vec![*one])).for_each(drop),
                }
            }
        }
    }
    loads
}
/// The aggregates of a group, with what has to be joined for them under a name, and whether that can
/// fail.
fn load(
    source: &Row,
    params: &mut Vec<Param>,
    group: &[&(usize, Reading<'_>)],
    name: &str,
) -> Translated<(Vec<Aggregated>, String, bool)> {
    let Some((index, first)) = group.first() else { return Err("nothing".into()) };
    let mut translator = Translator::new(source.resource, params).for_reader(first.reader.clone());
    let wire = |(text, type_): (String, SqlType)| match type_.is_ci() {
        true => (format!("({text})::{}", type_.wire_name()), type_),
        false => (text, type_),
    };
    if matches!(first.aggregate.kind, AggregateKind::First | AggregateKind::Exists) {
        let value = translator.single(source, first, Use::Result)?;
        check_nesting(&value.text)?;
        let text = format!("{}::{}", value.text, value.type_.name());
        let columns = vec![wire((text, value.type_))];
        let aggregated = Aggregated { index: *index, columns, type_: value.ash_type };
        return Ok((vec![aggregated], String::new(), value.can_fail));
    }
    let readings: Vec<&Reading<'_>> = group.iter().map(|(_, reading)| reading).collect();
    let computed = translator.computed(source, &readings, Use::Result)?;
    let (mut aggregated, mut selected) = (vec![], vec![]);
    for ((index, _), (values, field)) in group.iter().zip(computed.values) {
        let mut columns = vec![];
        for value in values {
            let (text, type_) = wire(value);
            let column = format!("c{}", selected.len());
            selected.push(format!("{text} AS {column}"));
            columns.push((format!("{name}.{column}"), type_));
        }
        let type_ = field.and_then(|field| field.ash_type);
        aggregated.push(Aggregated { index: *index, columns, type_ });
    }
    let select = format!("SELECT {} FROM {}", selected.join(", "), computed.rows);
    check_nesting(&select)?;
    Ok((aggregated, format!(" LEFT JOIN LATERAL ({select}) AS {name} ON TRUE"), computed.can_fail))
}
