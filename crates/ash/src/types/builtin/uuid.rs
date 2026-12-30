use super::*;
use crate::generator::Gen;
use crate::types::{Atomic, ConstraintKind, ConstraintSpec};
use crate::uuid as uuids;
use ::uuid::Uuid;

/// `:uuid`. UUIDs are lowercase strings with hyphens.
pub struct UuidType;
/// `:uuid_v7`: UUIDs that are ordered by the time they were generated at.
pub struct UuidV7Type;

fn from_bytes(bytes: &[u8]) -> Option<Uuid> {
    Uuid::from_slice(bytes).ok()
}
fn is_rfc_variant(uuid: &Uuid) -> bool {
    uuid.as_bytes()[8] >> 6 == 0b10
}
/// Casts text in the hyphenated format, and raw bytes that `accepts` allows.
fn cast(value: Value, accepts: impl Fn(&Uuid) -> bool) -> TypeResult {
    let text = match &value {
        Value::Nil => return Ok(value),
        Value::Str(text) => &**text,
        Value::CiString(text) => text.as_str(),
        Value::Binary(bytes) => {
            if let Some(uuid) =
                from_bytes(bytes).filter(|uuid| is_rfc_variant(uuid) && accepts(uuid))
            {
                return Ok(uuid.to_string().into());
            }
            std::str::from_utf8(bytes).map_err(|_| TypeError::Invalid)?
        }
        _ => return Err(TypeError::Invalid),
    };
    uuids::normalize(text.trim()).map(Value::from).ok_or(TypeError::Invalid)
}
/// Any 16 bytes are encoded.
fn encode_raw(value: &Value) -> Option<Value> {
    let bytes = match value {
        Value::Binary(bytes) => &**bytes,
        Value::Str(text) => text.as_bytes(),
        _ => return None,
    };
    from_bytes(bytes).map(|uuid| uuid.to_string().into())
}
fn to_raw(value: Value) -> TypeResult {
    match value {
        Value::Nil => Ok(value),
        Value::Str(text) => uuids::decode(&text).map(Value::binary).ok_or(TypeError::Invalid),
        _ => Err(TypeError::Invalid),
    }
}

impl Type for UuidType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.UUID")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Uuid
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        self.cast_input(value.clone(), constraints).is_ok()
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        cast(value, |uuid| matches!(uuid.get_version_num(), 1..=5 | 7))
    }
    fn coerce(&self, value: Value, constraints: &Keyword) -> TypeResult {
        encode_raw(&value).map_or_else(|| self.cast_input(value, constraints), Ok)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.coerce(value, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    /// The 16 bytes of the UUID.
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_raw(value)
    }
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(Gen::new(|_| uuids::generate().into()))
    }
}

impl Type for UuidV7Type {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.UUIDv7")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Uuid
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new(
                "strict?",
                ConstraintKind::Bool,
                "Requires the value to actually be a version 7 UUID. Without it, any well-formed \
                 UUID passes input casting and is stored as it is.",
            )
            .default(false),
        ]
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() || constraints.get_bool("strict?") != Some(true) {
            return Ok(value);
        }
        let is_v7 = value
            .as_str()
            .and_then(uuids::decode)
            .and_then(|bytes| from_bytes(&bytes))
            .is_some_and(|uuid| uuid.get_version_num() == 7 && is_rfc_variant(&uuid));
        if is_v7 { Ok(value) } else { Err("must be a version 7 UUID".into()) }
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        self.cast_input(value.clone(), constraints).is_ok()
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        cast(value, |uuid| match uuid.get_version_num() {
            7 => true,
            4 => crate::config::get().match_v4_uuids_in_uuid_v7,
            _ => false,
        })
    }
    fn coerce(&self, value: Value, constraints: &Keyword) -> TypeResult {
        encode_raw(&value).map_or_else(|| self.cast_input(value, constraints), Ok)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.coerce(value, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    /// The 16 bytes of the UUID.
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Binary(bytes) if bytes.len() == 16 => Ok(value),
            Value::Str(text) if text.len() == 16 => Ok(value),
            _ => to_raw(value),
        }
    }
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(Gen::new(|_| uuids::generate_v7().into()))
    }
}
