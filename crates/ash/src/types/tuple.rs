//! Tuples (`Ash.Type.Tuple`).

use super::composite::{self, FieldSpec};
use super::{
    AsType, ConstraintSpec, StorageStability, StorageType, Type, TypeLoadContext, TypeRef,
    TypeResult, api,
};
use crate::error::{Result, TypeError};
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::load::LoadStatement;
use crate::{Atom, Keyword, Value, atom};
use std::sync::Arc;

/// `:tuple`: a tuple whose elements are declared by the `fields` constraint, stored as a map from
/// field names to elements.
pub struct TupleType;

impl AsType for TupleType {
    fn type_ref() -> TypeRef {
        TypeRef::new(&TupleType)
    }
}

fn fields(constraints: &Keyword) -> Vec<FieldSpec<'_>> {
    composite::fields(constraints).unwrap_or_default()
}
fn position(fields: &[FieldSpec<'_>], name: Atom) -> usize {
    fields.iter().position(|field| field.name == name).unwrap_or(usize::MAX)
}
fn check_size(elements: &[Value], fields: &[FieldSpec<'_>]) -> TypeResult<()> {
    if elements.len() == fields.len() {
        return Ok(());
    }
    let vars =
        Keyword::new().with("expected_length", fields.len()).with("value_length", elements.len());
    Err(TypeError::detail(
        error_message("Expected %{expected_length} elements, got %{value_length}"),
        vars,
    ))
}

impl Type for TupleType {
    fn name(&self) -> Atom {
        atom!("Ash.Type.Tuple")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(TypeRef::new(&super::map::MapType))
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            composite::fields_constraint(
                "The types of the fields in the tuple, and their constraints. This type is stored \
                 as a map under the hood, keyed by the field name, and is represented in memory as \
                 a tuple.",
            )
            .required(),
        ]
    }
    fn init(&self, mut constraints: Keyword) -> TypeResult<Keyword> {
        if constraints.fetch(atom!("fields")).is_nil() {
            constraints.put(atom!("fields"), Keyword::new());
        }
        composite::init_fields(constraints)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Tuple(_))
    }
    /// Accepts tuples, and maps with the field names as keys, the only shape that JSON can have.
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil => Ok(value),
            Value::Tuple(elements) => {
                check_size(elements, &fields(constraints))?;
                Ok(value)
            }
            Value::Map(map) => Ok(Value::tuple(
                fields(constraints)
                    .iter()
                    .map(|field| map.get_name(field.name).cloned().unwrap_or(Value::Nil)),
            )),
            _ => Err(TypeError::Invalid),
        }
    }
    // Stored fields are in the embedded format, because data layers encode the map as JSON.
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        if !composite::is_map(&value) {
            return Err(TypeError::Invalid);
        }
        let cast = composite::convert_fields(
            &fields(constraints),
            |name| composite::fetch_field(&value, name),
            api::cast_from_embedded,
        )?;
        // Missing fields become `nil`, so that the others keep their positions.
        Ok(Value::tuple(cast.into_iter().map(|(_, value)| value.unwrap_or(Value::Nil))))
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let elements = match &value {
            Value::Nil => return Ok(value),
            Value::Tuple(elements) => elements,
            _ => return Err(TypeError::Invalid),
        };
        let fields = fields(constraints);
        if elements.len() != fields.len() {
            return Err(TypeError::Invalid);
        }
        let dumped = composite::convert_fields(
            &fields,
            |name| elements.get(position(&fields, name)).cloned(),
            api::dump_to_embedded,
        )?;
        let present = dumped.into_iter().filter_map(|(name, value)| Some((name, value?)));
        Ok(Value::map(present.collect()))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let elements = match &value {
            Value::Nil => return Ok(value),
            Value::Tuple(elements) => elements,
            _ => return Err(TypeError::Invalid),
        };
        let fields = fields(constraints);
        check_size(elements, &fields)?;
        let checked = composite::check_fields(&fields, |name| {
            elements.get(position(&fields, name)).cloned()
        })?;
        Ok(Value::tuple(checked.into_iter().map(|(_, value)| value)))
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        composite::storage_stability(composite::fields(constraints))
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        composite::referenced_types(constraints, atom!("fields"))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let generate = composite::generate_fields(composite::fields(constraints))?;
        Some(Gen::new(move |rng| {
            Value::tuple(generate(rng).into_iter().map(|(_, value)| value.unwrap_or(Value::Nil)))
        }))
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
        composite::load_fields(
            values,
            load,
            &fields(constraints),
            context,
            |value, _, index| value.as_tuple()?.get(index).cloned(),
            |value, _, index, loaded| {
                if let Value::Tuple(elements) = value {
                    Arc::make_mut(elements)[index] = loaded;
                }
            },
        )
    }
}
