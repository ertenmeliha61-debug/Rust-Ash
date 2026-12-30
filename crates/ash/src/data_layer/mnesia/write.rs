//! Creating, updating and destroying.

use super::store::{self, Key};
use super::{Mnesia, MnesiaQuery, atomically};
use crate::config::{LogLevel, log_with};
use crate::data_layer::memory::{self, Reader};
use crate::data_layer::{BulkCreateOptions, BulkWrite, DlResult, Upserted};
use crate::error::{AshError, Result};
use crate::resource::{ActionType, Identity};
use crate::value::RecordState;
use crate::{Atom, Changeset, Record, Resource, Value};
use std::sync::Arc;

fn key_of(record: &Record) -> Key {
    let keys = record.resource.primary_key();
    Arc::new(keys.iter().map(|name| record.value(*name)).collect())
}
fn original_data(changeset: &Changeset) -> Result<&Record> {
    changeset.data_record().ok_or_else(|| {
        AshError::framework("a single record can only be written with its original data")
    })
}

pub(super) fn create(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    log_with(LogLevel::Debug, || {
        let changes = memory::format_changes(changeset);
        format!("Mnesia: Creating {resource:?}:\n\nSetting {changes}")
    });
    atomically(|| Ok(insert(changeset)?))
}
fn insert(changeset: &Changeset) -> Result<Record> {
    let resource = changeset.resource;
    let mut record = changeset.apply_attributes()?;
    // Each one sees the values of the ones before.
    for atomic in &changeset.create_atomics {
        let values = memory::evaluate_atomics(std::slice::from_ref(atomic), &record, changeset)?;
        record.fields.extend(values);
    }
    let table = Mnesia::table(resource);
    let key = if resource.primary_key().is_empty() {
        // Ordered by time, and unique across restarts.
        let unique = crate::uuid::generate_v7();
        Arc::new(vec![Value::atom("__ash_synthetic_key__"), unique.into()])
    } else {
        key_of(&record)
    };
    if store::read_for_update(table, &key)?.is_some() {
        return Err(memory::primary_key_taken(resource));
    }
    store::write(table, key, Some(memory::dump_row(&record.fields, resource)?))?;
    record.state = RecordState::Loaded;
    Ok(record)
}

/// Creates or upserts many records in a single transaction. Without `upsert`, records can only be
/// created.
pub(super) fn bulk_create(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkCreateOptions,
) -> DlResult<BulkWrite> {
    log_with(LogLevel::Debug, || {
        let changes: Vec<String> = changesets.iter().map(memory::format_changes).collect();
        let operation = memory::describe_bulk_create(changesets.len(), options);
        format!("Mnesia: {operation} {resource:?}:\n\n{}", changes.join("\n"))
    });
    let changesets: Vec<Changeset> = if options.upsert {
        changesets.into_iter().map(|c| memory::prepare_bulk_upsert(c, options)).collect()
    } else {
        changesets
    };
    let keys = options.upsert_keys.as_deref().unwrap_or(resource.primary_key());
    let records = atomically(|| {
        let mut records = Vec::with_capacity(changesets.len());
        for changeset in &changesets {
            let mut record = if options.upsert {
                match upsert(changeset, keys, options.identity.as_deref())? {
                    Upserted::Record(record) => record,
                    Upserted::Skipped(_) => continue,
                }
            } else {
                insert(changeset)?
            };
            memory::put_bulk_metadata(&mut record, changeset);
            records.push(record);
        }
        memory::use_last_written(&mut records, key_of);
        Ok(records)
    })?;
    Ok(BulkWrite { records: options.return_records.then_some(records), failed: vec![] })
}

pub(super) fn upsert(
    changeset: &Changeset,
    keys: &[Atom],
    identity: Option<&Identity>,
) -> DlResult<Upserted> {
    let resource = changeset.resource;
    let keys = if keys.is_empty() { resource.primary_key() } else { keys };
    let Some(values) = memory::upsert_key_values(changeset, keys, identity) else {
        return Ok(Upserted::Record(insert(changeset)?));
    };
    let mut query = MnesiaQuery::new(resource, changeset.domain);
    let where_ = identity.and_then(|identity| identity.where_.as_ref());
    query.filter = Some(memory::key_filter(resource, &values, where_)?);
    query.tenant = changeset.tenant.clone();
    let mut found = query.run()?;
    let action = |mut record: Record, action| {
        record.put_metadata("upsert_action", Atom::new(action));
        Ok(Upserted::Record(record))
    };
    match (found.pop(), found.len()) {
        (None, _) => action(insert(changeset)?, "create"),
        (Some(found), 0) => {
            if !memory::matches_upsert_condition(changeset, &found)? {
                return memory::skipped_upsert(changeset, found);
            }
            let update = memory::changeset_for_upsert(changeset, keys, found);
            action(replace(&update)?, "update")
        }
        _ => Err(AshError::unknown("Multiple records matching keys").into()),
    }
}

pub(super) fn update(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    log_with(LogLevel::Debug, || {
        let key = changeset.data_record().map(Record::primary_key).unwrap_or_default();
        let key = match key.values().next() {
            Some(value) if key.len() == 1 => format!("{value:?}"),
            _ => format!("{key:?}"),
        };
        let changes = memory::format_changes(changeset);
        format!("Mnesia: Updating {resource:?} {key}:\n\nSetting {changes}")
    });
    // Manual actions can get here without them.
    let changeset = changeset.clone().set_defaults(ActionType::Update, true);
    atomically(|| Ok(replace(&changeset)?))
}
fn replace(changeset: &Changeset) -> Result<Record> {
    let resource = changeset.resource;
    let table = Mnesia::table(resource);
    let data = original_data(changeset)?;
    let key = key_of(data);
    let stored = store::read_for_update(table, &key)?
        .ok_or_else(|| AshError::unknown(format!("Record not found matching: {key:?}")))?;
    let current = memory::cast_row(&stored, resource)?;
    check_filter(changeset, Some(&current))?;

    let mut row = Arc::unwrap_or_clone(stored);
    row.extend(memory::dump_row(&changeset.attributes, resource)?);
    row.extend(memory::dump_atomics(changeset, &current)?);
    let written = memory::cast_row(&row, resource)?;
    let new_key = key_of(&written);
    if new_key != key {
        // The primary key changes, so the record moves.
        if store::read_for_update(table, &new_key)?.is_some() {
            return Err(memory::primary_key_taken(resource));
        }
        store::write(table, key, None)?;
    }
    store::write(table, new_key, Some(row))?;
    Ok(memory::merge_written(data, written))
}

pub(super) fn remove(changeset: &Changeset) -> Result<()> {
    let resource = changeset.resource;
    let table = Mnesia::table(resource);
    let key = key_of(original_data(changeset)?);
    let stored = store::read_for_update(table, &key)?;
    let current = stored.map(|row| memory::cast_row(&row, resource)).transpose()?;
    check_filter(changeset, current.as_ref())?;
    store::write(table, key, None)
}
/// The stored record must still match the filter of the changeset to be updated or destroyed.
fn check_filter(changeset: &Changeset, stored: Option<&Record>) -> Result<()> {
    let filter = changeset.filter.as_ref().filter(|filter| !memory::is_unrestricted(filter));
    let matches = match (filter, stored) {
        (None, _) => true,
        (_, None) => false,
        (filter, Some(stored)) => Reader::from_changeset(changeset).matches(stored, filter)?,
    };
    if matches { Ok(()) } else { Err(memory::stale_record(changeset.resource, filter)) }
}
