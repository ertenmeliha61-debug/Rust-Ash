use super::encrypted::{
    encode_inner, from_base64, init_inner, inner, inner_reference, inner_type_specs, same,
    stored_bytes, to_base64,
};
use super::*;
use crate::error::AshError;
use crate::generator::Gen;
use crate::types::{self, ConstraintKind, ConstraintSpec};
use crate::value::{FunctionValue, Hmac};
use ::hmac::Mac;
use sha2::{Sha256, Sha384, Sha512};
use std::cmp::Ordering;

/// `:hmac`: a value that is stored as its keyed hash, so that encrypted values can be looked up.
///
/// ```
/// use ash::prelude::*;
/// use ash::types::builtin::{HmacKey, hmac_key};
///
/// const KEY: [u8; 32] = [7; 32]; // read it from the environment
///
/// resource! {
///     pub Person, domain: Registry, data_layer: Ets;
///     attributes {
///         uuid_primary_key :id
///         attribute :ssn_lookup, :hmac {
///             constraints key: hmac_key("my_app.hmac_key", || HmacKey::sha256(KEY))
///             sensitive? true
///             public? true
///         }
///     }
///     actions { defaults [:read, create: :*] }
/// }
/// # domain! { pub Registry; resources { resource Person } }
///
/// # fn main() -> ash::Result<()> {
/// ash::create_input(Person, map! { ssn_lookup: "123-45" }, ())?;
/// let found = ash::read_one(Query::new(Person).filter(expr!(ssn_lookup == "123-45")), ())?;
/// assert!(found.is_some());
/// # Ok(())
/// # }
/// ```
///
/// The attribute holds the original value until the record is saved, and an [`Hmac`] after that.
/// Filters compare it with plain values. The hashes are the ones of `Ecto.HMAC`, so Elixir programs
/// with the same key can look them up, too. Hashes only match when equal values have equal bytes, so
/// use an inner type that normalizes its input where needed.
pub struct HmacType;

/// The key for the `:hmac` type.
#[derive(Clone)]
pub struct HmacKey {
    pub algorithm: HmacAlgorithm,
    pub key: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HmacAlgorithm {
    Sha256,
    Sha384,
    Sha512,
}
impl HmacAlgorithm {
    /// The size of the hashes in bytes.
    pub fn size(&self) -> usize {
        match self {
            HmacAlgorithm::Sha256 => 32,
            HmacAlgorithm::Sha384 => 48,
            HmacAlgorithm::Sha512 => 64,
        }
    }
}
/// What is hashed before every value, so that a hash never equals one that something else calculated
/// with the same key.
const PREFIX: &[u8] = b"Ecto.HMAC";

impl HmacKey {
    /// Panics when the key is shorter than the hashes of the algorithm.
    pub fn new(algorithm: HmacAlgorithm, key: impl Into<Vec<u8>>) -> Self {
        let (key, size) = (key.into(), algorithm.size());
        assert!(key.len() >= size, "a key for {algorithm:?} must have at least {size} bytes");
        HmacKey { algorithm, key }
    }
    /// A key for [`HmacAlgorithm::Sha256`], with at least 32 bytes.
    pub fn sha256(key: impl Into<Vec<u8>>) -> Self {
        HmacKey::new(HmacAlgorithm::Sha256, key)
    }
    /// The hash of a value, the same one as `Ecto.HMAC` calculates.
    pub fn hash(&self, value: &[u8]) -> Vec<u8> {
        macro_rules! hash {
            ($algorithm:ty) => {{
                let mut mac = <::hmac::Hmac<$algorithm> as Mac>::new_from_slice(&self.key)
                    .expect("keys can have any size");
                mac.update(PREFIX);
                mac.update(value);
                mac.finalize().into_bytes().to_vec()
            }};
        }
        match self.algorithm {
            HmacAlgorithm::Sha256 => hash!(Sha256),
            HmacAlgorithm::Sha384 => hash!(Sha384),
            HmacAlgorithm::Sha512 => hash!(Sha512),
        }
    }
}
impl std::fmt::Debug for HmacKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#HmacKey<{:?}, ...>", self.algorithm)
    }
}
/// The value for the `key` constraint. The function is called each time a value is hashed, so it
/// must be cheap. Types with the same `name` are taken to use the same key.
pub fn hmac_key(name: &str, key: impl Fn() -> HmacKey + Send + Sync + 'static) -> Value {
    FunctionValue::new(name, 0, move |_| Ok(Value::opaque(key()))).into()
}
fn key(constraints: &Keyword) -> TypeResult<HmacKey> {
    let key = match constraints.get("key") {
        Some(Value::Function(key)) => key.call(&[])?,
        _ => return Err("the `key` constraint is missing".into()),
    };
    match &key {
        Value::Opaque(key) => key.downcast_ref::<HmacKey>().cloned(),
        _ => None,
    }
    .ok_or_else(|| TypeError::message("the `key` constraint must be created with `hmac_key`"))
}

impl Hmac {
    /// Compares with another hash, or with a plain value, which is hashed first. Values that can
    /// not be hashed are less than any hash. Hashes that were calculated with another key or inner
    /// type can not be compared.
    pub fn compare(&self, other: &Value) -> crate::Result<Ordering> {
        if let Value::Hmac(other) = other {
            return if same(&self.constraints, &other.constraints, "key") {
                Ok(self.hash.cmp(&other.hash))
            } else {
                Err(AshError::unknown(
                    "cannot compare hashes that were calculated with another key, inner type, or \
                     inner constraints",
                ))
            };
        }
        let hash = HmacType
            .cast_input(other.clone(), &self.constraints)
            .and_then(|value| HmacType.dump_to_native(value, &self.constraints));
        Ok(match hash {
            Ok(Value::Binary(hash)) => self.hash[..].cmp(&hash),
            _ => Ordering::Greater,
        })
    }
}

impl Type for HmacType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.HMAC")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Binary
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let mut specs = vec![
            ConstraintSpec::new(
                "key",
                ConstraintKind::Function,
                "The hash algorithm and the key, see `hmac_key`.",
            )
            .required(),
        ];
        specs.extend(inner_type_specs("hash"));
        specs
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        init_inner(constraints)
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        inner_reference(constraints)
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        let (type_, constraints) = inner(constraints);
        matches!(value, Value::Hmac(_)) || types::matches_type(&type_, value, &constraints)
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil => Ok(value),
            Value::Hmac(hmac) if same(&hmac.constraints, constraints, "key") => Ok(value),
            Value::Hmac(_) => {
                Err("the hash was calculated with another key, inner type, or inner constraints"
                    .into())
            }
            _ => {
                let (type_, constraints) = inner(constraints);
                types::cast_input(&type_, value, &constraints)
            }
        }
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if matches!(value, Value::Nil | Value::Hmac(_)) {
            return Ok(value);
        }
        let (type_, constraints) = inner(constraints);
        types::apply_constraints(&type_, value, &constraints)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        Ok(Hmac { hash: stored_bytes(&value)?, constraints: constraints.clone() }.into())
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(value),
            Value::Hmac(hmac) => Ok(Value::binary(hmac.hash.clone())),
            value => {
                let binary = encode_inner(value, constraints)?;
                Ok(Value::binary(key(constraints)?.hash(&binary)))
            }
        }
    }
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.dump_to_native(value, constraints).map(to_base64)
    }
    fn cast_from_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        self.cast_stored(from_base64(&value)?, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    /// A plain value equals its hash.
    fn equal(&self, left: &Value, right: &Value, _constraints: &Keyword) -> bool {
        match (left, right) {
            (Value::Hmac(left), Value::Hmac(right)) => left.hash == right.hash,
            (Value::Hmac(hmac), value) | (value, Value::Hmac(hmac)) if !value.is_nil() => {
                hmac.compare(value).is_ok_and(Ordering::is_eq)
            }
            _ => left.loose_eq(right),
        }
    }
    fn simple_equality(&self) -> bool {
        false
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let (type_, constraints) = inner(constraints);
        types::generator(&type_, &constraints)
    }
}
