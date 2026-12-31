//! What the types with declared fields have in common: maps, keyword lists, tuples and structs.
//!
//! The `fields` constraint describes the fields:
//!
//! ```
//! use ash::prelude::*;
//! use ash::types::{cast, init};
//!
//! let constraints = kw! { fields: kw! {
//!     amount: kw! { type: "integer", constraints: kw! { max: 10 } },
//!     currency: kw! { type: "string", "allow_nil?": false },
//! } };
//! let map = TypeRef::from("map");
//! # let constraints = init(&map, constraints).unwrap();
//! let money = cast(&map, map! { "amount": "5", "currency": "EUR" }.into(), &constraints);
//! assert_eq!(money, Ok(map! { amount: 5, currency: "EUR" }.into()));
//! ```

use super::constraints::type_from_value;
use super::registry::BuiltinType;
use super::{
    ConstraintKind, ConstraintSpec, StorageStability, TypeLoadContext, TypeRef, TypeResult, api,
    embedded,
};
use crate::error::{AshError, ErrorDetail, ErrorKind, Result, TypeError};
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::load::{LoadItem, LoadStatement};
use crate::{Atom, Keyword, Map, Value, atom};
use rand::Rng;
use std::borrow::Cow;
use std::cell::RefCell;

/// The types with declared members, by short name.
pub(crate) static TYPES: &[BuiltinType] = &[
    ("map", &super::map::MapType),
    ("keyword", &super::keyword::KeywordType),
    ("tuple", &super::tuple::TupleType),
    ("struct", &super::structs::StructType),
    ("union", &super::union::UnionType),
];

type Detail = std::result::Result<ErrorDetail, AshError>;

/// A field declared by the `fields` constraint, or a member declared by the `types` constraint of a
/// union.
#[derive(Clone, Debug)]
pub struct FieldSpec<'a> {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Cow<'a, Keyword>,
    pub allow_nil: bool,
    /// Whether the constraints are initialized together with the constraints of the whole type.
    /// Turning it off allows for recursive types.
    pub init: bool,
}
impl<'a> FieldSpec<'a> {
    /// Reads `[type: .., constraints: .., ..]`.
    pub(super) fn parse(name: Atom, config: &'a Value) -> Option<Self> {
        match as_keyword(config)? {
            Cow::Borrowed(config) => FieldSpec::from_config(name, config),
            Cow::Owned(config) => {
                FieldSpec::from_config(name, &config).map(FieldSpec::with_owned_constraints)
            }
        }
    }
    fn from_config(name: Atom, config: &'a Keyword) -> Option<Self> {
        Some(FieldSpec {
            name,
            type_: type_from_value(config.get(atom!("type"))?)?,
            constraints: config
                .get(atom!("constraints"))
                .and_then(as_keyword)
                .unwrap_or(Cow::Owned(Keyword::new())),
            allow_nil: config.get_bool(atom!("allow_nil?")) != Some(false),
            init: config.get_bool(atom!("init?")) != Some(false),
        })
    }
    fn with_owned_constraints(self) -> FieldSpec<'static> {
        let FieldSpec { name, type_, constraints, allow_nil, init } = self;
        FieldSpec {
            name,
            type_,
            constraints: Cow::Owned(constraints.into_owned()),
            allow_nil,
            init,
        }
    }
}

/// The declared fields of a composite type, or `None` when the constraint is not set. Panics when a
/// field does not have a type.
pub fn fields(constraints: &Keyword) -> Option<Vec<FieldSpec<'_>>> {
    let parse = |name: Atom, config| {
        FieldSpec::parse(name, config).unwrap_or_else(|| no_type("field", name, config))
    };
    Some(match as_keyword(constraints.get(atom!("fields"))?)? {
        Cow::Borrowed(declared) => {
            declared.iter().map(|(name, config)| parse(*name, config)).collect()
        }
        Cow::Owned(declared) => declared
            .iter()
            .map(|(name, config)| {
                FieldSpec::parse(*name, config)
                    .unwrap_or_else(|| no_type("field", *name, config))
                    .with_owned_constraints()
            })
            .collect(),
    })
}
pub(super) fn no_type(kind: &str, name: Atom, config: &Value) -> ! {
    panic!("{kind} {name:?} has no valid type: {config:?}")
}

/// Views a value as a keyword list, which includes the empty list and lists of `{atom, value}`
/// tuples.
pub fn as_keyword(value: &Value) -> Option<Cow<'_, Keyword>> {
    match value {
        Value::Keyword(keyword) => Some(Cow::Borrowed(keyword)),
        Value::List(items) => items
            .iter()
            .map(|item| match item.as_tuple() {
                Some([Value::Atom(key), value]) => Some((*key, value.clone())),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|items| Cow::Owned(Keyword(items))),
        _ => None,
    }
}

/// Whether a value is an instance of a struct, as opposed to a plain map or a primitive.
pub(super) fn is_struct(value: &Value) -> bool {
    struct_name(value).is_some()
}
/// Whether a value is a map or a struct (`is_map/1`).
pub(super) fn is_map(value: &Value) -> bool {
    matches!(value, Value::Map(_)) || is_struct(value)
}
/// The name of the struct a value is an instance of.
pub(super) fn struct_name(value: &Value) -> Option<Atom> {
    Some(match value {
        Value::Record(record) => record.resource.name(),
        Value::Struct(value) => value.name,
        Value::Decimal(_) => atom!("Decimal"),
        Value::CiString(_) => atom!("Ash.CiString"),
        Value::Date(_) => atom!("Date"),
        Value::Time(_) => atom!("Time"),
        Value::NaiveDateTime(_) => atom!("NaiveDateTime"),
        Value::DateTime(_) => atom!("DateTime"),
        Value::Duration(_) => atom!("Duration"),
        Value::Union(_) => atom!("Ash.Union"),
        Value::Range(_) => atom!("Ash.Range"),
        Value::Vector(_) => atom!("Ash.Vector"),
        Value::Encrypted(_) => atom!("Ash.Encrypted"),
        Value::Hmac(_) => atom!("Ash.HMAC"),
        Value::File(_) => atom!("Ash.Type.File"),
        Value::Regex(_) => atom!("Regex"),
        Value::NotLoaded(_) => atom!("Ash.NotLoaded"),
        Value::ForbiddenField(_) => atom!("Ash.ForbiddenField"),
        Value::Opaque(value) if value.downcast_ref::<crate::Changeset>().is_some() => {
            atom!("Ash.Changeset")
        }
        Value::Opaque(value) if value.downcast_ref::<crate::Query>().is_some() => {
            atom!("Ash.Query")
        }
        Value::Opaque(value) if value.downcast_ref::<crate::BulkResult>().is_some() => {
            atom!("Ash.BulkResult")
        }
        _ => return None,
    })
}

/// Reads a field by its atom key, or by its string key.
pub(super) fn fetch_field(value: &Value, name: Atom) -> Option<Value> {
    value.get_field(name).cloned()
}
/// Reads a field by its atom key only.
pub(super) fn fetch_atom_field(value: &Value, name: Atom) -> Option<Value> {
    match value {
        Value::Map(map) => map.get_atom(name).cloned(),
        other => other.get_field(name).cloned(),
    }
}
pub(super) fn decode_json(text: &str) -> TypeResult {
    serde_json::from_str::<serde_json::Value>(text).map(Value::from).map_err(|_| TypeError::Invalid)
}

// ------------------------------------------------------------------------------------ Constraints

pub(super) fn fields_constraint(doc: &'static str) -> ConstraintSpec {
    let options = vec![
        ConstraintSpec::new("type", ConstraintKind::Type, "The type of the field.").required(),
        ConstraintSpec::new("allow_nil?", ConstraintKind::Bool, "Whether the field can be `nil`.")
            .default(true),
        ConstraintSpec::new("description", ConstraintKind::String, "Describes the field."),
        ConstraintSpec::new(
            "labels",
            ConstraintKind::KeywordList,
            "What the field is called, by language.",
        ),
        ConstraintSpec::new("constraints", ConstraintKind::KeywordList, "Constraints of the type.")
            .default(Keyword::new()),
        ConstraintSpec::new(
            "init?",
            ConstraintKind::Bool,
            "If false, the constraints of the field's type are not initialized together with this \
             type. Allows for recursive types.",
        )
        .default(true),
    ];
    ConstraintSpec::new("fields", ConstraintKind::EachKeys(options), doc)
}

/// Initializes the type and constraints of every declared field.
pub(super) fn init_fields(mut constraints: Keyword) -> TypeResult<Keyword> {
    let key = atom!("fields");
    let declared = match constraints.get(key) {
        None | Some(Value::Nil) => return Ok(constraints),
        Some(fields) => match as_keyword(fields) {
            Some(declared) => declared.into_owned(),
            None => return Err(format!("fields must be a list, got `{fields:?}`").into()),
        },
    };
    let mut duplicates: Vec<Value> = vec![];
    for (index, name) in declared.keys().enumerate() {
        if declared.keys().take(index).any(|other| other == name)
            && !duplicates.contains(&Value::Atom(name))
        {
            duplicates.push(Value::Atom(name));
        }
    }
    if !duplicates.is_empty() {
        let duplicates = Value::from(duplicates);
        let message = format!("fields must have unique names, got duplicates `{duplicates:?}`");
        return Err(message.into());
    }
    let fields = declared
        .into_iter()
        .map(|(name, config)| {
            let config = as_keyword(&config).unwrap_or_default().into_owned();
            let type_ = type_from_value(&config.fetch(atom!("type")))
                .ok_or_else(|| format!("field {name:?} has no valid type: {config:?}"))?;
            let constraints = init_member(&config, &type_)?;
            let mut initialized = Keyword::new().with(atom!("constraints"), constraints);
            initialized.put(atom!("type"), type_);
            Ok((name, config.merge(&initialized).into()))
        })
        .collect::<TypeResult<Vec<(Atom, Value)>>>()?;
    constraints.put_first(key, Keyword(fields));
    Ok(constraints)
}
/// The initialized constraints in the configuration of a field. They are left as they are when it
/// says `init?: false`.
pub(super) fn init_member(config: &Keyword, type_: &TypeRef) -> TypeResult<Keyword> {
    let constraints = config.fetch(atom!("constraints"));
    let constraints = as_keyword(&constraints).unwrap_or_default().into_owned();
    if config.get_bool(atom!("init?")) == Some(false) {
        return Ok(constraints);
    }
    Ok(api::init(type_, constraints)?)
}

/// The types mentioned by the declarations under `key`, for tooling and for finding recursive types.
/// This is also used to check constraints that were not validated yet, so mistakes are ignored.
pub(super) fn referenced_types(constraints: &Keyword, key: Atom) -> Vec<(TypeRef, Keyword, Value)> {
    let declared = constraints.get(key).and_then(as_keyword).unwrap_or_default();
    declared
        .iter()
        .filter_map(|(name, config)| FieldSpec::parse(*name, config))
        .filter(|field| field.init)
        .map(|field| {
            let via = (atom!("field"), field.name, field.type_.clone());
            (field.type_, field.constraints.into_owned(), Value::from(via))
        })
        .collect()
}

/// A value is only as stable as its least stable part.
pub(super) fn least_stable(
    stabilities: impl IntoIterator<Item = StorageStability>,
) -> StorageStability {
    stabilities.into_iter().fold(StorageStability::Stable, |left, right| match (left, right) {
        (StorageStability::Opaque, _) | (_, StorageStability::Opaque) => StorageStability::Opaque,
        (StorageStability::Runtime, _) | (_, StorageStability::Runtime) => {
            StorageStability::Runtime
        }
        _ => StorageStability::Stable,
    })
}
pub(super) fn storage_stability(declared: Option<Vec<FieldSpec<'_>>>) -> StorageStability {
    least_stable(
        declared
            .into_iter()
            .flatten()
            .map(|field| api::storage_stability(&field.type_, &field.constraints)),
    )
}

// ---------------------------------------------------------------------------------------- Casting

/// Converts every field with `convert`, a function that casts or dumps a value of a type. Missing
/// fields yield `None`. Stops at the first error.
pub(super) fn convert_fields(
    fields: &[FieldSpec<'_>],
    fetch: impl Fn(Atom) -> Option<Value>,
    convert: fn(&TypeRef, Value, &Keyword) -> TypeResult,
) -> TypeResult<Vec<(Atom, Option<Value>)>> {
    fields
        .iter()
        .map(|field| {
            let value = match fetch(field.name) {
                Some(value) => Some(convert(&field.type_, value, &field.constraints)?),
                None => None,
            };
            Ok((field.name, value))
        })
        .collect()
}

/// Casts every field as input and applies its constraints, collecting the errors of all fields.
/// Missing fields are left out, and are an error only when they do not allow `nil`.
pub(super) fn check_fields(
    fields: &[FieldSpec<'_>],
    fetch: impl Fn(Atom) -> Option<Value>,
) -> TypeResult<Vec<(Atom, Value)>> {
    let mut checked = Vec::with_capacity(fields.len());
    let mut errors: Vec<Detail> = vec![];
    for field in fields {
        match fetch(field.name) {
            Some(value) => match check_field(field, value) {
                Ok(value) => checked.push((field.name, value)),
                Err(error) => errors.extend(error.into_details()),
            },
            None if !field.allow_nil => errors.push(Ok(ErrorDetail {
                message: error_message("field must be present").into(),
                vars: Keyword::new().with(atom!("field"), field.name),
            })),
            None => {}
        }
    }
    if errors.is_empty() { Ok(checked) } else { Err(TypeError::from_details(errors)) }
}

fn check_field(field: &FieldSpec<'_>, value: Value) -> TypeResult {
    let (type_, constraints) = (&field.type_, &*field.constraints);
    let (cast, checked) = api::cast_and_check(type_, value.clone(), constraints)
        .map_err(|error| in_field(error, field.name, &value))?;
    let value = api::apply_remaining_constraints(type_, cast.clone(), constraints, checked)
        .map_err(|error| in_field(error, field.name, &cast))?;
    if value.is_nil() && !field.allow_nil {
        let vars = Keyword::new().with(atom!("field"), field.name);
        return Err(TypeError::detail(error_message("value must not be nil"), vars));
    }
    Ok(value)
}

/// Makes an error name the field it happened in. Errors that already name a field inside of it get
/// the field prepended to their path instead.
fn in_field(error: TypeError, field: Atom, value: &Value) -> TypeError {
    let details = error.into_details().into_iter().map(|detail| match detail {
        Ok(mut detail) => {
            if names_field(detail.vars.get(atom!("field")), detail.vars.get(atom!("fields"))) {
                prepend_path(&mut detail.vars, field);
            } else {
                let plain = detail.vars.is_empty();
                detail.vars.put(atom!("field"), field);
                if plain {
                    detail.vars.put(atom!("value"), value.clone());
                }
            }
            Ok(detail)
        }
        Err(error) => Err(error_in_field(error, field)),
    });
    TypeError::from_details(details.collect())
}
/// [`in_field`] for a complete error.
pub(super) fn error_in_field(error: AshError, field: Atom) -> AshError {
    let nameless = !names_field(error.get(atom!("field")), error.get(atom!("fields")));
    if nameless && has_field(error.kind()) {
        error.field(field)
    } else {
        error.at_path(&[Value::Atom(field)])
    }
}
fn names_field(field: Option<&Value>, fields: Option<&Value>) -> bool {
    field.is_some_and(|field| !field.is_nil())
        || fields.is_some_and(|fields| {
            !fields.is_nil() && fields.as_list().is_none_or(|fields| !fields.is_empty())
        })
}
/// Whether errors of a kind are about a single field.
fn has_field(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::InvalidArgument
            | ErrorKind::InvalidAttribute
            | ErrorKind::PeriodOutOfBounds
            | ErrorKind::Required
            | ErrorKind::StaleRecord
            | ErrorKind::InvalidActionArgument
            | ErrorKind::ForbiddenFieldAccess
            | ErrorKind::InvalidCustomInput
            | ErrorKind::InvalidStoredData
            | ErrorKind::InvalidQueryArgument
            | ErrorKind::InvalidCalculationArgument
            | ErrorKind::InvalidFilterReference
            | ErrorKind::InvalidQuery
            | ErrorKind::NoSuchField
            | ErrorKind::QueryRequired
            | ErrorKind::UnsortableField
            | ErrorKind::UnknownError
    )
}
/// Puts a segment at the front of the `path` variable of an error detail.
pub(super) fn prepend_path(vars: &mut Keyword, segment: impl Into<Value>) {
    let mut path = vec![segment.into()];
    path.extend(vars.fetch(atom!("path")).wrap_list());
    vars.put(atom!("path"), path);
}

/// Converts the errors of a composite type to `InvalidAttribute` errors that name the field.
pub fn to_invalid_attributes(error: TypeError) -> Vec<AshError> {
    error
        .into_details()
        .into_iter()
        .map(|detail| match detail {
            Ok(ErrorDetail { message, vars }) => {
                let mut error =
                    AshError::new(ErrorKind::InvalidAttribute).message(message).vars(&vars);
                if let Some(field) = vars.get(atom!("field")) {
                    error = error.with(atom!("field"), field.clone());
                }
                let value = vars.fetch(atom!("value"));
                error.with(atom!("value"), value).at_path(&vars.fetch(atom!("path")).wrap_list())
            }
            Err(error) => error,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------- Loading

pub(super) fn can_load_fields(declared: Option<Vec<FieldSpec<'_>>>) -> bool {
    declared.into_iter().flatten().any(|field| api::can_load(&field.type_, &field.constraints))
}

/// Loads through the declared fields of many values. Fields that can be loaded on are always
/// visited, even when nothing is requested, so that their types can do things like hiding forbidden
/// fields.
///
/// `get` reads a field by name and position, and returns `None` when the value has no such field;
/// `put` replaces it.
pub(super) fn load_fields(
    values: Vec<Value>,
    load: &LoadStatement,
    fields: &[FieldSpec<'_>],
    context: &TypeLoadContext,
    get: impl Fn(&Value, Atom, usize) -> Option<Value>,
    put: impl Fn(&mut Value, Atom, usize, Value),
) -> Result<Vec<Value>> {
    let mut explicit: Vec<(Atom, LoadStatement)> = vec![];
    for item in load.iter() {
        let (name, nested) = match item {
            LoadItem::Field { name, nested, .. } => (*name, nested.clone()),
            LoadItem::All => (atom!("*"), LoadStatement::new()),
            _ => continue,
        };
        match explicit.iter_mut().find(|(other, _)| *other == name) {
            Some(existing) => existing.1 = nested,
            None => explicit.push((name, nested)),
        }
    }
    let mut unknown: Vec<Value> = explicit
        .iter()
        .filter(|(name, _)| !fields.iter().any(|field| field.name == *name))
        .map(|(name, _)| Value::Atom(*name))
        .collect();
    if !unknown.is_empty() {
        unknown.sort();
        let declared: Vec<Value> = fields.iter().map(|field| Value::Atom(field.name)).collect();
        return Err(AshError::unknown(format!(
            "cannot load {:?}: not declared fields. Declared fields: {:?}",
            Value::from(unknown),
            Value::from(declared)
        )));
    }
    let mut values = values;
    for (index, field) in fields.iter().enumerate() {
        let requested = explicit.iter().find(|(name, _)| *name == field.name);
        let nested = match requested {
            Some((_, nested)) => nested.clone(),
            None if api::can_load(&field.type_, &field.constraints) => LoadStatement::new(),
            None => continue,
        };
        let (positions, slice): (Vec<usize>, Vec<Value>) = values
            .iter()
            .enumerate()
            .filter_map(|(position, value)| Some((position, get(value, field.name, index)?)))
            .unzip();
        let loaded = api::load(&field.type_, slice, &nested, &field.constraints, context)?;
        for (position, loaded) in positions.into_iter().zip(loaded) {
            put(&mut values[position], field.name, index, loaded);
        }
    }
    Ok(values)
}

/// Options for loading with the context of a type.
pub(super) fn load_opts(context: &TypeLoadContext) -> crate::Opts {
    let mut opts = crate::Opts::new();
    opts.domain = context.domain;
    opts.actor = context.actor.clone();
    opts.tenant = context.tenant.clone();
    opts.authorize = context.authorize;
    opts.tracer = context.tracer.clone();
    if !context.shared.is_empty() {
        opts.context = Some(Map::new().with(atom!("shared"), context.shared.clone()));
    }
    opts
}

// ------------------------------------------------------------------------------------- Generating

thread_local! {
    static GENERATING: RefCell<Vec<Atom>> = const { RefCell::new(vec![]) };
}
/// Makes the generator of a type that may contain itself. Inside of `f`, there is no generator for
/// the same type, so that the generated values are not nested without end.
pub(super) fn generate_once(name: Atom, f: impl FnOnce() -> Option<Gen>) -> Option<Gen> {
    if GENERATING.with_borrow(|names| names.contains(&name)) {
        return None;
    }
    GENERATING.with_borrow_mut(|names| names.push(name));
    let generator = f();
    GENERATING.with_borrow_mut(|names| names.pop());
    generator
}

/// Generates the values of all fields. Fields that allow `nil` are sometimes left out, and always
/// when their type can not generate values. `None` when a required field has such a type.
pub(super) fn generate_fields(
    declared: Option<Vec<FieldSpec<'_>>>,
) -> Option<impl Fn(&mut rand::rngs::StdRng) -> Vec<(Atom, Option<Value>)> + Send + Sync + 'static>
{
    let fields = declared
        .into_iter()
        .flatten()
        .map(|field| {
            let generator = match api::generator(&field.type_, &field.constraints) {
                Some(generator) => {
                    Some(non_nil(generator, field.type_, field.constraints.into_owned()))
                }
                None if field.allow_nil => None,
                None => return None,
            };
            Some((field.name, field.allow_nil, generator))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(move |rng: &mut rand::rngs::StdRng| {
        fields
            .iter()
            .map(|(name, optional, generator)| {
                let skip = *optional && rng.random_bool(0.5);
                let generator = generator.as_ref().filter(|_| !skip);
                (*name, generator.map(|generator| generator.generate(rng)))
            })
            .collect()
    })
}
/// Retries when a generated value would be cast to `nil`.
fn non_nil(generator: Gen, type_: TypeRef, constraints: Keyword) -> Gen {
    const ATTEMPTS: usize = 25;
    Gen::new(move |rng| {
        let mut value = generator.generate(rng);
        for _ in 0..ATTEMPTS {
            match api::cast(&type_, value.clone(), &constraints) {
                Ok(Value::Nil) => value = generator.generate(rng),
                _ => break,
            }
        }
        value
    })
}

/// The subject that a value is cast for, as stored by [`super::include_source`].
pub(super) fn source_of(constraints: &Keyword) -> Option<&crate::Subject> {
    embedded::subject(constraints.get(atom!("__source__"))?)
}
