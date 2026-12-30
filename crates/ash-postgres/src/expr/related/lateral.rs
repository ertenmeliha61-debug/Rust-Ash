//! The way from source records to the records that a relationship leads to, for a lateral join.
//!
//! Every step is read the way that Ash asks for: with its own filter, tenant and policies, and with
//! `parent(..)` for the record that it starts at. The filter and the sort of the query know the source
//! record as `parent(..)`, and for a many to many relationship also the join record.
//!
//! The keys are compared like in a filter, since that is what Ets does when it joins.

use super::aggregates::restricted_with_limit;
use super::{Join, Related, Row, Scope, any_row};
use crate::expr::{Translated, Translator, all, check_nesting, column};
use crate::order::Order;
use crate::param::Param;
use ash::data_layer::LateralJoinLink;
use ash::resource::{Relationship, RelationshipType};
use ash::sort::Sort;
use ash::{Atom, Filter};

/// What the query wants for each source record.
pub(crate) struct Wanted<'a> {
    pub filters: &'a [Filter],
    pub sort: &'a Sort,
    pub distinct: &'a Sort,
    /// Which of the records with the same values is kept.
    pub distinct_sort: &'a Sort,
}
/// The parts of a lateral join.
pub(crate) struct Lateral {
    /// The table of the source records as a `FROM` item.
    pub source: String,
    /// What comes before the names of its columns.
    pub source_prefix: String,
    /// The condition for the source records.
    pub is_source: String,
    /// The `FROM` items and the condition for the records that belong to a source.
    pub from: String,
    pub condition: String,
    /// What comes before the names of the columns of the records.
    pub prefix: String,
    pub order: Order,
    pub distinct: Order,
    pub distinct_order: Order,
    pub can_fail: bool,
}

impl Translator<'_> {
    /// Joins the records of the resource with the source records that have one of the `keys`: for
    /// each attribute of the primary key, an array of the values.
    pub fn lateral(
        mut self,
        path: &[LateralJoinLink],
        keys: Vec<(Atom, Param)>,
        wanted: &Wanted<'_>,
    ) -> Translated<Lateral> {
        let resource = self.resource;
        let first = path.first().ok_or("a lateral join without a relationship")?;
        let last = &path[path.len() - 1];
        let source = self.rows_of(first.query.resource)?;
        let [source_table] = &source.tables[..] else { return Err("several sources".into()) };
        let source_table = source_table.clone();
        let source = source.row;
        let is_source = self.has_key(&source, keys)?;

        let relationship = &first.relationship;
        let (way, join) = self.steps(&source, path)?;
        let mut related = match relationship.no_attributes && path.len() == 1 {
            true => self.rows_of(resource)?,
            false => {
                let keys = (last.source_attribute, last.destination_attribute);
                self.equal_rows(&way.row, keys, resource)?
            }
        };
        let joined = join.map(|name| (name, way.row.clone()));
        related = match (path.len(), &joined) {
            (1, _) => related,
            // There is one join record for each pair of records.
            (_, Some(_)) => way.then(related),
            // However many ways lead to a record, it is only one.
            _ => {
                let conditions = [way.conditions, related.conditions].concat();
                let found = any_row(way.tables, conditions, vec![], &[], vec![]);
                Related { conditions: vec![found], ..related }
            }
        };

        let row = related.row.clone();
        let scopes = || {
            let mut parent = Scope { many: false, ..Scope::new(source.clone()) };
            // In the filter of the relationship, `parent` knows the join record.
            parent.joins.extend(joined.iter().map(|(name, row)| Join {
                path: vec![*name],
                row: row.clone(),
                tables: vec![],
                conditions: vec![],
            }));
            vec![parent, Scope::new(row.clone())]
        };
        for filter in wanted.filters {
            let expression = filter.expression.as_ref().filter(|expr| !expr.is_true());
            if let Some(expression) = expression {
                related.conditions.extend(self.matches_in(scopes(), expression)?);
            }
        }
        let (order, order_can_fail) = self.sorted_in(scopes(), wanted.sort)?;
        let (distinct, distinct_can_fail) = self.sorted_in(scopes(), wanted.distinct)?;
        let (distinct_order, distinct_order_can_fail) =
            self.sorted_in(scopes(), wanted.distinct_sort)?;
        let condition = all(related.conditions);
        check_nesting(&condition.text)?;
        Ok(Lateral {
            source: source_table,
            source_prefix: source.prefix,
            is_source,
            from: related.tables.join(" CROSS JOIN "),
            condition: condition.text,
            prefix: row.prefix,
            order,
            distinct,
            distinct_order,
            can_fail: condition.can_fail
                || order_can_fail
                || distinct_can_fail
                || distinct_order_can_fail,
        })
    }
    fn has_key(&mut self, source: &Row, keys: Vec<(Atom, Param)>) -> Translated<String> {
        let (mut columns, mut lists) = (vec![], vec![]);
        for (name, values) in keys {
            let attribute = source.resource.attribute(name).ok_or("a missing key")?;
            columns.push(column(&source.prefix, attribute)?.text);
            let type_ = values.type_.name();
            lists.push(format!("{}::{type_}", self.push(values)));
        }
        Ok(match (&columns[..], &lists[..]) {
            ([], _) => return Err("source records without a primary key".into()),
            ([column], [list]) => format!("{column} = ANY({list})"),
            _ => {
                let (columns, lists) = (columns.join(", "), lists.join(", "));
                format!("({columns}) IN (SELECT * FROM unnest({lists}))")
            }
        })
    }
    /// The records between the source and the destination. For a many to many relationship, these are
    /// the join records, whose name is returned as well.
    fn steps(
        &mut self,
        source: &Row,
        path: &[LateralJoinLink],
    ) -> Translated<(Related, Option<Atom>)> {
        let mut way = Related { tables: vec![], conditions: vec![], row: source.clone() };
        for (link, step) in path.iter().zip(&path[1..]) {
            let from = way.row.clone();
            let query = restricted_with_limit(step.query.clone(), from.resource)?;
            let keys = (link.source_attribute, link.destination_attribute);
            let mut next = self.equal_rows(&from, keys, query.resource)?;
            let parent = Some(Scope::new(from.clone()));
            next.conditions.extend(self.filtered(&next.row, &query, parent)?);
            way = way.then(self.limited(&from, next, &query)?);
        }
        let is_joined = |relationship: &Relationship| {
            relationship.type_ == RelationshipType::ManyToMany && path.len() == 2
        };
        let join = path[0].relationship.join_relationship;
        Ok((way, join.filter(|_| is_joined(&path[0].relationship))))
    }
}
