//! Creating, updating and destroying.

use super::identities::{self, IdentityCheck};
use super::locks::Item;
use super::table::{Key, primary_key, storage_key, synthetic_key};
use super::transaction::{self, Replaced, TableView, Transaction};
use super::versions::{self, Periods, Supersession};
use super::{EtsQuery, debug};
use crate::changeset::ChangesetData;
use crate::data_layer::memory::{self, Reader, Row};
use crate::data_layer::{BulkCreateOptions, BulkUpdateOptions, BulkWrite, DlResult, Upserted};
use crate::error::{AshError, ErrorKind, Result};
use crate::resource::Identity;
use crate::temporal;
use crate::{Atom, Changeset, Record, Resource, Value};
use std::sync::Arc;

/// Locks a record by its primary key, which the versions of a temporal record share. A record
/// without a primary key can not be written again, so it needs no lock.
fn lock_record(tenant: Option<&Value>, record: &Record) -> Result<()> {
    if record.resource.primary_key().is_empty() {
        return Ok(());
    }
    let item = || Item::Record(primary_key(record.resource, record));
    transaction::lock(record.resource, tenant, item)
}
fn original_data(changeset: &Changeset) -> Result<&Record> {
    changeset.data_record().ok_or_else(|| {
        AshError::framework("a single record can only be written with its original data")
    })
}

// ---------------------------------------------------------------------------------- Create

/// The record that a changeset creates.
fn new_record(changeset: &Changeset) -> Result<Record> {
    let resource = changeset.resource;
    let mut record = changeset.apply_attributes()?;
    if resource.primary_key().iter().any(|key| record.value(*key).is_nil()) {
        return Err(AshError::new(ErrorKind::InvalidPrimaryKey)
            .resource(resource)
            .value(record.primary_key()));
    }
    let atomics = memory::evaluate_atomics(&changeset.create_atomics, &record, changeset)?;
    record.fields.extend(atomics);
    versions::establish_period(&mut record, changeset);
    versions::check_not_empty(&record)?;
    Ok(record)
}
fn new_key(record: &Record) -> Key {
    if record.resource.primary_key().is_empty() {
        synthetic_key()
    } else {
        storage_key(record.resource, record)
    }
}

pub(super) fn create(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    debug::created(resource, changeset);
    let tenant = changeset.tenant.as_ref();
    transaction::write(resource, tenant, true, || Ok(insert(changeset)?))
}
fn insert(changeset: &Changeset) -> Result<Record> {
    let resource = changeset.resource;
    let tenant = changeset.tenant.as_ref();
    transaction::check(resource)?;
    let record = new_record(changeset)?;
    lock_record(tenant, &record)?;
    IdentityCheck::new(changeset)?.take(None, &record)?;
    // Only now, because the table may have been stopped while waiting for a lock.
    let table = TableView::for_create(resource, tenant);
    Periods::of_record(&table, &record)?.check_not_overlapping(&record)?;
    let row = memory::dump_row(&record.fields, resource)?;
    let created = memory::cast_row(&row, resource)?;
    if table.insert_new(new_key(&record), Arc::new(row))? {
        Ok(created)
    } else {
        Err(memory::primary_key_taken(resource))
    }
}

pub(super) fn bulk_create(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkCreateOptions,
) -> DlResult<BulkWrite> {
    debug::bulk_created(resource, &changesets, options);
    transaction::write(resource, options.tenant.as_ref(), true, || {
        if options.upsert {
            bulk_upsert(resource, changesets, options)
        } else {
            Ok(bulk_insert(resource, changesets, options)?)
        }
    })
}
fn bulk_insert(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkCreateOptions,
) -> Result<BulkWrite> {
    let Some(first) = changesets.first() else {
        return Ok(BulkWrite { records: options.return_records.then(Vec::new), failed: vec![] });
    };
    let tenant = options.tenant.as_ref();
    transaction::check(resource)?;
    let mut identities = IdentityCheck::new(first)?;
    // All records are locked before the stored periods are read, so that they stay the same for the
    // whole batch.
    let mut records = Vec::with_capacity(changesets.len());
    for changeset in &changesets {
        let record = new_record(changeset)?;
        lock_record(tenant, &record)?;
        records.push(record);
    }
    let table = TableView::for_create(resource, tenant);
    let mut periods = Periods::of_all(&table, resource)?;
    let mut changes = Vec::with_capacity(records.len());
    let mut created = vec![];
    for (record, changeset) in records.iter().zip(&changesets) {
        identities.take(None, record)?;
        periods.check_not_overlapping(record)?;
        periods.remember(record);
        let row = memory::dump_row(&record.fields, resource)?;
        if options.return_records {
            let mut record = memory::cast_row(&row, resource)?;
            memory::put_bulk_metadata(&mut record, changeset);
            created.push(record);
        }
        changes.push((new_key(record), Some(Arc::new(row))));
    }
    table.write(changes)?;
    memory::use_last_written(&mut created, |record| storage_key(resource, record));
    Ok(BulkWrite { records: options.return_records.then_some(created), failed: vec![] })
}

// ---------------------------------------------------------------------------------- Upsert

fn bulk_upsert(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkCreateOptions,
) -> DlResult<BulkWrite> {
    let keys = options.upsert_keys.as_deref().unwrap_or(resource.primary_key());
    let mut records = vec![];
    for changeset in changesets {
        let changeset = memory::prepare_bulk_upsert(changeset, options);
        if let Upserted::Record(mut record) =
            find_and_upsert(&changeset, keys, options.identity.as_deref())?
        {
            memory::put_bulk_metadata(&mut record, &changeset);
            records.push(record);
        }
    }
    memory::use_last_written(&mut records, |record| storage_key(resource, record));
    // They always tell which of the changesets were skipped.
    Ok(BulkWrite { records: Some(records), failed: vec![] })
}
pub(super) fn upsert(
    resource: Resource,
    changeset: &Changeset,
    keys: &[Atom],
    identity: Option<&Identity>,
) -> DlResult<Upserted> {
    transaction::write(resource, changeset.tenant.as_ref(), true, || {
        find_and_upsert(changeset, keys, identity)
    })
}
fn find_and_upsert(
    changeset: &Changeset,
    keys: &[Atom],
    identity: Option<&Identity>,
) -> DlResult<Upserted> {
    let resource = changeset.resource;
    let keys = if keys.is_empty() { resource.primary_key() } else { keys };
    let Some(values) = memory::upsert_key_values(changeset, keys, identity) else {
        return Ok(Upserted::Record(insert(changeset)?));
    };
    // The value is locked before the lookup that decides whether a record is created or updated.
    transaction::lock(resource, changeset.tenant.as_ref(), || match identity {
        Some(identity) => identities::lock_item(resource, identity, &values),
        None => {
            let mut key = values.clone();
            key.sort_by_key(|(name, _)| resource.primary_key().iter().position(|key| key == name));
            Item::Record(key)
        }
    })?;
    let mut query = EtsQuery::new(resource, changeset.domain);
    let where_ = identity.and_then(|identity| identity.where_.as_ref());
    query.filter = Some(memory::key_filter(resource, &values, where_)?);
    query.tenant = changeset.tenant.clone();
    query.as_of = changeset
        .as_of
        .as_ref()
        .and_then(|as_of| temporal::write_instant(resource, as_of))
        .and_then(|instant| match instant {
            Value::DateTime(instant) => Some(instant),
            _ => None,
        });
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
            action(replace(&update, None)?, "update")
        }
        _ => Err(AshError::unknown("Multiple records matching keys").into()),
    }
}

// ---------------------------------------------------------------------------------- Update

pub(super) fn update(resource: Resource, changeset: &Changeset) -> DlResult<Record> {
    debug::updated(resource, changeset);
    let tenant = changeset.tenant.as_ref();
    transaction::write(resource, tenant, false, || Ok(replace(changeset, None)?))
}
/// Applies the changes to the stored record. `known` is its key, when it was just read.
fn replace(changeset: &Changeset, known: Option<Key>) -> Result<Record> {
    let resource = changeset.resource;
    let tenant = changeset.tenant.as_ref();
    let data = original_data(changeset)?;
    let stale = || memory::stale_record(resource, changeset.filter.as_ref());
    transaction::check(resource)?;
    let supersession = Supersession::new(changeset);
    lock_record(tenant, data)?;
    let table = TableView::for_update(resource, tenant).ok_or_else(stale)?;
    let reader = Reader::from_changeset(changeset);
    loop {
        let key = match &known {
            Some(key) => key.clone(),
            None => versions::holding_key(&table, data, supersession.as_ref())?,
        };
        let stored = table.get(&key)?.ok_or_else(stale)?;
        let current = memory::cast_row(&stored, resource)?;
        if !reader.matches(&current, changeset.filter.as_ref())? {
            return Err(stale());
        }
        let mut row: Row = (*stored).clone();
        row.extend(memory::dump_row(&changeset.attributes, resource)?);
        row.extend(memory::dump_atomics(changeset, &current)?);
        let mut written = memory::cast_row(&row, resource)?;
        IdentityCheck::new(changeset)?.take(Some(&current), &written)?;

        let changes = if let Some(supersession) = &supersession {
            let (changes, opened) = supersession.supersede(resource, &key, &stored, row)?;
            written = memory::cast_row(&opened, resource)?;
            changes
        } else {
            let new_key = storage_key(resource, &written);
            let mut changes = vec![];
            if new_key != key {
                // The primary key changes, so the record moves.
                lock_record(tenant, &written)?;
                changes.push((key.clone(), None));
            }
            changes.push((new_key, Some(Arc::new(row))));
            changes
        };
        match table.replace(&key, &stored, changes)? {
            Replaced::Done => return Ok(memory::merge_written(data, written)),
            Replaced::Taken => return Err(memory::primary_key_taken(resource)),
            Replaced::Changed => {}
        }
    }
}

pub(super) fn update_query(
    mut query: EtsQuery,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = changeset.resource;
    debug::query_updated(resource, &query, changeset);
    if let Some(filter) = &changeset.filter {
        query.and_filter(filter)?;
    }
    let matching = query.run()?;
    let mut updated = vec![];
    let mut each = changeset.clone();
    for record in matching.into_iter().filter(|record| versions::touches(record, changeset)) {
        let result = transaction::write(resource, query.tenant.as_ref(), false, || {
            let Some(current) = still_matching(&each, &query, record)? else {
                return Ok(None);
            };
            let key = storage_key(resource, &current);
            each.data = ChangesetData::Record(Box::new(current));
            Ok(Some(replace(&each, each_key(&each, key))?))
        })?;
        if let Some(mut record) = result
            && options.return_records
        {
            memory::put_bulk_metadata(&mut record, changeset);
            updated.push(record);
        }
    }
    let records = options.return_records.then(|| versions::first_versions(resource, updated));
    Ok(BulkWrite { records, failed: vec![] })
}
/// The key of a record that was just read, unless the write reaches another version of it.
fn each_key(changeset: &Changeset, key: Key) -> Option<Key> {
    (!changeset.resource.is_temporal() || versions::is_over_range(changeset)).then_some(key)
}
/// Reads a record that a bulk write matched again once its lock is held. `None` when it is gone or
/// does not match any more.
fn still_matching(
    changeset: &Changeset,
    query: &EtsQuery,
    record: Record,
) -> Result<Option<Record>> {
    let resource = changeset.resource;
    if Transaction::current(resource).is_none() {
        return Ok(Some(record));
    }
    lock_record(query.tenant.as_ref(), &record)?;
    let Some(table) = TableView::for_update(resource, query.tenant.as_ref()) else {
        return Ok(None);
    };
    let supersession = Supersession::new(changeset);
    let key = versions::holding_key(&table, &record, supersession.as_ref())?;
    let Some(stored) = table.get(&key)? else {
        return Ok(None);
    };
    let as_of = query.as_of.map(Into::into);
    let reader = Reader { as_of, ..Reader::from_changeset(changeset) };
    let current = memory::cast_row(&stored, resource)?;
    Ok(reader.matches(&current, query.filter.as_ref())?.then_some(current))
}

/// Updates many records, each with its own values. Records that are gone are left out.
pub(super) fn update_many(
    resource: Resource,
    changesets: Vec<Changeset>,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let mut result = BulkWrite { records: options.return_records.then(Vec::new), failed: vec![] };
    for changeset in changesets {
        match update(resource, &changeset) {
            Ok(mut record) => {
                if let Some(records) = &mut result.records {
                    memory::put_bulk_metadata(&mut record, &changeset);
                    records.push(record);
                }
            }
            Err(error) if error.error.kind() == ErrorKind::StaleRecord => {}
            Err(error) => result.failed.push((error.error, changeset)),
        }
    }
    Ok(result)
}

// ---------------------------------------------------------------------------------- Destroy

pub(super) fn destroy(resource: Resource, changeset: &Changeset) -> DlResult<()> {
    let tenant = changeset.tenant.as_ref();
    transaction::write(resource, tenant, false, || Ok(remove(changeset)?))
}
fn remove(changeset: &Changeset) -> Result<()> {
    let resource = changeset.resource;
    let tenant = changeset.tenant.as_ref();
    let data = original_data(changeset)?;
    let filter = changeset.filter.as_ref().filter(|filter| !memory::is_unrestricted(filter));
    let stale = || memory::stale_record(resource, filter);
    transaction::check(resource)?;
    let supersession = Supersession::new(changeset);
    lock_record(tenant, data)?;
    let Some(table) = TableView::for_update(resource, tenant) else {
        // Nothing has ever been written for this tenant, so there is nothing to destroy.
        return if filter.is_some() { Err(stale()) } else { Ok(()) };
    };
    loop {
        let key = versions::holding_key(&table, data, supersession.as_ref())?;
        let stored = table.get(&key)?;
        if filter.is_some() {
            let current = memory::cast_row(stored.as_ref().ok_or_else(stale)?, resource)?;
            if !Reader::from_changeset(changeset).matches(&current, filter)? {
                return Err(stale());
            }
        }
        if let Some(supersession) = &supersession {
            return supersession.retire(&table, &key, data);
        }
        match stored {
            None => return Ok(()),
            Some(stored) => {
                if table.replace(&key, &stored, vec![(key.clone(), None)])? == Replaced::Done {
                    return Ok(());
                }
            }
        }
    }
}

pub(super) fn destroy_query(
    query: EtsQuery,
    changeset: &Changeset,
    options: &BulkUpdateOptions,
) -> DlResult<BulkWrite> {
    let resource = changeset.resource;
    debug::query_destroyed(resource, &query);
    let matching = versions::once_per_record(query.run()?, changeset);
    let mut destroyed = vec![];
    let mut each = changeset.clone();
    for record in matching {
        let result = transaction::write(resource, query.tenant.as_ref(), false, || {
            let Some(current) = still_matching(&each, &query, record)? else {
                return Ok(None);
            };
            each.data = ChangesetData::Record(Box::new(current.clone()));
            remove(&each)?;
            Ok(Some(current))
        })?;
        if let Some(mut record) = result
            && options.return_records
        {
            memory::put_bulk_metadata(&mut record, changeset);
            destroyed.push(record);
        }
    }
    Ok(BulkWrite { records: options.return_records.then_some(destroyed), failed: vec![] })
}
