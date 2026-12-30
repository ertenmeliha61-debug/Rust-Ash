//! Values that `tools/differential/definitions/terms.ex` wrote.

use super::support::Definition;
use super::{random, seeded_definitions, shown_definitions};
use ash::{Atom, Keyword, Map, Record, Resource, Value};
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::sync::LazyLock;

/// The resources that values can refer to.
static RESOURCES: LazyLock<HashMap<&str, Resource>> = LazyLock::new(|| {
    let definitions = random::definitions()
        .into_iter()
        .chain(shown_definitions::definitions())
        .chain(seeded_definitions::definitions());
    let resources = definitions.filter_map(|definition| match definition {
        Definition::Resource(name, build) => Some((name, build().ok()?)),
        Definition::Domain(..) => None,
    });
    resources.collect()
});

pub fn pairs(pairs: &Json) -> Keyword {
    let pairs = pairs.as_array().unwrap().iter();
    Keyword(pairs.map(|pair| (Atom::new(pair[0].as_str().unwrap()), decode(&pair[1]))).collect())
}
fn list(items: &Json) -> Vec<Value> {
    items.as_array().unwrap().iter().map(decode).collect()
}

pub fn decode(json: &Json) -> Value {
    let (kind, value) = match json {
        Json::Object(object) => object.iter().next().unwrap(),
        Json::Array(_) => return Value::list(list(json)),
        other => return other.clone().into(),
    };
    let text = || value.as_str().unwrap();
    match kind.as_str() {
        "atom" => Value::atom(text()),
        "module" => match RESOURCES.get(text()) {
            Some(resource) => (*resource).into(),
            None => Value::atom(text()),
        },
        "float" => value.as_f64().unwrap().into(),
        "decimal" => Value::decimal(text().parse::<bigdecimal::BigDecimal>().unwrap()),
        "date" => Value::Date(text().parse().unwrap()),
        "datetime" => Value::DateTime(text().parse().unwrap()),
        "ci" => Value::ci_string(text()),
        "keyword" => pairs(value).into(),
        "record" => {
            let mut record = Record::new(RESOURCES[value[0].as_str().unwrap()]);
            for (name, value) in &pairs(&value[1]) {
                record.put(*name, value.clone());
            }
            record.into()
        }
        "tuple" => Value::Tuple(list(value).into()),
        "map" => {
            let mut map = Map::new();
            for pair in value.as_array().unwrap() {
                map.insert(decode(&pair[0]), decode(&pair[1]));
            }
            map.into()
        }
        other => panic!("unknown kind of value: {other}"),
    }
}

/// The opposite of [`decode`].
pub fn encode(value: &Value) -> Json {
    let pairs = |pairs: &Keyword| -> Json {
        pairs.iter().map(|(name, value)| json!([name.as_str(), encode(value)])).collect()
    };
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => (*value).into(),
        Value::Int(value) => i64::try_from(*value).unwrap().into(),
        Value::Str(text) => (&**text).into(),
        Value::Float(value) => json!({ "float": value }),
        Value::Atom(name) => json!({ "atom": name.as_str() }),
        Value::Decimal(value) => json!({ "decimal": value.to_string() }),
        Value::CiString(_) => json!({ "ci": value.to_string() }),
        Value::List(items) => items.iter().map(encode).collect(),
        Value::Keyword(keyword) => json!({ "keyword": pairs(keyword) }),
        other => panic!("{other:?} has no JSON form"),
    }
}
