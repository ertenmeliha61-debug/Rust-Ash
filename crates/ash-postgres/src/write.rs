//! Creating, updating and destroying.
//!
//! Every write is a single statement when its expressions have a translation. Otherwise the records
//! are locked and read, the expressions are evaluated in memory, and the results are written, all in
//! one transaction. The outcome is the same.
//!
//! What a statement returns is read before it is committed, so that nothing stays of a write that is
//! reported as an error. Only a statement whose result can always be read is sent without a
//! transaction, so that others do not wait longer than they have to for the rows that it locks.

use crate::Postgres;
use crate::error::{Subject, not_storable, unsupported};
use crate::expr::{ALIAS, Translator, uses_sql};
use crate::param::Param;
use crate::query::{Columns, PostgresQuery};
use crate::solve::without_sql;
use crate::table::{column_of, columns_of, identity_filter, qualified};
use crate::transaction::{MAX_PARAMS, Statement, atomically};
use crate::types::SqlType;
use ash::changeset::ChangesetData;
use ash::data_layer::memory::{self, Reader, Row};
use ash::data_layer::{BulkCreateOptions, BulkUpdateOptions, BulkWrite, DlResult, Upserted};
use ash::error::Result;
use ash::expr::Template;
use ash::query::QueryCalculation;
use ash::resource::{Identity, MultitenancyStrategy};
use ash::{AshError, Atom, Changeset, ErrorKind, Expr, Filter, Record, Resource, Value};
use indexmap::IndexMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Another transaction can remove a record right after it conflicted with an upsert.
const MAX_UPSERT_TRIES: usize = 5;

fn all_of<T>(resource: Resource, f: impl FnMut() -> DlResult<T>) -> DlResult<T> {
    atomically(resource, Postgres::repo(resource), f)
}
/// Tenants with a schema of their own are not supported. Without this, they would all write to the
/// same table.
fn check_tenancy(resource: Resource) -> Result<()> {
    if resource.multitenancy_strategy() != Some(MultitenancyStrategy::Context) {
        return Ok(());
    }
    Err(AshError::framework(format!(
        "the PostgreSQL data layer can not write {resource:?}, because it does not support \
         multitenancy with the strategy `:context`"
    )))
}
/// The stored form of an attribute as a parameter.
pub(crate) fn param(resource: Resource, name: Atom, value: &Value) -> Result<Param> {
    let attribute = resource
        .attribute(name)
        .ok_or_else(|| unsupported(resource, &format!("`{name}` is not an attribute")))?;
    let type_ =
        SqlType::of(attribute).ok_or_else(|| crate::table::not_storable(resource, attribute))?;
    Param::new(value, &type_).map_err(|reason| not_storable(attribute, reason))
}
fn original_data(changeset: &Changeset) -> Result<&Record> {
    changeset.data_record().ok_or_else(|| {
        AshError::framework("a single record can only be written with its original data")
    })
}
/// Whether every value that the columns of a resource can have is a value of its attributes. Many
/// types know more values here than in Ash, such as infinite timestamps, and other texts than the ones
/// that an atom allows.
fn is_always_readable(resource: Resource) -> bool {
    const TYPES: [&str; 8] = [
        "Ash.Type.Binary",
        "Ash.Type.Boolean",
        "Ash.Type.CiString",
        "Ash.Type.Float",
        "Ash.Type.Integer",
        "Ash.Type.String",
        "Ash.Type.UUID",
        "Ash.Type.UUIDv7",
    ];
    let mut attributes = resource.attributes().iter();
    attributes.all(|attribute| TYPES.contains(&attribute.type_.name().as_str()))
}
/// Whether an update can change a key that other records refer to, which any unique index without a
/// condition can be. Then the `UPDATE` waits until nobody refers to the record.
pub(crate) fn removes_keys(changeset: &Changeset) -> bool {
    let resource = changeset.resource;
    let is_set = |name: &Atom| {
        changeset.attributes.contains_key(name)
            || changeset.atomics.iter().any(|(other, _)| other == name)
    };
    let is_partial =
        |identity: &Identity| identity.where_.is_some() || resource.base_filter().is_some();
    let identities = resource.identities().iter().filter(|identity| !is_partial(identity));
    let mut keys = identities.flat_map(|identity| &identity.keys).chain(resource.primary_key());
    keys.any(is_set)
}
/// A filter for a record by its primary key.
fn key_condition(record: &Record, params: &mut Vec<Param>) -> Result<String> {
    let resource = record.resource;
    let keys: IndexMap<Atom, Value> =
        resource.primary_key().iter().map(|key| (*key, record.value(*key))).collect();
    if keys.is_empty() {
        return Err(unsupported(resource, "a record without a primary key can not be found again"));
    }
    let mut conditions = vec![];
    for (name, value) in memory::dump_row(&keys, resource)? {
        params.push(param(resource, name, &value)?);
        let type_ = params[params.len() - 1].type_.name();
        let column = column_of(resource, name)?;
        conditions.push(format!("{ALIAS}.{column} = ${}::{type_}", params.len()));
    }
    Ok(conditions.join(" AND "))
}

// ---------------------------------------------------------------------------------- Create

/// The record that a changeset creates. Its expressions can not refer to stored values, so they are
/// evaluated here.
fn new_record(changeset: &Changeset) -> Result<Record> {
    let resource = changeset.resource;
    let mut record = changeset.apply_attributes()?;
    let is_missing = |key: &Atom| {
        record.value(*key).is_nil() && resource.attribute(*key).is_none_or(|a| !a.generated)
    };
    if resource.primary_key().iter().any(is_missing) {
        return Err(AshError::new(ErrorKind::InvalidPrimaryKey)
            .resource(resource)
            .value(record.primary_key()));
    }
    let atomics = without_sql(changeset, &changeset.create_atomics, &record)?;
    let atomics = memory::evaluate_atomics(&atomics, &record, changeset)?;
    record.fields.extend(atomics);
    Ok(record)
}
/// The start of an `INSERT` for some records. The database decides about what was not given.
fn insert(resource: Resource, new: &[(&Changeset, Record)]) -> Result<Statement> {
    let names: Vec<Atom> = resource.attributes().iter().map(|attribute| attribute.name).collect();
    let mut params = vec![];
    let mut rows = Vec::with_capacity(new.len());
    for (changeset, record) in new {
        let row = memory::dump_row(&record.fields, resource)?;
        let mut values = Vec::with_capacity(names.len());
        for name in &names {
            let value = row.get(name).cloned().unwrap_or_default();
            let is_given = changeset.attributes.contains_key(name)
                || changeset.create_atomics.iter().any(|(atomic, _)| atomic == name);
            let is_given = is_given && !resource.attribute(*name).is_some_and(|a| a.generated);
            if value.is_nil() && !is_given {
                values.push("DEFAULT".to_owned());
                continue;
            }
            params.push(param(resource, *name, &value)?);
            values.push(format!("${}", params.len()));
        }
        rows.push(format!("({})", values.join(", ")));
    }
    let text = format!(
        "INSERT INTO {} AS {ALIAS} ({}) VALUES {}",
        qualified(resource)?,
        columns_of(resource, &names)?,
        rows.join(", ")
    );
    Ok(Statement { text, params, ..Statement::default() })
}
/// Adds the `RETURNING`, runs the statement, and reads the records.
fn returning(mut statement: Statement, subject: &Subject) -> Result<Vec<Record>> {
    let columns = Columns::all(subject.resource)?;
    statement.text.push_str(&format!(" RETURNING {}", columns.list()));
    statement.columns = columns.types();
    let read = |rows: Vec<Vec<Value>>| rows.into_iter().map(|row| columns.read(row)).collect();
    let can_not_fail = is_always_readable(subject.resource);
    statement.write(Postgres::repo(subject.resource), subject, can_not_fail, read)
}
/// Creates the records of all changesets, or none.
fn create_all(
    resource: Resource,
    changesets: &[&Changeset],
    return_records: bool,
) -> Result<Vec<Record>> {
    let new = changesets.iter().map(|changeset| Ok((*changeset, new_record(changeset)?)));
    let mut statement = insert(resource, &new.collect::<Result<Vec<_>>>()?)?;
    let columns = return_records.then(|| Columns::all(resource)).transpose()?;
    let list = columns.as_ref().map_or("TRUE".to_owned(), Columns::list);
    statement.text.push_str(&format!(" RETURNING {list}"));
    statement.columns = columns.as_ref().map_or(vec![SqlType::Bool], Columns::types);
    statement.write(Postgres::repo(resource), &Subject::create(resource), false, |rows| {
        // The records are returned in the order in which they are inserted. That does not tell
        // which ones are missing.
        if rows.len() != changesets.len() {
            let (created, count) = (rows.len(), changesets.len());
            return Err(AshError::unknown(format!(
                "PostgreSQL only created {created} of {count} records, for example because a \
                 trigger skips the others"
            )));
        }
        let Some(columns) = columns else { return Ok(vec![]) };
        rows.into_iter().map(|row| columns.read(row)).collect()
    })
}

pub(crate) fn create(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    check_tenancy(resource)?;
    let created = create_all(resource, &[changeset], true)?.pop();
    Ok(created.ok_or_else(|| AshError::framework("the created record was not returned"))?)
}
pub(crate) fn bulk_create(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkCreateOptions,
) -> DlResult<BulkWrite> {
    check_tenancy(resource)?;
    if changesets.is_empty() {
        return Ok(BulkWrite { records: options.return_records.then(Vec::new), failed: vec![] });
    }
    if options.upsert {
        return all_of(resource, || bulk_upsert(resource, &changesets, options));
    }
    let changesets: Vec<&Changeset> = changesets.iter().collect();
    let batches: Vec<&[&Changeset]> =
        changesets.chunks((MAX_PARAMS / resource.attributes().len().max(1)).max(1)).collect();
    let create = |batch: &&[&Changeset]| -> Result<Vec<Record>> {
        let mut records = create_all(resource, batch, options.return_records)?;
        for (record, changeset) in records.iter_mut().zip(*batch) {
            memory::put_bulk_metadata(record, changeset);
        }
        Ok(records)
    };
    let records = match &batches[..] {
        [batch] => create(batch)?,
        batches => all_of(resource, || {
            Ok(batches.iter().map(create).collect::<Result<Vec<_>>>()?.concat())
        })?,
    };
    Ok(BulkWrite { records: options.return_records.then_some(records), failed: vec![] })
}

// ---------------------------------------------------------------------------------- Upsert

/// Upserts one record after the other, since a statement can not write a record twice, and the
/// values to update can differ.
fn bulk_upsert(
    resource: Resource,
    changesets: &[Changeset],
    options: &BulkCreateOptions,
) -> DlResult<BulkWrite> {
    let keys = options.upsert_keys.as_deref().unwrap_or(resource.primary_key());
    let mut records = vec![];
    for changeset in changesets {
        let changeset = memory::prepare_bulk_upsert(changeset.clone(), options);
        if let Upserted::Record(mut record) =
            upsert(resource, &changeset, keys, options.identity.as_deref())?
        {
            memory::put_bulk_metadata(&mut record, &changeset);
            records.push(record);
        }
    }
    memory::use_last_written(&mut records, Record::primary_key);
    // They always tell which of the changesets were skipped.
    Ok(BulkWrite { records: Some(records), failed: vec![] })
}
pub(crate) fn upsert(
    resource: Resource,
    changeset: &Changeset,
    keys: &[Atom],
    identity: Option<&Identity>,
) -> DlResult<Upserted> {
    check_tenancy(resource)?;
    let keys = if keys.is_empty() { resource.primary_key() } else { keys };
    let (new, update) = (new_record(changeset)?, update_of_upsert(changeset, keys));
    let upsert = Upsert { resource, changeset, keys, identity, new, update };
    let columns = Columns::all(resource)?;
    let Some(statement) = upsert.statement(&columns)? else { return upsert.in_memory() };
    let read = |mut rows: Vec<Vec<Value>>| {
        let Some(mut row) = rows.pop() else { return Ok(None) };
        let is_created = row.pop() == Some(Value::Bool(true));
        Ok(Some(acted(columns.read(row)?, is_created)))
    };
    let (repo, can_not_fail) = (Postgres::repo(resource), is_always_readable(resource));
    let subject = Subject::update(&upsert.update);
    let written = statement.write(repo, &subject, can_not_fail, read)?;
    match written {
        Some(record) => Ok(Upserted::Record(record)),
        None => upsert.skipped(),
    }
}
fn acted(mut record: Record, is_created: bool) -> Record {
    let action = if is_created { "create" } else { "update" };
    record.put_metadata("upsert_action", Atom::new(action));
    record
}

/// A setting that the `DO UPDATE` of an upsert changes to a value that was not used before, so that
/// its `RETURNING` can tell whether the record was updated. The system column `xmax` does not exist
/// there for partitioned tables, and `old` is new in PostgreSQL 18.
const UPDATED: &str = "ash.updated";
fn next_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed).to_string()
}

/// The changeset that updates the record that an upsert conflicts with.
fn update_of_upsert(changeset: &Changeset, keys: &[Atom]) -> Changeset {
    let resource = changeset.resource;
    let mut update = memory::changeset_for_upsert(changeset, keys, Record::new(resource));
    // `upsert_fields: :replace_all` is also about a key that the database generates. The record that
    // is found has one already.
    let is_generated = |name: &Atom| resource.attribute(*name).is_some_and(|a| a.generated);
    update.attributes.retain(|name, value| !value.is_nil() || !is_generated(name));
    update
}

struct Upsert<'a> {
    resource: Resource,
    changeset: &'a Changeset,
    keys: &'a [Atom],
    identity: Option<&'a Identity>,
    /// What is created when there is no conflict.
    new: Record,
    /// What happens to the record that it conflicts with. This does not depend on the record.
    update: Changeset,
}
impl Upsert<'_> {
    fn insert(&self) -> Result<Statement> {
        insert(self.resource, &[(self.changeset, self.new.clone())])
    }
    /// The conflict that is expected. PostgreSQL finds the unique index by the condition as well,
    /// and only looks at it when the new record fulfills this condition.
    fn target(&self, params: &mut Vec<Param>) -> Result<String> {
        let resource = self.resource;
        let mut target = format!(" ON CONFLICT ({})", columns_of(resource, self.keys)?);
        if let Some(identity) = self.identity
            && let Some(filter) = identity_filter(resource, identity)?
        {
            let condition = Translator::for_index(resource, params).filter(&filter);
            let condition = condition.map_err(|reason| unsupported(resource, &reason))?;
            if let Some((condition, _)) = condition {
                target.push_str(&format!(" WHERE {condition}"));
            }
        }
        Ok(target)
    }
    /// Returns the record, and whether it was created. `None` when the condition or an atomic has no
    /// translation.
    fn statement(&self, columns: &Columns) -> Result<Option<Statement>> {
        let Upsert { resource, changeset, keys, .. } = *self;
        let mut statement = self.insert()?;
        let params = &mut statement.params;
        let target = self.target(params)?;
        let assignments = assignments(&self.update, params, Some(keys))?;
        let Some(assignments) = assignments else { return Ok(None) };

        params.push(Param::text(next_token()));
        let token = format!("${}", params.len());
        let mut conditions = vec![format!("set_config('{UPDATED}', {token}, true) = {token}")];
        // A record that the base filter hides is not updated.
        let base_filter = resource.base_filter().cloned();
        let base_filter = base_filter.map(|expr| Filter::parse(resource, expr)).transpose()?;
        for filter in [base_filter.as_ref(), changeset.filter.as_ref()].into_iter().flatten() {
            let reader = Reader::from_changeset(changeset);
            match Translator::for_upsert(resource, params).for_reader(reader).filter(filter) {
                Ok(Some((condition, _))) => conditions.push(condition),
                Ok(None) => {}
                Err(_) => return Ok(None),
            }
        }
        statement.text.push_str(&format!(
            "{target} DO UPDATE SET {assignments} WHERE {} RETURNING {}, \
             current_setting('{UPDATED}', true) IS DISTINCT FROM {token}",
            conditions.join(" AND "),
            columns.list()
        ));
        statement.columns = [columns.types(), vec![SqlType::Bool]].concat();
        Ok(Some(statement))
    }
    /// The stored record that conflicts with the new one, locked for its update when that follows.
    fn find_conflicting(&self, lock: bool) -> Result<Option<Record>> {
        let values: Vec<(Atom, Value)> =
            self.keys.iter().map(|key| (*key, self.new.value(*key))).collect();
        // Only `nils_distinct? false` lets a `nil` conflict with another one. This one is a value
        // that the database has filled in.
        let nils_conflict = self.identity.is_some_and(|identity| !identity.nils_distinct);
        if !nils_conflict && values.iter().any(|(_, value)| value.is_nil()) {
            return Ok(None);
        }
        let where_ = self.identity.and_then(|identity| identity.where_.as_ref());
        let mut query = PostgresQuery::new(self.resource, self.changeset.domain);
        query.read_for(Reader::from_changeset(self.changeset));
        query.filter(&memory::key_filter(self.resource, &values, where_)?)?;
        if lock {
            query.lock_for_write(removes_keys(&self.update));
        }
        Ok(query.run()?.pop())
    }
    /// The result when a record was neither created nor updated.
    fn skipped(&self) -> DlResult<Upserted> {
        match self.find_conflicting(false)? {
            Some(found) => memory::skipped_upsert(self.changeset, found),
            None => Err(self.not_found().into()),
        }
    }
    /// It conflicts with a record that is hidden by the base filter, or gone already.
    fn not_found(&self) -> AshError {
        match self.identity {
            None => memory::primary_key_taken(self.resource),
            Some(_) => memory::stale_record(self.resource, self.changeset.filter.as_ref()),
        }
    }
    /// The database decides whether there is a conflict, like it does for a single statement.
    fn in_memory(&self) -> DlResult<Upserted> {
        let Upsert { resource, changeset, .. } = *self;
        let mut insert = self.insert()?;
        let target = self.target(&mut insert.params)?;
        insert.text.push_str(&format!("{target} DO NOTHING"));
        all_of(resource, || {
            for _ in 0..MAX_UPSERT_TRIES {
                let created = returning(insert.clone(), &Subject::create(resource))?.pop();
                if let Some(record) = created {
                    return Ok(Upserted::Record(acted(record, true)));
                }
                let Some(found) = self.find_conflicting(true)? else { continue };
                if !memory::matches_upsert_condition(changeset, &found)? {
                    return memory::skipped_upsert(changeset, found);
                }
                let row = evaluate(&self.update, &found)?;
                let record = write_row(&self.update, &row, &found)?;
                return Ok(Upserted::Record(acted(record, false)));
            }
            Err(self.not_found().into())
        })
    }
}

// ---------------------------------------------------------------------------------- Update

/// The new values of an update, or of an upsert by some keys. `None` when an atomic has no
/// translation, or when nothing is updated, so that the records only have to be locked and read.
fn assignments(
    changeset: &Changeset,
    params: &mut Vec<Param>,
    upsert_keys: Option<&[Atom]>,
) -> Result<Option<String>> {
    let resource = changeset.resource;
    let mut values: IndexMap<Atom, String> = IndexMap::new();
    for (name, value) in memory::dump_row(&changeset.attributes, resource)? {
        params.push(param(resource, name, &value)?);
        values.insert(name, format!("${}", params.len()));
    }
    for (name, expr) in &changeset.atomics {
        let Some(attribute) = resource.attribute(*name) else { continue };
        let translator = match upsert_keys {
            Some(_) => Translator::for_upsert(resource, params),
            None => Translator::new(resource, params),
        };
        let reader = Reader::from_changeset(changeset);
        match translator.for_reader(reader).assignment(attribute, expr) {
            Ok(value) => values.insert(*name, value),
            Err(_) => return Ok(None),
        };
    }
    if values.is_empty() {
        let Some(keys) = upsert_keys else { return Ok(None) };
        // An upsert only returns a row that it updates. The key is the same in both, and unlike
        // others, it was given, so that the database does not generate it.
        let Some(key) = keys.first() else {
            return Err(unsupported(resource, "an upsert without a key"));
        };
        values.insert(*key, format!("{ALIAS}.{}", column_of(resource, *key)?));
    }
    let mut assignments = Vec::with_capacity(values.len());
    for (name, value) in values {
        assignments.push(format!("{} = {value}", column_of(resource, name)?));
    }
    Ok(Some(assignments.join(", ")))
}
/// The condition for a record that is written, and the filter of its changeset. `None` when that has
/// no translation.
fn record_condition(changeset: &Changeset, params: &mut Vec<Param>) -> Result<Option<String>> {
    let mut condition = key_condition(original_data(changeset)?, params)?;
    if let Some(filter) = &changeset.filter {
        let translator = Translator::new(changeset.resource, params);
        match translator.for_reader(Reader::from_changeset(changeset)).filter(filter) {
            Ok(Some((filter, _))) => condition.push_str(&format!(" AND {filter}")),
            Ok(None) => {}
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(condition))
}

pub(crate) fn update(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    check_tenancy(resource)?;
    let data = original_data(changeset)?;
    let stale = || memory::stale_record(resource, changeset.filter.as_ref());
    let mut params = vec![];
    let written = if let Some(assignments) = assignments(changeset, &mut params, None)?
        && let Some(condition) = record_condition(changeset, &mut params)?
    {
        let table = qualified(resource)?;
        let text = format!("UPDATE {table} AS {ALIAS} SET {assignments} WHERE {condition}");
        let statement = Statement { text, params, ..Statement::default() };
        returning(statement, &Subject::update(changeset))?.pop().ok_or_else(stale)?
    } else {
        all_of(resource, || {
            let current = lock_matching(changeset, removes_keys(changeset))?.ok_or_else(stale)?;
            Ok(write_row(changeset, &evaluate(changeset, &current)?, &current)?)
        })?
    };
    Ok(memory::merge_written(data, written))
}
/// Locks and reads the record that a changeset updates or destroys. `None` when it is gone, or does
/// not match the filter of the changeset.
fn lock_matching(changeset: &Changeset, removes_keys: bool) -> Result<Option<Record>> {
    let resource = changeset.resource;
    let mut params = vec![];
    if let Some(condition) = record_condition(changeset, &mut params)? {
        return lock_where(resource, &condition, params, removes_keys);
    }
    let mut params = vec![];
    let condition = key_condition(original_data(changeset)?, &mut params)?;
    let current = lock_where(resource, &condition, params, removes_keys)?;
    let Some(current) = current else { return Ok(None) };
    let reader = Reader::from_changeset(changeset);
    Ok(reader.matches(&current, changeset.filter.as_ref())?.then_some(current))
}
fn lock_where(
    resource: Resource,
    condition: &str,
    params: Vec<Param>,
    removes_keys: bool,
) -> Result<Option<Record>> {
    // See `PostgresQuery::lock_for_write`.
    let lock = if removes_keys { "FOR UPDATE" } else { "FOR NO KEY UPDATE" };
    let columns = Columns::all(resource)?;
    let table = qualified(resource)?;
    let list = columns.list();
    let text = format!("SELECT {list} FROM {table} AS {ALIAS} WHERE {condition} {lock}");
    let statement = Statement { text, params, columns: columns.types(), can_fail: false };
    let mut rows = statement.run(Postgres::repo(resource), &Subject::read(resource))?;
    rows.pop().map(|row| columns.read(row)).transpose()
}
/// The new values of a record that is locked.
fn evaluate(changeset: &Changeset, current: &Record) -> Result<Row> {
    let mut changeset = std::borrow::Cow::Borrowed(changeset);
    if changeset.atomics.iter().any(|(_, expr)| uses_sql(expr)) {
        let atomics = without_sql(&changeset, &changeset.atomics, current)?;
        changeset.to_mut().atomics = atomics;
    }
    let changeset = &*changeset;
    let mut row = memory::dump_row(&changeset.attributes, changeset.resource)?;
    row.extend(memory::dump_atomics(changeset, current)?);
    Ok(row)
}
fn write_row(changeset: &Changeset, row: &Row, current: &Record) -> Result<Record> {
    let resource = changeset.resource;
    let mut params = vec![];
    let mut assignments = vec![];
    for (name, value) in row {
        params.push(param(resource, *name, value)?);
        assignments.push(format!("{} = ${}", column_of(resource, *name)?, params.len()));
    }
    if assignments.is_empty() {
        return Ok(current.clone());
    }
    let condition = key_condition(current, &mut params)?;
    let (table, assignments) = (qualified(resource)?, assignments.join(", "));
    let text = format!("UPDATE {table} AS {ALIAS} SET {assignments} WHERE {condition}");
    let statement = Statement { text, params, ..Statement::default() };
    let written = returning(statement, &Subject::update(changeset))?.pop();
    written.ok_or_else(|| memory::stale_record(resource, None))
}

pub(crate) fn update_query(
    mut query: PostgresQuery,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = changeset.resource;
    check_tenancy(resource)?;
    if let Some(filter) = &changeset.filter {
        query.filter(filter)?;
    }
    let is_empty = changeset.attributes.is_empty() && changeset.atomics.is_empty();
    if is_empty && !options.return_records && !query.can_raise() {
        return Ok(BulkWrite::default());
    }
    // The parameters of the query come first, so that they keep their numbers.
    let mut params = query.params.clone();
    let assignments = match query.can_raise() {
        true => None,
        false => assignments(changeset, &mut params, None)?,
    };
    let Some(assignments) = assignments else {
        return all_of(resource, || {
            let mut each = changeset.clone();
            let mut rows = vec![];
            for current in lock_all(&query, removes_keys(changeset))? {
                each.data = ChangesetData::Record(Box::new(current.clone()));
                rows.push((evaluate(&each, &current)?, current));
            }
            // An expression can be about others of these records, and does not see what is written.
            let written = rows.iter().map(|(row, current)| write_row(changeset, row, current));
            finish_bulk(written.collect::<Result<_>>()?, changeset, options)
        });
    };
    query.params = params;
    let update = format!("UPDATE {} AS {ALIAS} SET {assignments}", qualified(resource)?);
    let statement = matching(&update, query, removes_keys(changeset))?;
    write_matching(&statement, &Subject::update(changeset), changeset, options)
}
/// Locks and reads the records of a query.
fn lock_all(query: &PostgresQuery, removes_keys: bool) -> Result<Vec<Record>> {
    let mut query = query.clone();
    query.lock_for_write(removes_keys);
    query.run()
}

/// The name of the records that are chosen for a write. Expressions of the statement can refer to
/// other tables, which do not have a name like this.
const CHOSEN: &str = "\"ash_postgres.chosen\"";

/// An `UPDATE` or `DELETE` for the records of a query.
fn matching(write: &str, mut query: PostgresQuery, removes_keys: bool) -> Result<Statement> {
    if query.is_only_filtered() && !query.is_locked() {
        let text = format!("{write}{}", query.where_clause());
        return Ok(Statement { text, params: query.params, ..Statement::default() });
    }
    // The records have to be chosen once, before anything is written. PostgreSQL may run a subquery
    // in the condition again for every row of the table. Each time, the lock would skip the rows
    // that this statement has written already, so that the limit lets the next ones through.
    query.lock_for_write(removes_keys);
    let resource = query.resource;
    let keys: Result<Vec<String>> = (resource.primary_key().iter())
        .map(|key| Ok(format!("{ALIAS}.{}", column_of(resource, *key)?)))
        .collect();
    let keys = keys?;
    let names: Vec<String> = (0..keys.len()).map(|index| format!("key_{index}")).collect();
    let (keys, names) = (keys.join(", "), names.join(", "));
    let chosen = query.statement(&keys, vec![])?;
    let text = format!(
        "WITH {CHOSEN} ({names}) AS MATERIALIZED ({}) {write} \
         WHERE ({keys}) IN (SELECT {names} FROM {CHOSEN})",
        chosen.text
    );
    Ok(Statement { text, params: chosen.params, ..Statement::default() })
}
/// Runs a statement for many records, and returns them when that is asked for.
fn write_matching(
    statement: &Statement,
    subject: &Subject,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = subject.resource;
    if !options.return_records {
        statement.run(Postgres::repo(resource), subject)?;
        return Ok(BulkWrite::default());
    }
    let write = || finish_bulk(returning(statement.clone(), subject)?, changeset, options);
    // Calculations can fail, and read other records.
    if options.calculations.is_empty() { write() } else { all_of(resource, write) }
}
fn finish_bulk(
    records: Vec<Record>,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    if !options.return_records {
        return Ok(BulkWrite::default());
    }
    let resource = changeset.resource;
    // The conditions of hooks that run for some of the records. What an atomic sets is stored now.
    let written = |expr: &Expr| match expr {
        Expr::Template(Template::AtomicRef(name)) => Some(Expr::field(*name)),
        _ => None,
    };
    if options.calculations.iter().any(|(_, expr)| uses_sql(expr)) {
        let reason = "a fragment of SQL in a condition that is about the result of a bulk action";
        return Err(unsupported(resource, reason).into());
    }
    let calculations: Vec<(QueryCalculation, Expr)> = (options.calculations.iter())
        .map(|(calculation, expr)| (calculation.clone(), expr.map(&mut |expr| written(expr))))
        .collect();
    let mut records =
        memory::add_calculations(records, &calculations, resource, changeset.domain, &[])?;
    records.iter_mut().for_each(|record| memory::put_bulk_metadata(record, changeset));
    Ok(BulkWrite { records: Some(records), failed: vec![] })
}

// ---------------------------------------------------------------------------------- Destroy

pub(crate) fn destroy(resource: Resource, changeset: &Changeset) -> DlResult<()> {
    check_tenancy(resource)?;
    let filter = changeset.filter.as_ref().filter(|filter| !memory::is_unrestricted(filter));
    let mut params = vec![];
    let is_destroyed = match record_condition(changeset, &mut params)? {
        Some(condition) => delete(resource, &condition, params)?,
        None => all_of(resource, || {
            let Some(current) = lock_matching(changeset, true)? else { return Ok(false) };
            let mut params = vec![];
            let condition = key_condition(&current, &mut params)?;
            Ok(delete(resource, &condition, params)?)
        })?,
    };
    // Without a filter, it does not matter who destroyed the record.
    if is_destroyed || filter.is_none() {
        return Ok(());
    }
    Err(memory::stale_record(resource, filter).into())
}
fn delete(resource: Resource, condition: &str, params: Vec<Param>) -> Result<bool> {
    let table = qualified(resource)?;
    let text = format!("DELETE FROM {table} AS {ALIAS} WHERE {condition} RETURNING TRUE");
    let statement = Statement { text, params, columns: vec![SqlType::Bool], can_fail: false };
    let subject = Subject::destroy(resource);
    Ok(!statement.run(Postgres::repo(resource), &subject)?.is_empty())
}

pub(crate) fn destroy_query(
    mut query: PostgresQuery,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = changeset.resource;
    check_tenancy(resource)?;
    if let Some(filter) = &changeset.filter {
        query.filter(filter)?;
    }
    if query.can_raise() {
        return all_of(resource, || {
            let records = lock_all(&query, true)?;
            for record in &records {
                let mut params = vec![];
                let condition = key_condition(record, &mut params)?;
                delete(resource, &condition, params)?;
            }
            finish_bulk(records, changeset, options)
        });
    }
    let delete = format!("DELETE FROM {} AS {ALIAS}", qualified(resource)?);
    let statement = matching(&delete, query, true)?;
    write_matching(&statement, &Subject::destroy(resource), changeset, options)
}

/// Checks that the expressions of a definition have a translation.
pub(crate) fn check_definition(resource: Resource) -> Result<()> {
    let check = |expr: &Expr, translator: Translator<'_>| -> Result<()> {
        let mut translator = translator;
        let translated = translator.filter(&Filter::parse(resource, expr.clone())?);
        translated.map(|_| ()).map_err(|reason| unsupported(resource, &reason))
    };
    if let Some(filter) = resource.base_filter() {
        // Nobody is known yet, which only matters for related records.
        check(filter, Translator::new(resource, &mut vec![]).for_reader(Reader::default()))?;
    }
    let conditions = resource.identities().iter().filter_map(|identity| identity.where_.as_ref());
    conditions
        .into_iter()
        .try_for_each(|filter| check(filter, Translator::for_index(resource, &mut vec![])))
}
