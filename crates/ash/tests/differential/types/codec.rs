//! Values as JSON, like `DiffTypes.Codec` in `support.exs`.

use super::definitions::type_named;
use ash::error::{AshError, ErrorDetail, TypeError};
use ash::types::builtin::{
    Cipher, EncryptionKey, HmacAlgorithm, HmacKey, encryption_keys, hmac_key,
};
use ash::value::{Bounds, Duration, Range, Vector, iso8601};
use ash::{Atom, Keyword, Map, Record, Value};
use bigdecimal::BigDecimal;
use chrono::{SecondsFormat, Timelike};
use serde_json::{Value as Json, json};

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
pub fn unhex(text: &str) -> Vec<u8> {
    let byte = |at| u8::from_str_radix(&text[at..at + 2], 16).unwrap();
    (0..text.len()).step_by(2).map(byte).collect()
}

fn encryption_key(name: &str) -> Vec<EncryptionKey> {
    let first = EncryptionKey::aes_256("v1", [1; 32]);
    match name {
        "keys1" => vec![first],
        "keys2" => vec![EncryptionKey::aes_128("v2", [2; 16]), first],
        "keys3" => vec![EncryptionKey::new("chacha", Cipher::ChaCha20Poly1305, [3; 32]), first],
        "keys4" => vec![EncryptionKey::new("ccm", Cipher::Aes256Ccm, [4; 32])],
        "keys5" => vec![EncryptionKey::new("gcm192", Cipher::Aes192Gcm, [5; 24])],
        _ => panic!("no keys {name}"),
    }
}
fn function(name: &str) -> Value {
    let owned = name.to_owned();
    match name {
        "hmac1" => hmac_key(name, || HmacKey::sha256([7; 32])),
        "hmac2" => hmac_key(name, || HmacKey::new(HmacAlgorithm::Sha512, [8; 64])),
        "hmac3" => hmac_key(name, || HmacKey::new(HmacAlgorithm::Sha384, [9; 100])),
        _ => encryption_keys(name, move || encryption_key(&owned)),
    }
}

pub fn decode(value: &Json) -> Value {
    let object = match value {
        Json::Array(items) => return Value::list(items.iter().map(decode)),
        Json::Object(object) => object,
        other => return other.clone().into(),
    };
    let (tag, value) = object.iter().next().unwrap();
    let text = || value.as_str().unwrap();
    let int = |at: usize| value[at].as_i64().unwrap();
    match tag.as_str() {
        "a" => match text() {
            "true" => true.into(),
            "false" => false.into(),
            "nil" => Value::Nil,
            name => Value::atom(name),
        },
        "int" => text().parse::<i128>().unwrap().into(),
        "b" => Value::binary(unhex(text())),
        "m" => {
            let mut map = Map::new();
            for pair in value.as_array().unwrap() {
                map.insert(decode(&pair[0]), decode(&pair[1]));
            }
            map.into()
        }
        // Pairs with `nil` or a boolean are no keyword list here.
        "kw" if value.as_array().unwrap().iter().any(|pair| is_literal(&pair[0])) => {
            let first = |name: &Json| decode(&json!({ "a": name }));
            let pairs = value.as_array().unwrap().iter();
            Value::list(pairs.map(|pair| Value::tuple([first(&pair[0]), decode(&pair[1])])))
        }
        "kw" => decode_keyword(value).into(),
        "t" => Value::tuple(value.as_array().unwrap().iter().map(decode)),
        "dec" => {
            let coefficient = value[0].as_str().unwrap().parse().unwrap();
            Value::decimal(BigDecimal::new(coefficient, -int(1)))
        }
        "date" => iso8601::parse_date(text()).unwrap().into(),
        "time" => iso8601::parse_time(text()).unwrap().into(),
        "ndt" => iso8601::parse_naive_datetime(text()).unwrap().into(),
        "dt" => iso8601::parse_datetime(text()).unwrap().into(),
        "dtz" => {
            let datetime = iso8601::parse_datetime(value[0].as_str().unwrap()).unwrap();
            Value::tuple([datetime.into(), decode(&value[1])])
        }
        "dur" => Duration {
            year: int(0),
            month: int(1),
            week: int(2),
            day: int(3),
            hour: int(4),
            minute: int(5),
            second: int(6),
            microsecond: (int(7), int(8) as u8),
        }
        .into(),
        "ci" => Value::ci_string(text()),
        "u" => Value::union(value[0].as_str().unwrap(), decode(&value[1])),
        "range" => Range {
            lower: decode(&value[0]).into_option(),
            upper: decode(&value[1]).into_option(),
            bounds: Bounds::parse(value[2].as_str().unwrap()).unwrap(),
            empty: value[3].as_bool().unwrap(),
        }
        .into(),
        "vec" => {
            let floats = value.as_array().unwrap().iter().map(|f| f.as_f64().unwrap() as f32);
            Vector::new(floats.collect()).unwrap().into()
        }
        "s" => {
            let fields = decode_keyword(&value[1]);
            super::definitions::instance(value[0].as_str().unwrap(), fields)
        }
        "type" => match type_named(text()) {
            Some(type_) => type_.into(),
            None => Value::atom(text()),
        },
        "regex" => Value::tuple([decode(&value[0]), decode(&value[1])]),
        "fun" => function(text()),
        other => panic!("unknown tag {other}"),
    }
}
fn is_literal(name: &Json) -> bool {
    ["nil", "true", "false"].iter().any(|literal| name == literal)
}
/// A list of `[name, value]`.
pub fn decode_keyword(pairs: &Json) -> Keyword {
    let pairs = pairs.as_array().unwrap().iter();
    Keyword(pairs.map(|pair| (Atom::new(pair[0].as_str().unwrap()), decode(&pair[1]))).collect())
}

fn text_or_bytes(bytes: &[u8]) -> Json {
    match std::str::from_utf8(bytes) {
        Ok(text) => json!(text),
        Err(_) => json!({ "b": hex(bytes) }),
    }
}
fn atom(name: Atom) -> Json {
    match name.as_str() {
        // Structs are types or names of structs here, but always modules in Elixir.
        name @ ("Plain" | "Money" | "Invoice") => json!({ "type": name }),
        name => json!({ "a": name }),
    }
}
fn keyword(pairs: &[(Atom, Value)]) -> Json {
    match pairs {
        [] => json!([]),
        pairs => {
            let pairs = pairs.iter().map(|(name, value)| json!([name.as_str(), encode(value)]));
            json!({ "kw": pairs.collect::<Vec<_>>() })
        }
    }
}
fn instance<'a>(name: Atom, fields: impl Iterator<Item = (&'a Atom, &'a Value)>) -> Json {
    let mut fields: Vec<_> = fields.map(|(name, value)| (name.as_str(), encode(value))).collect();
    fields.sort_by_key(|(name, _)| *name);
    json!({ "s": [name.as_str(), fields] })
}
fn record(value: &Record) -> Json {
    let names = value.resource.attributes().iter().map(|attribute| attribute.name);
    let fields: Vec<_> = names.map(|name| (name, value[name.as_str()].clone())).collect();
    instance(value.resource.name(), fields.iter().map(|(name, value)| (name, value)))
}
fn time(value: impl Timelike + std::fmt::Display) -> String {
    let text = value.to_string();
    let seconds = text.split_once('.').map_or(&*text, |(seconds, _)| seconds);
    format!("{seconds}.{:06}", value.nanosecond() / 1000)
}

/// Elixir writes the year 10000 without a sign.
fn year(text: String) -> String {
    text.trim_start_matches('+').to_owned()
}

pub fn encode(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(value) if value.unsigned_abs() < 9_007_199_254_740_992 => json!(*value as i64),
        Value::Int(value) => json!({ "int": value.to_string() }),
        Value::Float(value) => json!(value),
        Value::Decimal(value) => {
            let (coefficient, scale) = value.as_bigint_and_exponent();
            json!({ "dec": [coefficient.to_string(), -scale] })
        }
        Value::Atom(name) => atom(*name),
        Value::Str(value) => json!(&**value),
        Value::Binary(value) => text_or_bytes(value),
        Value::CiString(value) => json!({ "ci": value.as_str() }),
        Value::Date(value) => json!({ "date": year(value.to_string()) }),
        Value::Time(value) => json!({ "time": time(*value) }),
        Value::NaiveDateTime(value) => {
            json!({ "ndt": year(format!("{}T{}", value.date(), time(value.time()))) })
        }
        Value::DateTime(value) => {
            json!({ "dt": year(value.to_rfc3339_opts(SecondsFormat::Micros, true)) })
        }
        Value::Duration(d) => {
            let (microseconds, precision) = d.microsecond;
            let units = (d.year, d.month, d.week, d.day, d.hour, d.minute, d.second);
            let (year, month, week, day, hour, minute, second) = units;
            json!({ "dur": [year, month, week, day, hour, minute, second, microseconds, precision] })
        }
        Value::List(items) => {
            // Lists of pairs are keyword lists in Elixir.
            let pair = |item: &Value| match item.as_tuple()? {
                [name @ (Value::Nil | Value::Bool(_)), value] => {
                    Some((Atom::new(&format!("{name:?}")), value.clone()))
                }
                [Value::Atom(name), value] => Some((*name, value.clone())),
                _ => None,
            };
            match items.iter().map(pair).collect::<Option<Vec<_>>>() {
                Some(pairs) => keyword(&pairs),
                None => Json::Array(items.iter().map(encode).collect()),
            }
        }
        Value::Tuple(items) => match &items[..] {
            [Value::DateTime(_), Value::Str(zone)] if &**zone == "Europe/Berlin" => {
                json!({ "dtz": [encode(&items[0])["dt"], &**zone] })
            }
            items => json!({ "t": items.iter().map(encode).collect::<Vec<_>>() }),
        },
        Value::Map(map) => {
            let mut pairs: Vec<_> = map.iter().map(|(k, v)| (encode(k), encode(v))).collect();
            pairs.sort_by_cached_key(|(key, _)| key.to_string());
            json!({ "m": pairs })
        }
        Value::Keyword(pairs) => keyword(&pairs.0),
        Value::Record(value) => record(value),
        Value::Struct(value) => instance(value.name, value.fields.iter()),
        Value::Union(value) => json!({ "u": [value.type_name.as_str(), encode(&value.value)] }),
        Value::Range(range) => {
            let bound = |bound: &Option<Value>| bound.as_ref().map_or(Json::Null, encode);
            let (lower, upper) = (bound(&range.lower), bound(&range.upper));
            json!({ "range": [lower, upper, range.bounds.as_str(), range.empty] })
        }
        Value::Vector(value) => json!({ "vec": value.0 }),
        Value::Hmac(value) => json!({ "hmac": hex(&value.hash) }),
        Value::Encrypted(value) => json!({ "enc": hex(&value.ciphertext) }),
        Value::Regex(value) => {
            let source = value.0.as_str();
            match source.strip_prefix("(?i)") {
                Some(source) => json!({ "regex": [source, "i"] }),
                None => json!({ "regex": [source, ""] }),
            }
        }
        Value::Function(value) => json!({ "fun": &*value.name }),
        Value::Type(type_) => type_name(type_),
        Value::Resource(resource) => json!({ "type": resource.name().as_str() }),
        other => json!({ "unknown": format!("{other:?}") }),
    }
}
fn type_name(type_: &ash::TypeRef) -> Json {
    match type_.array_inner() {
        Some(inner) => json!({ "t": [{ "a": "array" }, type_name(inner)] }),
        None => json!({ "type": type_.name().as_str() }),
    }
}

/// The message, field, path and variables of every error.
pub fn errors(error: TypeError) -> Json {
    error.into_details().into_iter().map(detail).collect()
}
fn detail(error: Result<ErrorDetail, AshError>) -> Json {
    match error {
        Ok(ErrorDetail { message, vars }) if vars.is_empty() => json!({ "message": message }),
        Ok(ErrorDetail { message, vars }) => json!({ "message": message, "vars": sorted(&vars) }),
        Err(error) => full_error(&error),
    }
}
fn sorted(vars: &Keyword) -> Json {
    let mut vars: Vec<_> = vars.iter().map(|(name, v)| (name.as_str(), encode(v))).collect();
    vars.sort_by_key(|(name, _)| *name);
    json!(vars)
}
pub fn full_error(error: &AshError) -> Json {
    let kind = error.name().rsplit('.').next().unwrap();
    let mut out = json!({ "kind": kind, "path": encode(&Value::list(error.path().to_vec())) });
    if error.is_class() {
        out["errors"] = error.errors().iter().map(full_error).collect();
        return out;
    }
    for name in ["field", "fields", "value"] {
        let value = encode(&error.get(name).cloned().unwrap_or(Value::Nil));
        if !value.is_null() && (name != "fields" || value != json!([])) {
            out[name] = value;
        }
    }
    out["text"] = json!(error.message_text().trim());
    out
}
