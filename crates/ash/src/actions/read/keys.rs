//! Finding records by the values of fields, respecting how their types compare values.

use crate::types::{self, TypeRef};
use crate::{Atom, Keyword, Map, Record, Resource, Value};
use std::collections::HashMap;

/// One field that is compared.
#[derive(Clone)]
struct KeyField {
    name: Atom,
    type_: TypeRef,
    constraints: Keyword,
    /// Whether values of the type are their own keys.
    simple: bool,
}
impl KeyField {
    fn new(resource: Resource, name: Atom) -> Option<Self> {
        let attribute = resource.attribute(name)?;
        Some(KeyField {
            name,
            type_: attribute.type_.clone(),
            constraints: attribute.constraints.clone(),
            simple: types::simple_equality(&attribute.type_),
        })
    }
    /// A value that is equal for equal values of the type. `None` when the type has no such keys,
    /// and values have to be compared one by one.
    fn key(&self, value: &Value) -> Option<Value> {
        if self.simple {
            Some(value.clone())
        } else {
            types::to_simple_equality_comparable(&self.type_, value.clone())
        }
    }
    fn matches(&self, left: &Value, right: &Value) -> bool {
        types::equal(&self.type_, left, right, &self.constraints)
    }
}

/// Finds items by the values of one or more attributes. Lookups with a `nil` value never find
/// anything.
pub(super) struct FieldIndex<T> {
    fields: Vec<KeyField>,
    hashed: HashMap<Vec<Value>, Vec<T>>,
    /// Used when one of the types has no keys.
    listed: Vec<(Vec<Value>, Vec<T>)>,
}
impl<T> FieldIndex<T> {
    /// An index on attributes of a resource.
    pub fn new(resource: Resource, attributes: &[Atom]) -> Self {
        let fields = attributes.iter().filter_map(|a| KeyField::new(resource, *a)).collect();
        FieldIndex { fields, hashed: HashMap::new(), listed: vec![] }
    }
    /// An index on the primary key.
    pub fn by_primary_key(resource: Resource) -> Self {
        FieldIndex::new(resource, resource.primary_key())
    }
    fn keys(&self, values: &[Value]) -> Option<Vec<Value>> {
        self.fields.iter().zip(values).map(|(field, value)| field.key(value)).collect()
    }
    fn position(&self, values: &[Value]) -> Option<usize> {
        self.listed.iter().position(|(other, _)| {
            self.fields.iter().zip(other).zip(values).all(|((f, a), b)| f.matches(a, b))
        })
    }
    pub fn insert(&mut self, values: &[Value], item: T) {
        if !can_match(values) {
            return;
        }
        match self.keys(values) {
            Some(keys) => self.hashed.entry(keys).or_default().push(item),
            None => match self.position(values) {
                Some(position) => self.listed[position].1.push(item),
                None => self.listed.push((values.to_vec(), vec![item])),
            },
        }
    }
    /// The items that were inserted with equal values, in order.
    pub fn get(&self, values: &[Value]) -> &[T] {
        if !can_match(values) {
            return &[];
        }
        let found = match self.keys(values) {
            Some(keys) => self.hashed.get(&keys),
            None => self.position(values).map(|position| &self.listed[position].1),
        };
        found.map_or(&[], Vec::as_slice)
    }
    /// The values that a record is found by.
    pub fn values_of(&self, record: &Record) -> Vec<Value> {
        self.fields.iter().map(|field| record.value(field.name)).collect()
    }
    /// The same for a map of the values by name.
    pub fn values_in(&self, map: &Map) -> Vec<Value> {
        self.fields
            .iter()
            .map(|field| map.get_name(field.name).cloned().unwrap_or(Value::Nil))
            .collect()
    }
    pub fn insert_record(&mut self, record: &Record, item: T) {
        let values = self.values_of(record);
        self.insert(&values, item);
    }
    pub fn get_record(&self, record: &Record) -> &[T] {
        self.get(&self.values_of(record))
    }
}

fn can_match(values: &[Value]) -> bool {
    !values.is_empty() && !values.iter().any(Value::is_nil)
}
