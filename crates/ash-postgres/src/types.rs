//! The PostgreSQL types that values are stored and compared as.

use ash::resource::Attribute;
use ash::types::{self, StorageType};
use postgres::types::Type;

/// The type of a column or expression. Several of them are the same type in PostgreSQL, but not in
/// Ash.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SqlType {
    Bool,
    Int,
    /// An integer with any number of digits, as a `numeric`. Never the type of a column.
    WideInt,
    Float,
    Decimal,
    Text,
    CiText,
    Uuid,
    Bytes,
    Date,
    Time,
    /// Without a timezone.
    Naive,
    /// In UTC. Stored without a timezone, like Ecto does.
    Utc,
    Interval,
    Json,
    Array(Box<SqlType>),
    /// What a fragment of SQL returns, which only PostgreSQL knows. It becomes another type before anything is
    /// done with it, and is never the type of a column or value.
    Unknown,
}
impl SqlType {
    /// The type that values of an attribute are stored as. `None` when there is none.
    pub fn of(attribute: &Attribute) -> Option<SqlType> {
        SqlType::of_storage(&types::storage_type(&attribute.type_, &attribute.constraints))
    }
    pub fn of_storage(storage: &StorageType) -> Option<SqlType> {
        Some(match storage {
            StorageType::String => SqlType::Text,
            StorageType::CiString => SqlType::CiText,
            StorageType::Integer => SqlType::Int,
            StorageType::Float => SqlType::Float,
            StorageType::Decimal => SqlType::Decimal,
            StorageType::Boolean => SqlType::Bool,
            StorageType::Binary => SqlType::Bytes,
            StorageType::Uuid => SqlType::Uuid,
            StorageType::Map => SqlType::Json,
            StorageType::Date => SqlType::Date,
            StorageType::Time | StorageType::TimeUsec => SqlType::Time,
            StorageType::UtcDatetime | StorageType::UtcDatetimeUsec => SqlType::Utc,
            StorageType::NaiveDatetime => SqlType::Naive,
            StorageType::Duration => SqlType::Interval,
            // Lists of lists would have to be rectangular.
            StorageType::Array(inner) => match SqlType::of_storage(inner)? {
                SqlType::Array(_) => return None,
                inner => SqlType::Array(Box::new(inner)),
            },
            StorageType::Vector | StorageType::Range(_) | StorageType::Custom(_) => return None,
        })
    }
    /// The name of the type for casts.
    pub fn name(&self) -> String {
        match self {
            SqlType::Bool => "boolean",
            SqlType::Int => "bigint",
            SqlType::WideInt | SqlType::Decimal => "numeric",
            SqlType::Float => "double precision",
            SqlType::Text => "text",
            SqlType::CiText => "citext",
            SqlType::Uuid => "uuid",
            SqlType::Bytes => "bytea",
            SqlType::Date => "date",
            SqlType::Time => "time",
            SqlType::Naive | SqlType::Utc => "timestamp",
            SqlType::Interval => "interval",
            SqlType::Json => "jsonb",
            SqlType::Array(inner) => return format!("{}[]", inner.name()),
            // Only errors have it.
            SqlType::Unknown => {
                "fragment of SQL whose type is not known: write `type(fragment(..), :string)`, or the type \
                 that it has"
            }
        }
        .to_owned()
    }
    /// The name of the type that values are read as.
    pub fn wire_name(&self) -> String {
        self.name().replace("citext", "text")
    }
    /// The type that values are sent and received as. The type of case insensitive strings comes
    /// from an extension, so these are sent as plain ones.
    pub fn wire(&self) -> Type {
        match self {
            SqlType::Bool => Type::BOOL,
            SqlType::Int => Type::INT8,
            SqlType::WideInt | SqlType::Decimal => Type::NUMERIC,
            SqlType::Float => Type::FLOAT8,
            SqlType::Text | SqlType::CiText => Type::TEXT,
            SqlType::Uuid => Type::UUID,
            SqlType::Bytes => Type::BYTEA,
            SqlType::Date => Type::DATE,
            SqlType::Time => Type::TIME,
            SqlType::Naive | SqlType::Utc => Type::TIMESTAMP,
            SqlType::Interval => Type::INTERVAL,
            SqlType::Json => Type::JSONB,
            SqlType::Array(inner) => match **inner {
                SqlType::Bool => Type::BOOL_ARRAY,
                SqlType::Int => Type::INT8_ARRAY,
                SqlType::WideInt | SqlType::Decimal => Type::NUMERIC_ARRAY,
                SqlType::Float => Type::FLOAT8_ARRAY,
                SqlType::Text | SqlType::CiText => Type::TEXT_ARRAY,
                SqlType::Uuid => Type::UUID_ARRAY,
                SqlType::Bytes => Type::BYTEA_ARRAY,
                SqlType::Date => Type::DATE_ARRAY,
                SqlType::Time => Type::TIME_ARRAY,
                SqlType::Naive | SqlType::Utc => Type::TIMESTAMP_ARRAY,
                SqlType::Interval => Type::INTERVAL_ARRAY,
                SqlType::Json => Type::JSONB_ARRAY,
                SqlType::Array(_) | SqlType::Unknown => Type::ANYARRAY,
            },
            SqlType::Unknown => Type::UNKNOWN,
        }
    }
    /// Whether this is a type of the extension `citext`.
    pub fn is_ci(&self) -> bool {
        match self {
            SqlType::CiText => true,
            SqlType::Array(inner) => inner.is_ci(),
            _ => false,
        }
    }
    /// The type of the items of an array, or the type itself.
    pub fn item(&self) -> &SqlType {
        match self {
            SqlType::Array(inner) => inner,
            type_ => type_,
        }
    }
    pub fn is_text(&self) -> bool {
        matches!(self, SqlType::Text | SqlType::CiText)
    }
    pub fn is_integer(&self) -> bool {
        matches!(self, SqlType::Int | SqlType::WideInt)
    }
    pub fn is_number(&self) -> bool {
        self.is_integer() || matches!(self, SqlType::Float | SqlType::Decimal)
    }
    /// Whether PostgreSQL orders values of this type like Ash does, apart from collations.
    pub fn is_ordered(&self) -> bool {
        !matches!(self, SqlType::Json | SqlType::Array(_) | SqlType::Unknown)
    }
}

/// An identifier in double quotes. The client refuses to send a statement with a null character.
pub(crate) fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
