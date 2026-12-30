//! Related records.
//!
//! A filter such as `comments.title == "a" and comments.hidden == false` matches when both conditions
//! hold for the same comment, and `is_nil(author.name)` also when there is no author. So a filter with
//! paths of relationships holds when it does for any row of a join, in which a missing record is a row
//! of `NULL`s. It becomes an `EXISTS` over that join, for the record in the outer statement:
//!
//! ```sql
//! EXISTS (SELECT 1 FROM (SELECT 1) AS "one" LEFT JOIN "authors" AS r1 ON (r1."id" = t0."author_id")
//!         WHERE (r1."name" IS NULL))
//! ```
//!
//! This way, it works in every clause, and never changes how many records there are. A relationship whose
//! record the filter can not do without, because it compares a field of it, is not joined on the outside.
//! PostgreSQL finds better plans then.
//!
//! The body of an `exists` is a filter on the related records in the same way.
//!
//! Only the records that Ash would load are related: the ones that the read action of the relationship
//! returns, with the base filter, the tenant, and the filter of the relationship. What can not be said
//! in SQL, such as a manual relationship or a limit, is refused.

mod aggregates;
mod lateral;

pub(crate) use aggregates::{Loads, load_aggregates};
pub(crate) use lateral::Wanted;

use super::{Operand, Sql, Translated, Translator, all, column, column_type};
use crate::Postgres;
use crate::table::qualified;
use crate::types::SqlType;
use ash::actions::read::relationships;
use ash::actions::read::{CalcScope, add_calc_context_to_query, handle_multitenancy};
use ash::expr::{BoolOp, Exists, Operator};
use ash::resource::{ActionType, Attribute, MultitenancyStrategy, Relationship, RelationshipType};
use ash::types::new_type;
use ash::{AshError, Atom, Expr, Keyword, Opts, Query, Resource, TypeRef};

/// More tables than this are not a sensible statement. Relationships whose filters use each other
/// have no end.
const MAX_TABLES: usize = 1000;

/// Whether the tables of two resources can be used in the same statement.
pub(crate) fn can_join(resource: Resource, other: Resource) -> bool {
    other.data_layer().name() == resource.data_layer().name()
        && Postgres::repo(resource) == Postgres::repo(other)
}
/// Whether a filter can use a relationship. The records of another data layer or database are read
/// first by Ash.
pub(crate) fn can_filter_by(resource: Resource, relationship: &Relationship) -> bool {
    let is_joined = relationship.try_destination().is_none_or(|other| can_join(resource, other));
    match refused(relationship) {
        None => true,
        Some(Refused::NoAttributes) => !is_joined,
        Some(_) => false,
    }
}

/// Why a relationship can not be joined.
#[derive(Clone, Copy, PartialEq)]
enum Refused {
    Manual,
    NoAttributes,
    Limited,
    Temporal,
}
fn refused(relationship: &Relationship) -> Option<Refused> {
    let is_limited = relationship.limit.is_some() || relationship.offset.is_some();
    if relationship.manual.is_some() {
        Some(Refused::Manual)
    } else if relationship.no_attributes && relationship.through_path.is_none() {
        Some(Refused::NoAttributes)
    } else if relationship.from_many || is_limited {
        Some(Refused::Limited)
    } else if relationship.temporal_keys.is_some() {
        Some(Refused::Temporal)
    } else {
        None
    }
}
impl Refused {
    fn reason(self) -> &'static str {
        match self {
            Refused::Manual => "is manual",
            Refused::NoAttributes => "has no attributes",
            Refused::Limited => "only has some of the records, because of a sort, limit or offset",
            Refused::Temporal => "is about periods",
        }
    }
}

/// What becomes of a value that Ash does not know, see [`Translator::known`].
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Unknown {
    IsNil,
    /// Then the expression is evaluated in memory, which is an error for these records.
    IsRefused,
}

/// A row that the statement can refer to.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub resource: Resource,
    /// What comes before the name of a column.
    pub prefix: String,
    /// The condition for the row to exist, unless it always does.
    pub exists: Option<String>,
}
impl Row {
    pub fn new(resource: Resource, prefix: String) -> Self {
        Row { resource, prefix, exists: None }
    }
    /// The attribute of this record with the name of another one. Ash resolves the names in the
    /// `parent(..)` of `path.exists(..)` for the record that the path starts at, but takes the values
    /// from the one at its end, which can be of another resource.
    pub fn own(&self, attribute: &Attribute) -> Translated<&'static Attribute> {
        let own = self.resource.attribute(attribute.name).map(|own| &**own);
        own.ok_or_else(|| {
            format!("`{}`, which is not an attribute of {:?}", attribute.name, self.resource)
        })
    }
}

/// What names are looked up in: the row of a record, and the rows that are joined to it.
pub(super) struct Scope {
    pub row: Row,
    /// The path to the record that names are about at the moment, such as the one of a calculation.
    path: Vec<Atom>,
    /// Whether a path from there may lead to several records. A value can only have one.
    many: bool,
    joins: Vec<Join>,
    /// Whether an expression used any of the joins.
    is_joined: bool,
    /// Whether it is the condition of an index, in which there can be no queries.
    is_index: bool,
}
#[derive(Clone)]
struct Join {
    path: Vec<Atom>,
    row: Row,
    tables: Vec<String>,
    conditions: Vec<Sql>,
}
impl Scope {
    pub fn new(row: Row) -> Self {
        Scope { row, path: vec![], many: true, joins: vec![], is_joined: false, is_index: false }
    }
    pub fn of_index(row: Row) -> Self {
        Scope { is_index: true, ..Scope::new(row) }
    }
    pub fn is_index(&self) -> bool {
        self.is_index
    }
    fn join(&self, path: &[Atom]) -> Option<&Join> {
        self.joins.iter().find(|join| join.path == path)
    }
    /// The resource that names are about.
    fn resource(&self) -> Resource {
        self.join(&self.path).map_or(self.row.resource, |join| join.row.resource)
    }
}

/// The keys of a relationship, and how loading it compares them. That can be stricter than SQL.
#[derive(Clone, Copy)]
struct Keys {
    from: Atom,
    to: Atom,
    /// Whether the type of `to` says which values are equal, and not the one of `from`.
    by_destination: bool,
    /// Whether the filter of the relationship can refer to the source record. The keys are only
    /// compared by a filter then, like with `==`.
    by_filter: bool,
}
impl Keys {
    /// Whether the texts of the keys have to be equal, too. Refuses types whose values are equal in
    /// SQL, but not when the relationship is loaded, such as 1 and 1.0.
    fn compares_texts(&self, from: &Attribute, to: &Attribute) -> Translated<bool> {
        let unwrap = |a: &Attribute| new_type::unwrap(&a.type_, &a.constraints);
        let ((left, left_constraints), (right, right_constraints)) = (unwrap(from), unwrap(to));
        let (from_type, to_type) = (column_type(from)?, column_type(to)?);
        let compares_texts = if left == right {
            let is_plain = |constraints: &Keyword| constraints.get_keyword("fields").is_none();
            let are_plain = is_plain(&left_constraints) && is_plain(&right_constraints);
            match from_type.item() {
                // In SQL, a month is equal to 30 days.
                SqlType::Interval => (!self.by_filter).then_some(true),
                // Inside of JSON, 1 is equal to 1.0. Types with fields compare them one by one.
                SqlType::Json => {
                    let is_map = &*left.name() == "Ash.Type.Map" && are_plain;
                    (is_map && !self.by_filter).then_some(true)
                }
                _ => Some(false),
            }
        } else {
            match (KeyKind::of(&left), KeyKind::of(&right)) {
                (Some(KeyKind::Text), Some(KeyKind::Text)) => {
                    // A filter makes a UUID of the text first, so that its case does not matter.
                    let converts = from_type == SqlType::Text && to_type == SqlType::Uuid;
                    (!(self.by_filter && converts)).then_some(false)
                }
                (Some(KeyKind::Atom), Some(KeyKind::Atom)) => Some(false),
                // The other way around, what is found depends on the other records that the
                // relationship is loaded for.
                (Some(KeyKind::Text), Some(KeyKind::CiString)) if self.by_destination => {
                    Some(false)
                }
                _ => None,
            }
        };
        compares_texts.ok_or_else(|| {
            let Keys { from, to, .. } = self;
            format!("a relationship from `{from}`, a {left}, to `{to}`, a {right}")
        })
    }
}
/// What the values of a type are that is stored as a text or UUID. No atom is equal to a string when a
/// relationship is loaded.
enum KeyKind {
    Text,
    CiString,
    Atom,
}
impl KeyKind {
    fn of(type_: &TypeRef) -> Option<KeyKind> {
        if let Some(definition) = type_.module().and_then(|module| module.enum_type()) {
            let values = definition.values();
            return match values.iter().filter(|value| value.value.as_str().is_some()).count() {
                0 => Some(KeyKind::Atom),
                count => (count == values.len()).then_some(KeyKind::Text),
            };
        }
        match type_.name().strip_prefix("Ash.Type.")? {
            "String" | "UUID" | "UUIDv7" => Some(KeyKind::Text),
            "CiString" => Some(KeyKind::CiString),
            "Atom" => Some(KeyKind::Atom),
            _ => None,
        }
    }
}

/// The attribute that is a key of a relationship.
fn key(resource: Resource, name: Atom) -> Translated<&'static Attribute> {
    let attribute = resource.attribute(name).map(|attribute| &**attribute);
    attribute.ok_or_else(|| format!("`{name}`, which is not an attribute of {resource:?}"))
}
/// The tables behind a relationship, or a path of them, and what the rows have to fulfill.
struct Related {
    tables: Vec<String>,
    conditions: Vec<Sql>,
    row: Row,
}

impl Translator<'_> {
    fn scope(&mut self) -> &mut Scope {
        self.scopes.last_mut().expect("there is always a scope")
    }
    /// The resources that `parent(..)` refers to, innermost first.
    pub(super) fn parents(&self) -> Vec<Resource> {
        self.scopes.iter().rev().skip(1).map(Scope::resource).collect()
    }
    /// Translates what is inside of `parent(..)`.
    pub(super) fn in_parent<T>(
        &mut self,
        translate: impl FnOnce(&mut Self) -> Translated<T>,
    ) -> Translated<T> {
        if self.scopes.len() == 1 {
            return Err("`parent` outside of `exists` and the filter of a relationship".into());
        }
        let scope = self.scopes.pop();
        let translated = translate(self);
        self.scopes.extend(scope);
        translated
    }
    /// Translates a value of the record at the end of a path. Relationships to many records have no
    /// single value there.
    pub(super) fn at_one<T>(
        &mut self,
        path: &[Atom],
        translate: impl FnOnce(&mut Self) -> Translated<T>,
    ) -> Translated<T> {
        let scope = self.scope();
        let (length, many) = (scope.path.len(), scope.many);
        scope.path.extend(path);
        scope.many = false;
        let translated = translate(self);
        let scope = self.scope();
        scope.path.truncate(length);
        scope.many = many;
        translated
    }

    /// The conditions for the record of the current scope to match a filter.
    pub(super) fn matches(&mut self, expr: &Expr) -> Translated<Vec<Sql>> {
        let (mut own, mut related, mut needed) = (vec![], vec![], vec![]);
        for operand in expr.operands(BoolOp::And) {
            self.scope().is_joined = false;
            let known = self.known.len();
            let condition = self.condition(operand, false)?;
            // A record with a value that is not known does not match.
            let mut conditions = self.known.split_off(known);
            conditions.insert(0, condition);
            let condition = all(conditions);
            if self.scope().is_joined {
                needs(operand, &mut needed);
                related.push(condition);
            } else {
                own.push(condition);
            }
        }
        if !related.is_empty() {
            let joins = std::mem::take(&mut self.scope().joins);
            own.push(any_row(vec![], vec![], joins, &needed, related));
        }
        Ok(own)
    }
    /// The value of an expression for the record of the current scope.
    pub(super) fn value(
        &mut self,
        unknown: Unknown,
        translate: impl FnOnce(&mut Self) -> Translated<Operand>,
    ) -> Translated<Operand> {
        let known = self.known.len();
        let operand = self.at_one(&[], translate)?;
        let known = self.known.split_off(known);
        let joins = std::mem::take(&mut self.scope().joins);
        let Operand::Sql(mut sql) = operand else { return Ok(operand) };
        if !known.is_empty() {
            if unknown == Unknown::IsRefused {
                return Err("a value that is not always known".into());
            }
            let known = all(known);
            sql.text = format!("(CASE WHEN {} THEN {} END)", known.text, sql.text);
            sql.can_fail |= known.can_fail;
        }
        if joins.is_empty() {
            return Ok(sql.into());
        }
        let can_fail = sql.can_fail || joins.iter().any(Join::can_fail);
        let outer: String = joins.into_iter().map(Join::outer).collect();
        // Nothing keeps the table from having two records for a relationship to one.
        let text = format!("(SELECT {} FROM {ONE_ROW}{outer} LIMIT 1)", sql.text);
        Ok(Sql { text, can_fail, ..sql }.into())
    }

    /// The row at the end of a path from the current record. What is missing on the way is joined.
    pub(super) fn row(&mut self, path: &[Atom]) -> Translated<Row> {
        let index = self.scopes.len() - 1;
        let scope = &mut self.scopes[index];
        let start = scope.path.len();
        let path = [&scope.path[..], path].concat();
        scope.is_joined |= !path.is_empty();
        let mut row = scope.row.clone();
        for end in 1..=path.len() {
            let (path, name) = (&path[..end], path[end - 1]);
            let scope = &self.scopes[index];
            let join = scope.join(path);
            let is_many = || row.resource.relationship(name).is_some_and(|r| r.is_many());
            if end > start && !scope.many && !join.is_some_and(Join::is_given) && is_many() {
                return Err(format!(
                    "a value of `{name}`, which can be many records. Use `exists` for conditions"
                ));
            }
            if let Some(join) = join {
                row = join.row.clone();
                continue;
            }
            if scope.is_index {
                return Err(format!("the related records `{name}` in the condition of an index"));
            }
            let Related { tables, conditions, row: joined } = self.related(&row, name)?;
            row = joined;
            let join = Join { path: path.to_vec(), row: row.clone(), tables, conditions };
            self.scopes[index].joins.push(join);
        }
        Ok(row)
    }

    /// `exists(path, expr)`, or `exists(Resource, expr)`.
    pub(super) fn exists(&mut self, exists: &Exists) -> Translated<Sql> {
        let at = self.row(&exists.at_path)?;
        let related = match &exists.resource {
            Some(resource) => {
                let mut related = self.unrelated(resource.get())?;
                // The columns of a missing record can not keep it from finding anything.
                let at = at.exists.filter(|_| !exists.at_path.is_empty());
                related.conditions.extend(at.map(|exists| Sql::bool(exists).not_null()));
                related
            }
            None => {
                let mut related = Related { tables: vec![], conditions: vec![], row: at };
                for name in &exists.path {
                    let next = self.related(&related.row, *name)?;
                    related = related.then(next);
                }
                related
            }
        };
        // `parent(..)` is the record that the path starts at.
        let length = self.scope().path.len();
        self.scope().path.extend(&exists.at_path);
        // Below `path.exists(..)`, Ash takes one of the records of the parents, and not any of them.
        let many: Vec<bool> = self.scopes.iter().map(|scope| scope.many).collect();
        if !exists.at_path.is_empty() {
            self.scopes.iter_mut().for_each(|scope| scope.many = false);
        }
        self.scopes.push(Scope::new(related.row));
        let known = self.known.len();
        let body = self.condition(&exists.expr, false)?;
        let known = self.known.split_off(known);
        let joins = self.scopes.pop().map(|scope| scope.joins).unwrap_or_default();
        self.scope().path.truncate(length);
        self.scopes.iter_mut().zip(many).for_each(|(scope, many)| scope.many = many);
        let mut needed = vec![];
        exists.expr.operands(BoolOp::And).iter().for_each(|expr| needs(expr, &mut needed));
        let Related { tables, conditions, .. } = related;
        if known.is_empty() {
            return Ok(any_row(tables, conditions, joins, &needed, vec![body]));
        }
        // Whether there is a match is not known either when it is not for one of the records.
        let known = all(known);
        let unknown = Sql { text: format!("(NOT {})", known.text), ..known.clone() };
        let any_unknown =
            any_row(tables.clone(), conditions.clone(), joins.clone(), &[], vec![unknown]);
        let found = any_row(tables, conditions, joins, &needed, vec![body, known]);
        let text = format!("({} OR NOT {})", found.text, any_unknown.text);
        self.known
            .push(Sql { text, ..found.clone() }.can_fail(found.can_fail || any_unknown.can_fail));
        Ok(found)
    }

    /// The records that a relationship leads to from a row.
    fn related(&mut self, source: &Row, name: Atom) -> Translated<Related> {
        let relationship = source
            .resource
            .relationship(name)
            .ok_or_else(|| format!("`{name}`, which is not a relationship"))?;
        if let Some(refused) = refused(relationship) {
            return Err(format!("the relationship `{name}`, which {}", refused.reason()));
        }
        self.deeper(&name, |t| t.follow(source, relationship))
    }
    fn follow(&mut self, source: &Row, relationship: &Relationship) -> Translated<Related> {
        let query = self.related_query(source.resource, relationship.name)?;
        self.follow_with(source, relationship, &query)
    }
    /// The same for the records that a query for the relationship reads.
    fn follow_with(
        &mut self,
        source: &Row,
        relationship: &Relationship,
        query: &Query,
    ) -> Translated<Related> {
        let mut parent = Scope::new(source.clone());
        let mut related = Related { tables: vec![], conditions: vec![], row: source.clone() };
        let by_filter = relationship.filter.is_some() || relationship.sort.is_some();
        if let Some(path) = &relationship.through_path {
            for name in path {
                let next = self.related(&related.row, *name)?;
                related = related.then(next);
            }
        } else if relationship.type_ == RelationshipType::ManyToMany {
            let name = relationship
                .join_relationship
                .ok_or_else(|| format!("`{}` without a join relationship", relationship.name))?;
            let to_join = relationship.source_attribute_on_join_resource();
            let join = source.resource.relationship(name).ok_or("a missing join relationship")?;
            if let Some(refused) = refused(join) {
                return Err(format!("the relationship `{name}`, which {}", refused.reason()));
            }
            let query = self.related_query(source.resource, name)?;
            let from = relationship.source_attribute();
            let keys = Keys { from, to: to_join, by_destination: false, by_filter: false };
            related = self.table(source, keys, relationship.through())?;
            let source = Scope::new(source.clone());
            related.conditions.extend(self.filtered(&related.row, &query, Some(source))?);
            // In the filter of the relationship, `parent` knows the join record that led to the record.
            parent.joins.push(Join {
                path: vec![name],
                row: related.row.clone(),
                tables: vec![],
                conditions: vec![],
            });
            let keys = Keys {
                from: relationship.destination_attribute_on_join_resource(),
                to: relationship.destination_attribute(),
                by_destination: true,
                by_filter,
            };
            let next = self.table(&related.row, keys, relationship.destination())?;
            related = related.then(next);
        } else {
            let keys = Keys {
                from: relationship.source_attribute(),
                to: relationship.destination_attribute(),
                by_destination: false,
                by_filter,
            };
            related = self.table(source, keys, relationship.destination())?;
        }
        related.conditions.extend(self.filtered(&related.row, query, Some(parent))?);
        Ok(related)
    }
    /// The rows of a resource with the value of a column of another row, as loading the relationship
    /// finds them.
    fn table(&mut self, source: &Row, keys: Keys, resource: Resource) -> Translated<Related> {
        let (from, to) = (key(source.resource, keys.from)?, key(resource, keys.to)?);
        let compares_texts = keys.compares_texts(from, to)?;
        let mut related = self.equal_rows(source, (keys.from, keys.to), resource)?;
        if compares_texts {
            let from = column(&source.prefix, from)?;
            let to = column(&related.row.prefix, to)?;
            let text = format!("({}::text = {}::text)", from.text, to.text);
            related.conditions.push(Sql::bool(text));
        }
        Ok(related)
    }
    /// The rows of a resource with the value of a column of another row, compared like in a filter.
    fn equal_rows(
        &mut self,
        source: &Row,
        (from, to): (Atom, Atom),
        resource: Resource,
    ) -> Translated<Related> {
        let (from, to) = (key(source.resource, from)?, key(resource, to)?);
        let mut related = self.rows_of(resource)?;
        let from = column(&source.prefix, from)?;
        let to = column(&related.row.prefix, to)?;
        related.row.exists = Some(format!("({} IS NOT NULL)", to.text));
        match self.compare(Operator::Eq, from.into(), to.into())? {
            Operand::Sql(condition) => related.conditions.push(condition),
            Operand::Value(_) => return Err("a relationship that joins by a value".into()),
        }
        Ok(related)
    }
    /// All rows of a resource, with a name of their own.
    fn rows_of(&mut self, resource: Resource) -> Translated<Related> {
        if !can_join(self.resource, resource) {
            return Err(format!("{resource:?}, which is not in the same database"));
        }
        if resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context) {
            return Err(format!("{resource:?}, which has tenants by context"));
        }
        if resource.is_temporal() {
            return Err(format!("{resource:?}, which is temporal"));
        }
        if self.tables == MAX_TABLES {
            return Err(format!("more than {MAX_TABLES} related tables"));
        }
        self.tables += 1;
        let table = qualified(resource).map_err(|error| error.message_text())?;
        Ok(Related {
            tables: vec![format!("{table} AS r{}", self.tables)],
            conditions: vec![],
            row: Row::new(resource, format!("r{}.", self.tables)),
        })
    }
    /// The records of a resource without a relationship to it.
    fn unrelated(&mut self, resource: Resource) -> Translated<Related> {
        let mut related = self.rows_of(resource)?;
        let query = self.internal_query(resource)?;
        let read = resource.require_primary_action(ActionType::Read).map_err(text)?.name;
        let opts = Opts {
            actor: query.private.actor.clone(),
            tenant: query.tenant.clone(),
            authorize: Some(false),
            ..Opts::default()
        };
        let query = restricted(query.for_read(read, (), opts), None)?;
        related.conditions.extend(self.filtered(&related.row, &query, None)?);
        Ok(related)
    }
    /// The conditions for a row to be one of the records of a query.
    fn filtered(
        &mut self,
        row: &Row,
        query: &Query,
        parent: Option<Scope>,
    ) -> Translated<Vec<Sql>> {
        let filter = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
        let Some(filter) = filter.filter(|filter| !filter.is_true()) else { return Ok(vec![]) };
        // A field of the parent has one value.
        let parent = parent.map(|parent| Scope { many: false, ..parent });
        let scopes = parent.into_iter().chain([Scope::new(row.clone())]).collect();
        self.matches_in(scopes, filter)
    }
    /// The conditions for the record of the last scope to match a filter. The other ones are its
    /// parents.
    fn matches_in(&mut self, scopes: Vec<Scope>, filter: &Expr) -> Translated<Vec<Sql>> {
        let outer = std::mem::replace(&mut self.scopes, scopes);
        let conditions = self.matches(filter);
        let scopes = std::mem::replace(&mut self.scopes, outer);
        let conditions = conditions?;
        // What the filter needs of records that are related to the parent.
        let joins = scopes.into_iter().flat_map(|scope| scope.joins);
        let joins: Vec<Join> = joins.filter(|join| !join.is_given()).collect();
        if joins.is_empty() {
            return Ok(conditions);
        }
        Ok(vec![any_row(vec![], vec![], joins, &[], conditions)])
    }

    /// A query that Ash itself runs for the same actor and tenant as the statement.
    fn internal_query(&self, resource: Resource) -> Translated<Query> {
        let reader = self.reader.as_ref();
        let reader = reader.ok_or("related records without knowing who the statement is for")?;
        let mut query = Query::new(resource).set_tenant(reader.tenant.clone());
        query.domain = reader.domain;
        query.private.actor = reader.actor.clone();
        query.private.authorize = Some(false);
        query.private.internal = true;
        Ok(query)
    }
    /// The query that loads a relationship.
    fn related_query(&self, source: Resource, name: Atom) -> Translated<Query> {
        let query = self.internal_query(source)?;
        let related = relationships::related_query(name, None, None, &query);
        let (_, query) = related.map_err(|error| in_relationship(&name, &text(error)))?;
        restricted(query, Some(source)).map_err(|reason| in_relationship(&name, &reason))
    }
}
fn text(error: AshError) -> String {
    error.message_text()
}
fn in_relationship(name: &str, reason: &str) -> String {
    format!("the relationship `{name}`: {reason}")
}
/// Adds what every read adds to its query, and makes sure that there is nothing else to it than its
/// filter. The records are only looked at, so their order does not matter.
fn restricted(query: Query, source: Option<Resource>) -> Translated<Query> {
    let query = handle_multitenancy(query).map_err(text)?;
    let opts =
        Opts { actor: query.private.actor.clone(), authorize: Some(false), ..Opts::default() };
    let scope =
        CalcScope { parent_stack: source.into_iter().collect(), ..CalcScope::of(&query, &opts) };
    let query = add_calc_context_to_query(query, &scope).map_err(text)?;
    let action = query.action.as_ref();
    let has_hooks = !(query.before_action.is_empty()
        && query.after_action.is_empty()
        && query.before_transaction.is_empty()
        && query.after_transaction.is_empty()
        && query.around_transaction.is_empty());
    let reason = if action.is_some_and(|action| action.manual.is_some()) {
        "a manual action"
    } else if action.is_some_and(|action| action.modify_query.is_some()) {
        "`modify_query`"
    } else if has_hooks {
        "hooks"
    } else if query.limit.is_some() || query.offset > 0 || query.distinct.is_some() {
        "a limit, offset or `distinct`"
    } else if !query.combination_of.is_empty() || query.private.read.result.is_some() {
        "a result of its own"
    } else {
        return Ok(query);
    };
    let name = action.map_or("read", |action| action.name.as_str());
    Err(format!("the action `{name}` of {:?} with {reason}", query.resource))
}

impl Related {
    /// Goes on from the row to the ones that are related to it.
    fn then(mut self, next: Related) -> Related {
        self.tables.extend(next.tables);
        self.conditions.extend(next.conditions);
        Related { row: next.row, ..self }
    }
}
impl Join {
    /// Whether the row is one of the statement around the expression.
    fn is_given(&self) -> bool {
        self.tables.is_empty()
    }
    fn can_fail(&self) -> bool {
        self.conditions.iter().any(|condition| condition.can_fail)
    }
    /// Joins the tables, with a row of `NULL`s when no row fulfills the conditions.
    fn outer(self) -> String {
        let tables = match &self.tables[..] {
            [table] => table.clone(),
            tables => format!("({})", tables.join(" CROSS JOIN ")),
        };
        format!(" LEFT JOIN {tables} ON {}", all(self.conditions).text)
    }
}
/// A table with one row, to join others to.
const ONE_ROW: &str = "(SELECT 1) AS \"one\"";

/// Whether any row of a join fulfills all conditions. Of the `joins`, the ones on the way to a path in
/// `needed` have to exist.
fn any_row(
    mut tables: Vec<String>,
    mut conditions: Vec<Sql>,
    joins: Vec<Join>,
    needed: &[Vec<Atom>],
    filter: Vec<Sql>,
) -> Sql {
    let (inner, outer): (Vec<Join>, Vec<Join>) =
        joins.into_iter().partition(|join| needed.iter().any(|path| path.starts_with(&join.path)));
    for join in inner {
        tables.extend(join.tables);
        conditions.extend(join.conditions);
    }
    let can_fail = outer.iter().any(Join::can_fail);
    let outer: String = outer.into_iter().map(Join::outer).collect();
    let from = if tables.is_empty() { ONE_ROW.to_owned() } else { tables.join(" CROSS JOIN ") };
    conditions.extend(filter);
    let condition = all(conditions);
    let text = format!("EXISTS (SELECT 1 FROM {from}{outer} WHERE {})", condition.text);
    Sql::bool(text).not_null().can_fail(can_fail || condition.can_fail)
}
/// Adds the paths whose record has to exist for a condition to hold: the ones of the fields that it
/// compares, since the result is `nil` otherwise.
fn needs(condition: &Expr, paths: &mut Vec<Vec<Atom>>) {
    let is_comparison = |operator: Operator| {
        matches!(
            operator,
            Operator::Eq
                | Operator::NotEq
                | Operator::LessThan
                | Operator::LessThanOrEqual
                | Operator::GreaterThan
                | Operator::GreaterThanOrEqual
                | Operator::In
        )
    };
    let condition = match condition {
        Expr::Not(inner) if !matches!(**inner, Expr::Exists(_)) => inner,
        condition => condition,
    };
    let fields = match condition {
        // Without a record there, it is `false`, and not `nil`.
        Expr::Exists(exists) => return paths.push(exists.at_path.clone()),
        Expr::Op(op) if is_comparison(op.op) => vec![&op.left, &op.right],
        condition => vec![condition],
    };
    for field in fields {
        if let Expr::Ref(reference) = field
            && !aggregates::has_default(&reference.field)
        {
            paths.push(reference.relationship_path.clone());
        }
    }
}
