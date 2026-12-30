//! The dynamic value model.
//!
//! Ash is a data driven framework: attribute values, arguments, options, actors and results are
//! all looked up by name at runtime. [`Value`] is the type that flows through every one of those
//! places. It is cheap to clone (everything larger than a word is behind an `Arc`), totally ordered
//! with Erlang's term ordering, and hashable, so it can be used as a map key or in a set.

mod convert;
pub(crate) mod datetime;
pub mod decimal;
pub(crate) mod display;
mod duration;
mod fields;
pub mod iso8601;
mod map;
mod ordering;
mod range;
mod record;
mod serde_impl;
mod structs;
mod vector;

pub(crate) use convert::mismatch;
pub use convert::{FromValue, from_value, to_value};
pub use datetime::UtcDateTime;
pub use map::Map;
pub(crate) use ordering::keyword_items;
pub use range::RangeRelation;
pub use record::{Record, RecordState};
pub(crate) use structs::lowercase;
pub use structs::{
    Bounds, Casing, CiString, Duration, Encrypted, ForbiddenField, FunctionValue, Hmac, LazyFn,
    NotLoaded, NotLoadedType, Opaque, Range, StructValue, Union, Vector,
};

use crate::expr::Expr;
use crate::{Atom, Domain, Keyword, Resource, TypeRef};
use bigdecimal::BigDecimal;
use jiff::civil;
use std::sync::Arc;

/// Any runtime value: the fields of a [`Record`], arguments, input and results.
///
/// Rust values are converted with `into()`, and back with the `as_*` and `into_*` methods,
/// [`FromValue`], or [`from_value`] for types that implement `Deserialize`. Values that contain
/// others are shared, so that cloning is cheap.
///
/// ```
/// use ash::prelude::*;
///
/// let value: Value = map! { name: "Ada", tags: ["a", "b"] }.into();
/// assert_eq!(value.field("name").as_str(), Some("Ada"));
/// assert_eq!(value.field("tags").as_list().map(<[Value]>::len), Some(2));
/// // Missing fields are `nil`
/// assert!(value.field("age").is_nil());
///
/// assert_eq!(Value::from(None::<i64>), Value::Nil);
/// let age: i64 = ash::FromValue::from_value(Value::from(36))?;
/// assert_eq!(age, 36);
/// # Ok::<(), AshError>(())
/// ```
/// `PartialEq` is *strict* (Elixir's `===`): `Int(1) != Float(1.0)`. Use [`Value::loose_eq`] for
/// `==`, and [`crate::types::equal`] for equality as defined by a type.
#[derive(Clone, Default)]
#[non_exhaustive]
pub enum Value {
    #[default]
    Nil,
    Bool(bool),
    Int(i128),
    Float(f64),
    Decimal(Arc<BigDecimal>),
    Atom(Atom),
    Str(Arc<str>),
    Binary(Arc<[u8]>),
    CiString(Arc<CiString>),
    Date(civil::Date),
    Time(civil::Time),
    NaiveDateTime(civil::DateTime),
    /// Always UTC. Second or microsecond precision is decided by the type that produced it.
    DateTime(UtcDateTime),
    Duration(Arc<Duration>),
    List(Arc<Vec<Value>>),
    Tuple(Arc<Vec<Value>>),
    Map(Arc<Map>),
    Keyword(Arc<Keyword>),
    /// An instance of a resource.
    Record(Arc<Record>),
    /// An instance of a non resource struct: typed structs, signals and custom structs.
    Struct(Arc<StructValue>),
    Union(Arc<Union>),
    Range(Arc<Range>),
    Vector(Arc<Vector>),
    Encrypted(Arc<Encrypted>),
    Hmac(Arc<Hmac>),
    File(Arc<crate::types::file::File>),
    Regex(Arc<crate::value::RegexValue>),
    Function(FunctionValue),
    /// A type used as a value, for example in constraints such as `items: [type: ..]`.
    Type(TypeRef),
    Resource(Resource),
    Domain(Domain),
    /// An expression used as a value, for example `{:atomic, expr(..)}` style inputs.
    Expr(Arc<Expr>),
    NotLoaded(Arc<NotLoaded>),
    ForbiddenField(Arc<ForbiddenField>),
    /// Any other Rust value. Compared by identity.
    Opaque(Opaque),
}

/// A compiled regex that compares by its source.
#[derive(Clone, Debug)]
pub struct RegexValue(pub regex::Regex);

impl Value {
    pub fn str(value: impl AsRef<str>) -> Self {
        Value::Str(Arc::from(value.as_ref()))
    }
    pub fn atom(value: impl Into<Atom>) -> Self {
        Value::Atom(value.into())
    }
    pub fn binary(value: impl Into<Vec<u8>>) -> Self {
        Value::Binary(Arc::from(value.into()))
    }
    pub fn decimal(value: impl Into<BigDecimal>) -> Self {
        Value::Decimal(Arc::new(value.into()))
    }
    pub fn list(values: impl IntoIterator<Item = impl Into<Value>>) -> Self {
        Value::List(Arc::new(values.into_iter().map(Into::into).collect()))
    }
    pub fn tuple(values: impl IntoIterator<Item = impl Into<Value>>) -> Self {
        Value::Tuple(Arc::new(values.into_iter().map(Into::into).collect()))
    }
    pub fn map(map: Map) -> Self {
        Value::Map(Arc::new(map))
    }
    pub fn keyword(keyword: Keyword) -> Self {
        Value::Keyword(Arc::new(keyword))
    }
    pub fn union(tag: impl Into<Atom>, value: impl Into<Value>) -> Self {
        Value::Union(Arc::new(Union { type_name: tag.into(), value: value.into() }))
    }
    pub fn ci_string(value: impl Into<String>) -> Self {
        Value::CiString(Arc::new(CiString::new(value)))
    }
    pub fn expr(expr: Expr) -> Self {
        match expr {
            Expr::Value(value) => value,
            other => Value::Expr(Arc::new(other)),
        }
    }
    pub fn opaque<T: std::any::Any + Send + Sync>(value: T) -> Self {
        Value::Opaque(Opaque::new(value))
    }
    /// The current UTC time with microsecond precision (`DateTime.utc_now/0`).
    pub fn now() -> Self {
        Value::DateTime(crate::temporal::utc_now())
    }

    pub fn is_nil(&self) -> bool {
        matches!(self, Value::Nil)
    }
    /// Everything except `nil` and `false` is truthy.
    pub fn is_truthy(&self) -> bool {
        !matches!(self, Value::Nil | Value::Bool(false))
    }
    pub fn is_not_loaded(&self) -> bool {
        matches!(self, Value::NotLoaded(_))
    }
    pub fn is_forbidden_field(&self) -> bool {
        matches!(self, Value::ForbiddenField(_))
    }
    /// `None` for `nil`, `Some(self)` otherwise.
    pub fn into_option(self) -> Option<Value> {
        if self.is_nil() { None } else { Some(self) }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i128> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        use bigdecimal::ToPrimitive;
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            Value::Decimal(d) => d.to_f64(),
            _ => None,
        }
    }
    pub fn as_atom(&self) -> Option<Atom> {
        match self {
            Value::Atom(a) => Some(*a),
            _ => None,
        }
    }
    /// The contents of a string or case insensitive string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            Value::CiString(s) => Some(s.as_str()),
            _ => None,
        }
    }
    /// The text of a string, case insensitive string or atom.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Atom(a) => Some(a.as_str()),
            other => other.as_str(),
        }
    }
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
    pub fn as_tuple(&self) -> Option<&[Value]> {
        match self {
            Value::Tuple(l) => Some(l),
            _ => None,
        }
    }
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }
    pub fn as_keyword(&self) -> Option<&Keyword> {
        match self {
            Value::Keyword(k) => Some(k),
            _ => None,
        }
    }
    pub fn as_record(&self) -> Option<&Record> {
        match self {
            Value::Record(r) => Some(r),
            _ => None,
        }
    }
    pub fn as_struct(&self) -> Option<&StructValue> {
        match self {
            Value::Struct(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_union(&self) -> Option<&Union> {
        match self {
            Value::Union(u) => Some(u),
            _ => None,
        }
    }
    pub fn as_type(&self) -> Option<&TypeRef> {
        match self {
            Value::Type(t) => Some(t),
            _ => None,
        }
    }
    /// The resource, resolving references such as the ones in `[instance_of: Post]`.
    pub fn as_resource(&self) -> Option<Resource> {
        match self {
            Value::Resource(resource) => Some(*resource),
            Value::Opaque(value) => {
                value.downcast_ref::<crate::ResourceRef>().map(crate::ResourceRef::get)
            }
            _ => None,
        }
    }
    /// The page of a relationship that was loaded with pagination.
    pub fn as_page(&self) -> Option<&crate::page::Page> {
        match self {
            Value::Opaque(value) => value.downcast_ref(),
            _ => None,
        }
    }
    pub fn as_expr(&self) -> Option<&Expr> {
        match self {
            Value::Expr(e) => Some(e),
            _ => None,
        }
    }
    pub fn into_record(self) -> Option<Record> {
        match self {
            Value::Record(r) => Some(Arc::unwrap_or_clone(r)),
            _ => None,
        }
    }
    pub fn into_list(self) -> Option<Vec<Value>> {
        match self {
            Value::List(l) => Some(Arc::unwrap_or_clone(l)),
            _ => None,
        }
    }

    /// The value as a keyword list: a keyword, or a list of `{atom, value}` tuples.
    pub fn to_keyword(&self) -> Option<Keyword> {
        match self {
            Value::Keyword(keyword) => Some((**keyword).clone()),
            Value::List(items) => items
                .iter()
                .map(|item| match item.as_tuple()? {
                    [Value::Atom(key), value] => Some((*key, value.clone())),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(Keyword),
            _ => None,
        }
    }

    /// `List.wrap/1`: `nil` becomes `[]`, a list stays, anything else becomes a one element list.
    pub fn wrap_list(self) -> Vec<Value> {
        match self {
            Value::Nil => vec![],
            Value::List(l) => Arc::unwrap_or_clone(l),
            other => vec![other],
        }
    }

    /// Looks up a field by name in anything that has named fields: records, structs, maps (atom
    /// key first, then string key) and keywords. Returns `None` when there is no such field.
    pub fn get_field(&self, name: impl Into<Atom>) -> Option<&Value> {
        let name = name.into();
        match self {
            Value::Record(r) => r.get(name),
            Value::Struct(s) => s.fields.get(&name),
            Value::Map(m) => m.get_name(name),
            Value::Keyword(k) => k.get(name),
            Value::Union(u) => match name.as_str() {
                "value" => Some(&u.value),
                _ => None,
            },
            _ => None,
        }
    }
    /// [`Value::get_field`] that treats missing fields as `nil` (`Map.get/2`).
    pub fn field(&self, name: impl Into<Atom>) -> Value {
        self.get_field(name).cloned().unwrap_or(Value::Nil)
    }
    /// Follows a path of names or list indexes. Missing entries yield `nil`; not loaded values are
    /// returned as they are.
    pub fn get_path(&self, path: &[Value]) -> Value {
        let mut current = self.clone();
        for segment in path {
            if current.is_not_loaded() {
                return current;
            }
            current = match (&current, segment) {
                (Value::List(l), Value::Int(i)) => {
                    let len = l.len() as i128;
                    let index = if *i < 0 { len + *i } else { *i };
                    usize::try_from(index)
                        .ok()
                        .and_then(|i| l.get(i))
                        .cloned()
                        .unwrap_or(Value::Nil)
                }
                (Value::Map(m), key) => match m.get(key) {
                    Some(v) => v.clone(),
                    None => key.as_text().and_then(|k| m.get_str(k)).cloned().unwrap_or(Value::Nil),
                },
                // Paths can come from input, which must not create atoms.
                (_, key) => match key.as_text().and_then(Atom::existing) {
                    Some(name) => current.field(name),
                    None => Value::Nil,
                },
            };
        }
        current
    }

    /// Elixir's `==`, where integers, floats (but not decimals) compare by numeric value.
    pub fn loose_eq(&self, other: &Value) -> bool {
        ordering::loose_eq(self, other)
    }

    /// Elixir's `<`, `>` and `==`: like [`Ord`], but `1` and `1.0` are equal. Use
    /// [`crate::comparable::compare`] to compare dates, decimals and so on by what they mean.
    pub fn loose_cmp(&self, other: &Value) -> std::cmp::Ordering {
        ordering::loose_cmp(self, other)
    }

    /// A short name of the kind of value, used in error messages.
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Nil => "nil",
            Value::Bool(_) => "boolean",
            Value::Int(_) => "integer",
            Value::Float(_) => "float",
            Value::Decimal(_) => "decimal",
            Value::Atom(_) => "atom",
            Value::Str(_) => "string",
            Value::Binary(_) => "binary",
            Value::CiString(_) => "ci_string",
            Value::Date(_) => "date",
            Value::Time(_) => "time",
            Value::NaiveDateTime(_) => "naive_datetime",
            Value::DateTime(_) => "datetime",
            Value::Duration(_) => "duration",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Map(_) => "map",
            Value::Keyword(_) => "keyword",
            Value::Record(_) => "record",
            Value::Struct(_) => "struct",
            Value::Union(_) => "union",
            Value::Range(_) => "range",
            Value::Vector(_) => "vector",
            Value::Encrypted(_) => "encrypted",
            Value::Hmac(_) => "hmac",
            Value::File(_) => "file",
            Value::Regex(_) => "regex",
            Value::Function(_) => "function",
            Value::Type(_) => "type",
            Value::Resource(_) => "resource",
            Value::Domain(_) => "domain",
            Value::Expr(_) => "expression",
            Value::NotLoaded(_) => "not_loaded",
            Value::ForbiddenField(_) => "forbidden_field",
            Value::Opaque(_) => "opaque",
        }
    }
}

/// Builds a [`Value`](crate::Value) list: `list![1, "two", atom!("three")]`.
#[macro_export]
macro_rules! list {
    ($($value:expr),* $(,)?) => {
        $crate::Value::List(::std::sync::Arc::new(::std::vec![$($crate::Value::from($value)),*]))
    };
}

/// Builds a [`Map`](crate::Map) with atom keys: `map!{ title: "Hello", views: 10 }`.
///
/// Any other key can be given in parentheses: `map!{ ("string key"): 1 }`. Names that are not Rust
/// identifiers can be string literals, and still become atoms: `map!{ "active?": true }`.
#[macro_export]
macro_rules! map {
    () => { $crate::Map::new() };
    ($($key:tt : $value:expr),+ $(,)?) => {{
        let mut map = $crate::Map::new();
        $(map.insert($crate::__map_key!($key), $crate::Value::from($value));)+
        map
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __map_key {
    ($key:ident) => {
        $crate::Value::Atom($crate::atom!(::std::stringify!($key)))
    };
    ($key:literal) => {
        $crate::Value::Atom($crate::atom!($key))
    };
    (($key:expr)) => {
        $crate::Value::from($key)
    };
}
