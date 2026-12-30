//! The tables of resources: their names, and a way to create them.

use crate::Postgres;
use crate::error::{self, unsupported};
use crate::expr::Translator;
use crate::param::Param;
use crate::transaction::{Statement, atomically};
use crate::types::{SqlType, quote};
use ash::error::Result;
use ash::resource::{Attribute, Identity, MultitenancyStrategy};
use ash::types::{self, StorageType};
use ash::{AshError, Atom, Expr, Filter, Resource, Value};

/// PostgreSQL cuts off longer names.
const MAX_NAME: usize = 63;

fn cut_off(name: &str, length: usize) -> &str {
    let end = (0..=length.min(name.len())).rev().find(|end| name.is_char_boundary(*end));
    &name[..end.unwrap_or_default()]
}
/// The name that something in the database really has.
pub(crate) fn real_name(name: &str) -> &str {
    cut_off(name, MAX_NAME)
}
/// The name that PostgreSQL gives to a constraint or an index without one. When it gets too long,
/// the longer part is shortened first.
pub(crate) fn object_name(table: &str, columns: &str, label: &str) -> String {
    let columns = if columns.is_empty() { String::new() } else { format!("_{columns}") };
    let room = MAX_NAME - label.len() - 1;
    let (mut table_length, mut columns_length) = (table.len(), columns.len());
    while table_length + columns_length > room {
        match table_length >= columns_length {
            true => table_length -= 1,
            false => columns_length -= 1,
        }
    }
    let (table, columns) = (cut_off(table, table_length), cut_off(&columns, columns_length));
    format!("{table}{columns}_{label}")
}
/// The table of a resource, for statements.
pub(crate) fn qualified(resource: Resource) -> Result<String> {
    let table = quote(&Postgres::table(resource)?);
    Ok(match Postgres::schema(resource) {
        Some(schema) => format!("{}.{table}", quote(&schema)),
        None => table,
    })
}
/// The index of the primary key, with the name that PostgreSQL gives it.
pub(crate) fn primary_key_index(resource: Resource) -> Option<String> {
    let table = Postgres::table(resource).ok()?;
    Some(format!("{}_pkey", cut_off(&table, MAX_NAME - "_pkey".len())))
}
/// The unique index that enforces an identity, with the name that AshPostgres gives it unless the
/// option `identity_index_names` has another one.
pub(crate) fn identity_index(resource: Resource, identity: &Identity) -> Option<String> {
    let names = resource.section_option("postgres", "identity_index_names");
    let given = names.and_then(Value::as_keyword).and_then(|names| names.get(identity.name));
    let name = match given.and_then(Value::as_text) {
        Some(name) => name.to_owned(),
        None => format!("{}_{}_index", Postgres::table(resource).ok()?, identity.name),
    };
    Some(cut_off(&name, MAX_NAME).to_owned())
}
/// The attributes that make up an identity: its keys, after the one with the tenant.
pub(crate) fn identity_keys(resource: Resource, identity: &Identity) -> Vec<Atom> {
    let by_attribute = resource.multitenancy_strategy() == Some(MultitenancyStrategy::Attribute);
    let tenant =
        resource.multitenancy_attribute().filter(|_| by_attribute && !identity.all_tenants);
    let keys = identity.keys.iter().copied().filter(|key| Some(*key) != tenant);
    tenant.into_iter().chain(keys).collect()
}
/// The records that an identity is about, unless it is all of them.
pub(crate) fn identity_filter(resource: Resource, identity: &Identity) -> Result<Option<Filter>> {
    let conditions = [resource.base_filter(), identity.where_.as_ref()];
    let condition = conditions.into_iter().flatten().cloned().reduce(Expr::and);
    condition.map(|condition| Filter::parse(resource, condition)).transpose()
}
/// The quoted column of an attribute.
pub(crate) fn column_of(resource: Resource, name: Atom) -> Result<String> {
    match resource.attribute(name) {
        Some(attribute) => Ok(quote(&attribute.source)),
        None => Err(unsupported(resource, &format!("`{name}` is not an attribute"))),
    }
}

/// Creates the table of a resource with its columns, primary key and identities, for tests and
/// development.
///
/// **This is not a migration system.** It does not change a table that exists, does not know
/// foreign keys, defaults or other indexes, and does not remember what it did. Create the tables of
/// an application with [migrations](crate::migrations).
///
/// ```no_run
/// # use ash::prelude::*;
/// # fn example(posts: Resource) -> ash::Result<()> {
/// ash_postgres::CreateTable::new(posts).run()?;
/// ash_postgres::Postgres::drop_table(posts)
/// # }
/// ```
pub struct CreateTable {
    resource: Resource,
    collation: Option<String>,
}
impl CreateTable {
    pub fn new(resource: impl Into<Resource>) -> Self {
        CreateTable { resource: resource.into(), collation: None }
    }
    /// The collation of all texts, such as `C`, which has the order that Ash has in memory. The
    /// default is that of the database.
    pub fn collation(mut self, name: impl Into<String>) -> Self {
        self.collation = Some(name.into());
        self
    }
    /// The statements. The database is only asked when an identity has conditions with values,
    /// which it quotes.
    pub fn statements(&self) -> Result<Vec<String>> {
        let resource = self.resource;
        let table = qualified(resource)?;
        let mut statements = vec![];
        if let Some(schema) = Postgres::schema(resource) {
            statements.push(format!("CREATE SCHEMA IF NOT EXISTS {}", quote(&schema)));
        }
        let is_ci = |a: &Attribute| SqlType::of(a).is_some_and(|type_| type_.is_ci());
        if resource.attributes().iter().any(is_ci) {
            statements.push("CREATE EXTENSION IF NOT EXISTS citext".to_owned());
        }
        let columns = resource.attributes().iter().map(|attribute| self.column(attribute));
        let mut lines = columns.collect::<Result<Vec<_>>>()?;
        if let (Some(index), [_, ..]) = (primary_key_index(resource), resource.primary_key()) {
            let columns = columns_of(resource, resource.primary_key())?;
            lines.push(format!("CONSTRAINT {} PRIMARY KEY ({columns})", quote(&index)));
        }
        statements.push(format!("CREATE TABLE {table} (\n  {}\n)", lines.join(",\n  ")));
        for identity in resource.identities() {
            statements.push(unique_index(resource, identity, &table)?);
        }
        Ok(statements)
    }
    fn column(&self, attribute: &Attribute) -> Result<String> {
        let resource = self.resource;
        let type_ = SqlType::of(attribute).ok_or_else(|| not_storable(resource, attribute))?;
        let storage = types::storage_type(&attribute.type_, &attribute.constraints);
        // Without this, seconds would be stored with microseconds.
        let precision = match storage {
            StorageType::UtcDatetime | StorageType::NaiveDatetime | StorageType::Time => "(0)",
            _ => "",
        };
        let mut column = format!("{} {}{precision}", quote(&attribute.source), type_.name());
        let holds_text = match &type_ {
            SqlType::Array(inner) => inner.is_text(),
            type_ => type_.is_text(),
        };
        if let Some(collation) = self.collation.as_ref().filter(|_| holds_text) {
            column.push_str(&format!(" COLLATE {}", quote(collation)));
        }
        if attribute.generated && type_ == SqlType::Int {
            column.push_str(" GENERATED BY DEFAULT AS IDENTITY");
        }
        if !attribute.allow_nil || attribute.primary_key {
            column.push_str(" NOT NULL");
        }
        Ok(column)
    }
    /// Runs the statements. Fails when the table exists.
    pub fn run(&self) -> Result<()> {
        let mut statements = self.statements()?;
        // Schemas and extensions can not be created twice at the same time.
        let lock = "SELECT pg_advisory_xact_lock(hashtext('ash_postgres.create_table'))";
        statements.insert(0, lock.to_owned());
        run_all(self.resource, statements)
    }
}
fn run_all(resource: Resource, statements: Vec<String>) -> Result<()> {
    let repo = Postgres::repo(resource);
    let subject = error::Subject::read(resource);
    let run = || {
        for text in &statements {
            Statement { text: text.clone(), ..Statement::default() }.run(repo, &subject)?;
        }
        Ok(())
    };
    Ok(atomically(resource, repo, run)?)
}
impl Postgres {
    /// Deletes the table of a resource with everything in it, if it exists. For tests and
    /// development, like [`CreateTable`].
    pub fn drop_table(resource: impl Into<Resource>) -> Result<()> {
        let resource = resource.into();
        run_all(resource, vec![format!("DROP TABLE IF EXISTS {}", qualified(resource)?)])
    }
}

pub(crate) fn not_storable(resource: Resource, attribute: &Attribute) -> AshError {
    resource.error(
        &["attributes", &attribute.name],
        format!("The PostgreSQL data layer can not store values of the type {}", attribute.type_),
    )
}
pub(crate) fn columns_of(resource: Resource, names: &[Atom]) -> Result<String> {
    let columns: Result<Vec<String>> =
        names.iter().map(|name| column_of(resource, *name)).collect();
    Ok(columns?.join(", "))
}
fn unique_index(resource: Resource, identity: &Identity, table: &str) -> Result<String> {
    let index = identity_index(resource, identity).unwrap_or_default();
    let columns = columns_of(resource, &identity_keys(resource, identity))?;
    let nils = if identity.nils_distinct { "" } else { " NULLS NOT DISTINCT" };
    let mut statement =
        format!("CREATE UNIQUE INDEX {} ON {table} ({columns}){nils}", quote(&index));
    if let Some(filter) = identity_filter(resource, identity)? {
        let mut params = vec![];
        let condition = Translator::for_index(resource, &mut params).filter(&filter);
        let condition = condition.map_err(|reason| unsupported(resource, &reason))?;
        if let Some((condition, _)) = condition {
            let literals = quote_params(resource, &params)?;
            statement.push_str(&format!(" WHERE {}", with_literals(&condition, &literals)));
        }
    }
    Ok(statement)
}
/// Definitions can not have parameters, so the database makes literals of them.
fn quote_params(resource: Resource, params: &[Param]) -> Result<Vec<String>> {
    if params.is_empty() {
        return Ok(vec![]);
    }
    let quoted: Vec<String> =
        (1..=params.len()).map(|index| format!("quote_literal(${index}::text)")).collect();
    let statement = Statement {
        text: format!("SELECT {}", quoted.join(", ")),
        params: params.to_vec(),
        columns: vec![SqlType::Text; params.len()],
        can_fail: false,
    };
    let rows = statement.run(Postgres::repo(resource), &error::Subject::read(resource))?;
    let row = rows.first().map(Vec::as_slice).unwrap_or_default();
    let literal = |(value, param): (&Value, &Param)| {
        format!("{}::{}", value.as_str().unwrap_or("NULL"), param.type_.name())
    };
    Ok(row.iter().zip(params).map(literal).collect())
}
/// Replaces `$1` and so on, but not inside of names.
pub(crate) fn with_literals(condition: &str, literals: &[String]) -> String {
    let mut out = String::with_capacity(condition.len());
    let mut chars = condition.chars().peekable();
    let mut in_name = false;
    while let Some(char) = chars.next() {
        in_name ^= char == '"';
        if char != '$' || in_name {
            out.push(char);
            continue;
        }
        let mut index = 0;
        while let Some(digit) = chars.peek().and_then(|char| char.to_digit(10)) {
            index = index * 10 + digit as usize;
            chars.next();
        }
        out.push_str(literals.get(index - 1).map_or("NULL", String::as_str));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cut_off_between_characters() {
        assert_eq!(cut_off("abc", 5), "abc");
        assert_eq!(cut_off("aé", 2), "a");
        assert_eq!(cut_off("aé", 3), "aé");
    }

    #[test]
    fn long_names_of_constraints_are_shortened_like_postgresql_does() {
        assert_eq!(object_name("posts", "author_id", "fkey"), "posts_author_id_fkey");
        assert_eq!(object_name("posts", "", "pkey"), "posts_pkey");
        // What PostgreSQL 18 makes of `CREATE TABLE {table} ({column} bigint REFERENCES ..)`.
        for (table, column, expected) in [
            (40, 40, format!("{}_{}_fkey", "t".repeat(29), "c".repeat(28))),
            (60, 10, format!("{}_{}_fkey", "t".repeat(47), "c".repeat(10))),
            (10, 60, format!("{}_{}_fkey", "t".repeat(10), "c".repeat(47))),
        ] {
            let (table, column) = ("t".repeat(table), "c".repeat(column));
            assert_eq!(object_name(&table, &column, "fkey"), expected);
        }
    }

    #[test]
    fn literals_only_replace_parameters() {
        let literals = ["'x'::text".to_owned(), "'$1'::text".to_owned()];
        assert_eq!(
            with_literals(r#"("a$1" = $1 AND "b""$2" = $2)"#, &literals),
            r#"("a$1" = 'x'::text AND "b""$2" = '$1'::text)"#
        );
    }
}
