//! Errors of PostgreSQL as errors of Ash.

use crate::Postgres;
use crate::table::{identity_index, identity_keys, object_name, primary_key_index, real_name};
use crate::write::removes_keys;
use ash::data_layer::memory::primary_key_taken;
use ash::resource::{Attribute, Relationship, RelationshipType};
use ash::{AshError, Atom, Changeset, ErrorKind, Resource, Value};
use postgres::error::{DbError, SqlState};
use postgres::types::WrongType;
use std::error::Error;
use std::io;

/// What a statement is about.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Subject {
    pub resource: Resource,
    /// Whether it writes records, which can refer to others.
    creates: bool,
    /// Whether it takes a key away that other records can refer to.
    removes_keys: bool,
    /// Whether it is SQL of the application, which can do anything to any table.
    pub any_table: bool,
}
impl Subject {
    pub fn read(resource: Resource) -> Self {
        Subject { resource, creates: false, removes_keys: false, any_table: false }
    }
    pub fn create(resource: Resource) -> Self {
        Subject { creates: true, ..Subject::read(resource) }
    }
    pub fn update(changeset: &Changeset) -> Self {
        let removes_keys = removes_keys(changeset);
        Subject { removes_keys, ..Subject::create(changeset.resource) }
    }
    pub fn destroy(resource: Resource) -> Self {
        Subject { removes_keys: true, ..Subject::read(resource) }
    }
    pub fn sql(resource: Resource) -> Self {
        Subject { resource, creates: true, removes_keys: true, any_table: true }
    }
    pub fn writes(&self) -> bool {
        self.creates || self.removes_keys
    }
    /// What two statements did to the same resource.
    fn and(self, other: &Subject) -> Self {
        Subject {
            creates: self.creates || other.creates,
            removes_keys: self.removes_keys || other.removes_keys,
            any_table: self.any_table && other.any_table,
            ..self
        }
    }
}

/// Whether the statement was canceled, by a timeout or by somebody else.
pub(crate) fn is_canceled(error: &postgres::Error) -> bool {
    error.code() == Some(&SqlState::QUERY_CANCELED)
}

/// The error of a statement. The original one is its [source](AshError::find_source), since the
/// details may contain values that not everybody should see.
pub(crate) fn explain(error: postgres::Error, subject: Option<&Subject>) -> AshError {
    let known = match (error.as_db_error(), subject) {
        (Some(database), Some(subject)) => explain_known(database, subject),
        _ => None,
    };
    let unknown = || match error.as_db_error() {
        Some(_) => format!("PostgreSQL: {}", describe(&error)),
        None => match describe_misfit(&error) {
            Some(problem) => format!("could not run the statement: {problem}"),
            None => format!("the connection to PostgreSQL failed: {}", describe(&error)),
        },
    };
    known.unwrap_or_else(|| AshError::unknown(unknown())).source(error)
}
/// The error of a `COMMIT`, which is when deferred constraints are checked.
pub(crate) fn explain_commit(error: postgres::Error, written: &[Subject]) -> AshError {
    let subject = error.as_db_error().and_then(|database| {
        let is_own = |subject: &&Subject| is_table_of(subject.resource, database);
        let own = written.iter().filter(is_own).copied().reduce(|all, subject| all.and(&subject));
        let mut referenced = written.iter().filter(|subject| subject.removes_keys).copied();
        own.or_else(|| referenced.next().filter(|_| referenced.next().is_none()))
    });
    explain(error, subject.as_ref())
}
/// What is wrong, with the reason, which the text of the crate `postgres` does not contain.
pub(crate) fn describe(error: &postgres::Error) -> String {
    match (error.as_db_error(), error.source()) {
        (Some(database), _) => describe_database_error(database),
        (None, Some(reason)) => format!("{error}: {reason}"),
        (None, None) => error.to_string(),
    }
}
/// What is wrong with a statement that the client can not send, such as a value of another type than
/// PostgreSQL expects. The connection still works then. Types of an application can give any reason,
/// also one with the value in it.
fn describe_misfit(error: &postgres::Error) -> Option<String> {
    let reason = error.source();
    let of_text = reason.and_then(|reason| reason.downcast_ref::<io::Error>());
    let is_text = of_text.is_some_and(|reason| reason.kind() == io::ErrorKind::InvalidInput);
    if error.is_closed() || of_text.is_some() && !is_text {
        return None;
    }
    let is_known = |reason: &&(dyn Error + 'static)| is_text || reason.is::<WrongType>();
    Some(match reason.filter(is_known) {
        Some(reason) => format!("{error}: {reason}"),
        None => error.to_string(),
    })
}
/// The messages about wrong data quote it. Nobody knows here whether it is sensitive.
fn describe_database_error(error: &DbError) -> String {
    let code = error.code();
    if !code.code().starts_with("22") {
        return error.message().to_owned();
    }
    let what = match code.code() {
        "22001" => "a text is too long",
        "22003" => "a number is out of range",
        "22007" => "a date or time is invalid",
        "22008" => "a date or time is out of range",
        "22012" => "division by zero",
        "22P02" | "22P03" => "a value is not valid for its type",
        _ => "a value is invalid",
    };
    format!("{what} (SQLSTATE {})", code.code())
}

/// The errors that Ash has a better description for.
fn explain_known(error: &DbError, subject: &Subject) -> Option<AshError> {
    let resource = subject.resource;
    let code = error.code();
    let is_of_resource = error.table().is_some() && is_table_of(resource, error);
    if subject.any_table && !is_of_resource {
        return None;
    }
    if *code == SqlState::NUMERIC_VALUE_OUT_OF_RANGE && subject.writes() {
        return Some(AshError::invalid_changes(&[], "a number is out of range"));
    }
    if *code == SqlState::UNDEFINED_TABLE {
        return Some(AshError::framework(format!(
            "the table of {resource:?} does not exist: {}",
            error.message()
        )));
    }
    if *code == SqlState::INVALID_COLUMN_REFERENCE {
        return Some(AshError::framework(format!(
            "the fields that {resource:?} is upserted by need a unique index: {}",
            error.message()
        )));
    }
    let is_violation = code.code().starts_with("23") && subject.writes();
    // The context names the function of a trigger whose own statement has failed, most likely about
    // another table. That can have the same name in another schema. Without a context, the table is
    // the one of the resource, a partition of it, or one that refers to it. An error that a trigger
    // raises itself does not name a schema.
    let is_of_trigger = error.where_().is_some() && error.schema().is_some();
    if is_violation && !is_of_trigger { violation(error, subject) } else { None }
}
/// Whether an error is about the table of a resource. Not every error names a table.
fn is_table_of(resource: Resource, error: &DbError) -> bool {
    let is_same =
        |own: &str, other: Option<&str>| other.is_none_or(|other| real_name(own) == other);
    Postgres::table(resource).is_ok_and(|table| is_same(&table, error.table()))
        && Postgres::schema(resource).is_none_or(|schema| is_same(&schema, error.schema()))
}

const LEFT_BEHIND: &str = "would leave records behind";

/// The error of a constraint. The ones that nobody has named are errors without a field.
fn violation(error: &DbError, subject: &Subject) -> Option<AshError> {
    let resource = subject.resource;
    let code = error.code();
    if *code == SqlState::NOT_NULL_VIOLATION {
        let column = error.column()?;
        let attribute = resource.attributes().iter().find(|a| real_name(&a.source) == column)?;
        return Some(AshError::required(attribute.name, "attribute").resource(resource));
    }
    let constraint = error.constraint()?;
    let names = Names { resource, partition: error.table(), constraint };
    // PostgreSQL 18 has a code of its own for `ON DELETE RESTRICT`.
    let is_reference =
        [SqlState::FOREIGN_KEY_VIOLATION, SqlState::RESTRICT_VIOLATION].contains(code);
    let reference = is_reference.then(|| names.foreign_key()).flatten();
    let leaves_behind = is_reference && is_left_behind(error, subject, reference);
    if leaves_behind && subject.any_table {
        // Records of another table are gone, most likely.
        return None;
    }

    let taken = "has already been taken";
    let message = match () {
        _ if leaves_behind => LEFT_BEHIND,
        _ if is_reference => "does not exist",
        _ if *code == SqlState::UNIQUE_VIOLATION => taken,
        _ if *code == SqlState::EXCLUSION_VIOLATION => "conflicts with another record",
        _ => "is invalid",
    };
    if let Some(error) = given(resource, constraint, message) {
        return Some(error);
    }
    if leaves_behind {
        return Some(AshError::invalid_changes(resource.primary_key(), message));
    }
    let named = match () {
        _ if *code == SqlState::UNIQUE_VIOLATION => names.unique(message),
        _ if *code == SqlState::CHECK_VIOLATION => names.check(message),
        _ => reference.map(|relationship| {
            AshError::invalid_attribute(relationship.source_attribute(), message)
        }),
    };
    let unnamed = || format!("violates the constraint `{constraint}`");
    Some(named.unwrap_or_else(|| AshError::invalid_changes(&[], unnamed())))
}
/// Whether a violation of a foreign key is about records that still refer to the resource, and not
/// about a reference of its own to a record that is missing.
fn is_left_behind(error: &DbError, subject: &Subject, reference: Option<&Relationship>) -> bool {
    if !(subject.creates && subject.removes_keys) {
        return subject.removes_keys;
    }
    // An update can change a key and a reference, and a transaction can create and destroy.
    let resource = subject.resource;
    let source = |name: Atom| resource.attribute(name).map(|attribute| attribute.source.as_str());
    match (reference, columns_of_violation(error.detail())) {
        (Some(reference), Some(columns)) => {
            source(reference.source_attribute()).is_none_or(|source| !columns.contains(source))
        }
        (Some(reference), None) => reference.destination() == resource,
        // References of the table to itself have a relationship, usually.
        (None, _) if is_table_of(resource, error) => false,
        (None, Some(columns)) => {
            let keys = resource.identities().iter().map(|identity| &identity.keys[..]);
            let mut keys = keys.chain([resource.primary_key()]);
            keys.any(|key| {
                columns.are(&key.iter().filter_map(|name| source(*name)).collect::<Vec<_>>())
            })
        }
        (None, None) => true,
    }
}
/// The columns that the details of a violation begin with, as in `Key (team_id)=(9) is not present in
/// table "teams".` The text around the parentheses is translated, and can begin with the name of the
/// table. The values come after the columns, and must not end up in a message.
struct Columns<'a>(&'a str);
fn columns_of_violation(detail: Option<&str>) -> Option<Columns<'_>> {
    let detail = detail?;
    detail.find(")=(").map(|end| Columns(&detail[..end]))
}
impl Columns<'_> {
    /// Names can contain parentheses, so the text is compared with the ones that are known.
    fn are(&self, names: &[&str]) -> bool {
        self.0.ends_with(&format!("({}", names.join(", ")))
    }
    fn contains(&self, name: &str) -> bool {
        self.are(&[name])
            || self.0.ends_with(&format!(", {name}"))
            || self.0.contains(&format!("({name}, "))
            || self.0.contains(&format!(", {name}, "))
    }
}
/// What the option `constraints` says about a constraint.
fn given(resource: Resource, constraint: &str, message: &str) -> Option<AshError> {
    let constraints = resource.section_option("postgres", "constraints")?.as_keyword()?;
    let is_named = |(name, _): &&(Atom, Value)| real_name(name.as_str()) == constraint;
    let options = constraints.iter().find(is_named)?.1.as_keyword()?;
    let fields = options.get("fields").map(|fields| fields.clone().wrap_list());
    let fields: Vec<Atom> = fields.iter().flatten().filter_map(Value::as_atom).collect();
    let message = options.get("message").and_then(Value::as_text).unwrap_or(message);
    Some(AshError::invalid_changes(&fields, message))
}

/// Finds out what a constraint is about by its name, which is one that AshPostgres or PostgreSQL
/// gives it.
struct Names<'a> {
    resource: Resource,
    /// The indexes of partitions have other names than the ones of the table.
    partition: Option<&'a str>,
    constraint: &'a str,
}
impl Names<'_> {
    fn is_of(&self, columns: &str, label: &str) -> bool {
        let table = Postgres::table(self.resource).ok();
        let mut tables = table.as_deref().into_iter().chain(self.partition);
        tables.any(|table| {
            real_name(&format!("{table}_{columns}_{label}")) == self.constraint
                || object_name(table, columns, label) == self.constraint
        })
    }
    /// The relationship of a foreign key.
    fn foreign_key(&self) -> Option<&'static Relationship> {
        let mut relationships = self.resource.relationships().iter();
        relationships.find(|relationship| {
            let attribute = self.resource.attribute(relationship.source_attribute());
            relationship.type_ == RelationshipType::BelongsTo
                && attribute.is_some_and(|attribute| self.is_of(&attribute.source, "fkey"))
        })
    }
    fn check(&self, message: &str) -> Option<AshError> {
        let mut attributes = self.resource.attributes().iter();
        let attribute = attributes.find(|a| self.is_of(&a.source, "check"))?;
        Some(AshError::invalid_attribute(attribute.name, message))
    }
    fn unique(&self, message: &str) -> Option<AshError> {
        let resource = self.resource;
        let of_partition = self.partition.map(|partition| object_name(partition, "", "pkey"));
        if [primary_key_index(resource), of_partition]
            .iter()
            .flatten()
            .any(|name| name == self.constraint)
        {
            return Some(primary_key_taken(resource));
        }
        let identities = resource.identities();
        let has_name =
            |i: &&_| identity_index(resource, i).is_some_and(|name| name == self.constraint);
        let has_columns = |i: &&_| {
            let columns: Vec<&str> = identity_keys(resource, i)
                .into_iter()
                .filter_map(|key| resource.attribute(key))
                .map(|attribute| attribute.source.as_str())
                .collect();
            let columns = columns.join("_");
            self.is_of(&columns, "key") || self.is_of(&columns, "idx")
        };
        let identity = identities.iter().find(has_name);
        let identity = identity.or_else(|| identities.iter().find(has_columns))?;
        let fields = identity.field_names.as_ref().unwrap_or(&identity.keys);
        let message = identity.message.as_deref().unwrap_or(message);
        Some(AshError::invalid_changes(fields, message))
    }
}

/// A value that can not be written.
pub(crate) fn not_storable(attribute: &Attribute, reason: String) -> AshError {
    AshError::invalid_attribute(attribute.name, reason)
}
/// Something that has no counterpart in SQL.
pub(crate) fn unsupported(resource: Resource, what: &str) -> AshError {
    AshError::new(ErrorKind::InvalidUsage).resource(resource).message(format!(
        "the PostgreSQL data layer can not translate an expression of {resource:?}: {what}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_of_a_violation_in_any_language() {
        for detail in [
            "Key (team_id)=(9) is not present in table \"teams\".",
            "Schlüssel (team_id)=(9) ist nicht in Tabelle »teams« vorhanden.",
            "(team_id)=(9) 키가 \"teams\" 테이블에 없습니다.",
            "テーブル\"teams (old)\"にキー(team_id)=(9)がありません",
            // The value looks like other columns.
            "Key (team_id)=((id)=(1), id) is not present in table \"teams\".",
        ] {
            let columns = columns_of_violation(Some(detail)).unwrap();
            assert!(columns.contains("team_id") && columns.are(&["team_id"]), "{detail}");
            assert!(!columns.contains("id") && !columns.are(&["id"]), "{detail}");
        }
        let detail = "Key (org, team (new), id)=(1, 2, 3) is still referenced from table \"a\".";
        let columns = columns_of_violation(Some(detail)).unwrap();
        assert!(["org", "team (new)", "id"].iter().all(|name| columns.contains(name)));
        assert!(columns.are(&["org", "team (new)", "id"]) && !columns.are(&["id"]));
        assert!(!columns.contains("team") && !columns.contains("new"));
        // What users without the right to read the table get to see.
        assert!(columns_of_violation(Some("Key is not present in table \"teams\".")).is_none());
        assert!(columns_of_violation(None).is_none());
    }
}
