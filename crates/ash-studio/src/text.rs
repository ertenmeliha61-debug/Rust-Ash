//! Names, types and values, written for people.

use crate::blueprint::{Labels, Part};
use crate::phrases::{self, Filling, Phrase, Several, Text};
use ash::resource::DefaultValue;
use ash::resource::info::underscore;
use ash::types::{TypeRef, registry};
use ash::{Atom, Keyword, Value};

/// `Order` for `shop::Order`.
pub fn last_segment(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit(['.', ':']).next().unwrap_or(name)
}
/// `Order.place` for the action `shop::Order.place`.
pub fn short_action(id: &str) -> &str {
    id.rsplit("::").next().unwrap_or(id)
}
/// The name of a type of the developer in words: `Normalize sku` for `shop::NormalizeSku`. Nothing for a
/// closure, which has no name.
pub fn words(name: &str) -> Option<String> {
    if name.contains("{{") {
        return None;
    }
    Some(sentence(&underscore(last_segment(name)).replace('_', " ")))
}
/// The text with a capital letter in front.
pub fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A value as a developer writes it: `:paid`, `3` or `stock + 1`.
pub fn value(value: &Value) -> String {
    match value {
        Value::Decimal(_) => value.to_string(),
        value => format!("{value:?}"),
    }
}
/// The values of a list without its brackets, and the names in it without colons.
pub fn bare(given: &Value) -> String {
    let text = match given {
        Value::Atom(name) => return name.to_string(),
        Value::List(items) if items.iter().all(|item| matches!(item, Value::Atom(_))) => {
            let names: Vec<String> = items.iter().map(Value::to_string).collect();
            return names.join(", ");
        }
        given => value(given),
    };
    let inner = text.strip_prefix('[').and_then(|text| text.strip_suffix(']'));
    inner.map(str::to_owned).unwrap_or(text)
}
/// The names in an option that has one or several of them.
pub fn names(value: &Value) -> Vec<String> {
    match value {
        Value::Nil => vec![],
        Value::List(items) => items.iter().map(Value::to_string).collect(),
        value => vec![value.to_string()],
    }
}
pub fn default(default: &DefaultValue) -> String {
    match default {
        DefaultValue::Value(given) => value(given),
        DefaultValue::Lazy(function) => function.name.to_string(),
    }
}
/// Fills the variables of a message in: `must be at least %{min}`.
pub fn interpolate(message: &str, vars: &Keyword) -> String {
    let mut text = message.to_owned();
    for (name, given) in vars.iter() {
        let pattern = format!("%{{{name}}}");
        if text.contains(&pattern) {
            let given = match given {
                Value::Str(text) => text.to_string(),
                given => value(given),
            };
            text = text.replace(&pattern, &given);
        }
    }
    text
}

/// `string`, `OrderStatus` or `list of string`.
pub fn type_name(type_: &TypeRef, constraints: &Keyword) -> Text {
    let none = Keyword::new();
    if let Some(inner) = type_.array_inner() {
        let items = constraints.get_keyword("items").unwrap_or(&none);
        return phrases::LIST_OF.with([("type", type_name(inner, items).into())]);
    }
    if let Some(name) = record_type(type_, constraints) {
        return Text::own(last_segment(name.as_str()));
    }
    let short = type_.module().and_then(registry::short_name);
    let own = || last_segment(&type_.name()).to_owned();
    Text::Own(short.map(|name| name.to_string()).unwrap_or_else(own))
}
/// The name of the resource or struct that the values of a type are.
pub fn record_type(type_: &TypeRef, constraints: &Keyword) -> Option<Atom> {
    use ash::types::structs::InstanceOf;
    match type_.is("struct").then(|| InstanceOf::from_constraints(constraints))?? {
        InstanceOf::Resource(resource) => Some(resource.name()),
        InstanceOf::Struct(name) => Some(name),
    }
}
/// `at least 3 characters`, or the values of an enum.
pub fn constraints(type_: &TypeRef, constraints: &Keyword) -> Vec<Text> {
    let is_list = type_.is_array();
    if let Some(inner) = type_.array_inner() {
        let items = constraints.get_keyword("items").cloned().unwrap_or_default();
        let own = constraints.iter().filter_map(|(name, value)| constraint(name, value, is_list));
        let each = |text: Text| phrases::EACH.with([("constraint", text.into())]);
        return own.chain(self::constraints(inner, &items).into_iter().map(each)).collect();
    }
    if let Some(values) = type_.module().and_then(|module| module.enum_type()) {
        let values = phrases::any(values.values().iter().map(|value| value.value.to_string()));
        return vec![phrases::ONE_OF.with([("values", values)])];
    }
    let known = type_.module().map(|module| module.constraints()).unwrap_or_default();
    let is_default = |name: &Atom, value: &Value| {
        known.iter().any(|spec| spec.name == *name && spec.default.as_ref() == Some(value))
    };
    let own = constraints.iter().filter(|(name, value)| !is_default(name, value));
    own.filter_map(|(name, value)| constraint(name, value, is_list)).collect()
}
/// What is in a map or struct, or in each item of a list of them.
pub fn parts(type_: &TypeRef, constraints: &Keyword) -> Vec<Part> {
    if let Some(inner) = type_.array_inner() {
        return constraints
            .get_keyword("items")
            .map(|items| parts(inner, items))
            .unwrap_or_default();
    }
    constraints.get_keyword("fields").map(parts_of).unwrap_or_default()
}
fn parts_of(fields: &Keyword) -> Vec<Part> {
    let part = |(name, given): &(Atom, Value)| {
        let given = given.as_keyword()?;
        let type_ = given.get("type")?.as_type()?;
        let own = given.get_keyword("constraints").cloned().unwrap_or_default();
        let labels = given.get_keyword("labels").map(ash::Labels::from_keyword).unwrap_or_default();
        Some(Part {
            name: name.to_string(),
            type_: type_name(type_, &own),
            required: given.get_bool("allow_nil?") == Some(false),
            constraints: constraints(type_, &own),
            labels: Labels::of(name, &labels),
            description: given.get_str("description").map(str::to_owned),
            parts: parts(type_, &own),
        })
    };
    fields.iter().filter_map(part).collect()
}
/// `quantity (integer, at least 1)`
fn part(part: Part) -> Text {
    let optional = (!part.required).then(|| phrases::OPTIONAL.into());
    let about = std::iter::once(part.type_).chain(optional).chain(part.constraints).collect();
    phrases::PART.with([("name", part.name.into()), ("about", Several::List(about).into())])
}
fn constraint(name: &Atom, given: &Value, is_list: bool) -> Option<Text> {
    let things = || {
        let one = matches!(given, Value::Int(1));
        let phrase = match (is_list, one) {
            (true, true) => phrases::ITEM,
            (true, false) => phrases::ITEMS,
            (false, true) => phrases::CHARACTER,
            (false, false) => phrases::CHARACTERS,
        };
        phrase.with([("number", value(given).into())]).into()
    };
    let limit = |phrase: Phrase, value: Filling| phrase.with([("value", value)]);
    let plain = || value(given).into();
    Some(match (name.as_str(), given) {
        ("fields", Value::Keyword(fields)) => {
            let parts = parts_of(fields).into_iter().map(part).collect();
            phrases::WITH_PARTS.with([("parts", Several::All(parts).into())])
        }
        ("items" | "instance_of" | "empty_values", _) => return None,
        ("nil_items?" | "remove_nil_items?", Value::Bool(false)) => return None,
        (_, Value::Nil) => return None,
        // The names of the types say it already.
        ("precision", Value::Atom(_)) => return None,
        ("min", _) => limit(phrases::AT_LEAST, plain()),
        ("max", _) => limit(phrases::AT_MOST, plain()),
        ("greater_than", _) => limit(phrases::MORE_THAN, plain()),
        ("less_than", _) => limit(phrases::LESS_THAN, plain()),
        ("min_length", _) => limit(phrases::AT_LEAST, things()),
        ("max_length", _) => limit(phrases::AT_MOST, things()),
        ("match", _) => phrases::MATCHES.with([("pattern", plain())]),
        ("one_of", Value::List(_)) => {
            phrases::ONE_OF.with([("values", phrases::any(names(given)))])
        }
        ("one_of", _) => phrases::ONE_OF.with([("values", bare(given).into())]),
        ("trim?", Value::Bool(false)) => phrases::KEEPS_SPACES.into(),
        ("allow_empty?", Value::Bool(true)) => phrases::CAN_BE_EMPTY.into(),
        (name, _) => Text::Own(format!("{name}: {}", value(given))),
    })
}
