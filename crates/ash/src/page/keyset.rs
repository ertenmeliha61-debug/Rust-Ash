//! Keyset pagination: opaque cursors that hold the sort values of a record.
//!
//! Without a signing secret, a keyset is JSON, so it can be read and changed by the client. It
//! only holds values of types that can be cast from untrusted input, and never of private fields:
//! a keyset that would have to contain one refers to its record by primary key instead. With
//! [`keyset_signing_secret`](crate::config::Config::keyset_signing_secret), keysets are encrypted,
//! and can hold the values of any field.
//!
//! An encrypted keyset is only valid for the resource, the read action, the sort and the tenant that it
//! was made for, see `binding.rs`. Otherwise a client could use the one of a sort by a hidden field in a sort by a
//! field that it can write, and find the hidden value with a few pages.
//!
//! When the records of a page are sorted by a field that may be hidden from the actor, a changed
//! keyset would tell which of the hidden values come after the ones in the keyset. So its values only
//! count as far as other records show them, see [`filter`].

use super::binding::Binding;
use super::codec;
use crate::actions::read::{
    CalcScope, add_calc_context_to_query, check_opts, handle_multitenancy, run_authorize_results,
};
use crate::authorizer::FieldAccess;
use crate::can::{CanOutcome, can_outcome};
use crate::expr::{Ref, RefField};
use crate::filter::{HydrateContext, hydrate_refs, list_refs};
use crate::load::{LoadItem, LoadStatement};
use crate::query::{DataLayerQueryOpts, QueryCalculation};
use crate::resource::calculation::builtins::Expression;
use crate::resource::info::Field;
use crate::sort::{Sort, SortItem, SortOrder};
use crate::{
    AshError, Atom, ErrorKind, Expr, Keyword, Loadable, Map, Opts, Query, Record, Resource, Result,
    TypeRef, Value, atom,
};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use hmac::{Hmac, Mac};
use parking_lot::RwLock;
use rand::RngCore;
use sha2::Sha256;
use std::sync::Arc;

/// Nobody minds bits after the last byte, like in Elixir.
const STANDARD: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

/// Which side of a keyset to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    After,
    Before,
}
impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Direction::After => "after",
            Direction::Before => "before",
        }
    }
    /// The comparison that finds the records on this side, and whether records with `nil` are
    /// before the ones with a value when reading in this direction.
    fn operator(self, order: SortOrder) -> (&'static str, bool) {
        let ascending = order.is_ascending() == (self == Direction::After);
        let nils_first = order.nils_first() == (self == Direction::After);
        (if ascending { ">" } else { "<" }, nils_first)
    }
    fn reverse(self) -> Direction {
        match self {
            Direction::After => Direction::Before,
            Direction::Before => Direction::After,
        }
    }
}
type FieldType = Option<(TypeRef, Keyword)>;

/// What a keyset contains.
#[derive(Debug, PartialEq)]
enum Content {
    /// The sort values.
    Values(Vec<Value>),
    /// The primary key of the record that has the sort values.
    Ref(Vec<Value>),
}
/// How far decoded values can be trusted.
#[derive(Clone, Copy, PartialEq)]
enum Format {
    Json,
    Signed,
}
#[derive(Debug, PartialEq)]
enum EncodeError {
    /// The value of a sort field has no form that can be shown to the client.
    Field(String, FieldType),
    PrimaryKey,
}

// ------------------------------------------------------------------------------------ Building

/// Stores the keyset of every record in its metadata, or `nil` when its sort values can not be
/// encoded.
///
/// The keysets are for the primary read action. With multitenancy, they are for the tenant that the
/// records were read in.
pub fn data_with_keyset(records: &mut [Record], resource: Resource, sort: &Sort) {
    let mut tenants = records.iter().map(|record| record.get_metadata(atom!("tenant")));
    let tenant = tenants.next().flatten().filter(|first| tenants.all(|t| t == Some(first)));
    let query = Query::new(resource).set_tenant(tenant.cloned());
    add_keysets(records, Encoder::new(resource, sort, &[], Seal::of(&query, sort)));
}
/// [`data_with_keyset`] for the records of a query. Parts of its sort may come from user input.
/// `sorted_by` are the same records with everything that they are sorted by, see
/// [`with_sort_values`].
pub(crate) fn add_keysets_of_query(
    records: &mut [Record],
    sorted_by: Option<&[Record]>,
    query: &Query,
) {
    let from_input = &query.sort_input_indices;
    let seal = match query.private.read.reversed {
        true => Seal::of(query, &crate::sort::reverse(&query.sort)),
        false => Seal::of(query, &query.sort),
    };
    let encoder = Encoder::new(query.resource, &query.sort, from_input, seal);
    let Some(sorted_by) = sorted_by else { return add_keysets(records, encoder) };
    for (record, sorted_by) in records.iter_mut().zip(sorted_by) {
        record.metadata.put(atom!("keyset"), encoder.encode(sorted_by).ok());
    }
}
/// Copies of the records with the calculations that the query sorts by, or `None` when the data layer
/// has returned all of them. It does not do the ones that are the same for every record, for example,
/// and some data layers do none at all.
pub(crate) fn with_sort_values(records: &[Record], query: &Query) -> Result<Option<Vec<Record>>> {
    let is_missing = |(index, item): (usize, &SortItem)| match &item.field {
        RefField::Calculation(calculation) => records.iter().any(|record| match calculation.load {
            Some(field) => record.get(field).is_none_or(Value::is_not_loaded),
            None => computed(&record.calculations, &calculation.name, index).is_none(),
        }),
        _ => false,
    };
    if !query.sort.iter().enumerate().any(is_missing) {
        return Ok(None);
    }
    load_sort(query, records.to_vec(), &query.sort).map(Some)
}
fn add_keysets(records: &mut [Record], encoder: Encoder<'_>) {
    for record in records {
        let keyset = encoder.encode(record).ok();
        record.metadata.put(atom!("keyset"), keyset);
    }
}
/// The values that a record is sorted by. A stream continues after them, even when the record is gone
/// by then, or its keyset does not show them.
pub fn position(record: &Record, sort: &Sort) -> Vec<Value> {
    sort.iter().enumerate().map(|(index, item)| field_value(record, item, index)).collect()
}
/// The filter for the records after a position.
pub fn after_position(query: &Query, position: &[Value]) -> Expr {
    seek(query, &query.sort, position, Direction::After)
}
/// Fails, explaining why, when a record has no keyset. That is fine for reads that only compute
/// keysets, but the records of a keyset page need one.
pub fn ensure_keysets(records: &[Record], resource: Resource, sort: &Sort) -> Result<()> {
    let missing = |record: &&Record| {
        record.get_metadata(atom!("keyset")).is_some_and(|keyset| keyset.is_nil())
    };
    let Some(record) = records.iter().find(missing) else { return Ok(()) };
    let reason = match Encoder::new(resource, sort, &[], None).encode(record) {
        Err(EncodeError::Field(field, None)) => format!(
            "Cannot build a keyset for {resource:?} sorted by {field}.\n\nThe type of {field} \
             couldn't be determined, so Ash can't encode its value without a signing secret. \
             Either give the sort a type, or set `keyset_signing_secret` in the configuration, \
             which encodes keysets as signed terms.\n"
        ),
        Err(EncodeError::Field(field, Some((type_, _)))) => format!(
            "Cannot build a keyset for {resource:?} sorted by {field}.\n\nAsh can't encode the \
             value of {field} (of type {type_:?}) without a signing secret. Without one, keyset \
             pages can only be sorted by types that implement `cast_from_untrusted_embedded`, and \
             by lists of them. Either implement this method in the type, or set \
             `keyset_signing_secret` in the configuration, which encodes keysets as signed \
             terms.\n"
        ),
        _ => format!(
            "Cannot build a keyset for {resource:?}, because its sort values couldn't be encoded \
             as JSON. Set `keyset_signing_secret` in the configuration, which encodes keysets as \
             signed terms.\n"
        ),
    };
    Err(AshError::framework(reason))
}
/// Replaces a keyset that holds the value of a field that is hidden from the actor with one that
/// refers to the record.
///
/// Keysets are built before field policies run. An encrypted keyset can not be read, but a JSON one
/// can. Sorts from user input are rewritten by field policies to sort by `nil` where the actor may
/// not see the field, so their part of the keyset is harmless already.
pub fn refer_forbidden(
    record: &mut Record,
    resource: Resource,
    sort: &Sort,
    sort_input_indices: &[usize],
) {
    if Key::configured().is_some() || record.get_metadata(atom!("keyset")).is_none_or(Value::is_nil)
    {
        return;
    }
    let is_forbidden = |(index, item): (usize, &SortItem)| {
        !sort_input_indices.contains(&index)
            && field_value(record, item, index).is_forbidden_field()
    };
    if sort.iter().enumerate().any(is_forbidden) {
        let keyset = encode_ref(record, resource, None).ok();
        record.metadata.put(atom!("keyset"), keyset);
    }
}

/// Encodes the keysets of many records with the same sort.
struct Encoder<'a> {
    resource: Resource,
    sort: &'a Sort,
    seal: Option<Seal>,
    /// The types of the sort fields. Only known without a seal, like `private`.
    types: Vec<FieldType>,
    /// Whether the sort includes something that is not public.
    private: bool,
}
impl<'a> Encoder<'a> {
    fn new(resource: Resource, sort: &'a Sort, from_input: &[usize], seal: Option<Seal>) -> Self {
        if seal.is_some() {
            return Encoder { resource, sort, types: vec![], seal, private: false };
        }
        let private = sort.iter().enumerate().any(|(index, item)| {
            is_private(resource, &item.field)
                || !from_input.contains(&index) && computes_protected(resource, &item.field)
        });
        let types = sort.iter().map(|item| field_type(resource, &item.field)).collect();
        Encoder { resource, sort, types, seal, private }
    }
    fn encode(&self, record: &Record) -> Result<String, EncodeError> {
        let values: Vec<Value> = (self.sort.iter().enumerate())
            .map(|(index, item)| field_value(record, item, index))
            .collect();
        let forbidden = values.iter().any(Value::is_forbidden_field);
        if let Some(seal) = &self.seal
            && !forbidden
            && seal.binding.is_exact
            && let Some(bytes) = codec::encode(&Value::list(values.iter().cloned()))
        {
            return Ok(STANDARD.encode(seal.encrypt(&bytes)));
        }
        if self.seal.is_some() || forbidden || self.private {
            return encode_ref(record, self.resource, self.seal.as_ref());
        }
        let json: Vec<serde_json::Value> = values
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let type_ = &self.types[index];
                json_value(type_, value).ok_or_else(|| {
                    EncodeError::Field(describe_field(&self.sort[index].field), type_.clone())
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(STANDARD.encode(serde_json::Value::Array(json).to_string()))
    }
}
/// A keyset that refers to its record, for when its sort values can not be shown.
fn encode_ref(
    record: &Record,
    resource: Resource,
    seal: Option<&Seal>,
) -> Result<String, EncodeError> {
    let primary_key = resource.primary_key();
    if let Some(seal) = seal {
        let values = Value::list(primary_key.iter().map(|name| record.value(*name)));
        let content = Value::tuple([Value::from("ref"), values]);
        let bytes = codec::encode(&content).ok_or(EncodeError::PrimaryKey)?;
        return Ok(STANDARD.encode(seal.encrypt(&bytes)));
    }
    let values: Vec<serde_json::Value> = primary_key
        .iter()
        .map(|name| {
            let attribute = resource.attribute(*name)?;
            let type_ = Some((attribute.type_.clone(), attribute.constraints.clone()));
            json_value(&type_, &record.value(*name))
        })
        .collect::<Option<_>>()
        .ok_or(EncodeError::PrimaryKey)?;
    Ok(STANDARD.encode(serde_json::json!({ "ref": values }).to_string()))
}
fn json_value(type_: &FieldType, value: &Value) -> Option<serde_json::Value> {
    if value.is_nil() {
        return Some(serde_json::Value::Null);
    }
    let (type_, constraints) = type_.as_ref()?;
    if !crate::types::casts_from_untrusted_embedded(type_) {
        return None;
    }
    let dumped = crate::types::dump_to_embedded(type_, value.clone(), constraints).ok()?;
    serde_json::to_value(&dumped).ok().filter(|json| !json.is_null())
}

/// The value of a calculation or aggregate without a field. Anonymous ones in sorts are renamed when
/// they are computed in memory.
fn computed<'a>(values: &'a Map, name: &Value, index: usize) -> Option<&'a Value> {
    values.get(name).or_else(|| values.get(&crate::sort::runtime::runtime_sort_name(index)))
}
/// The value a record is sorted by.
fn field_value(record: &Record, item: &SortItem, index: usize) -> Value {
    let computed =
        |values: &Map, name: &Value| computed(values, name, index).cloned().unwrap_or(Value::Nil);
    match &item.field {
        RefField::Calculation(calculation) => match calculation.load {
            Some(field) => record.value(field),
            None => computed(&record.calculations, &calculation.name),
        },
        RefField::Aggregate(aggregate) => match aggregate.load {
            Some(field) => record.value(field),
            None => computed(&record.aggregates, &aggregate.name),
        },
        field => record.value(field.name()),
    }
}
fn field_type(resource: Resource, field: &RefField) -> FieldType {
    match field {
        RefField::Attribute(field) => Some((field.type_.clone(), field.constraints.clone())),
        RefField::Calculation(calculation) => match &calculation.type_ {
            Some(type_) => Some((type_.clone(), calculation.constraints.clone())),
            None => expression_type(resource, calculation),
        },
        RefField::Aggregate(field) => Some((field.type_.clone()?, field.constraints.clone())),
        RefField::Name(name) => match resource.field(*name)? {
            Field::Attribute(field) => Some((field.type_.clone(), field.constraints.clone())),
            Field::Calculation(field) => Some((field.type_.clone(), field.constraints.clone())),
            Field::Aggregate(field) => resource.aggregate_type(&field).ok(),
            Field::Relationship(_) => None,
        },
    }
}
fn resolved_expression(resource: Resource, calculation: &QueryCalculation) -> Option<Expr> {
    let module = calculation.module.as_any()?.downcast_ref::<Expression>()?;
    hydrate_refs(&module.expr, &HydrateContext::new(resource)).ok()
}
/// Sorts by an expression often do not say which type it has.
fn expression_type(resource: Resource, calculation: &QueryCalculation) -> FieldType {
    crate::types::resolver::determine_type(&resolved_expression(resource, calculation)?)
}
/// Whether a sort shows something that is not public. A calculation of the resource is public or
/// not on its own, whatever it refers to.
fn is_private(resource: Resource, field: &RefField) -> bool {
    let is_private_name =
        |resource: Resource, name: Atom| resource.field(name).is_none_or(|f| !f.is_public());
    match field {
        RefField::Name(name) => is_private_name(resource, *name),
        RefField::Attribute(attribute) => !attribute.public,
        RefField::Aggregate(aggregate) => {
            aggregate.agg_name.is_none_or(|name| is_private_name(resource, name))
        }
        RefField::Calculation(calculation) => {
            if let Some(name) = calculation.calc_name {
                return is_private_name(resource, name);
            }
            let Some(expr) = resolved_expression(resource, calculation) else { return true };
            list_refs(&expr, false, false).iter().any(|reference| {
                match resource.related(&reference.relationship_path) {
                    // A sort by `author.full_name` does not say whether that calculation is public.
                    Some(_) if is_anonymous(&reference.field) => true,
                    Some(related) => is_private(related, &reference.field),
                    None => true,
                }
            })
        }
    }
}
/// Whether an expression to sort by refers to fields that authorizers may hide. Its value does not
/// become a forbidden field on the records on which they are, unlike the ones of fields.
fn computes_protected(resource: Resource, field: &RefField) -> bool {
    let RefField::Calculation(calculation) = field else { return false };
    if calculation.calc_name.is_some() || crate::config::get().trust_unsigned_keysets {
        return false;
    }
    let Some(expr) = resolved_expression(resource, calculation) else { return false };
    list_refs(&expr, false, false).iter().any(|reference| {
        let name = resource_field(&reference.field);
        let related = resource.related(&reference.relationship_path);
        name.zip(related).is_some_and(|(name, related)| related.protected_fields().contains(&name))
    })
}
/// The name of a field of the resource, unlike anonymous calculations and aggregates.
pub(super) fn resource_field(field: &RefField) -> Option<Atom> {
    match field {
        RefField::Calculation(calculation) => calculation.calc_name,
        RefField::Aggregate(aggregate) => aggregate.agg_name,
        field => Some(field.name()),
    }
}
fn is_anonymous(field: &RefField) -> bool {
    matches!(field, RefField::Calculation(calculation) if calculation.name == Value::atom("__calc__"))
}
/// Anonymous sorts only have a generated name, so they are described by their expression.
fn describe_field(field: &RefField) -> String {
    match field {
        RefField::Calculation(calculation) => match calculation.calc_name {
            Some(name) => format!("{name:?}"),
            None => match calculation.module.opts().get("expr") {
                Some(expr) => format!("the expression `{expr:?}`"),
                None => format!("{:?}", calculation.name),
            },
        },
        RefField::Aggregate(aggregate) => format!("{:?}", aggregate.name),
        field => format!("{:?}", field.name()),
    }
}

// ------------------------------------------------------------------------------------ Signing

/// Upstream starts its keysets with `AKE1`. Those are not bound to a query.
const PREFIX: &[u8] = b"AKE2";
const NONCE_LENGTH: usize = 12;

struct Key {
    secret: Vec<u8>,
    cipher: Aes256Gcm,
}
impl Key {
    /// The key for the configured secret. Deriving it is about as expensive as encrypting a
    /// keyset, so the last one is kept. Panics when the secret is empty.
    fn configured() -> Option<Arc<Key>> {
        static LAST: RwLock<Option<Arc<Key>>> = RwLock::new(None);
        let config = crate::config::get();
        let secret = config.keyset_signing_secret.as_deref()?;
        assert!(
            !secret.is_empty(),
            "the setting `keyset_signing_secret` must be a non-empty string or `None`, got an \
             empty string"
        );
        if let Some(key) = LAST.read().as_ref().filter(|key| key.secret == secret) {
            return Some(key.clone());
        }
        let key = Arc::new(Key::derive(secret));
        *LAST.write() = Some(key.clone());
        Some(key)
    }
    fn derive(secret: &[u8]) -> Key {
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("HMAC accepts keys of any length");
        mac.update(b"ash keyset encryption");
        let key = mac.finalize().into_bytes();
        Key { secret: secret.to_vec(), cipher: Aes256Gcm::new(&key) }
    }
}
/// The key with what the keysets are of, so that one of another query can not be decrypted.
struct Seal {
    key: Arc<Key>,
    binding: Binding,
}
impl Seal {
    /// The seal of the keysets of a query with this sort, if there is a secret.
    fn of(query: &Query, sort: &Sort) -> Option<Seal> {
        Some(Seal { key: Key::configured()?, binding: Binding::new(query, sort) })
    }
    fn encrypt(&self, message: &[u8]) -> Vec<u8> {
        let mut nonce = [0; NONCE_LENGTH];
        rand::rng().fill_bytes(&mut nonce);
        let payload = Payload { msg: message, aad: &self.binding.digest };
        let encrypted = self
            .key
            .cipher
            .encrypt(Nonce::from_slice(&nonce), payload)
            .expect("keysets are far below the maximum length of a message");
        [PREFIX, &nonce, &encrypted].concat()
    }
    fn decrypt(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let (nonce, encrypted) = bytes.strip_prefix(PREFIX)?.split_at_checked(NONCE_LENGTH)?;
        let payload = Payload { msg: encrypted, aad: &self.binding.digest };
        self.key.cipher.decrypt(Nonce::from_slice(nonce), payload).ok()
    }
}

// ------------------------------------------------------------------------------------ Reading

/// The filter for the records on one side of a keyset.
///
/// Without a secret, the client may have changed the values in it. When the sort shows a field that
/// is hidden on some records, the page begins at the last record up to these values that the actor
/// can read and that shows its own ones. This is the record that the keyset is of, unless that one
/// has changed or is gone.
pub fn filter(query: &Query, keyset: &str, sort: &Sort, direction: Direction) -> Result<Expr> {
    decoded_filter(query, keyset, sort, direction).map_err(|error| {
        // A keyset holds the sort values of a record, so it shows them to whoever sees it.
        let redact = error.kind() == ErrorKind::InvalidKeyset
            && crate::config::get().redact_sensitive_values_in_errors
            && sort.iter().any(|item| is_sensitive(query.resource, &item.field));
        if redact { error.value("**redacted**") } else { error }
    })
}
fn is_sensitive(resource: Resource, field: &RefField) -> bool {
    match field {
        RefField::Name(name) => resource.is_sensitive(*name),
        RefField::Attribute(field) => field.sensitive,
        RefField::Calculation(field) => field.sensitive,
        RefField::Aggregate(field) => field.sensitive,
    }
}
fn decoded_filter(query: &Query, keyset: &str, sort: &Sort, direction: Direction) -> Result<Expr> {
    let invalid = || AshError::new(ErrorKind::InvalidKeyset).value(keyset);
    let (format, content) = decode(keyset, Seal::of(query, sort).as_ref())
        .ok_or_else(|| invalid().with("key", Atom::new(direction.as_str())))?;
    let values = match content {
        Content::Ref(primary_key) => {
            let record = read_referenced(query, format, primary_key).ok_or_else(invalid)?;
            let record = load_sort(query, record, sort).map_err(|_| invalid())?;
            (sort.iter().enumerate())
                .map(|(index, item)| field_value(&record, item, index))
                .collect()
        }
        Content::Values(values) => {
            if values.len() != sort.len() {
                return Err(invalid());
            }
            let cast = |(value, item): (Value, &SortItem)| {
                cast_value(field_type(query.resource, &item.field), value, format)
            };
            let values: Option<Vec<Value>> = values.into_iter().zip(sort).map(cast).collect();
            let values = values.ok_or_else(invalid)?;
            let shown = if format == Format::Signed || crate::config::get().trust_unsigned_keysets {
                Shown::Always
            } else {
                shown(query, sort)?
            };
            match shown {
                Shown::Always => values,
                Shown::Never => return Err(invalid()),
                Shown::On(condition) => {
                    let known = known_record(query, sort, &values, direction, condition)?;
                    match known.ok_or_else(invalid)? {
                        Some(record) => (sort.iter().enumerate())
                            .map(|(index, item)| field_value(&record, item, index))
                            .collect(),
                        // There is nothing on the other side that the actor knows.
                        None => return Ok(true.into()),
                    }
                }
            }
        }
    };
    Ok(seek(query, sort, &values, direction))
}

/// On which records a keyset holds their sort values, instead of referring to them.
enum Shown {
    Always,
    On(Expr),
    Never,
}
fn shown(query: &Query, sort: &Sort) -> Result<Shown> {
    let resource = query.resource;
    let mut fields = vec![];
    for (index, item) in sort.iter().enumerate() {
        // Hidden values count as `nil` in sorts from input, so nothing can be found out.
        let from_input = query.sort_input_indices.contains(&index);
        if is_private(resource, &item.field)
            || !from_input && computes_protected(resource, &item.field)
        {
            return Ok(Shown::Never);
        }
        fields.extend(resource_field(&item.field).filter(|_| !from_input));
    }
    if query.private.authorize != Some(true) || resource.authorizers().is_empty() {
        return Ok(Shown::Always);
    }
    let subject = query.clone().into();
    let actor = query.private.actor.clone().unwrap_or(Value::Nil);
    let access =
        crate::authorizer::evaluate_field_policies(&subject, &fields, &actor, query.domain)?;
    Ok(match access.into_iter().map(|(_, access)| access).reduce(FieldAccess::and) {
        None | Some(FieldAccess::Allowed(true)) => Shown::Always,
        Some(FieldAccess::Allowed(false)) => Shown::Never,
        Some(FieldAccess::Filter(condition)) => Shown::On(condition),
    })
}
/// The record at the values of a keyset, or else the closest one on the other side of them, among
/// the records that the actor can read and that match a condition. Has its sort values loaded. The
/// outer `None` means that this can not be known.
fn known_record(
    query: &Query,
    sort: &Sort,
    values: &[Value],
    direction: Direction,
    condition: Expr,
) -> Result<Option<Option<Record>>> {
    let mut readable = query.clone();
    readable.filter = None;
    readable.authorize_results.clear();
    let actor = query.private.actor.clone().unwrap_or(Value::Nil);
    let readable = match can_outcome(readable.into(), actor, check_opts())? {
        CanOutcome::Yes(Some(subject)) => subject.into_query(),
        CanOutcome::Yes(None) => None,
        CanOutcome::No(_) | CanOutcome::Maybe => return Ok(None),
    };
    let mut read = internal_read(query).filter(condition);
    if let Some(readable) = readable {
        read.authorize_results = readable.authorize_results;
        if let Some(filter) = readable.filter.and_then(|filter| filter.expression) {
            read = read.filter(filter);
        }
    }
    read = read.filter(
        seek(query, sort, values, direction.reverse()).or(at_position(query, sort, values)),
    );
    read.sort = match direction {
        Direction::After => crate::sort::reverse(sort),
        Direction::Before => sort.clone(),
    };
    let read = with_context(read.limit(1), query)?;
    let options = DataLayerQueryOpts { runs_authorize_results: true, ..Default::default() };
    let data_layer_query = read.data_layer_query_with(options)?;
    let Some(record) = crate::data_layer::run_query(data_layer_query, query.resource)?.pop() else {
        return Ok(Some(None));
    };
    match run_authorize_results(&read, vec![record])?.pop() {
        Some(record) => load_sort(query, record, sort).map(|record| Some(Some(record))),
        None => Ok(None),
    }
}

fn decode(keyset: &str, seal: Option<&Seal>) -> Option<(Format, Content)> {
    match seal {
        Some(seal) => {
            let message = seal.decrypt(&STANDARD.decode(keyset).ok()?)?;
            let content = match codec::decode(&message)? {
                Value::List(values) => Content::Values(values.to_vec()),
                Value::Tuple(parts) => match parts.as_slice() {
                    [Value::Str(tag), Value::List(values)] if &**tag == "ref" => {
                        Content::Ref(values.to_vec())
                    }
                    _ => return None,
                },
                _ => return None,
            };
            Some((Format::Signed, content))
        }
        None => {
            if keyset.len() > crate::config::get().max_keyset_byte_size {
                return None;
            }
            let json = serde_json::from_slice(&STANDARD.decode(keyset).ok()?).ok()?;
            let values = |items: Vec<serde_json::Value>| items.into_iter().map(Value::from);
            let content = match json {
                serde_json::Value::Array(items) => Content::Values(values(items).collect()),
                serde_json::Value::Object(mut object) if object.len() == 1 => {
                    match object.remove("ref")? {
                        serde_json::Value::Array(items) => Content::Ref(values(items).collect()),
                        _ => return None,
                    }
                }
                _ => return None,
            };
            Some((Format::Json, content))
        }
    }
}
/// Every value is cast to the type of its field, so that a forged keyset can not smuggle anything
/// else into the filter.
fn cast_value(type_: FieldType, value: Value, format: Format) -> Option<Value> {
    if value.is_nil() {
        return Some(value);
    }
    match (type_, format) {
        (Some((type_, constraints)), Format::Json) => {
            crate::types::cast_from_untrusted_embedded(&type_, value, &constraints).ok()
        }
        (Some((type_, constraints)), Format::Signed) => {
            crate::types::cast_input(&type_, value, &constraints).ok()
        }
        (None, Format::Json) => None,
        (None, Format::Signed) => Some(value),
    }
}

/// Reads the record that a keyset refers to. Its sort values may be hidden from the actor, so they
/// are only used to build the filter, and never returned.
fn read_referenced(query: &Query, format: Format, values: Vec<Value>) -> Option<Record> {
    let resource = query.resource;
    let names = resource.primary_key();
    if names.is_empty() || names.len() != values.len() {
        return None;
    }
    let mut primary_key = Map::new();
    for (name, value) in names.iter().zip(values) {
        let attribute = resource.attribute(*name)?;
        let type_ = Some((attribute.type_.clone(), attribute.constraints.clone()));
        primary_key.put(*name, cast_value(type_, value, format)?.into_option()?);
    }
    let read = with_context(internal_read(query).filter(primary_key), query).ok()?;
    let mut records = crate::data_layer::run_query(read.data_layer_query().ok()?, resource).ok()?;
    if records.len() == 1 { records.pop() } else { None }
}
/// A query for records that only decide about the records of another query, for the same actor and
/// tenant.
fn internal_read(query: &Query) -> Query {
    let mut read = Query::new(query.resource).set_tenant(query.tenant.clone());
    read.domain = query.domain;
    read.private.actor = query.private.actor.clone();
    read.private.internal = true;
    read.private.multitenancy =
        query.private.multitenancy.or_else(|| Some(query.action.as_ref()?.multitenancy));
    match &query.as_of {
        Some(as_of) => read.as_of(as_of.clone()),
        None => read,
    }
}
fn with_context(read: Query, query: &Query) -> Result<Query> {
    let read = handle_multitenancy(read)?;
    let scope = CalcScope {
        actor: query.private.actor.clone(),
        authorize: true,
        tenant: query.tenant.clone(),
        tracer: query.private.tracer.clone(),
        domain: query.domain,
        source_context: query.context.clone(),
        ..Default::default()
    };
    add_calc_context_to_query(read, &scope.expand())
}
/// Loads the sort values with the arguments they have in the sort, for the actor of the query, so
/// that they are the ones that its filter compares with.
fn load_sort<T: Loadable>(query: &Query, data: T, sort: &Sort) -> Result<T> {
    let load: Vec<LoadItem> = sort
        .iter()
        .filter_map(|item| match &item.field {
            RefField::Calculation(field) => Some(LoadItem::from((**field).clone())),
            RefField::Aggregate(field) => Some(LoadItem::from((**field).clone())),
            RefField::Name(name) if query.resource.attribute(*name).is_none() => {
                Some(LoadItem::from(*name))
            }
            RefField::Name(_) | RefField::Attribute(_) => None,
        })
        .collect();
    if load.is_empty() {
        return Ok(data);
    }
    let mut values = Query::new(query.resource).select(&[]).load(LoadStatement(load));
    values.private.internal = true;
    let opts = Opts {
        domain: query.domain,
        actor: query.private.actor.clone(),
        tenant: query.tenant.clone(),
        as_of: query.as_of.clone(),
        context: Some(query.context.clone()),
        authorize: Some(false),
        reuse_values: Some(true),
        ..Default::default()
    };
    crate::load_query(data, values, opts)
}

/// `(x > a) or (x == a and y > b) or (x == a and y == b and z > c)`
fn seek(query: &Query, sort: &Sort, values: &[Value], direction: Direction) -> Expr {
    let resource = query.resource;
    let mut alternatives: Vec<Expr> = vec![];
    let mut equal: Option<Expr> = None;
    for (index, (item, value)) in sort.iter().zip(values).enumerate() {
        let field = sort_reference(query, item, index);

        let is_nil = |is_nil: bool| Expr::op("is_nil", field.clone(), is_nil);
        let compare = |operator| Expr::op(operator, field.clone(), Expr::Value(value.clone()));
        let (operator, nils_first) = direction.operator(item.order);
        let nils_follow = !nils_first && allow_nil(resource, &item.field);
        let or_nil = |expr: Expr| if nils_follow { expr.or(is_nil(true)) } else { expr };

        let further = match (value.is_nil(), nils_first) {
            // Everything with a value follows.
            (true, true) => Some(is_nil(false)),
            // Nothing follows `nil`, apart from other records with `nil`.
            (true, false) => None,
            (false, _) => Some(or_nil(compare(operator))),
        };
        if let Some(further) = further {
            alternatives.push(match &equal {
                Some(equal) => equal.clone().and(further),
                None => further,
            });
        }
        let same = has_value(&field, value);
        equal = Some(match equal {
            Some(equal) => equal.and(same),
            None => same,
        });
    }
    // With nothing to sort by, or only `nil`s that nothing follows, there are no more records.
    alternatives.into_iter().reduce(Expr::or).unwrap_or(Expr::from(false))
}
/// The filter for the record that has all of the sort values.
fn at_position(query: &Query, sort: &Sort, values: &[Value]) -> Expr {
    (sort.iter().zip(values).enumerate())
        .map(|(index, (item, value))| has_value(&sort_reference(query, item, index), value))
        .reduce(Expr::and)
        .unwrap_or(Expr::from(false))
}
fn sort_reference(query: &Query, item: &SortItem, index: usize) -> Expr {
    let resource = query.resource;
    let field = match &item.field {
        RefField::Name(name) => match resource.attribute(*name) {
            Some(attribute) => RefField::Attribute(attribute.clone()),
            None => RefField::Name(*name),
        },
        field => field.clone(),
    };
    let mut reference = Ref::new(field, vec![]);
    reference.resource = Some(resource);
    // The filter shows as much about the field as the sort does, so the same policies apply.
    reference.input = query.sort_input_indices.contains(&index);
    Expr::reference(reference)
}
fn has_value(field: &Expr, value: &Value) -> Expr {
    if value.is_nil() {
        Expr::op("is_nil", field.clone(), true)
    } else {
        Expr::op("==", field.clone(), Expr::Value(value.clone()))
    }
}
fn allow_nil(resource: Resource, field: &RefField) -> bool {
    match field {
        RefField::Attribute(field) => field.allow_nil,
        RefField::Calculation(field) => field.allow_nil,
        RefField::Aggregate(field) => field.allow_nil(),
        RefField::Name(name) => match resource.field(*name) {
            Some(Field::Attribute(field)) => field.allow_nil,
            Some(Field::Calculation(field)) => field.allow_nil,
            Some(Field::Aggregate(field)) => field.kind.allow_nil() && field.default.is_none(),
            _ => true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::{Attribute, Resource, ResourceDsl};
    use crate::value::{CiString, StructValue};
    use crate::{list, map};
    use std::sync::LazyLock;

    static POST: LazyLock<Resource> = LazyLock::new(|| {
        let public =
            |name: &str, type_: &str| Attribute { public: true, ..Attribute::new(name, type_) };
        ResourceDsl::new("KeysetUnitPost")
            .add(Attribute::uuid_primary_key("id"))
            .add(public("title", "string"))
            .add(Attribute { allow_nil: false, ..public("score", "integer") })
            .add(public("inserted_at", "utc_datetime_usec"))
            .add(public("anything", "url_encoded_binary"))
            .add(Attribute::new("secret", "string"))
            .build()
            .unwrap()
    });
    fn sort(fields: &[(&str, SortOrder)]) -> Sort {
        let item = |(name, order): &(&str, SortOrder)| SortItem {
            field: RefField::Attribute(POST.attribute(*name).unwrap().clone()),
            order: *order,
        };
        fields.iter().map(item).collect()
    }
    fn record() -> Record {
        let id = "0b6d1f0e-3c5e-4a37-9a3f-111111111111";
        Record::build(*POST, map! { id: id, title: "a", score: 5, secret: "hidden" })
    }
    fn seal(secret: &[u8], sort: &Sort) -> Option<Seal> {
        let binding = Binding::new(&Query::new(*POST), sort);
        Some(Seal { key: Arc::new(Key::derive(secret)), binding })
    }
    fn json(keyset: &str) -> String {
        String::from_utf8(STANDARD.decode(keyset).unwrap()).unwrap()
    }
    use SortOrder::*;

    #[test]
    fn unsigned_keysets_are_json() {
        let sort = sort(&[("title", Asc), ("score", Desc), ("inserted_at", Asc)]);
        let keyset = Encoder::new(*POST, &sort, &[], None).encode(&record()).unwrap();
        assert_eq!(json(&keyset), r#"["a",5,null]"#);
        let content = Content::Values(vec!["a".into(), 5.into(), Value::Nil]);
        assert!(decode(&keyset, None) == Some((Format::Json, content)));
        assert!(decode(&keyset, seal(b"secret", &sort).as_ref()).is_none());
    }

    #[test]
    fn private_and_forbidden_fields_are_not_shown() {
        let by_secret = sort(&[("secret", Asc)]);
        let keyset = Encoder::new(*POST, &by_secret, &[], None).encode(&record()).unwrap();
        assert_eq!(json(&keyset), r#"{"ref":["0b6d1f0e-3c5e-4a37-9a3f-111111111111"]}"#);

        let by_title = sort(&[("title", Asc)]);
        let mut forbidden = record();
        data_with_keyset(std::slice::from_mut(&mut forbidden), *POST, &by_title);
        let hidden = crate::value::ForbiddenField {
            field: Atom::new("title"),
            kind: crate::value::NotLoadedType::Attribute,
            original_value: "a".into(),
        };
        forbidden.put("title", Value::ForbiddenField(Arc::new(hidden)));
        let keyset =
            |record: &Record| json(record.get_metadata("keyset").and_then(Value::as_str).unwrap());
        let mut from_input = forbidden.clone();
        refer_forbidden(&mut from_input, *POST, &by_title, &[0]);
        assert_eq!(keyset(&from_input), r#"["a"]"#);
        refer_forbidden(&mut forbidden, *POST, &by_title, &[]);
        assert!(keyset(&forbidden).starts_with(r#"{"ref":"#));
    }

    #[test]
    fn signed_keysets_are_encrypted() {
        let sort = sort(&[("secret", Asc), ("score", Asc)]);
        let seal = |secret: &[u8]| seal(secret, &sort);
        let keyset = Encoder::new(*POST, &sort, &[], seal(b"secret")).encode(&record()).unwrap();
        let key = seal(b"secret");
        let bytes = STANDARD.decode(&keyset).unwrap();
        assert!(!bytes.windows(6).any(|window| window == b"hidden"));
        let content = Content::Values(vec!["hidden".into(), 5.into()]);
        assert!(decode(&keyset, key.as_ref()) == Some((Format::Signed, content)));

        assert!(decode(&keyset, seal(b"other").as_ref()).is_none());
        let mut tampered = bytes.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(decode(&STANDARD.encode(tampered), key.as_ref()).is_none());
        assert!(decode(&STANDARD.encode(b"[1]"), key.as_ref()).is_none());

        // One in the format from before keysets were bound to anything
        let payload = Payload { msg: b"\x0f\x00", aad: b"ash keyset" };
        let cipher = &key.as_ref().unwrap().key.cipher;
        let encrypted = cipher.encrypt(Nonce::from_slice(&[0; NONCE_LENGTH]), payload).unwrap();
        for prefix in [b"AKE1", PREFIX] {
            let old = [prefix, &[0; NONCE_LENGTH], &encrypted[..]].concat();
            assert!(decode(&STANDARD.encode(old), key.as_ref()).is_none());
        }

        // Without a secret, nobody can tell who wrote it.
        assert!(decode(&keyset, None).is_none());
        let plain = codec::encode(&list![CiString::new("x"), StructValue::new("X")]).unwrap();
        for key in [None, key.as_ref()] {
            assert!(decode(&STANDARD.encode(&plain), key).is_none());
        }
    }

    #[test]
    fn forged_input_is_refused() {
        for text in ["", "!", "[1]"] {
            assert!(decode(text, None).is_none(), "{text}");
        }
        for json in ["1", r#"{"ref":1}"#, r#"{"id":"0b6d1f0e-3c5e-4a37-9a3f-111111111111"}"#] {
            assert!(decode(&STANDARD.encode(json), None).is_none(), "{json}");
        }
        let too_long = STANDARD.encode(format!("[\"{}\"]", "a".repeat(20_000)));
        assert!(decode(&too_long, None).is_none());

        let query = Query::new(*POST);
        let by_score = sort(&[("score", Asc)]);
        for text in [r#"["not a number"]"#, r#"[{"a":1}]"#, "[1, 2]", "[]"] {
            let keyset = STANDARD.encode(text);
            let error = filter(&query, &keyset, &by_score, Direction::After).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidKeyset, "{text}");
        }
        let error = filter(&query, "~", &by_score, Direction::Before).unwrap_err();
        assert_eq!(error.get("key"), Some(&Value::atom("before")));
    }

    #[test]
    fn values_without_a_public_form_need_a_secret() {
        let by_anything = sort(&[("anything", Asc)]);
        let mut records = [record().with("anything", Value::binary([1, 2]))];
        data_with_keyset(&mut records, *POST, &by_anything);
        assert_eq!(records[0].get_metadata("keyset"), Some(&Value::Nil));
        let error = ensure_keysets(&records, *POST, &by_anything).unwrap_err();
        assert!(error.to_string().contains("without a signing secret"), "{error}");
        let seal = seal(b"secret", &by_anything);
        assert!(Encoder::new(*POST, &by_anything, &[], seal).encode(&records[0]).is_ok());
    }

    #[test]
    fn large_integers_have_keysets() {
        let by_score = sort(&[("score", Asc)]);
        for score in [i128::MAX, -(1 << 70), u64::MAX.into()] {
            let record = record().with("score", score);
            let keyset = Encoder::new(*POST, &by_score, &[], None).encode(&record).unwrap();
            let filter = filter(&Query::new(*POST), &keyset, &by_score, Direction::After).unwrap();
            assert_eq!(format!("{filter:?}"), format!("score > {score}"));
        }
    }

    #[test]
    fn records_on_one_side_of_a_keyset() {
        let query = Query::new(*POST);
        let after = |fields: &[(&str, SortOrder)], values: &[Value]| {
            format!("{:?}", seek(&query, &sort(fields), values, Direction::After))
        };
        let before = |fields: &[(&str, SortOrder)], values: &[Value]| {
            format!("{:?}", seek(&query, &sort(fields), values, Direction::Before))
        };
        assert_eq!(after(&[("score", Asc)], &[1.into()]), "score > 1");
        assert_eq!(before(&[("score", Asc)], &[1.into()]), "score < 1");
        assert_eq!(after(&[("score", Desc)], &[1.into()]), "score < 1");
        // Records with `nil` are last, so they follow.
        assert!(after(&[("title", Asc)], &["a".into()]).contains("is_nil"));
        assert!(!after(&[("title", Desc)], &["a".into()]).contains("is_nil"));
        assert!(before(&[("title", Desc)], &["a".into()]).contains("is_nil"));
        assert_eq!(
            after(&[("score", Asc), ("id", Desc)], &[1.into(), "x".into()]),
            "score > 1 or (score == 1 and id < \"x\")"
        );
        // Nothing but the next field decides after `nil`.
        assert!(
            !after(&[("title", Asc), ("score", Asc)], &[Value::Nil, 1.into()]).contains(" or ")
        );
    }
}
