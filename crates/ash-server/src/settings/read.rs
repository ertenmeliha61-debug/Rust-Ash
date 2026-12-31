//! Reading values with serde. Knows where a problem is, never shows a value, and takes text for numbers.

use serde::de::value::StringDeserializer;
use serde::de::{self, DeserializeSeed, Deserializer, IntoDeserializer, Unexpected, Visitor};
use serde::forward_to_deserialize_any;
use std::fmt;
use toml::{Value, map::Map};

/// What is wrong with a value, and where inside of it.
#[derive(Debug)]
pub(super) struct Problem {
    pub path: Vec<String>,
    /// Nothing when the value is missing.
    pub message: Option<String>,
}
impl Problem {
    fn new(message: String) -> Problem {
        Problem { path: vec![], message: Some(message) }
    }
    fn at(name: &str, message: Option<String>) -> Problem {
        Problem { path: vec![name.to_owned()], message }
    }
    fn inside(mut self, name: &str) -> Problem {
        self.path.insert(0, name.to_owned());
        self
    }
}
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message.as_deref().unwrap_or("is missing"))
    }
}
impl std::error::Error for Problem {}
impl de::Error for Problem {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Problem::new(format!("is wrong: {message}"))
    }
    // The ones of serde show the value, which can be a secret.
    fn invalid_type(_: Unexpected<'_>, expected: &dyn de::Expected) -> Self {
        Problem::new(format!("has to be {expected}"))
    }
    fn invalid_value(_: Unexpected<'_>, expected: &dyn de::Expected) -> Self {
        Problem::new(format!("has to be {expected}"))
    }
    fn unknown_variant(_: &str, expected: &'static [&'static str]) -> Self {
        Problem::new(format!("has to be one of `{}`", expected.join("`, `")))
    }
    fn unknown_field(field: &str, expected: &'static [&'static str]) -> Self {
        let message = format!("is no setting. There are `{}`", expected.join("`, `"));
        Problem::at(field, Some(message))
    }
    fn missing_field(field: &'static str) -> Self {
        Problem::at(field, None)
    }
}

pub(super) struct Reader<'a>(pub &'a Value);

/// A text that is a number becomes one. Everything else is for the visitor to refuse.
macro_rules! numbers {
    ($($method:ident as $type:ty => $visit:ident),*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Problem> {
            match self.0.as_str().and_then(|text| text.trim().parse::<$type>().ok()) {
                Some(number) => visitor.$visit(number),
                None => self.deserialize_any(visitor),
            }
        }
    )*};
}
impl<'de> Deserializer<'de> for Reader<'_> {
    type Error = Problem;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Problem> {
        match self.0 {
            Value::String(text) => visitor.visit_str(text),
            Value::Integer(number) => visitor.visit_i64(*number),
            Value::Float(number) => visitor.visit_f64(*number),
            Value::Boolean(boolean) => visitor.visit_bool(*boolean),
            Value::Datetime(time) => visitor.visit_string(time.to_string()),
            Value::Array(values) => visitor.visit_seq(Items { values: values.iter(), index: 0 }),
            Value::Table(table) => {
                visitor.visit_map(Fields { fields: table.iter(), current: None })
            }
        }
    }
    numbers! {
        deserialize_i8 as i64 => visit_i64, deserialize_i16 as i64 => visit_i64,
        deserialize_i32 as i64 => visit_i64, deserialize_i64 as i64 => visit_i64,
        deserialize_i128 as i128 => visit_i128, deserialize_u8 as u64 => visit_u64,
        deserialize_u16 as u64 => visit_u64, deserialize_u32 as u64 => visit_u64,
        deserialize_u64 as u64 => visit_u64, deserialize_u128 as u128 => visit_u128,
        deserialize_f32 as f64 => visit_f64, deserialize_f64 as f64 => visit_f64,
        deserialize_bool as bool => visit_bool
    }
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Problem> {
        visitor.visit_some(self)
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Problem> {
        visitor.visit_newtype_struct(self)
    }
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Problem> {
        let Value::String(text) = self.0 else { return self.deserialize_any(visitor) };
        let texts = text.split(',').map(str::trim).filter(|text| !text.is_empty());
        let texts: Vec<Value> = texts.map(|text| Value::String(text.to_owned())).collect();
        visitor.visit_seq(Items { values: texts.iter(), index: 0 })
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Problem> {
        match self.0 {
            Value::String(text) => visitor.visit_enum(text.as_str().into_deserializer()),
            Value::Table(table) => {
                let fields = Fields { fields: table.iter(), current: None };
                visitor.visit_enum(de::value::MapAccessDeserializer::new(fields))
            }
            _ => self.deserialize_any(visitor),
        }
    }
    forward_to_deserialize_any! {
        char str string bytes byte_buf unit unit_struct tuple tuple_struct map struct identifier ignored_any
    }
}

struct Items<'a> {
    values: std::slice::Iter<'a, Value>,
    index: usize,
}
impl<'de> de::SeqAccess<'de> for Items<'_> {
    type Error = Problem;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Problem> {
        let Some(value) = self.values.next() else { return Ok(None) };
        let index = self.index.to_string();
        self.index += 1;
        seed.deserialize(Reader(value)).map(Some).map_err(|problem| problem.inside(&index))
    }
}
struct Fields<'a> {
    fields: <&'a Map<String, Value> as IntoIterator>::IntoIter,
    current: Option<(&'a String, &'a Value)>,
}
impl<'de> de::MapAccess<'de> for Fields<'_> {
    type Error = Problem;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Problem> {
        self.current = self.fields.next();
        let Some((name, _)) = self.current else { return Ok(None) };
        let name: StringDeserializer<Problem> = name.clone().into_deserializer();
        seed.deserialize(name).map(Some)
    }
    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Problem> {
        let Some((name, value)) = self.current else {
            return Err(Problem::new("is wrong: there is a value without a key".to_owned()));
        };
        seed.deserialize(Reader(value)).map_err(|problem| problem.inside(name))
    }
}
