use super::{Map, Value, decimal, display};
use base64::Engine;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::ser::{CharEscape, CompactFormatter, Formatter};
use std::io;

/// A JSON representation. Not loaded and forbidden fields are left out of records.
pub(crate) fn to_json(value: &Value) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

impl Value {
    /// Converts to JSON. Not loaded and forbidden fields are left out of records.
    pub fn to_json(&self) -> serde_json::Value {
        to_json(self)
    }
}

/// Writes JSON with the bytes that Elixir's `Jason` writes, for values that are hashed.
struct Jason;
impl Formatter for Jason {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(display::shortest_float(value).as_bytes())
    }
    fn write_char_escape<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        escape: CharEscape,
    ) -> io::Result<()> {
        match escape {
            CharEscape::AsciiControl(byte) => write!(writer, "\\u{byte:04X}"),
            escape => CompactFormatter.write_char_escape(writer, escape),
        }
    }
}
impl Value {
    /// The bytes of the JSON that Elixir writes. The order of the keys of maps differs, since Elixir
    /// does not define it.
    pub(crate) fn to_jason(&self) -> Option<Vec<u8>> {
        let mut out = vec![];
        self.serialize(&mut serde_json::Serializer::with_formatter(&mut out, Jason)).ok()?;
        Some(out)
    }
}

impl super::Record {
    /// Converts to a JSON object. Not loaded and forbidden fields are left out.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

fn hidden(value: &Value) -> bool {
    matches!(value, Value::NotLoaded(_) | Value::ForbiddenField(_))
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Nil | Value::NotLoaded(_) | Value::ForbiddenField(_) => s.serialize_unit(),
            Value::Bool(b) => s.serialize_bool(*b),
            Value::Int(i) => match (i64::try_from(*i), u64::try_from(*i)) {
                (Ok(i), _) => s.serialize_i64(i),
                (_, Ok(u)) => s.serialize_u64(u),
                _ => s.serialize_str(&i.to_string()),
            },
            Value::Float(f) => s.serialize_f64(*f),
            Value::Decimal(d) => s.serialize_str(&decimal::to_plain_string(d)),
            Value::Atom(a) => s.serialize_str(a),
            Value::Str(v) => s.serialize_str(v),
            Value::CiString(v) => s.serialize_str(v.as_str()),
            Value::DateTime(d) => s.serialize_str(&display::format_datetime(d)),
            Value::NaiveDateTime(d) => s.serialize_str(&display::format_naive(d, 'T')),
            Value::Binary(b) => {
                s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(b))
            }
            Value::List(l) | Value::Tuple(l) => s.collect_seq(l.iter()),
            Value::Vector(v) => s.collect_seq(v.0.iter()),
            Value::Map(m) => m.serialize(s),
            Value::Keyword(k) => {
                let mut map = s.serialize_map(Some(k.len()))?;
                for (key, value) in k.iter() {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
            Value::Record(r) => r.serialize(s),
            Value::Struct(v) => {
                let mut map = s.serialize_map(None)?;
                for (key, value) in v.fields.iter().filter(|(_, v)| !hidden(v)) {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
            Value::Union(u) => u.value.serialize(s),
            Value::Range(r) => {
                let mut map = s.serialize_map(None)?;
                map.serialize_entry("lower", &r.lower)?;
                map.serialize_entry("upper", &r.upper)?;
                map.serialize_entry("bounds", r.bounds.as_str())?;
                map.serialize_entry("empty", &r.empty)?;
                map.end()
            }
            other => s.serialize_str(&other.to_string()),
        }
    }
}
impl Serialize for Map {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.len()))?;
        for (key, value) in self.iter() {
            match key {
                Value::Nil => map.serialize_entry("nil", value)?,
                key => map.serialize_entry(&key.to_string(), value)?,
            }
        }
        map.end()
    }
}
impl Serialize for super::Record {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        for (key, value) in self.fields.iter().filter(|(_, v)| !hidden(v)) {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl From<serde_json::Value> for Value {
    fn from(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Value::Nil,
            serde_json::Value::Bool(b) => Value::Bool(b),
            serde_json::Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => Value::Int(i.into()),
                (_, Some(u)) => Value::Int(u.into()),
                _ => Value::Float(n.as_f64().unwrap_or(f64::NAN)),
            },
            serde_json::Value::String(s) => Value::from(s),
            serde_json::Value::Array(l) => Value::list(l),
            serde_json::Value::Object(o) => {
                Value::map(o.into_iter().map(|(k, v)| (Value::from(k), Value::from(v))).collect())
            }
        }
    }
}
/// Reads any self describing format. Object keys become string keys.
impl<'de> serde::Deserialize<'de> for Value {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        serde_json::Value::deserialize(d).map(Value::from)
    }
}
