//! What the names and types of the schema stand for, and the values on both sides.

use crate::names::Taken;
use ash::Result;
use ash_api::{ClientError, List, Problem};
use async_graphql::dynamic::{FieldValue, InputValue, TypeRef};
use async_graphql::{Name, Value};
use serde_json::{Map as JsonMap, Value as Json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The types of a schema, by name. The ones that are not here are scalars.
#[derive(Default)]
pub(crate) struct Defs {
    pub enums: HashMap<String, EnumDef>,
    pub inputs: HashMap<String, Known>,
    /// Inputs with one field for each member of a union.
    pub union_inputs: HashMap<String, Known>,
    /// The inputs that are filters, for a resource or for a value.
    pub filters: HashSet<String>,
    pub objects: HashSet<String>,
    /// The type of each member, and whether the value is in its field `value`.
    pub unions: HashMap<String, HashMap<String, (String, bool)>>,
    pub records: HashMap<String, RecordDef>,
}
#[derive(Default)]
pub(crate) struct EnumDef {
    pub to_ash: HashMap<String, Json>,
    pub to_graphql: HashMap<String, Name>,
}
/// A resource. These are the fields that have to be selected.
#[derive(Default)]
pub(crate) struct RecordDef {
    pub key: Vec<String>,
    pub fields: HashMap<String, Source>,
}
pub(crate) enum Source {
    /// An attribute or aggregate.
    Plain(String),
    Calculation(String, Known),
    /// A relationship, with the type of the related records.
    Related(String, String, Known),
}
/// The arguments of a field, or the fields of an input, by their name in GraphQL.
pub(crate) type Known = HashMap<String, Input>;
#[derive(Clone)]
pub(crate) struct Input {
    /// The name in Ash.
    pub name: String,
    pub type_: TypeRef,
}

/// Collects arguments, or the fields of an input.
#[derive(Default)]
pub(crate) struct Inputs {
    pub known: Known,
    pub values: Vec<InputValue>,
    taken: Taken,
}
impl Inputs {
    /// `what` is for people, for the case that there is one with this name already.
    pub fn add(
        &mut self,
        graphql: &str,
        name: &str,
        type_: TypeRef,
        description: Option<&str>,
        what: String,
    ) -> Result<()> {
        self.taken.take(graphql, what)?;
        let mut value = InputValue::new(graphql, type_.clone());
        if let Some(description) = description {
            value = value.description(description);
        }
        self.values.push(value);
        self.known.insert(graphql.to_owned(), Input { name: name.to_owned(), type_ });
        Ok(())
    }
}

/// Stands for a variable that was not given. No client can write this name.
const MISSING: &str = "\0missing";
pub(crate) fn missing() -> Value {
    Value::Enum(Name::new(MISSING))
}
pub(crate) fn is_missing(value: &Value) -> bool {
    matches!(value, Value::Enum(name) if name == MISSING)
}
fn invalid(message: &str) -> ClientError {
    ClientError::invalid(Problem::new("invalid", message))
}
/// Adds the field to an error that does not know it yet.
pub(crate) fn at(mut error: ClientError, field: &str) -> ClientError {
    for problem in &mut error.problems {
        if problem.fields.is_empty() {
            problem.field.get_or_insert_with(|| field.to_owned());
        }
    }
    error
}

impl Defs {
    /// What a client has sent, as `ash-api` takes it. The validation of `async-graphql` lets some
    /// mistakes pass when variables are missing, so nothing is taken for granted here.
    pub fn input(&self, type_: &TypeRef, value: Value) -> Result<Json, ClientError> {
        match (type_, value) {
            (_, Value::Null) => Ok(Json::Null),
            (_, value) if is_missing(&value) => Ok(Json::Null),
            (TypeRef::NonNull(inner), value) => self.input(inner, value),
            (TypeRef::List(inner), Value::List(items)) => {
                items.into_iter().map(|item| self.input(inner, item)).collect()
            }
            // GraphQL takes a single value for a list with one item.
            (TypeRef::List(inner), value) => Ok(Json::Array(vec![self.input(inner, value)?])),
            (TypeRef::Named(name), value) => self.named_input(name, value),
        }
    }
    fn named_input(&self, type_: &str, value: Value) -> Result<Json, ClientError> {
        if let Some(def) = self.enums.get(type_) {
            let text = match &value {
                Value::Enum(name) => name.as_str(),
                Value::String(text) => text,
                _ => "",
            };
            return def
                .to_ash
                .get(text)
                .cloned()
                .ok_or_else(|| invalid("is not one of the values"));
        }
        let union = self.union_inputs.get(type_);
        let Some(known) = union.or_else(|| self.inputs.get(type_)) else {
            return value.into_json().map_err(ClientError::internal);
        };
        let Value::Object(fields) = value else { return Err(invalid("has to be an object")) };
        let mut json = JsonMap::new();
        for (name, value) in fields {
            if is_missing(&value) {
                continue;
            }
            let Some(input) = known.get(name.as_str()) else {
                let problem = Problem::new("unknown_input", "there is no such input");
                return Err(ClientError::invalid(problem.field(name.as_str())));
            };
            let value = self.input(&input.type_, value).map_err(|error| at(error, &name))?;
            // A filter without anything in it, maybe because of a variable that was not given, does not
            // ask for anything. Ash would look for `true`.
            let is_empty = value.as_object().is_some_and(JsonMap::is_empty) || value.is_null();
            if is_empty && self.filters.contains(input.type_.type_name()) {
                continue;
            }
            json.insert(input.name.clone(), value);
        }
        if union.is_none() {
            return Ok(Json::Object(json));
        }
        match json.into_iter().collect::<Vec<_>>().as_mut_slice() {
            [(member, value)] if !value.is_null() => {
                let member = Json::from(std::mem::take(member));
                Ok(Json::from_iter([("type", member), ("value", value.take())]))
            }
            _ => Err(invalid("needs exactly one of its fields")),
        }
    }

    /// What `ash-api` shows, as a value of this type.
    pub fn output<'a>(
        &self,
        type_: &TypeRef,
        json: Cow<'a, Json>,
    ) -> Result<Option<FieldValue<'a>>, ClientError> {
        let wrong = || ClientError::internal(format!("a value does not fit the type {type_}"));
        if json.is_null() {
            return if matches!(type_, TypeRef::NonNull(_)) { Err(wrong()) } else { Ok(None) };
        }
        let name = match type_ {
            TypeRef::NonNull(inner) => return self.output(inner, json),
            TypeRef::List(inner) => {
                let items: Vec<Cow<'a, Json>> = match json {
                    Cow::Borrowed(Json::Array(items)) => items.iter().map(Cow::Borrowed).collect(),
                    Cow::Owned(Json::Array(items)) => items.into_iter().map(Cow::Owned).collect(),
                    _ => return Err(wrong()),
                };
                let item = |json| Ok(self.output(inner, json)?.unwrap_or(FieldValue::NULL));
                let items: Result<Vec<_>, ClientError> = items.into_iter().map(item).collect();
                return Ok(Some(FieldValue::list(items?)));
            }
            TypeRef::Named(name) => &**name,
        };
        if self.objects.contains(name) {
            return Ok(Some(object(json)));
        }
        if let Some(def) = self.enums.get(name) {
            let name = def.to_graphql.get(&*text(&json)).ok_or_else(wrong)?;
            return Ok(Some(FieldValue::value(Value::Enum(name.clone()))));
        }
        if let Some(members) = self.unions.get(name) {
            let member = json.get("type").and_then(Json::as_str);
            let (type_, is_wrapped) =
                member.and_then(|member| members.get(member)).ok_or_else(wrong)?;
            let value = match (is_wrapped, json) {
                (true, json) => json,
                (false, Cow::Borrowed(json)) => Cow::Borrowed(&json["value"]),
                (false, Cow::Owned(mut json)) => Cow::Owned(json["value"].take()),
            };
            if value.is_null() {
                return Ok(None);
            }
            return Ok(Some(object(value).with_type(type_.clone())));
        }
        let value = Value::from_json(json.into_owned()).map_err(ClientError::internal)?;
        Ok(Some(FieldValue::value(value)))
    }
}
/// The fields take what they need out of the JSON.
fn object(json: Cow<'_, Json>) -> FieldValue<'_> {
    match json {
        Cow::Borrowed(json) => FieldValue::borrowed_any(json),
        Cow::Owned(json) => FieldValue::owned_any(json),
    }
}
/// The key of a value in [`EnumDef::to_graphql`].
pub(crate) fn text(json: &Json) -> Cow<'_, str> {
    match json {
        Json::String(text) => Cow::Borrowed(text),
        json => Cow::Owned(json.to_string()),
    }
}

/// Takes the arguments that say which records to read out of the others.
pub(crate) fn list_of(args: &mut JsonMap<String, Json>) -> Result<List, ClientError> {
    let mut number = |name: &str| match args.remove(name) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => {
            let number = value.as_u64().and_then(|number| usize::try_from(number).ok());
            let problem = Problem::new("invalid_page", "has to be a number that is not negative");
            number.map(Some).ok_or_else(|| ClientError::invalid(problem.field(name)))
        }
    };
    let (limit, offset) = (number("limit")?, number("offset")?);
    let mut text = |name: &str| Some(args.remove(name)?.as_str()?.to_owned());
    let (after, before) = (text("after"), text("before"));
    let sort = args.remove("sort").and_then(|sort| {
        let part = |sort: &Json| {
            let order = sort.get("order").and_then(Json::as_str).unwrap_or_default();
            Some(format!("{order}{}", sort.get("field")?.as_str()?))
        };
        let parts: Vec<String> = sort.as_array()?.iter().filter_map(part).collect();
        Some(parts.join(","))
    });
    let filter = args.remove("filter").filter(|filter| !filter.is_null());
    Ok(List { filter, sort, limit, offset, after, before, ..Default::default() })
}
