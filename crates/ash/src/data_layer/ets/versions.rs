//! The versions of records of temporal resources.
//!
//! Every version is a row of its own, with the period it is valid for in its key. An update or
//! destroy closes the version that holds the instant it is made at, or the part of each version
//! that lies in the range it is made for, and an update stores the changed values from there on.

use super::table::{Key, insert_period, primary_key, storage_key};
use super::transaction::TableView;
use crate::data_layer::memory::Row;
use crate::error::{AshError, ErrorKind, Result, TypeError};
use crate::temporal::{self, AsOf};
use crate::value::{Bounds, Range};
use crate::{Atom, Changeset, Record, Resource, Value, comparable, types};
use std::collections::HashMap;
use std::sync::Arc;

/// A row to write (or to delete, for `None`).
pub(super) type Change = (Key, Option<Arc<Row>>);

fn as_of(changeset: &Changeset) -> AsOf {
    changeset.as_of.clone().unwrap_or(AsOf::Value(Value::Nil))
}
/// Whether a write is made for a range of time, not from an instant on.
pub(super) fn is_over_range(changeset: &Changeset) -> bool {
    matches!(changeset.as_of, Some(AsOf::Range(_)))
}
fn range_in(record: &Record, period: Atom) -> Option<&Range> {
    match record.get(period) {
        Some(Value::Range(range)) => Some(range),
        _ => None,
    }
}
fn stale(resource: Resource, period: Atom) -> AshError {
    AshError::new(ErrorKind::StaleRecord).resource(resource).field(period)
}
fn invalid_period(period: Atom, value: &Range, message: &str) -> AshError {
    AshError::invalid_attribute(period, message).value(value.clone())
}
fn out_of_bounds(resource: Resource, period: Atom, written: &Range, within: &Range) -> AshError {
    AshError::new(ErrorKind::PeriodOutOfBounds)
        .resource(resource)
        .field(period)
        .with("period", written.clone())
        .with("within", within.clone())
}

// ---------------------------------------------------------------------------------- Creating

/// Sets the period of a new record, unless it was given.
pub(super) fn establish_period(record: &mut Record, changeset: &Changeset) {
    if let Some(attribute) = record.resource.temporal_attribute()
        && record.value(attribute).is_nil()
        && let Some(period) = temporal::write_period(record.resource, &as_of(changeset))
    {
        record.put(attribute, period);
    }
}
pub(super) fn check_not_empty(record: &Record) -> Result<()> {
    if let Some(attribute) = record.resource.temporal_attribute()
        && let Some(period) = range_in(record, attribute)
        && period.is_empty()
    {
        let message = "is empty, so the record could not be read at any point in time";
        return Err(invalid_period(attribute, period, message));
    }
    Ok(())
}

/// The periods of stored records, by primary key.
#[derive(Default)]
pub(super) struct Periods(HashMap<Vec<(Atom, Value)>, Vec<Value>>);
impl Periods {
    /// The periods of every record.
    pub fn of_all(table: &TableView, resource: Resource) -> Result<Self> {
        Periods::collect(table, resource, |_| true)
    }
    /// The periods of the versions of one record.
    pub fn of_record(table: &TableView, record: &Record) -> Result<Self> {
        let wanted = primary_key(record.resource, record);
        Periods::collect(table, record.resource, |key| {
            wanted.iter().all(|field| key.contains(field))
        })
    }
    fn collect(
        table: &TableView,
        resource: Resource,
        matches: impl FnMut(&Key) -> bool,
    ) -> Result<Self> {
        let mut periods = Periods::default();
        if let Some(attribute) = resource.temporal_attribute() {
            for key in table.keys(matches)? {
                let mut key = Arc::unwrap_or_clone(key);
                if let Some(position) = key.iter().position(|(name, _)| *name == attribute) {
                    let (_, period) = key.remove(position);
                    periods.0.entry(key).or_default().push(period);
                }
            }
        }
        Ok(periods)
    }
    fn of(&self, record: &Record) -> impl Iterator<Item = &Range> {
        let periods = self.0.get(&primary_key(record.resource, record));
        periods.into_iter().flatten().filter_map(|period| match period {
            Value::Range(range) => Some(&**range),
            _ => None,
        })
    }
    pub fn check_not_overlapping(&self, record: &Record) -> Result<()> {
        if let Some(attribute) = record.resource.temporal_attribute()
            && let Some(period) = range_in(record, attribute)
            && self.of(record).any(|stored| stored.intersects(period))
        {
            let message = "overlaps the period of an existing version of this record";
            return Err(invalid_period(attribute, period, message));
        }
        Ok(())
    }
    /// Adds a record that is about to be stored.
    pub fn remember(&mut self, record: &Record) {
        if let Some(attribute) = record.resource.temporal_attribute() {
            let periods = self.0.entry(primary_key(record.resource, record)).or_default();
            periods.push(record.value(attribute));
        }
    }
}

// ---------------------------------------------------------------------------------- Changing

/// The period that a write takes effect for, and how it reaches the versions of a record.
pub(super) struct Supersession {
    attribute: Atom,
    written: Range,
    over_range: bool,
}
impl Supersession {
    /// `None` for writes in place: to resources that are not temporal, or without a time.
    pub fn new(changeset: &Changeset) -> Option<Self> {
        let attribute = changeset.resource.temporal_attribute()?;
        let written = temporal::write_period(changeset.resource, &as_of(changeset))?;
        Some(Supersession { attribute, written, over_range: is_over_range(changeset) })
    }

    /// The change that ends the validity of a version for the written period. Closing a version at
    /// the instant it began leaves nothing to keep.
    fn close(
        &self,
        resource: Resource,
        key: &Key,
        stored: &Row,
        written: &Range,
    ) -> Result<Vec<Change>> {
        let prior = self.prior(resource, key)?;
        let kept = [
            close_at(&prior, written.lower.as_ref(), resource, self.attribute)?,
            resume_after(&prior, written, resource, self.attribute)?,
        ];
        self.replace(resource, key, stored, kept)
    }
    fn prior(&self, resource: Resource, key: &Key) -> Result<Arc<Range>> {
        match key.iter().find(|(name, _)| *name == self.attribute) {
            Some((_, Value::Range(range))) => Ok(range.clone()),
            _ => Err(stale(resource, self.attribute)),
        }
    }
    /// Deletes a version, and stores its values for the periods that are kept.
    fn replace(
        &self,
        resource: Resource,
        key: &Key,
        stored: &Row,
        kept: [Option<Range>; 2],
    ) -> Result<Vec<Change>> {
        let mut changes = vec![(key.clone(), None)];
        for period in kept.into_iter().flatten() {
            let (key, row) = self.version(resource, key, stored.clone(), period)?;
            changes.push((key, Some(row)));
        }
        Ok(changes)
    }
    fn version(
        &self,
        resource: Resource,
        key: &Key,
        mut row: Row,
        period: Range,
    ) -> Result<(Key, Arc<Row>)> {
        let attribute = resource.temporal_period().expect("temporal resources have a period");
        let period = Value::from(period);
        let dumped =
            types::dump_to_native(&attribute.type_, period.clone(), &attribute.constraints);
        let dumped = dumped.map_err(|error| match error {
            TypeError::Invalid => {
                AshError::unknown(format!("could not store the period {period:?}"))
            }
            error => error.into(),
        })?;
        row.insert(self.attribute, dumped);
        let mut key = (**key).clone();
        insert_period(&mut key, self.attribute, period);
        Ok((Arc::new(key), Arc::new(row)))
    }

    /// Ends the validity of a record: of the version under `key`, or of every version that a range
    /// overlaps.
    pub fn retire(&self, table: &TableView, key: &Key, record: &Record) -> Result<()> {
        let resource = record.resource;
        if !self.over_range {
            let stored = table.get(key)?.ok_or_else(|| stale(resource, self.attribute))?;
            return table.write(self.close(resource, key, &stored, &self.written)?);
        }
        let mut changes = vec![];
        for version in Periods::of_record(table, record)?.of(record) {
            if !version.intersects(&self.written) {
                continue;
            }
            let mut key = primary_key(resource, record);
            insert_period(&mut key, self.attribute, version.clone().into());
            let key = Arc::new(key);
            if let Some(stored) = table.get(&key)? {
                let part = overlap(version, &self.written);
                changes.extend(self.close(resource, &key, &stored, &part)?);
            }
        }
        if changes.is_empty() {
            return Err(stale(resource, self.attribute));
        }
        table.write(changes)
    }

    /// The changes that store new values from the written period on, and the row with these values and
    /// their period.
    pub fn supersede(
        &self,
        resource: Resource,
        key: &Key,
        stored: &Row,
        values: Row,
    ) -> Result<(Vec<Change>, Arc<Row>)> {
        let prior = self.prior(resource, key)?;
        let written = clip(&prior, &self.written);
        let closed = close_at(&prior, written.lower.as_ref(), resource, self.attribute)?;
        let resumed = resume_after(&prior, &written, resource, self.attribute)?;
        let opening = open_at(&prior, &written, resource, self.attribute)?;
        if opening.is_empty() {
            // The version does not hold any of the written period.
            return Err(stale(resource, self.attribute));
        }
        let (opened_key, opened) = self.version(resource, key, values, opening)?;
        let mut changes = self.replace(resource, key, stored, [closed, resumed])?;
        changes.push((opened_key, Some(opened.clone())));
        Ok((changes, opened))
    }
}

/// The key of the version that a write reaches. A write at an instant reaches the version that holds
/// it, even when the one the caller has was superseded since it was read. A write for a range
/// reaches the versions it overlaps on its own.
pub(super) fn holding_key(
    table: &TableView,
    record: &Record,
    supersession: Option<&Supersession>,
) -> Result<Key> {
    let key = storage_key(record.resource, record);
    let Some(supersession) = supersession.filter(|supersession| !supersession.over_range) else {
        return Ok(key);
    };
    let instant = supersession.written.lower.clone().unwrap_or(Value::Nil);
    let holds = |range: &Range| range.contains(&instant);
    if range_in(record, supersession.attribute).is_some_and(holds) && table.get(&key)?.is_some() {
        return Ok(key);
    }
    match Periods::of_record(table, record)?.of(record).find(|range| holds(range)) {
        Some(holding) => {
            let mut key = Arc::unwrap_or_clone(key);
            insert_period(&mut key, supersession.attribute, holding.clone().into());
            Ok(Arc::new(key))
        }
        None => Ok(key),
    }
}

/// Whether a write for a range reaches a version. Other writes only see versions that they reach.
pub(super) fn touches(record: &Record, changeset: &Changeset) -> bool {
    match (&changeset.as_of, record.resource.temporal_attribute()) {
        (Some(AsOf::Range(range)), Some(attribute)) => {
            range_in(record, attribute).is_none_or(|period| period.intersects(range))
        }
        _ => true,
    }
}
/// Keeps the earliest version of each record.
pub(super) fn first_versions(resource: Resource, mut records: Vec<Record>) -> Vec<Record> {
    let Some(attribute) = resource.temporal_attribute() else {
        return records;
    };
    // The position and the start of the earliest version, by primary key.
    type First = (usize, Option<Value>);
    let mut firsts: HashMap<Vec<(Atom, Value)>, First> = HashMap::new();
    for (position, record) in records.iter().enumerate() {
        let lower = range_in(record, attribute).and_then(|range| range.lower.clone());
        let first = firsts
            .entry(primary_key(resource, record))
            .or_insert_with(|| (position, lower.clone()));
        if is_before(lower.as_ref(), first.1.as_ref()) {
            *first = (position, lower);
        }
    }
    let kept: std::collections::HashSet<usize> =
        firsts.into_values().map(|(position, _)| position).collect();
    let mut position = 0;
    records.retain(|_| {
        position += 1;
        kept.contains(&(position - 1))
    });
    records
}
/// The records of a bulk destroy: each record once, when it is made for a range.
pub(super) fn once_per_record(records: Vec<Record>, changeset: &Changeset) -> Vec<Record> {
    if !is_over_range(changeset) {
        return records;
    }
    let touched = records.into_iter().filter(|record| touches(record, changeset)).collect();
    first_versions(changeset.resource, touched)
}
// ---------------------------------------------------------------------------------- Ranges

/// Whether one lower bound is before another. Without a value it is unbounded.
fn is_before(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(left), Some(right)) => comparable::less_than(left, right),
    }
}

/// What remains of a version before a write. `None` when that is nothing.
fn close_at(
    prior: &Range,
    at: Option<&Value>,
    resource: Resource,
    period: Atom,
) -> Result<Option<Range>> {
    let Some(at) = at else {
        return Ok(None);
    };
    if !prior.contains(at) {
        return Err(stale(resource, period));
    }
    let closed = Range { upper: Some(at.clone()), ..prior.clone() };
    Ok((!closed.is_empty()).then_some(closed))
}
/// What remains of a version after a write. A write from an instant on has no end.
fn resume_after(
    prior: &Range,
    written: &Range,
    resource: Resource,
    period: Atom,
) -> Result<Option<Range>> {
    if written.upper.is_none() {
        return Ok(None);
    }
    if !prior.contains_range(written) {
        return Err(out_of_bounds(resource, period, written, prior));
    }
    let resumed = Range {
        lower: written.upper.clone(),
        bounds: Bounds::new(!written.bounds.upper_inclusive(), prior.bounds.upper_inclusive()),
        ..prior.clone()
    };
    Ok((!resumed.is_empty()).then_some(resumed))
}
/// The period of the new version. A write without an end leaves the end of the version in place.
fn open_at(prior: &Range, written: &Range, resource: Resource, period: Atom) -> Result<Range> {
    if written.upper.is_none() {
        return Ok(Range { lower: written.lower.clone(), ..prior.clone() });
    }
    let opening = Range {
        lower: written.lower.clone(),
        upper: written.upper.clone(),
        bounds: written.bounds,
        ..prior.clone()
    };
    if prior.contains_range(&opening) {
        Ok(opening)
    } else {
        Err(out_of_bounds(resource, period, &opening, prior))
    }
}
/// A version that only holds a part of the written period takes that part.
fn clip(prior: &Range, written: &Range) -> Range {
    let mut clipped = written.clone();
    let Some(prior_lower) = &prior.lower else {
        return clipped;
    };
    if written.lower.as_ref().is_some_and(|lower| comparable::less_than(lower, prior_lower)) {
        clipped.lower = prior.lower.clone();
    }
    clipped.upper = match (&prior.upper, &written.upper) {
        (None, upper) | (upper, None) => upper.clone(),
        (Some(prior), Some(written)) if comparable::less_than(prior, written) => {
            Some(prior.clone())
        }
        (_, written) => written.clone(),
    };
    clipped
}
/// The part of `written` that a version holds.
fn overlap(version: &Range, written: &Range) -> Range {
    let is_later = match (&written.lower, &version.lower) {
        (_, None) => true,
        (None, _) => false,
        (Some(written), Some(version)) => comparable::greater_than(written, version),
    };
    let is_earlier = match (&written.upper, &version.upper) {
        (_, None) => true,
        (None, _) => false,
        (Some(written), Some(version)) => comparable::less_than(written, version),
    };
    let lower = if is_later { written } else { version };
    let upper = if is_earlier { written } else { version };
    Range {
        lower: lower.lower.clone(),
        upper: upper.upper.clone(),
        bounds: Bounds::new(lower.bounds.lower_inclusive(), upper.bounds.upper_inclusive()),
        empty: false,
    }
}
