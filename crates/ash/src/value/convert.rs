//! Conversions between Rust types and [`Value`].

use super::*;
use crate::error::{AshError, ErrorKind};
use std::collections::{BTreeMap, HashMap};

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value { fn from(v: $t) -> Self { Value::Int(v as i128) } }
        impl From<&$t> for Value { fn from(v: &$t) -> Self { Value::Int(*v as i128) } }
        impl FromValue for $t {
            fn from_value(value: Value) -> crate::Result<Self> {
                match &value {
                    Value::Int(i) => <$t>::try_from(*i).map_err(|_| mismatch(stringify!($t), &value)),
                    _ => Err(mismatch(stringify!($t), &value)),
                }
            }
        }
    )*};
}
from_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);

macro_rules! from_simple {
    ($($t:ty => |$v:ident| $e:expr),* $(,)?) => {$(
        impl From<$t> for Value { fn from($v: $t) -> Self { $e } }
    )*};
}
from_simple! {
    bool => |v| Value::Bool(v),
    &bool => |v| Value::Bool(*v),
    f32 => |v| Value::Float(v as f64),
    f64 => |v| Value::Float(v),
    &f64 => |v| Value::Float(*v),
    BigDecimal => |v| Value::Decimal(Arc::new(v)),
    Atom => |v| Value::Atom(v),
    &Atom => |v| Value::Atom(*v),
    &str => |v| Value::Str(Arc::from(v)),
    &String => |v| Value::Str(Arc::from(v.as_str())),
    String => |v| Value::Str(Arc::from(v)),
    std::borrow::Cow<'_, str> => |v| Value::Str(Arc::from(v.as_ref())),
    Arc<str> => |v| Value::Str(v),
    char => |v| Value::str(v.to_string()),
    CiString => |v| Value::CiString(Arc::new(v)),
    civil::Date => |v| Value::Date(v),
    civil::Time => |v| Value::Time(v),
    civil::DateTime => |v| Value::NaiveDateTime(v),
    UtcDateTime => |v| Value::DateTime(v),
    Duration => |v| Value::Duration(Arc::new(v)),
    uuid::Uuid => |v| Value::str(v.to_string()),
    Map => |v| Value::Map(Arc::new(v)),
    &Map => |v| Value::Map(Arc::new(v.clone())),
    Keyword => |v| Value::Keyword(Arc::new(v)),
    &Keyword => |v| Value::Keyword(Arc::new(v.clone())),
    Record => |v| Value::Record(Arc::new(v)),
    &Record => |v| Value::Record(Arc::new(v.clone())),
    Arc<Record> => |v| Value::Record(v),
    StructValue => |v| Value::Struct(Arc::new(v)),
    Union => |v| Value::Union(Arc::new(v)),
    Range => |v| Value::Range(Arc::new(v)),
    Vector => |v| Value::Vector(Arc::new(v)),
    Encrypted => |v| Value::Encrypted(Arc::new(v)),
    Hmac => |v| Value::Hmac(Arc::new(v)),
    regex::Regex => |v| Value::Regex(Arc::new(RegexValue(v))),
    FunctionValue => |v| Value::Function(v),
    TypeRef => |v| Value::Type(v),
    &TypeRef => |v| Value::Type(v.clone()),
    Resource => |v| Value::Resource(v),
    Domain => |v| Value::Domain(v),
    Expr => |v| Value::expr(v),
    &Value => |v| v.clone(),
    () => |_v| Value::Nil,
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Value::Nil, Into::into)
    }
}
impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(value: Vec<T>) -> Self {
        Value::list(value)
    }
}
impl<T: Into<Value>> FromIterator<T> for Value {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        items.into_iter().collect::<Vec<T>>().into()
    }
}
impl<T: Into<Value> + Clone> From<&[T]> for Value {
    fn from(value: &[T]) -> Self {
        Value::list(value.iter().cloned())
    }
}
impl<T: Into<Value>, const N: usize> From<[T; N]> for Value {
    fn from(value: [T; N]) -> Self {
        Value::list(value)
    }
}
impl<A: Into<Value>, B: Into<Value>> From<(A, B)> for Value {
    fn from(value: (A, B)) -> Self {
        Value::Tuple(Arc::new(vec![value.0.into(), value.1.into()]))
    }
}
impl<A: Into<Value>, B: Into<Value>, C: Into<Value>> From<(A, B, C)> for Value {
    fn from(value: (A, B, C)) -> Self {
        Value::Tuple(Arc::new(vec![value.0.into(), value.1.into(), value.2.into()]))
    }
}

pub(crate) fn mismatch(expected: &str, value: &Value) -> AshError {
    AshError::new(ErrorKind::InvalidCastedValue)
        .with("value", value.clone())
        .message(format!("expected {expected}, got: {value:?}"))
}

/// Conversion out of a [`Value`], used by typed accessors such as [`Record::get_as`].
pub trait FromValue: Sized {
    fn from_value(value: Value) -> crate::Result<Self>;
}
macro_rules! into_simple {
    ($($t:ty : $name:literal => $($p:pat => $e:expr),+);* $(;)?) => {$(
        impl FromValue for $t {
            fn from_value(value: Value) -> crate::Result<Self> {
                match value { $($p => Ok($e),)+ other => Err(mismatch($name, &other)) }
            }
        }
    )*};
}
into_simple! {
    bool: "a boolean" => Value::Bool(b) => b;
    f64: "a number" => Value::Float(f) => f, Value::Int(i) => i as f64;
    String: "a string" => Value::Str(s) => s.to_string(), Value::CiString(s) => s.string.clone(), Value::Atom(a) => a.to_string();
    Atom: "an atom" => Value::Atom(a) => a;
    BigDecimal: "a decimal" => Value::Decimal(d) => (*d).clone(), Value::Int(i) => BigDecimal::from(i);
    CiString: "a case insensitive string" => Value::CiString(s) => (*s).clone(), Value::Str(s) => CiString::new(s.to_string());
    civil::Date: "a date" => Value::Date(d) => d;
    civil::Time: "a time" => Value::Time(d) => d;
    civil::DateTime: "a naive datetime" => Value::NaiveDateTime(d) => d;
    UtcDateTime: "a datetime" => Value::DateTime(d) => d;
    Duration: "a duration" => Value::Duration(d) => *d;
    Map: "a map" => Value::Map(m) => Arc::unwrap_or_clone(m);
    Keyword: "a keyword list" => Value::Keyword(k) => Arc::unwrap_or_clone(k);
    Record: "a record" => Value::Record(r) => Arc::unwrap_or_clone(r);
    StructValue: "a struct" => Value::Struct(r) => Arc::unwrap_or_clone(r);
    Union: "a union" => Value::Union(r) => Arc::unwrap_or_clone(r);
    Range: "a range" => Value::Range(r) => Arc::unwrap_or_clone(r);
    Vector: "a vector" => Value::Vector(r) => Arc::unwrap_or_clone(r);
    Vec<u8>: "a binary" => Value::Binary(b) => b.to_vec(), Value::Str(s) => s.as_bytes().to_vec();
    Resource: "a resource" => Value::Resource(r) => r;
    TypeRef: "a type" => Value::Type(t) => t;
}
impl FromValue for Value {
    fn from_value(value: Value) -> crate::Result<Self> {
        Ok(value)
    }
}
impl FromValue for uuid::Uuid {
    fn from_value(value: Value) -> crate::Result<Self> {
        value
            .as_str()
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .ok_or_else(|| mismatch("a uuid", &value))
    }
}
impl<T: FromValue> FromValue for Option<T> {
    fn from_value(value: Value) -> crate::Result<Self> {
        if value.is_nil() { Ok(None) } else { T::from_value(value).map(Some) }
    }
}
/// Implemented for lists of every element except bytes, which read from binaries.
macro_rules! from_value_vec {
    ($($t:ty),*) => {$(
        impl FromValue for Vec<$t> {
            fn from_value(value: Value) -> crate::Result<Self> {
                match value {
                    Value::List(l) => Arc::unwrap_or_clone(l).into_iter().map(<$t>::from_value).collect(),
                    other => Err(mismatch("a list", &other)),
                }
            }
        }
    )*};
}
from_value_vec!(
    Value,
    bool,
    i32,
    i64,
    u32,
    u64,
    i128,
    f64,
    String,
    Atom,
    BigDecimal,
    CiString,
    civil::Date,
    civil::Time,
    civil::DateTime,
    UtcDateTime,
    Map,
    Record,
    uuid::Uuid,
    StructValue,
    Union,
    Range
);
impl<T: FromValue> FromValue for BTreeMap<String, T> {
    fn from_value(value: Value) -> crate::Result<Self> {
        let map = Map::from_value(value)?;
        map.into_iter()
            .map(|(k, v)| {
                Ok((
                    k.as_text().ok_or_else(|| mismatch("a string", &k))?.to_owned(),
                    T::from_value(v)?,
                ))
            })
            .collect()
    }
}
impl<T: FromValue> FromValue for HashMap<String, T> {
    fn from_value(value: Value) -> crate::Result<Self> {
        Ok(BTreeMap::<String, T>::from_value(value)?.into_iter().collect())
    }
}

/// Deserializes any `serde` type from a value. Records and structs are read as maps.
pub fn from_value<T: serde::de::DeserializeOwned>(value: &Value) -> crate::Result<T> {
    serde_json::from_value(super::serde_impl::to_json(value)).map_err(|e| {
        AshError::new(ErrorKind::InvalidCastedValue)
            .with("value", value.clone())
            .message(e.to_string())
    })
}
/// Serializes any `serde` type into a value. Objects become maps with string keys.
pub fn to_value<T: serde::Serialize>(value: &T) -> crate::Result<Value> {
    serde_json::to_value(value).map(Value::from).map_err(|e| AshError::unknown(e.to_string()))
}
