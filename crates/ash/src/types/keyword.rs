//! Keyword lists (`Ash.Type.Keyword`).

use super::composite::{self, as_keyword};
use super::{
    AsType, ConstraintSpec, StorageStability, StorageType, Type, TypeLoadContext, TypeRef,
    TypeResult, api,
};
use crate::error::{Result, TypeError};
use crate::generator::Gen;
use crate::load::LoadStatement;
use crate::{Atom, Keyword, Map, Value, atom};
use std::sync::Arc;

/// `:keyword`: a keyword list with declared fields, stored as a map.
pub struct KeywordType;

impl AsType for KeywordType {
    fn type_ref() -> TypeRef {
        TypeRef::new(&KeywordType)
    }
}

/// Picks the declared fields out of a map, without casting them.
fn from_map(value: &Value, constraints: &Keyword) -> Keyword {
    composite::fields(constraints)
        .unwrap_or_default()
        .iter()
        .filter_map(|field| Some((field.name, composite::fetch_field(value, field.name)?)))
        .collect()
}

impl Type for KeywordType {
    fn name(&self) -> Atom {
        atom!("Ash.Type.Keyword")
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
                "The types of the fields in the keyword, and their constraints. Only those fields \
                 will be in the casted keyword.",
            )
            .required(),
        ]
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        composite::init_fields(constraints)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        as_keyword(value).is_some()
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(Value::Nil),
            Value::Str(text) if text.is_empty() => Ok(Value::Nil),
            Value::Str(text) => self.cast_input(composite::decode_json(&text)?, constraints),
            // Field values are cast by `apply_constraints`. They must not be cast like stored
            // values, because this is untrusted input.
            value if composite::is_map(&value) => Ok(from_map(&value, constraints).into()),
            value => {
                let keyword = as_keyword(&value).ok_or(TypeError::Invalid)?;
                let fields = composite::fields(constraints).unwrap_or_default();
                let declared = |name: Atom| fields.iter().any(|field| field.name == name);
                Ok(keyword
                    .iter()
                    .filter(|(name, _)| declared(*name))
                    .map(|(name, value)| (*name, value.clone()))
                    .collect::<Keyword>()
                    .into())
            }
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
        let Some(fields) = composite::fields(constraints) else {
            return Ok(Keyword::new().into());
        };
        let cast = composite::convert_fields(
            &fields,
            |name| composite::fetch_field(&value, name),
            api::cast_from_embedded,
        )?;
        let present = cast.into_iter().filter_map(|(name, value)| Some((name, value?)));
        Ok(present.collect::<Keyword>().into())
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let keyword = as_keyword(&value);
        if keyword.is_none() && !composite::is_map(&value) {
            return Err(TypeError::Invalid);
        }
        let Some(fields) = composite::fields(constraints) else {
            return Ok(match keyword {
                Some(keyword) => Map::from(keyword.into_owned()).into(),
                None => value,
            });
        };
        let dumped = composite::convert_fields(
            &fields,
            |name| match &keyword {
                Some(keyword) => keyword.get(name).cloned(),
                None => composite::fetch_field(&value, name),
            },
            api::dump_to_embedded,
        )?;
        let present = dumped.into_iter().filter_map(|(name, value)| Some((name, value?)));
        Ok(Value::map(present.collect()))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let (Some(fields), false) = (composite::fields(constraints), value.is_nil()) else {
            return Ok(value);
        };
        let keyword = as_keyword(&value).ok_or(TypeError::Invalid)?;
        let checked = composite::check_fields(&fields, |name| keyword.get(name).cloned())?;
        Ok(Keyword(checked).into())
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
            let fields = generate(rng).into_iter();
            fields.filter_map(|(name, value)| Some((name, value?))).collect::<Keyword>().into()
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
        let fields = composite::fields(constraints).unwrap_or_default();
        composite::load_fields(
            values,
            load,
            &fields,
            context,
            |value, name, _| as_keyword(value)?.get(name).cloned(),
            |value, name, _, loaded| {
                if let Value::Keyword(keyword) = value {
                    Arc::make_mut(keyword).put(name, loaded);
                }
            },
        )
    }
}
