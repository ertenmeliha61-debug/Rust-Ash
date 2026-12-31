//! What a job gets, as JSON, and back.

use ash::resource::ActionType;
use ash::types::{cast_from_embedded, cast_input, dump_to_embedded};
use ash::{
    Action, AshError, Atom, Keyword, Map, Opts, Query, Record, Resource, Result, TypeRef, Value,
};
use serde_json::{Map as JsonMap, Value as Json, json};

/// What an action is called with later.
#[derive(Clone, Default)]
pub(crate) struct Call {
    pub key: Option<Map>,
    pub input: Map,
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    /// Does not call the action, but adds a job for each record that the trigger is about.
    pub scan: bool,
}

impl Call {
    pub fn encode(&self, resource: Resource, action: &Action) -> Result<Json> {
        let needs_key = matches!(action.type_, ActionType::Update | ActionType::Destroy);
        if needs_key && self.key.is_none() && !self.scan {
            return Err(AshError::framework(format!(
                "`{}.{}` needs to know which record it is about: add `.record(&record)`",
                resource.name(),
                action.name
            )));
        }
        let key = self.key.as_ref().map(|key| dump(resource, action, key, Fields::Key));
        Ok(json!({
            "key": key.transpose()?,
            "input": dump(resource, action, &self.input, Fields::Input)?,
            "actor": self.actor.as_ref().map(dump_person).transpose()?,
            "tenant": self.tenant.as_ref().map(dump_person).transpose()?,
            "scan": self.scan,
        }))
    }
    /// Blocks, because an actor that is a record is read again.
    pub fn decode(resource: Resource, action: &Action, json: &Json) -> Result<Decoded> {
        let person = |name: &str| match &json[name] {
            Json::Null => Ok(Some(None)),
            person => Ok::<_, AshError>(load_person(person)?.map(Some)),
        };
        let Some(actor) = person("actor")? else { return Ok(Decoded::Gone("actor")) };
        let Some(tenant) = person("tenant")? else { return Ok(Decoded::Gone("tenant")) };
        let key = json["key"].as_object().map(|key| cast(resource, action, key, Fields::Key));
        let empty = JsonMap::new();
        let input = json["input"].as_object().unwrap_or(&empty);
        Ok(Decoded::Call(Call {
            key: key.transpose()?,
            input: cast(resource, action, input, Fields::Input)?,
            actor,
            tenant,
            scan: json["scan"] == true,
        }))
    }
}
pub(crate) enum Decoded {
    Call(Call),
    /// The actor or tenant was a record that does not exist any more.
    Gone(&'static str),
}

#[derive(Clone, Copy, PartialEq)]
enum Fields {
    Key,
    Input,
}
/// The type of an attribute of the key, or of an input.
fn type_of(
    resource: Resource,
    action: &Action,
    name: Atom,
    fields: Fields,
) -> Result<(&TypeRef, &Keyword)> {
    let argument = action.arguments.iter().find(|argument| argument.name == name);
    if fields == Fields::Input
        && let Some(argument) = argument
    {
        return Ok((&argument.type_, &argument.constraints));
    }
    let is_known = match fields {
        Fields::Key => resource.primary_key().contains(&name),
        Fields::Input => resource.is_action_input(action.name, name.as_str()),
    };
    match resource.attribute(name).filter(|_| is_known) {
        Some(attribute) => Ok((&attribute.type_, &attribute.constraints)),
        None => Err(AshError::framework(format!(
            "`{}.{}` has no input `{name}`",
            resource.name(),
            action.name
        ))),
    }
}
fn name_of(key: &Value) -> Result<Atom> {
    let name = key.as_text().map(Atom::new);
    name.ok_or_else(|| AshError::framework("the names of the input have to be texts"))
}
fn dump(resource: Resource, action: &Action, values: &Map, fields: Fields) -> Result<Json> {
    let mut json = JsonMap::new();
    for (key, value) in values.iter() {
        let name = name_of(key)?;
        let (type_, constraints) = type_of(resource, action, name, fields)?;
        let dumped = cast_input(type_, value.clone(), constraints)
            .and_then(|value| dump_to_embedded(type_, value, constraints));
        let dumped = dumped.map_err(|_| unusable(name, type_))?;
        json.insert(name.to_string(), dumped.to_json());
    }
    Ok(Json::Object(json))
}
fn cast(
    resource: Resource,
    action: &Action,
    values: &JsonMap<String, Json>,
    fields: Fields,
) -> Result<Map> {
    let cast_one = |(name, value): (&String, &Json)| {
        let name = Atom::new(name);
        let (type_, constraints) = type_of(resource, action, name, fields)?;
        let value = cast_from_embedded(type_, Value::from(value.clone()), constraints);
        Ok((name, value.map_err(|_| unusable(name, type_))?))
    };
    values.iter().map(cast_one).collect()
}
/// Without the value, which can be a secret.
fn unusable(name: Atom, type_: &TypeRef) -> AshError {
    let message = format!("is not a value that can be kept for later as {type_}");
    AshError::invalid_argument(name, message)
}

/// An actor or tenant. A record can have changed until the job runs, and can have secrets, so only its key is kept.
fn dump_person(person: &Value) -> Result<Json> {
    let Some(record) = person.as_record() else { return Ok(json!({ "value": person.to_json() })) };
    let tenant = record.get_metadata("tenant").cloned().and_then(Value::into_option);
    Ok(json!({
        "resource": record.resource.name().as_str(),
        "key": dump_key(record)?,
        "tenant": tenant.map(|tenant| tenant.to_json()),
    }))
}
/// The primary key of a record.
pub(crate) fn dump_key(record: &Record) -> Result<Json> {
    let resource = record.resource;
    let mut json = JsonMap::new();
    for name in resource.primary_key() {
        let Some(attribute) = resource.attribute(*name) else { continue };
        let (type_, constraints) = (&attribute.type_, &attribute.constraints);
        let value = dump_to_embedded(type_, record.value(*name), constraints);
        let value = value.map_err(|_| unusable(*name, type_))?;
        json.insert(name.to_string(), value.to_json());
    }
    Ok(Json::Object(json))
}
/// `None` when the record is gone.
fn load_person(json: &Json) -> Result<Option<Value>> {
    let Some(name) = json["resource"].as_str() else {
        return Ok(Some(Value::from(json["value"].clone())));
    };
    let resource = Resource::lookup(name).ok_or_else(|| {
        AshError::framework(format!("this program does not know the resource `{name}` of an actor"))
    })?;
    let mut key = Map::new();
    for name in resource.primary_key() {
        let Some(attribute) = resource.attribute(*name) else { continue };
        let (type_, constraints) = (&attribute.type_, &attribute.constraints);
        let value = Value::from(json["key"][name.as_str()].clone());
        let value = cast_from_embedded(type_, value, constraints);
        key.put(*name, value.map_err(|_| unusable(*name, type_))?);
    }
    let tenant = Value::from(json["tenant"].clone());
    let record = find(resource, key, None, tenant)?;
    Ok(record.map(Value::from))
}
/// Reads a record by its key, whoever may see it.
pub(crate) fn find(
    resource: Resource,
    key: Map,
    condition: Option<ash::Expr>,
    tenant: Value,
) -> Result<Option<Record>> {
    let query = Query::new(resource).filter(key);
    let query = condition.into_iter().fold(query, Query::filter);
    ash::read_one(query, Opts::new().authorize(false).tenant(tenant))
}
