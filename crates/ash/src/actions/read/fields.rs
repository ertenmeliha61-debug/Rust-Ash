//! Values of fields after a read: loading through them, moving them between records, and hiding
//! what the actor may not see.

use super::keys::FieldIndex;
use crate::actions::helpers::{restrict_field_access, visibility_fields};
use crate::load::LoadStatement;
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::Attribute;
use crate::types::{self, Rewrite, TypeLoadContext, TypeRef};
use crate::{Atom, Keyword, Opts, Query, Record, Resource, Result, Value, atom};
use indexmap::IndexMap;
use std::sync::Arc;

/// Where a value is kept in a record.
pub(super) enum Slot<'a> {
    Field(Atom),
    Calculation(&'a Value),
    Aggregate(&'a Value),
}
impl<'a> Slot<'a> {
    pub fn of(calculation: &'a QueryCalculation) -> Self {
        match calculation.load {
            Some(field) => Slot::Field(field),
            None => Slot::Calculation(&calculation.name),
        }
    }
    pub fn of_aggregate(aggregate: &'a Aggregate) -> Self {
        match aggregate.load {
            Some(field) => Slot::Field(field),
            None => Slot::Aggregate(&aggregate.name),
        }
    }
    pub fn get_mut<'r>(&self, record: &'r mut Record) -> Option<&'r mut Value> {
        match self {
            Slot::Field(field) => record.fields.get_mut(field),
            Slot::Calculation(name) => record.calculations.0.get_mut(*name),
            Slot::Aggregate(name) => record.aggregates.0.get_mut(*name),
        }
    }
    pub fn put(&self, record: &mut Record, value: Value) {
        match self {
            Slot::Field(field) => {
                record.fields.insert(*field, value);
            }
            Slot::Calculation(name) => {
                record.calculations.0.insert((*name).clone(), value);
            }
            Slot::Aggregate(name) => {
                record.aggregates.0.insert((*name).clone(), value);
            }
        }
    }
}

// --------------------------------------------------------------------------------- Loading through

/// The selected attributes whose type can load something, with what to load. Those types also apply
/// the field policies of what they contain, so that happens even when nothing is to be loaded.
fn loadable_attributes(query: &Query) -> Vec<(&'static Arc<Attribute>, LoadStatement)> {
    let resource = query.resource;
    let given = &query.load_through.attribute;
    let mut loads: Vec<(&'static Arc<Attribute>, LoadStatement)> = given
        .iter()
        .filter_map(|(name, load)| Some((resource.attribute(*name)?, load.clone())))
        .collect();
    for attribute in resource.attributes() {
        let selected = query.select.as_ref().is_none_or(|s| s.contains(&attribute.name));
        if selected
            && !given.contains_key(&attribute.name)
            && types::can_load(&attribute.type_, &attribute.constraints)
            && let Some(attribute) = resource.attribute(attribute.name)
        {
            loads.push((attribute, LoadStatement::default()));
        }
    }
    loads
}

/// The aggregates that something is loaded on, with their type.
fn loaded_aggregates(
    query: &Query,
) -> impl Iterator<Item = (&Aggregate, &TypeRef, &LoadStatement)> {
    query.load_through.aggregate.iter().filter_map(|(name, load)| {
        let aggregate = query.aggregates.get(name)?;
        Some((aggregate, aggregate.type_.as_ref()?, load))
    })
}

/// Loads on the values of fields of types that support it. `calculations` are the ones that already
/// have a value, and `stored` says whether attributes and aggregates are loaded on too.
pub(super) fn load_through(
    mut records: Vec<Record>,
    query: &Query,
    calculations: &[QueryCalculation],
    stored: bool,
    opts: &Opts,
) -> Result<Vec<Record>> {
    if records.is_empty() {
        return Ok(records);
    }
    let context = TypeLoadContext {
        domain: query.domain,
        actor: opts.actor.clone(),
        tenant: query.tenant.clone(),
        authorize: opts.authorize,
        tracer: opts.tracer.clone(),
        shared: query
            .context
            .get_atom(atom!("shared"))
            .and_then(Value::as_map)
            .cloned()
            .unwrap_or_default(),
    };
    for calculation in calculations {
        let Some(type_) = &calculation.type_ else { continue };
        let load = query.load_through.calculation.get(&calculation.name);
        if load.is_none() && !can_load_items(type_, &calculation.constraints) {
            continue;
        }
        let load = load.cloned().unwrap_or_default();
        let slot = Slot::of(calculation);
        load_slot(&mut records, &slot, type_, &calculation.constraints, &load, &context)?;
    }
    if stored {
        for (aggregate, type_, load) in loaded_aggregates(query) {
            let slot = Slot::of_aggregate(aggregate);
            load_slot(&mut records, &slot, type_, &aggregate.constraints, load, &context)?;
        }
        for (attribute, load) in loadable_attributes(query) {
            let slot = Slot::Field(attribute.name);
            let constraints = &attribute.constraints;
            load_slot(&mut records, &slot, &attribute.type_, constraints, &load, &context)?;
        }
    }
    Ok(records)
}
fn item_constraints(constraints: &Keyword) -> Keyword {
    match constraints.get(atom!("items")) {
        Some(Value::Keyword(items)) => (**items).clone(),
        _ => Keyword::new(),
    }
}
fn can_load_items(type_: &TypeRef, constraints: &Keyword) -> bool {
    match type_ {
        TypeRef::Array(inner) => types::can_load(inner, &item_constraints(constraints)),
        _ => types::can_load(type_, constraints),
    }
}
/// Loads on the values of one field of all records at once.
fn load_slot(
    records: &mut [Record],
    slot: &Slot<'_>,
    type_: &TypeRef,
    constraints: &Keyword,
    load: &LoadStatement,
    context: &TypeLoadContext,
) -> Result<()> {
    let is_value = |v: &Value| !(v.is_nil() || v.is_not_loaded() || v.is_forbidden_field());
    let mut values = vec![];
    let mut lengths = vec![];
    for record in records.iter_mut() {
        let value = slot.get_mut(record).filter(|v| is_value(v)).map(std::mem::take);
        lengths.push(match (type_, value) {
            (_, None) => None,
            (TypeRef::Array(_), Some(value)) => {
                let items = value.wrap_list();
                let length = items.len();
                values.extend(items);
                Some(length)
            }
            (_, Some(value)) => {
                values.push(value);
                Some(1)
            }
        });
    }
    if values.is_empty() {
        for (record, length) in records.iter_mut().zip(lengths) {
            if length.is_some() {
                slot.put(record, Value::list(Vec::<Value>::new()));
            }
        }
        return Ok(());
    }
    let mut loaded = match type_ {
        TypeRef::Array(inner) => {
            types::load(inner, values, load, &item_constraints(constraints), context)?
        }
        _ => types::load(type_, values, load, constraints, context)?,
    }
    .into_iter();
    for (record, length) in records.iter_mut().zip(lengths) {
        let Some(length) = length else { continue };
        let value = match type_ {
            TypeRef::Array(_) => Value::list(loaded.by_ref().take(length)),
            _ => loaded.next().unwrap_or(Value::Nil),
        };
        slot.put(record, value);
    }
    Ok(())
}

// ----------------------------------------------------------------------------- Attaching results

/// Which values to copy from the records of a read to the ones that they were loaded for.
pub(super) struct Attached {
    pub fields: Vec<Atom>,
    pub aggregates: Vec<Value>,
    pub calculations: Vec<Value>,
}
impl Attached {
    /// Everything that `requested` asks for, and the results of the field policies that `ran`
    /// evaluated.
    pub fn of(requested: &Query, ran: &Query, relationships: bool) -> Self {
        let mut attached = Attached {
            fields: requested.select.clone().unwrap_or_default(),
            aggregates: vec![],
            calculations: vec![],
        };
        if relationships {
            attached.fields.extend(requested.load.keys());
        }
        for aggregate in requested.aggregates.values() {
            match aggregate.load {
                Some(field) => attached.fields.push(field),
                None => attached.aggregates.push(aggregate.name.clone()),
            }
        }
        let visibility = ran.calculations.keys().filter(|key| visibility_fields(key).is_some());
        attached.calculations.extend(visibility.cloned());
        for calculation in requested.calculations.values() {
            match calculation.load {
                Some(field) => attached.fields.push(field),
                None => attached.calculations.push(calculation.name.clone()),
            }
        }
        attached
    }
    fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.aggregates.is_empty() && self.calculations.is_empty()
    }
    fn copy(&self, from: &Record, to: &mut Record) {
        for field in &self.fields {
            if let Some(value) = from.get(*field) {
                to.fields.insert(*field, value.clone());
            }
        }
        for name in &self.aggregates {
            if let Some(value) = from.aggregates.get(name) {
                to.aggregates.0.insert(name.clone(), value.clone());
            }
        }
        for name in &self.calculations {
            if let Some(value) = from.calculations.get(name) {
                to.calculations.0.insert(name.clone(), value.clone());
            }
        }
    }
    /// Copies values onto the records that the read was for. Without primary keys, both have to be
    /// in the same order. Returns the positions of the records that the read did not return.
    pub fn attach(
        &self,
        resource: Resource,
        results: &[Record],
        records: &mut [Record],
        missing_primary_keys: bool,
    ) -> Vec<usize> {
        if self.is_empty() {
            return vec![];
        }
        if resource.is_embedded() || resource.primary_key().is_empty() || missing_primary_keys {
            for (record, result) in records.iter_mut().zip(results) {
                self.copy(result, record);
            }
            return vec![];
        }
        let mut index = FieldIndex::by_primary_key(resource);
        for (position, result) in results.iter().enumerate() {
            index.insert_record(result, position);
        }
        let mut missing = vec![];
        for (position, record) in records.iter_mut().enumerate() {
            match index.get_record(record).last() {
                Some(result) => self.copy(&results[*result], record),
                None => missing.push(position),
            }
        }
        missing
    }
}

// --------------------------------------------------------------------------------- Field policies

/// Replaces the fields of records inside of a value that the actor may not see, once everything
/// that needs them is done. The statement is what was loaded on the records.
pub fn cleanup_field_auth(
    records: Vec<Record>,
    resource: Resource,
    load: &LoadStatement,
) -> Vec<Record> {
    if records.is_empty() {
        return records;
    }
    let mut query = Query::new(resource).load(load.clone());
    query.private.read.cleaning_up_field_auth = true;
    let records = restrict_field_access(records, &query);
    cleanup_nested(records, &query)
}
/// Does the same for the values inside of records that a read returns. Relationships are not
/// touched, because the reads that loaded them restricted their own results.
pub(super) fn cleanup_nested(mut records: Vec<Record>, query: &Query) -> Vec<Record> {
    if records.is_empty() {
        return records;
    }
    for (attribute, load) in loadable_attributes(query) {
        cleanup_slot(
            &mut records,
            &Slot::Field(attribute.name),
            &attribute.type_,
            &attribute.constraints,
            load,
        );
    }
    let loads: IndexMap<Value, LoadStatement> = query.load_through.calculation.clone();
    for (name, load) in loads {
        let Some(calculation) = query.calculations.get(&name) else { continue };
        if let Some(type_) = &calculation.type_ {
            cleanup_slot(
                &mut records,
                &Slot::of(calculation),
                type_,
                &calculation.constraints,
                load,
            );
        }
    }
    for (aggregate, type_, load) in loaded_aggregates(query) {
        let slot = Slot::of_aggregate(aggregate);
        cleanup_slot(&mut records, &slot, type_, &aggregate.constraints, load.clone());
    }
    records
}
fn cleanup_slot(
    records: &mut [Record],
    slot: &Slot<'_>,
    type_: &TypeRef,
    constraints: &Keyword,
    load: LoadStatement,
) {
    let embedded = type_.module().filter(|t| t.new_type().is_none());
    if let Some(resource) = embedded.and_then(|t| t.embedded_resource()) {
        // All of them at once, so that the query is only built once.
        let mut positions = vec![];
        let mut values = vec![];
        for (position, record) in records.iter_mut().enumerate() {
            if let Some(value @ Value::Record(_)) = slot.get_mut(record) {
                positions.push(position);
                values.extend(std::mem::take(value).into_record());
            }
        }
        let cleaned = cleanup_field_auth(values, resource, &load);
        for (position, value) in positions.into_iter().zip(cleaned) {
            slot.put(&mut records[position], value.into());
        }
        return;
    }
    let rewrites = [Rewrite::CleanupFieldAuth(load)];
    for record in records {
        if let Some(value) = slot.get_mut(record) {
            *value = types::rewrite(type_, std::mem::take(value), &rewrites, constraints);
        }
    }
}
