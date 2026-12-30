//! Identities of resources in a transaction group.
//!
//! They are checked by the write itself, against the stored records, so that the check and the write
//! are one step. A write locks each identity value that it takes, so writes that take the same value
//! run one after another. A value that the record already had is not checked again.

use super::Ets;
use super::locks::Item;
use super::table::primary_key;
use super::transaction::{self, TableView};
use crate::data_layer::memory::{self, Reader, Row};
use crate::error::{AshError, Result};
use crate::filter::Filter;
use crate::resource::{Identity, MultitenancyStrategy};
use crate::{Atom, Changeset, Expr, Record, Resource, Value, types};
use std::collections::HashMap;
use std::sync::Arc;

type Values = Vec<(Atom, Value)>;
/// By the comparable form of a value of an identity.
type ByValue<T> = HashMap<Option<Vec<Value>>, Vec<T>>;
/// The rows with a value for an identity. Whether the identity counts them is not known yet.
#[derive(Default)]
struct Stored {
    /// Of the table when it was read. `None` when there was no table.
    version: Option<u64>,
    rows: ByValue<Arc<Row>>,
}

/// The lock for the value of an identity. It names the value in the form that its type is compared
/// by. When a type has none, the identity is locked as a whole.
pub(super) fn lock_item(resource: Resource, identity: &Identity, values: &Values) -> Item {
    Item::Identity(identity.name, comparable(resource, values))
}
fn comparable(resource: Resource, values: &Values) -> Option<Vec<Value>> {
    values
        .iter()
        .map(|(name, value)| {
            let type_ = &resource.attribute(*name)?.type_;
            if value.is_nil() || types::simple_equality(type_) {
                Some(value.clone())
            } else {
                types::to_simple_equality_comparable(type_, value.clone())
            }
        })
        .collect()
}

/// Checks the identities of the records that are written by one write.
pub(super) struct IdentityCheck<'a> {
    resource: Resource,
    changeset: &'a Changeset,
    /// The enforced identities, with the filter for the records that they count.
    identities: Vec<(&'static Identity, Option<Filter>)>,
    stored: HashMap<Atom, Stored>,
    /// What this write takes itself.
    written: HashMap<Atom, ByValue<Record>>,
}
impl<'a> IdentityCheck<'a> {
    /// The changeset provides the tenant, the time of the write, and the identity of an upsert,
    /// which is left to the lookup of the upsert.
    pub fn new(changeset: &'a Changeset) -> Result<Self> {
        let resource = changeset.resource;
        let mut identities = vec![];
        if Ets::transaction_group(resource).is_some() {
            for identity in resource.identities() {
                if Some(identity.name) == changeset.private.upsert_identity {
                    continue;
                }
                if identity.keys.iter().any(|key| resource.calculation(*key).is_some()) {
                    return Err(AshError::framework(
                        "Cannot check an identity based on calculated fields.",
                    ));
                }
                let conditions = [resource.base_filter(), identity.where_.as_ref()];
                let expr = conditions.into_iter().flatten().cloned().reduce(Expr::and);
                let filter = expr.map(|expr| Filter::parse(resource, expr)).transpose()?;
                identities.push((identity, filter));
            }
        }
        let (stored, written) = (HashMap::new(), HashMap::new());
        Ok(IdentityCheck { resource, changeset, identities, stored, written })
    }
    fn reader(&self) -> Reader {
        Reader { actor: None, ..Reader::from_changeset(self.changeset) }
    }

    /// Takes the values that a record has for the identities. Each one is locked, and fails when another
    /// record has it, before the next one is looked at. They count for the next records.
    pub fn take(&mut self, before: Option<&Record>, written: &Record) -> Result<()> {
        for (identity, filter) in self.identities.clone() {
            let filter = filter.as_ref();
            let Some(values) = self.values(identity, filter, written)? else { continue };
            if let Some(before) = before
                && self.values(identity, filter, before)?.as_ref() == Some(&values)
            {
                continue;
            }
            transaction::lock(self.resource, self.changeset.tenant.as_ref(), || {
                lock_item(self.resource, identity, &values)
            })?;
            let key = comparable(self.resource, &values);
            if self.is_taken(identity, filter, &key, &values, written)? {
                let fields = identity.field_names.as_ref().unwrap_or(&identity.keys);
                let message = identity.message.as_deref().unwrap_or("has already been taken");
                return Err(AshError::invalid_changes(fields, message));
            }
            let taken = self.written.entry(identity.name).or_default();
            taken.entry(key).or_default().push(written.clone());
        }
        Ok(())
    }
    fn is_taken(
        &mut self,
        identity: &Identity,
        filter: Option<&Filter>,
        key: &Option<Vec<Value>>,
        values: &Values,
        record: &Record,
    ) -> Result<bool> {
        self.read_stored(identity)?;
        let own_key = primary_key(self.resource, record);
        let has_values = |other: &Record| {
            (own_key.is_empty() || primary_key(self.resource, other) != own_key)
                && values.iter().all(|(name, value)| equal(self.resource, *name, value, other))
        };
        let written = self.written.get(&identity.name).and_then(|taken| taken.get(key));
        if written.into_iter().flatten().any(&has_values) {
            return Ok(true);
        }
        for row in self.stored[&identity.name].rows.get(key).into_iter().flatten() {
            let stored = memory::cast_row(row, self.resource)?;
            if has_values(&stored) && self.counts(&stored, filter)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// Whether a stored record is valid at the time of the write, and admitted by an identity.
    fn counts(&self, record: &Record, filter: Option<&Filter>) -> Result<bool> {
        if let (Some(period), Some(as_of)) =
            (self.resource.temporal_attribute(), &self.changeset.as_of)
        {
            let as_of = Value::from(as_of.clone());
            if !matches!(record.get(period), Some(Value::Range(r)) if r.contains(&as_of)) {
                return Ok(false);
            }
        }
        self.reader().matches(record, filter)
    }

    /// What a record holds an identity by: its keys, with the tenant attribute among them unless
    /// the identity spans tenants. `None` when the identity does not count the record.
    fn values(
        &self,
        identity: &Identity,
        filter: Option<&Filter>,
        record: &Record,
    ) -> Result<Option<Values>> {
        match self.key_values(identity, record) {
            Some(values) if self.reader().matches(record, filter)? => Ok(Some(values)),
            _ => Ok(None),
        }
    }
    fn key_values(&self, identity: &Identity, record: &Record) -> Option<Values> {
        let values: Values =
            self.keys(identity).into_iter().map(|name| (name, record.value(name))).collect();
        let is_distinct = identity.nils_distinct && values.iter().any(|(_, value)| value.is_nil());
        (!is_distinct).then_some(values)
    }
    fn keys(&self, identity: &Identity) -> Vec<Atom> {
        let by_attribute =
            self.resource.multitenancy_strategy() == Some(MultitenancyStrategy::Attribute);
        let tenant = self
            .resource
            .multitenancy_attribute()
            .filter(|_| by_attribute && !identity.all_tenants);
        let keys = identity.keys.iter().copied().filter(|key| Some(*key) != tenant);
        tenant.into_iter().chain(keys).collect()
    }
    /// Reads the stored records, of which only the keys are cast, unless that was already done since
    /// the last change of the table.
    fn read_stored(&mut self, identity: &Identity) -> Result<()> {
        let tenant = self.changeset.tenant.as_ref().filter(|_| !identity.all_tenants);
        let table = TableView::find(self.resource, tenant);
        // Read before the rows. They can only be newer.
        let version = table.as_ref().map(TableView::version);
        if self.stored.get(&identity.name).is_some_and(|stored| stored.version == version) {
            return Ok(());
        }
        let mut stored = Stored { version, ..Stored::default() };
        let keys: Vec<_> = self
            .keys(identity)
            .into_iter()
            .filter_map(|name| self.resource.attribute(name))
            .collect();
        for row in table.map(|table| table.rows()).transpose()?.unwrap_or_default() {
            let mut values = Values::with_capacity(keys.len());
            for attribute in &keys {
                let value = memory::cast_field(&row, attribute, self.resource)?;
                values.push((attribute.name, value));
            }
            if !identity.nils_distinct || values.iter().all(|(_, value)| !value.is_nil()) {
                let key = comparable(self.resource, &values);
                stored.rows.entry(key).or_default().push(row);
            }
        }
        self.stored.insert(identity.name, stored);
        Ok(())
    }
}
fn equal(resource: Resource, name: Atom, value: &Value, record: &Record) -> bool {
    let stored = record.value(name);
    match resource.attribute(name) {
        _ if value.is_nil() || stored.is_nil() => value.is_nil() && stored.is_nil(),
        Some(attribute) => types::equal(&attribute.type_, value, &stored, &attribute.constraints),
        None => *value == stored,
    }
}
