//! Finding out which related record an input is about.

use crate::changeset::ManageOpts;
use crate::resource::{Attribute, Relationship, RelationshipType};
use crate::{AshError, Atom, Map, Record, Resource, Result, Value, types};
use std::collections::HashMap;

/// The sets of fields that identify a record of the destination, in order of priority. Without
/// `use_identities`, that is the primary key, and the field that plain values stand for if it is
/// unique.
pub fn identifying_keys(relationship: &Relationship, opts: &ManageOpts) -> Result<Vec<Vec<Atom>>> {
    let destination = relationship.destination();
    let primary_key = crate::atom!("_primary_key");
    let mut identities = opts.use_identities.clone().unwrap_or_else(|| {
        let of_value = opts.value_is_key.and_then(|key| {
            let mut identities = destination.identities().iter();
            identities.find(|identity| identity.keys == [key] && identity.where_.is_none())
        });
        std::iter::once(primary_key).chain(of_value.map(|identity| identity.name)).collect()
    });
    if let Some(priority) = &opts.identity_priority {
        // Identities without a priority go last.
        identities
            .sort_by_key(|name| priority.iter().position(|p| p == name).unwrap_or(usize::MAX));
    }
    identities
        .into_iter()
        .map(|name| {
            if name == primary_key {
                return Ok(destination.primary_key().to_vec());
            }
            let identity = destination.identity(name).ok_or_else(|| {
                AshError::new(crate::ErrorKind::NoIdentityFound)
                    .resource(destination)
                    .with("identity", name)
            })?;
            if identity.where_.is_some() {
                return Err(AshError::framework(format!(
                    "Cannot currently use identities with a `where` statement in managed_relationships. Got {destination:?}.{name}"
                )));
            }
            Ok(identity.keys.clone())
        })
        .collect()
}

/// The keys used for relationships to a single record: the primary key and every identity.
pub fn all_keys(destination: Resource) -> Vec<Vec<Atom>> {
    std::iter::once(destination.primary_key().to_vec())
        .chain(destination.identities().iter().map(|identity| identity.keys.clone()))
        .collect()
}

/// Whether the input is a record of the destination, which is related as it is.
pub fn as_destination<'a>(input: &'a Value, relationship: &Relationship) -> Option<&'a Record> {
    input.as_record().filter(|record| record.resource == relationship.destination())
}

/// The input as a map. Records of other resources are read like maps.
pub fn to_map(input: &Value) -> Map {
    match input {
        Value::Map(map) => (**map).clone(),
        Value::Keyword(keyword) => Map::from(&**keyword),
        Value::Record(record) => record.fields.iter().map(|(k, v)| (*k, v.clone())).collect(),
        Value::Struct(value) => value.fields.iter().map(|(k, v)| (*k, v.clone())).collect(),
        _ => Map::new(),
    }
}

/// Related records by the values that identify them, to find the ones that an input is about.
pub struct RelatedIndex<'a> {
    records: &'a [Record],
    keys: Vec<KeyIndex<'a>>,
    /// Whether a to-one relationship is matched by any input (`on_no_match: :match`).
    any: bool,
}
struct KeyIndex<'a> {
    fields: Vec<&'a Attribute>,
    /// Every record of the relationship has the same foreign key, so input that is not a record does
    /// not have to repeat it.
    foreign_key: Option<&'a Attribute>,
    /// The positions of records. `None` when the values of a field can only be compared in pairs.
    positions: Option<HashMap<Vec<Value>, Vec<usize>>>,
}
impl<'a> RelatedIndex<'a> {
    pub fn new(
        records: &'a [Record],
        keys: &[Vec<Atom>],
        relationship: &Relationship,
        any: bool,
    ) -> Self {
        let destination = relationship.destination();
        let has_foreign_key =
            matches!(relationship.type_, RelationshipType::HasOne | RelationshipType::HasMany);
        let index = |key: &Vec<Atom>| {
            // A key with a field that is not an attribute matches nothing.
            let fields: Option<Vec<&Attribute>> =
                key.iter().map(|name| destination.attribute(*name).map(|a| &**a)).collect();
            let (foreign_key, fields): (Vec<_>, Vec<_>) = fields?.into_iter().partition(|field| {
                has_foreign_key && field.name == relationship.destination_attribute()
            });
            let mut positions = fields
                .iter()
                .all(|field| types::simple_equality_comparable(&field.type_))
                .then(HashMap::<Vec<Value>, Vec<usize>>::new);
            if let Some(positions) = &mut positions {
                for (position, record) in records.iter().enumerate() {
                    if let Some(values) = comparable(&fields, |name| record.get(name)) {
                        positions.entry(values).or_default().push(position);
                    }
                }
            }
            Some(KeyIndex { fields, foreign_key: foreign_key.into_iter().next(), positions })
        };
        RelatedIndex { records, keys: keys.iter().filter_map(index).collect(), any }
    }

    /// The first record that the input is about.
    pub fn find(&self, input: &Value) -> Option<&'a Record> {
        if let ([only], true) = (self.records, self.any) {
            return Some(only);
        }
        self.positions(input).into_iter().min().map(|position| &self.records[position])
    }
    /// The records that no input is about.
    pub fn missing(&self, inputs: &[Value]) -> Vec<&'a Record> {
        let mut found = vec![false; self.records.len()];
        for position in inputs.iter().flat_map(|input| self.positions(input)) {
            found[position] = true;
        }
        self.records
            .iter()
            .zip(found)
            .filter(|(_, found)| !found)
            .map(|(record, _)| record)
            .collect()
    }

    fn positions(&self, input: &Value) -> Vec<usize> {
        let mut found = vec![];
        for key in &self.keys {
            let same_source = |position: &usize| match key.foreign_key {
                Some(field) if matches!(input, Value::Record(_) | Value::Struct(_)) => {
                    field_matches(&self.records[*position], input, field)
                }
                _ => true,
            };
            match &key.positions {
                Some(positions) => {
                    let values = comparable(&key.fields, |name| input.get_field(name));
                    let candidates = values.and_then(|values| positions.get(&values));
                    found.extend(candidates.into_iter().flatten().copied().filter(same_source));
                }
                None => {
                    let matches = |position: &usize| {
                        let record = &self.records[*position];
                        key.fields.iter().all(|field| field_matches(record, input, field))
                    };
                    found.extend((0..self.records.len()).filter(matches).filter(same_source));
                }
            }
        }
        found
    }
}

/// The values of fields in a form that can be compared. `None` when one is missing or invalid.
fn comparable<'v>(
    fields: &[&Attribute],
    get: impl Fn(Atom) -> Option<&'v Value>,
) -> Option<Vec<Value>> {
    fields
        .iter()
        .map(|field| {
            types::to_simple_equality_comparable(&field.type_, cast(field, get(field.name))?)
        })
        .collect()
}
fn cast(field: &Attribute, value: Option<&Value>) -> Option<Value> {
    let value = value.filter(|value| !value.is_nil())?;
    types::cast_input(&field.type_, value.clone(), &field.constraints).ok()
}
fn field_matches(record: &Record, input: &Value, field: &Attribute) -> bool {
    match (cast(field, record.get(field.name)), cast(field, input.get_field(field.name))) {
        (Some(current), Some(given)) => {
            types::equal(&field.type_, &current, &given, &field.constraints)
        }
        _ => false,
    }
}

/// The values of the first key that the input has a value for.
pub fn lookup_key(input: &Value, keys: &[Vec<Atom>]) -> Option<Map> {
    keys.iter().find_map(|key| {
        key.iter()
            .map(|field| input.get_field(*field).map(|value| (Value::Atom(*field), value.clone())))
            .collect()
    })
}
