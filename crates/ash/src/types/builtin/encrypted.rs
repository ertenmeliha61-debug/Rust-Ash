use super::binary::STANDARD;
use super::*;
use crate::generator::Gen;
use crate::types::{self, ConstraintKind, ConstraintSpec, StorageStability, constraints};
use crate::value::{Encrypted, FunctionValue};
use ::hmac::{Hmac, Mac};
use aes_gcm::aead::{Aead, AeadCore, KeyInit, Nonce, Payload};
use aes_gcm::aes::{Aes128, Aes192, Aes256};
use aes_gcm::{Aes128Gcm, Aes256Gcm, AesGcm};
use base64::Engine;
use ccm::Ccm;
use ccm::consts::{U12, U16};
use chacha20poly1305::ChaCha20Poly1305;
use rand::RngCore;
use sha2::Sha256;

/// `:encrypted`: a value that is encrypted before it is written to the data layer.
///
/// ```
/// use ash::prelude::*;
/// use ash::types::builtin::{EncryptionKey, encryption_keys};
///
/// const KEY: [u8; 32] = [7; 32]; // read it from the environment
///
/// resource! {
///     pub Person, domain: Registry, data_layer: Ets;
///     attributes {
///         uuid_primary_key :id
///         attribute :ssn, :encrypted {
///             constraints keys: encryption_keys("my_app.keys", || vec![EncryptionKey::aes_256("v1", KEY)])
///             sensitive? true
///             public? true
///         }
///     }
///     actions { defaults [:read, create: :*] }
/// }
/// # domain! { pub Registry; resources { resource Person } }
///
/// # fn main() -> ash::Result<()> {
/// ash::create_input(Person, map! { ssn: "123-45" }, ())?;
/// let person = ash::read_one(Person, ())?.unwrap();
/// assert_eq!(person["ssn"], "123-45".into());
/// # Ok(())
/// # }
/// ```
///
/// Encrypting a value twice gives different results, so the data layer can only check encrypted
/// attributes for `nil`; everything else happens in memory. Store an `:hmac` of the value in another
/// attribute to look it up. A ciphertext is not bound to a record or a column, so use different keys
/// for columns whose values must not be interchangeable.
///
/// The stored values have the format of `Ecto.Encrypted`, so that Elixir programs with the same keys
/// can read them, and the other way round. Every value is encrypted with a key of its own, which is
/// derived from the configured one and a random salt.
pub struct EncryptedType;

/// A key for the `:encrypted` type.
#[derive(Clone)]
pub struct EncryptionKey {
    /// Identifies the key, in 1 to 255 bytes. It is stored next to the ciphertext.
    pub tag: String,
    pub cipher: Cipher,
    pub key: Vec<u8>,
}
/// The cipher of an [`EncryptionKey`], which is not stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    Aes128Gcm,
    Aes192Gcm,
    Aes256Gcm,
    Aes128Ccm,
    Aes192Ccm,
    Aes256Ccm,
    ChaCha20Poly1305,
}
impl Cipher {
    /// The size of keys in bytes.
    pub fn key_length(&self) -> usize {
        match self {
            Cipher::Aes128Gcm | Cipher::Aes128Ccm => 16,
            Cipher::Aes192Gcm | Cipher::Aes192Ccm => 24,
            Cipher::Aes256Gcm | Cipher::Aes256Ccm | Cipher::ChaCha20Poly1305 => 32,
        }
    }
}
impl EncryptionKey {
    /// Panics when the key does not have the size that the cipher needs, or when the tag is empty or
    /// longer than 255 bytes.
    pub fn new(tag: impl Into<String>, cipher: Cipher, key: impl Into<Vec<u8>>) -> Self {
        let (tag, key, size) = (tag.into(), key.into(), cipher.key_length());
        assert_eq!(key.len(), size, "a key for {cipher:?} must have {size} bytes");
        assert!((1..=255).contains(&tag.len()), "the tag of a key must have 1 to 255 bytes");
        EncryptionKey { tag, cipher, key }
    }
    /// A key for [`Cipher::Aes256Gcm`], with 32 bytes. See [`EncryptionKey::new`].
    pub fn aes_256(tag: impl Into<String>, key: impl Into<Vec<u8>>) -> Self {
        Self::new(tag, Cipher::Aes256Gcm, key)
    }
    /// A key for [`Cipher::Aes128Gcm`], with 16 bytes. See [`EncryptionKey::new`].
    pub fn aes_128(tag: impl Into<String>, key: impl Into<Vec<u8>>) -> Self {
        Self::new(tag, Cipher::Aes128Gcm, key)
    }
}
impl std::fmt::Debug for EncryptionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#EncryptionKey<{:?}, ...>", self.tag)
    }
}

/// The value for the `keys` constraint. The first key encrypts values, and all of them can decrypt,
/// so keys are rotated by adding a new one at the front.
///
/// The function is called each time a value is encrypted or decrypted, so it must be cheap. Types
/// with the same `name` are taken to use the same keys.
pub fn encryption_keys(
    name: &str,
    keys: impl Fn() -> Vec<EncryptionKey> + Send + Sync + 'static,
) -> Value {
    FunctionValue::new(name, 0, move |_| Ok(Value::opaque(keys()))).into()
}
/// The value for the `read_compatibility` constraint: decrypts stored values that are in another
/// format. It gets the stored bytes and the constraints. Values are always written in the format of
/// this type, so reading and writing them again migrates them.
pub fn read_compatibility(
    name: &str,
    decrypt: impl Fn(&[u8], &Keyword) -> Option<Value> + Send + Sync + 'static,
) -> Value {
    FunctionValue::new(name, 2, move |args| match args {
        [Value::Binary(stored), Value::Keyword(constraints)] => {
            match decrypt(stored, constraints) {
                Some(value) => Ok(value),
                None => Err("the value can not be decrypted".into()),
            }
        }
        _ => Err("expected a binary and constraints".into()),
    })
    .into()
}

const FORMAT: u8 = 1;
const SALT_SIZE: usize = 12;
/// The size of the nonce of every supported cipher.
const NONCE_SIZE: usize = 12;

/// The start of a stored value: the version of the format, and the tag of the key. It is
/// authenticated together with the value. After it come the salt, the nonce, and the ciphertext with
/// the authentication tag.
fn header(tag: &str) -> Vec<u8> {
    let mut out = vec![FORMAT, tag.len() as u8];
    out.extend(tag.as_bytes());
    out
}
/// Splits a stored value into the header, the tag of the key, and the rest.
fn split_header(stored: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let [FORMAT, size, ..] = stored else { return None };
    let (header, rest) = stored.split_at_checked(2 + usize::from(*size))?;
    Some((header, &header[2..], rest))
}
/// The key for a single value.
fn derive_key(key: &EncryptionKey, salt: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key.key).expect("keys can have any size");
    mac.update(b"Ecto.Encrypted");
    mac.update(salt);
    let mut derived = mac.finalize().into_bytes().to_vec();
    derived.truncate(key.key.len());
    derived
}

type Run = fn(&[u8], &[u8], Payload<'_, '_>) -> Option<Vec<u8>>;
fn seal<C>(key: &[u8], nonce: &[u8], payload: Payload<'_, '_>) -> Option<Vec<u8>>
where
    C: Aead + AeadCore + KeyInit,
{
    C::new_from_slice(key).ok()?.encrypt(Nonce::<C>::from_slice(nonce), payload).ok()
}
fn open<C>(key: &[u8], nonce: &[u8], payload: Payload<'_, '_>) -> Option<Vec<u8>>
where
    C: Aead + AeadCore + KeyInit,
{
    C::new_from_slice(key).ok()?.decrypt(Nonce::<C>::from_slice(nonce), payload).ok()
}
impl Cipher {
    /// How to encrypt and decrypt.
    fn functions(self) -> (Run, Run) {
        fn both<C: Aead + AeadCore + KeyInit>() -> (Run, Run) {
            (seal::<C>, open::<C>)
        }
        match self {
            Cipher::Aes128Gcm => both::<Aes128Gcm>(),
            Cipher::Aes192Gcm => both::<AesGcm<Aes192, U12>>(),
            Cipher::Aes256Gcm => both::<Aes256Gcm>(),
            Cipher::Aes128Ccm => both::<Ccm<Aes128, U16, U12>>(),
            Cipher::Aes192Ccm => both::<Ccm<Aes192, U16, U12>>(),
            Cipher::Aes256Ccm => both::<Ccm<Aes256, U16, U12>>(),
            Cipher::ChaCha20Poly1305 => both::<ChaCha20Poly1305>(),
        }
    }
}
fn encrypt(key: &EncryptionKey, value: &[u8]) -> TypeResult<Vec<u8>> {
    let mut random = [0; SALT_SIZE + NONCE_SIZE];
    rand::rng().fill_bytes(&mut random);
    let (salt, nonce) = random.split_at(SALT_SIZE);
    let mut out = header(&key.tag);
    let (seal, _) = key.cipher.functions();
    let sealed = seal(&derive_key(key, salt), nonce, Payload { msg: value, aad: &out });
    out.extend(random);
    out.extend(sealed.ok_or(TypeError::Invalid)?);
    Ok(out)
}
fn decrypt(keys: &[EncryptionKey], stored: &[u8]) -> Option<Vec<u8>> {
    let (header, tag, rest) = split_header(stored)?;
    let (salt, rest) = rest.split_at_checked(SALT_SIZE)?;
    let (nonce, sealed) = rest.split_at_checked(NONCE_SIZE)?;
    let key = keys.iter().find(|key| key.tag.as_bytes() == tag)?;
    let (_, open) = key.cipher.functions();
    open(&derive_key(key, salt), nonce, Payload { msg: sealed, aad: header })
}

fn keys(constraints: &Keyword) -> TypeResult<Vec<EncryptionKey>> {
    let keys = match constraints.get("keys") {
        Some(Value::Function(keys)) => keys.call(&[])?,
        _ => return Err("the `keys` constraint is missing".into()),
    };
    match keys {
        Value::Opaque(keys) if keys.downcast_ref::<Vec<EncryptionKey>>().is_some() => {
            Ok(keys.downcast_ref::<Vec<EncryptionKey>>().cloned().unwrap_or_default())
        }
        _ => Err("the `keys` constraint must be created with `encryption_keys`".into()),
    }
}
fn decrypts(constraints: &Keyword) -> bool {
    constraints.get_bool("decrypt?").unwrap_or(true)
}
/// Decrypts a stored value, and casts it with the inner type.
fn decrypt_stored(ciphertext: &[u8], constraints: &Keyword) -> TypeResult {
    if let Some(binary) = decrypt(&keys(constraints)?, ciphertext) {
        return decode_inner(binary, constraints);
    }
    match constraints.get("read_compatibility") {
        Some(Value::Function(read)) => {
            let args = [Value::binary(ciphertext), constraints.into()];
            read.call(&args).map_err(|_| TypeError::Invalid)
        }
        _ => Err(TypeError::Invalid),
    }
}

impl Encrypted {
    /// Decrypts the value. Fails when it was changed, or when none of the keys fit.
    pub fn decrypt(&self) -> TypeResult {
        decrypt_stored(&self.ciphertext, &self.constraints)
    }
}

// The inner type, shared with `:hmac`.

pub(super) fn inner_type_specs(verb: &str) -> Vec<ConstraintSpec> {
    let doc = match verb {
        "hash" => {
            "The type of the values to hash. If the inner type stores strings or binaries, its \
             native value is hashed. Otherwise, the JSON of its embedded value is hashed."
        }
        _ => {
            "The type of the values to encrypt. If the inner type stores strings or binaries, its \
             native value is encrypted. Otherwise, the JSON of its embedded value is encrypted."
        }
    };
    vec![
        ConstraintSpec::new("inner_type", ConstraintKind::Type, doc).default(Value::atom("string")),
        ConstraintSpec::new(
            "inner_constraints",
            ConstraintKind::KeywordList,
            "The constraints of `inner_type`.",
        )
        .default(Keyword::new()),
    ]
}
pub(super) fn init_inner(mut constraints: Keyword) -> TypeResult<Keyword> {
    let (type_, of_inner) = inner(&constraints);
    let of_inner = types::init(&type_, of_inner)?;
    constraints.put_first("inner_type", type_).put_first("inner_constraints", of_inner);
    Ok(constraints)
}
pub(super) fn inner(constraints: &Keyword) -> (TypeRef, Keyword) {
    let type_ = constraints.get("inner_type").and_then(constraints::type_from_value);
    (
        type_.unwrap_or_else(StringType::type_ref),
        constraints.get_keyword("inner_constraints").cloned().unwrap_or_default(),
    )
}
pub(super) fn inner_reference(constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
    let (type_, constraints) = inner(constraints);
    vec![(type_, constraints, Value::atom("inner_type"))]
}
/// Whether two types have the same keys and inner type.
pub(super) fn same(left: &Keyword, right: &Keyword, key: &str) -> bool {
    left.get(key) == right.get(key) && inner(left) == inner(right)
}
/// The native value is used when it consists of bytes.
fn is_native(type_: &TypeRef, constraints: &Keyword) -> bool {
    matches!(types::storage_type(type_, constraints), StorageType::String | StorageType::Binary)
}
/// The bytes of a value of the inner type. `None` for `nil`.
pub(super) fn encode_inner(value: Value, constraints: &Keyword) -> TypeResult<Vec<u8>> {
    let (type_, constraints) = inner(constraints);
    if !is_native(&type_, &constraints) {
        let embedded = types::dump_to_embedded(&type_, value, &constraints)?;
        return embedded.to_jason().ok_or(TypeError::Invalid);
    }
    match types::dump_to_native(&type_, value, &constraints)? {
        Value::Str(text) => Ok(text.as_bytes().to_vec()),
        Value::Binary(bytes) => Ok(bytes.to_vec()),
        _ => Err(TypeError::Invalid),
    }
}
fn decode_inner(binary: Vec<u8>, constraints: &Keyword) -> TypeResult {
    let (type_, constraints) = inner(constraints);
    if !is_native(&type_, &constraints) {
        let embedded: Value = serde_json::from_slice(&binary).map_err(|_| TypeError::Invalid)?;
        return types::cast_from_embedded(&type_, embedded, &constraints);
    }
    let is_text = types::storage_type(&type_, &constraints) == StorageType::String;
    let value = match String::from_utf8(binary) {
        Ok(text) if is_text => text.into(),
        Ok(text) => Value::binary(text),
        Err(error) => Value::binary(error.into_bytes()),
    };
    types::cast_stored(&type_, value, &constraints)
}
/// Bytes from a data layer.
pub(super) fn stored_bytes(value: &Value) -> TypeResult<Vec<u8>> {
    match value {
        Value::Binary(bytes) => Ok(bytes.to_vec()),
        Value::Str(text) => Ok(text.as_bytes().to_vec()),
        _ => Err(TypeError::Invalid),
    }
}
/// Embedded values are stored as JSON, so bytes are Base64 encoded.
pub(super) fn to_base64(value: Value) -> Value {
    match value {
        Value::Binary(bytes) => STANDARD.encode(bytes).into(),
        nil => nil,
    }
}
pub(super) fn from_base64(value: &Value) -> TypeResult<Value> {
    let Value::Str(text) = value else { return Err(TypeError::Invalid) };
    STANDARD.decode(text.as_bytes()).map(Value::binary).map_err(|_| TypeError::Invalid)
}

impl Type for EncryptedType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Encrypted")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Binary
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let mut specs = vec![
            ConstraintSpec::new(
                "keys",
                ConstraintKind::Function,
                "The keys, see `encryption_keys`. The first key encrypts values. All keys can \
                 decrypt values.",
            )
            .required(),
        ];
        specs.extend(inner_type_specs("encrypt"));
        specs.extend([
            ConstraintSpec::new(
                "decrypt?",
                ConstraintKind::Bool,
                "Whether to decrypt values read from the data layer. If `false`, the attribute \
                 holds an `Encrypted`, which `Encrypted::decrypt` decrypts.",
            )
            .default(true),
            ConstraintSpec::new(
                "read_compatibility",
                ConstraintKind::Function,
                "Decrypts stored values that are in another format, see `read_compatibility`.",
            ),
        ]);
        specs
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        init_inner(constraints)
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        if decrypts(constraints) { StorageStability::Runtime } else { StorageStability::Opaque }
    }
    fn acts_as(&self, constraints: &Keyword) -> Option<TypeRef> {
        decrypts(constraints).then(|| inner(constraints).0)
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        inner_reference(constraints)
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        let (type_, constraints) = inner(constraints);
        matches!(value, Value::Encrypted(_)) || types::matches_type(&type_, value, &constraints)
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil => Ok(value),
            Value::Encrypted(encrypted) if same(&encrypted.constraints, constraints, "keys") => {
                Ok(value)
            }
            Value::Encrypted(_) => {
                Err("the value was encrypted with other keys, inner type, or inner constraints"
                    .into())
            }
            _ => {
                let (type_, constraints) = inner(constraints);
                types::cast_input(&type_, value, &constraints)
            }
        }
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if matches!(value, Value::Nil | Value::Encrypted(_)) {
            return Ok(value);
        }
        let (type_, constraints) = inner(constraints);
        types::apply_constraints(&type_, value, &constraints)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let ciphertext = stored_bytes(&value)?;
        if decrypts(constraints) {
            decrypt_stored(&ciphertext, constraints)
        } else {
            Ok(Encrypted { ciphertext, constraints: constraints.clone() }.into())
        }
    }
    /// Encrypts the value. An [`Encrypted`] is kept as it is when the first key encrypted it, and
    /// encrypted again otherwise.
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let keys = keys(constraints)?;
        let first = keys.first().ok_or_else(|| TypeError::message("there are no keys"))?;
        let value = match value {
            Value::Encrypted(encrypted) => {
                let tag = split_header(&encrypted.ciphertext).map(|(_, tag, _)| tag);
                if tag == Some(first.tag.as_bytes()) {
                    return Ok(Value::binary(encrypted.ciphertext.clone()));
                }
                decrypt_stored(&encrypted.ciphertext, constraints)?
            }
            value => value,
        };
        encrypt(first, &encode_inner(value, constraints)?).map(Value::binary)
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
    fn handles_change(&self) -> bool {
        true
    }
    fn handle_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        if matches!(old, Value::Encrypted(_)) || matches!(new, Value::Encrypted(_)) {
            return Ok(new);
        }
        let (type_, constraints) = inner(constraints);
        types::handle_change(&type_, old, new, &constraints)
    }
    fn prepare_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        if matches!(old, Value::Encrypted(_)) || matches!(new, Value::Encrypted(_)) {
            return Ok(new);
        }
        let (type_, constraints) = inner(constraints);
        types::prepare_change(&type_, old, new, &constraints)
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let (type_, constraints) = inner(constraints);
        types::generator(&type_, &constraints)
    }
}
