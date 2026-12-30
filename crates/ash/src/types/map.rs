//! Maps (`Ash.Type.Map`).

use super::composite::{self, FieldSpec};
use super::{
    AsType, ConstraintKind, ConstraintSpec, StorageStability, StorageType, Type, TypeLoadContext,
    TypeRef, TypeResult, api,
};
use crate::error::{Result, TypeError};
use crate::generator::Gen;
use crate::load::LoadStatement;
use crate::{Atom, Keyword, Map, Value, atom};
use std::sync::Arc;

/// `:map`: a map, stored as a map.
///
/// Without the `fields` constraint any map is accepted as it is. With it, only the declared fields
/// are kept, and each is cast to its type.
pub struct MapType;

impl AsType for MapType {
    fn type_ref() -> TypeRef {
        TypeRef::new(&MapType)
    }
}

/// Converts the declared fields, or returns the map as it is when there are none.
fn convert(
    value: Value,
    constraints: &Keyword,
    convert: fn(&TypeRef, Value, &Keyword) -> TypeResult,
) -> TypeResult {
    if value.is_nil() {
        return Ok(value);
    }
    if !composite::is_map(&value) {
        return Err(TypeError::Invalid);
    }
    let Some(fields) = composite::fields(constraints) else {
        return Ok(value);
    };
    let keep_nil = constraints.get_bool(atom!("preserve_nil_values?")) == Some(true);
    let converted =
        composite::convert_fields(&fields, |name| composite::fetch_field(&value, name), convert)?;
    let mut map = Map::new();
    for (name, value) in converted {
        match value {
            Some(value) if keep_nil || !value.is_nil() => map.put(name, value),
            _ => continue,
        };
    }
    Ok(Value::map(map))
}

/// Casts what maps and structs accept as input: a map, or the same encoded as JSON.
pub(super) fn cast_map_input(value: Value) -> TypeResult {
    match value {
        Value::Nil => Ok(Value::Nil),
        Value::Str(text) if text.is_empty() => Ok(Value::Nil),
        Value::Str(text) => cast_map_input(composite::decode_json(&text)?),
        value if composite::is_map(&value) => Ok(value),
        _ => Err(TypeError::Invalid),
    }
}

/// Generates a map with the declared fields, some of the optional ones missing.
pub(super) fn generate_map(declared: Option<Vec<FieldSpec<'_>>>) -> Option<Gen> {
    let generate = composite::generate_fields(declared)?;
    Some(Gen::new(move |rng| {
        let fields = generate(rng).into_iter();
        Value::map(fields.filter_map(|(name, value)| Some((name, value?))).collect())
    }))
}

impl Type for MapType {
    fn name(&self) -> Atom {
        atom!("Ash.Type.Map")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new(
                "preserve_nil_values?",
                ConstraintKind::Bool,
                "If set to true, nil values will be preserved both when storing and in the casted \
                 map. Otherwise, keys whose values are `nil` will be omitted.",
            )
            .default(false),
            composite::fields_constraint(
                "The types of the fields in the map, and their constraints. If constraints are \
                 specified, only those fields will be in the casted map.",
            ),
        ]
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        composite::init_fields(constraints)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        composite::is_map(value)
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        cast_map_input(value)
    }
    // Stored fields are in the embedded format, because data layers encode the map as JSON.
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        convert(value, constraints, api::cast_from_embedded)
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        convert(value, constraints, api::dump_to_embedded)
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let Some(fields) = composite::fields(constraints) else {
            return Ok(value);
        };
        let checked =
            composite::check_fields(&fields, |name| composite::fetch_field(&value, name))?;
        Ok(Value::map(checked.into_iter().collect()))
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        composite::storage_stability(composite::fields(constraints))
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        composite::referenced_types(constraints, atom!("fields"))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        generate_map(composite::fields(constraints))
    }
    fn can_load(&self, constraints: &Keyword) -> bool {
        composite::can_load_fields(composite::fields(constraints))
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &LoadStatement,
        constraints: &Keyword,
        context: &TypeLoadContext,
    ) -> Result<Vec<Value>> {
        let fields = composite::fields(constraints).unwrap_or_default();
        composite::load_fields(
            values,
            load,
            &fields,
            context,
            |value, name, _| composite::fetch_atom_field(value, name),
            |value, name, _, loaded| match value {
                Value::Map(map) => {
                    Arc::make_mut(map).put(name, loaded);
                }
                Value::Struct(value) => {
                    Arc::make_mut(value).fields.insert(name, loaded);
                }
                Value::Record(record) => {
                    Arc::make_mut(record).put(name, loaded);
                }
                _ => {}
            },
        )
    }
}
