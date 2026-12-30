//! The built in scalar types. Refer to them by their short name, such as `:string`.

mod atom;
mod binary;
mod boolean;
mod bounds;
mod calendar;
mod date;
mod datetime;
mod duration;
mod encrypted;
mod grid;
mod hmac;
mod integer;
mod number;
mod other;
mod precision;
mod range;
mod string;
mod time;
mod uuid;
mod vector;

pub use atom::AtomType;
pub use binary::{BinaryType, UrlEncodedBinaryType};
pub use boolean::BooleanType;
pub use date::DateType;
pub use datetime::{DateTimeType, NaiveDatetimeType, UtcDatetimeType, UtcDatetimeUsecType};
pub use duration::{DurationNameType, DurationType};
pub use encrypted::{Cipher, EncryptedType, EncryptionKey, encryption_keys, read_compatibility};
pub use hmac::{HmacAlgorithm, HmacKey, HmacType, hmac_key};
pub use integer::IntegerType;
pub use number::{DecimalType, FloatType};
pub use other::{FunctionType, ModuleType, TermType, register_function, register_module};
pub use range::{RangeType, period, resolution};
pub use string::{CiStringType, StringType, string_length};
pub use time::{TimeType, TimeUsecType};
pub use uuid::{UuidType, UuidV7Type};
pub use vector::VectorType;

use super::registry::BuiltinType;
use super::{AsType, StorageType, Type, TypeRef, TypeResult};
use crate::error::{ErrorDetail, ErrorKind, TypeError};
use crate::expr::Expr;
use crate::{Atom, Keyword, Map, Value};

/// The types of this module by short name.
pub(crate) static TYPES: &[BuiltinType] = &[
    ("term", &TermType),
    ("atom", &AtomType),
    ("string", &StringType),
    ("integer", &IntegerType),
    ("file", &super::file::FileType),
    ("float", &FloatType),
    ("duration_name", &DurationNameType),
    ("function", &FunctionType),
    ("boolean", &BooleanType),
    ("uuid", &UuidType),
    ("uuid_v7", &UuidV7Type),
    ("binary", &BinaryType),
    ("date", &DateType),
    ("time", &TimeType),
    ("time_usec", &TimeUsecType),
    ("decimal", &DecimalType),
    ("ci_string", &CiStringType),
    ("naive_datetime", &NaiveDatetimeType),
    ("utc_datetime", &UtcDatetimeType),
    ("utc_datetime_usec", &UtcDatetimeUsecType),
    ("datetime", &DateTimeType),
    ("duration", &DurationType),
    ("url_encoded_binary", &UrlEncodedBinaryType),
    ("module", &ModuleType),
    ("vector", &VectorType),
    ("range", &RangeType),
    ("encrypted", &EncryptedType),
    ("hmac", &HmacType),
];

macro_rules! as_type {
    ($($type_:ident),* $(,)?) => {$(
        impl AsType for $type_ {
            fn type_ref() -> TypeRef {
                TypeRef::Module(&$type_)
            }
        }
    )*};
}
as_type!(
    AtomType,
    StringType,
    IntegerType,
    BooleanType,
    UuidType,
    UuidV7Type,
    BinaryType,
    DateType,
    TimeType,
    TimeUsecType,
    CiStringType,
    NaiveDatetimeType,
    UtcDatetimeType,
    UtcDatetimeUsecType,
    DateTimeType,
    UrlEncodedBinaryType,
    TermType,
    FloatType,
    DurationNameType,
    FunctionType,
    DecimalType,
    DurationType,
    ModuleType,
    VectorType,
    RangeType,
    EncryptedType,
    HmacType,
);

/// The result of applying constraints: the value, unless there are errors.
fn unless_errors(value: Value, errors: Vec<ErrorDetail>) -> TypeResult {
    if errors.is_empty() { Ok(value) } else { Err(TypeError::Details(errors)) }
}
fn detail(message: &str, vars: Keyword) -> ErrorDetail {
    ErrorDetail { message: message.to_owned(), vars }
}
/// Whether a value would be an atom in Elixir.
fn is_atom(value: &Value) -> bool {
    use Value::*;
    matches!(value, Atom(_) | Bool(_) | Nil | Type(_) | Resource(_) | Domain(_))
}

/// `if condition do error(InvalidChanges, message, vars) else value end`
fn error_if(condition: Expr, message: &str, vars: Map, value: Expr) -> Expr {
    let kind = Expr::Value(Atom::new(ErrorKind::InvalidChanges.name()).into());
    let details = crate::kw! { message: message, vars: vars };
    let error = Expr::call("error", vec![kind, Expr::Value(details.into())]);
    Expr::call("if", vec![condition, error, value])
}
