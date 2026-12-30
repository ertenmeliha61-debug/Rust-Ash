use super::*;
use crate::generator::Gen;
use crate::types::Atomic;
use base64::Engine;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose};
use rand::Rng;

/// `:binary`: arbitrary bytes, always as a [`Value::Binary`]. Strings are valid input.
pub struct BinaryType;
/// `:url_encoded_binary`: like `:binary`, but input that is url safe Base64 is decoded.
pub struct UrlEncodedBinaryType;

const URL_SAFE: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);
/// Base64 with padding. Like Elixir, it does not care for the bits after the last byte.
pub(super) const STANDARD: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

fn to_binary(value: Value) -> TypeResult {
    match value {
        Value::Nil | Value::Binary(_) => Ok(value),
        Value::Str(text) => Ok(Value::binary(text.as_bytes())),
        _ => Err(TypeError::Invalid),
    }
}
fn random_bytes() -> Gen {
    Gen::new(|rng| {
        let mut bytes = vec![0; rng.random_range(0..32)];
        rng.fill(&mut bytes[..]);
        Value::binary(bytes)
    })
}

impl Type for BinaryType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Binary")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Binary
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Str(_) | Value::Binary(_))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_binary(value)
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_binary(value)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_binary(value)
    }
    /// Base64
    fn dump_to_embedded(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(match to_binary(value)? {
            Value::Binary(bytes) => STANDARD.encode(bytes).into(),
            nil => nil,
        })
    }
    fn cast_from_embedded(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Str(text) => match STANDARD.decode(text.as_bytes()) {
                Ok(bytes) => Ok(Value::binary(bytes)),
                Err(_) => Ok(Value::binary(text.as_bytes())),
            },
            value => to_binary(value),
        }
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(random_bytes())
    }
}

impl Type for UrlEncodedBinaryType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.UrlEncodedBinary")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Binary
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Str(_) | Value::Binary(_))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        let decoded = match &value {
            Value::Str(text) => URL_SAFE.decode(text.as_bytes()).ok(),
            Value::Binary(bytes) => URL_SAFE.decode(bytes).ok(),
            _ => None,
        };
        decoded.map_or_else(|| to_binary(value), |bytes| Ok(Value::binary(bytes)))
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_binary(value)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_binary(value)
    }
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        BinaryType.dump_to_embedded(value, constraints)
    }
    fn cast_from_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        BinaryType.cast_from_embedded(value, constraints)
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        let bytes = random_bytes();
        Some(Gen::new(move |rng| match bytes.generate(rng) {
            Value::Binary(bytes) if rng.random() => general_purpose::URL_SAFE.encode(bytes).into(),
            value => value,
        }))
    }
}
