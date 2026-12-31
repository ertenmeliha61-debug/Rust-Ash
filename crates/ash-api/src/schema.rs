//! JSON Schemas (draft 2020-12, as in OpenAPI 3.1) of what clients send and get.

use crate::{Api, Exposed};
use ash::manifest::{Action, Argument, Field, FieldKind, Type, TypeField, TypeKind};
use ash::policy::info::authorizes_fields;
use ash::resource::{AggregateKind, Cardinality};
use ash::{Keyword, Labels, Resource, Value};
use serde_json::{Map as JsonMap, Value as Json, json};
use std::collections::BTreeMap;

/// Describes the inputs and results of an [`Api`].
///
/// Types with a name are references, whose definitions are in [`Schemas::definitions`]. Embedded resources
/// have two: `Address` is what clients get, and `AddressInput` what they send.
#[derive(Clone, Copy)]
pub struct Schemas<'a> {
    api: &'a Api,
    prefix: &'a str,
    has_labels: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Input,
    Output,
}

impl<'a> Schemas<'a> {
    /// `prefix` is where the document has its definitions: `#/components/schemas/` in OpenAPI, and
    /// `#/$defs/` in a schema of its own.
    pub fn new(api: &'a Api, prefix: &'a str) -> Self {
        Schemas { api, prefix, has_labels: false }
    }
    /// Adds what fields and records are called for people as `x-labels`, by language. Extensions of JSON Schema begin with
    /// `x-`, and whoever does not know them ignores them.
    pub fn with_labels(self) -> Self {
        Schemas { has_labels: true, ..self }
    }
    fn labelled(&self, mut schema: Json, name: &str, labels: &Labels) -> Json {
        let labels = labels.or_usual(name);
        if self.has_labels && !labels.is_empty() {
            schema["x-labels"] = labels.to_json();
        }
        schema
    }
    /// What clients get for a record. Everything but the attributes that are selected by default is only
    /// there when it was asked for.
    pub fn record(&self, exposed: &Exposed) -> Json {
        self.reference(&self.record_name(exposed))
    }
    /// The object with the inputs of an action.
    pub fn inputs(&self, action: &Action) -> Json {
        self.arguments(&action.inputs)
    }
    /// The object with some inputs, such as the arguments of a calculation.
    pub fn arguments(&self, inputs: &[Argument]) -> Json {
        let required = inputs.iter().filter(|input| input.required == Some(true));
        let required: Vec<&str> = required.map(|input| input.name.as_str()).collect();
        let property = |input: &Argument| {
            let schema = nullable(self.of(&input.type_, Use::Input), input.allow_nil);
            let schema = described(schema, input.description.as_deref());
            (input.name.to_string(), self.labelled(schema, &input.name, &input.labels))
        };
        let mut schema = json!({
            "type": "object",
            "properties": inputs.iter().map(property).collect::<JsonMap<_, _>>(),
            "additionalProperties": false,
        });
        if !required.is_empty() {
            schema["required"] = required.into();
        }
        schema
    }
    /// What clients send for a type.
    pub fn input(&self, type_: &Type) -> Json {
        self.of(type_, Use::Input)
    }
    /// What clients get for a type, such as the result of a generic action.
    pub fn output(&self, type_: &Type) -> Json {
        self.of(type_, Use::Output)
    }
    /// `{"errors": [..]}`, see [`ClientError::to_json`](crate::ClientError::to_json).
    pub fn errors() -> Json {
        json!({
            "type": "object",
            "required": ["errors"],
            "properties": {"errors": {"type": "array", "items": {
                "type": "object",
                "required": ["code", "message"],
                "properties": {
                    "code": {"type": "string"},
                    "message": {"type": "string"},
                    "field": {"type": "string"},
                    "fields": {"type": "array", "items": {"type": "string"}},
                    "path": {"type": "array", "items": {"type": ["string", "integer"]}},
                },
            }}},
        })
    }
    /// The definitions of all records, enums, new types and embedded resources, by name.
    pub fn definitions(&self) -> BTreeMap<String, Json> {
        let mut definitions = BTreeMap::new();
        for exposed in self.api.resources() {
            let shape = &exposed.shape;
            let mut properties: JsonMap<String, Json> =
                shape.all_fields().map(|field| self.property(exposed.resource, field)).collect();
            for (relationship, destination) in self.api.relationships(exposed) {
                let one = self.record(destination);
                let schema = match relationship.cardinality {
                    Cardinality::Many => json!({"type": "array", "items": one}),
                    _ => nullable(one, true),
                };
                let schema = described(schema, relationship.description.as_deref());
                let schema = self.labelled(schema, &relationship.name, &relationship.labels);
                properties.insert(relationship.name.to_string(), schema);
            }
            // A primary key does not have to be public.
            let key = shape.primary_key.iter().filter(|name| shape.fields.contains_key(*name));
            let required: Vec<&str> = key.map(|name| name.as_str()).collect();
            let schema = json!({"type": "object", "properties": properties, "required": required});
            let schema = described(schema, shape.description.as_deref());
            definitions.insert(self.record_name(exposed), self.labelled(schema, "", &shape.labels));
        }
        for type_ in &self.api.manifest().types {
            let name = self.type_name(type_);
            let Some(shape) = &type_.resource else {
                definitions.insert(format!("{name}Input"), self.own(type_, Use::Input));
                definitions.insert(name, self.own(type_, Use::Output));
                continue;
            };
            // Nobody can ask for the calculations of an embedded resource.
            let attributes = shape.fields_by_kind(FieldKind::Attribute);
            let properties: JsonMap<_, _> =
                attributes.map(|field| self.property(shape.module, field)).collect();
            let schema = json!({"type": "object", "properties": properties});
            definitions.insert(name.clone(), described(schema, shape.description.as_deref()));
            let writable = shape.all_fields().filter(|field| field.writable);
            let input = |field: &Field| {
                let schema = nullable(self.of(&field.type_, Use::Input), field.allow_nil);
                let schema = described(schema, field.description.as_deref());
                (field.name.to_string(), self.labelled(schema, &field.name, &field.labels))
            };
            let properties: JsonMap<_, _> = writable.map(input).collect();
            let schema = json!({"type": "object", "properties": properties});
            definitions
                .insert(format!("{name}Input"), described(schema, shape.description.as_deref()));
        }
        // An enum is the same in both directions.
        let same: Vec<String> = (definitions.iter())
            .filter(|(name, input)| {
                let output = name.strip_suffix("Input").and_then(|name| definitions.get(name));
                output == Some(*input) && input.get("enum").is_some()
            })
            .map(|(name, _)| name.clone())
            .collect();
        same.iter().for_each(|name| drop(definitions.remove(name)));
        definitions
    }
    /// What clients get for a field. It is `null` when a field policy hides it, which is never so for the
    /// primary key.
    fn property(&self, resource: Resource, field: &Field) -> (String, Json) {
        let can_be_hidden = !field.primary_key && authorizes_fields(resource);
        let mut schema = self.of(&field.type_, Use::Output);
        if let (Some(AggregateKind::Sum), Some(schema)) =
            (&field.aggregate_kind, schema.as_object_mut())
        {
            // What each number has to be says nothing about all of them together.
            schema.retain(|name, _| !["minimum", "maximum"].contains(&name.as_str()));
        }
        let schema = nullable(schema, field.allow_nil || can_be_hidden);
        let schema = described(schema, field.description.as_deref());
        (field.name.to_string(), self.labelled(schema, &field.name, &field.labels))
    }
    fn reference(&self, name: &str) -> Json {
        json!({"$ref": format!("{}{name}", self.prefix)})
    }
    fn record_name(&self, exposed: &Exposed) -> String {
        let is_same = |other: &&Exposed| other.shape.name == exposed.shape.name;
        match self.api.resources().iter().filter(is_same).count() {
            1 => exposed.shape.name.clone(),
            _ => full_name(exposed.resource.name().as_str()),
        }
    }
    /// The short name, unless something else has it as well.
    fn type_name(&self, type_: &Type) -> String {
        let manifest = self.api.manifest();
        let types = manifest.types.iter().filter(|other| other.name == type_.name).count();
        let records = self.api.resources().iter().filter(|e| e.shape.name == type_.name).count();
        match (types + records, &type_.module) {
            (0 | 1, _) | (_, None) => type_.name.clone(),
            (_, Some(module)) => full_name(module.name().as_str()),
        }
    }
    /// A type where it is used.
    fn of(&self, type_: &Type, use_: Use) -> Json {
        let named = |type_: &Type| {
            let name = self.type_name(type_);
            match use_ {
                Use::Input if !is_enum(type_) => self.reference(&format!("{name}Input")),
                _ => self.reference(&name),
            }
        };
        match type_.kind {
            TypeKind::TypeRef => {
                let definition = type_.module.as_ref().and_then(|m| self.api.definition(m));
                named(definition.unwrap_or(type_))
            }
            TypeKind::EmbeddedResource => {
                let types = &self.api.manifest().types;
                let is_it = |other: &&Type| {
                    let shape = other.resource.as_ref();
                    shape.is_some_and(|shape| Some(shape.module) == type_.resource_module)
                };
                types.iter().find(is_it).map_or_else(|| json!({"type": "object"}), named)
            }
            TypeKind::Resource => {
                let resource = type_.effective_resource().and_then(|r| self.api.of_resource(r));
                resource.map_or_else(|| json!({"type": "object"}), |exposed| self.record(exposed))
            }
            _ => self.own(type_, use_),
        }
    }
    /// A type, written out.
    fn own(&self, type_: &Type, use_: Use) -> Json {
        let text = |format: &str| json!({"type": "string", "format": format});
        let constraints = &type_.constraints;
        match type_.kind {
            TypeKind::String | TypeKind::CiString | TypeKind::Atom => {
                let mut schema = json!({"type": "string"});
                limit(
                    &mut schema,
                    constraints,
                    &[("min_length", "minLength"), ("max_length", "maxLength")],
                );
                if let Some(values) = constraints.get("one_of").and_then(Value::as_list) {
                    schema["enum"] = values.iter().map(Value::to_json).collect();
                }
                schema
            }
            TypeKind::Integer => {
                let mut schema = json!({"type": "integer"});
                limit(&mut schema, constraints, &[("min", "minimum"), ("max", "maximum")]);
                schema
            }
            TypeKind::Float => {
                let mut schema = json!({"type": "number"});
                limit(&mut schema, constraints, &[("min", "minimum"), ("max", "maximum")]);
                schema
            }
            TypeKind::Decimal => match use_ {
                Use::Input => {
                    json!({"type": ["string", "number"], "description": "A decimal number"})
                }
                Use::Output => json!({"type": "string", "description": "A decimal number"}),
            },
            TypeKind::Boolean => json!({"type": "boolean"}),
            TypeKind::Uuid => text("uuid"),
            TypeKind::Date => text("date"),
            TypeKind::Time | TypeKind::TimeUsec => {
                json!({"type": "string", "description": "HH:MM:SS"})
            }
            TypeKind::DateTime | TypeKind::UtcDatetime | TypeKind::UtcDatetimeUsec => {
                text("date-time")
            }
            TypeKind::NaiveDatetime => {
                json!({"type": "string", "description": "A date and time without an offset"})
            }
            TypeKind::Duration => text("duration"),
            TypeKind::Binary => json!({"type": "string", "contentEncoding": "base64"}),
            TypeKind::Enum => {
                let values = type_.values.iter().flatten().map(Value::to_json);
                json!({"enum": values.collect::<Vec<_>>()})
            }
            TypeKind::Array => {
                let item = type_.item_type.as_deref();
                let item = item.map_or_else(|| json!({}), |item| self.of(item, use_));
                let mut schema = json!({"type": "array", "items": item});
                limit(
                    &mut schema,
                    constraints,
                    &[("min_length", "minItems"), ("max_length", "maxItems")],
                );
                schema
            }
            TypeKind::Union => {
                let members = type_.members.iter().flatten().map(|member| {
                    json!({
                        "type": "object",
                        "required": ["type", "value"],
                        "properties": {
                            "type": {"const": member.name.as_str()},
                            "value": nullable(self.of(&member.type_, use_), true),
                        },
                    })
                });
                json!({"oneOf": members.collect::<Vec<_>>()})
            }
            TypeKind::Tuple => {
                let elements = type_.nested_fields().iter();
                let elements: Vec<Json> =
                    elements.map(|element| self.part(element, use_)).collect();
                match elements.is_empty() {
                    true => json!({"type": "array"}),
                    false => json!({"type": "array", "prefixItems": elements}),
                }
            }
            TypeKind::Map | TypeKind::Struct | TypeKind::Keyword => {
                let fields = type_.nested_fields();
                if fields.is_empty() {
                    return json!({"type": "object"});
                }
                let property = |field: &TypeField| (field.name.to_string(), self.part(field, use_));
                let required = fields.iter().filter(|field| !field.allow_nil);
                let required: Vec<&str> = required.map(|field| field.name.as_str()).collect();
                let properties: JsonMap<_, _> = fields.iter().map(property).collect();
                let mut schema = json!({"type": "object", "properties": properties});
                if !required.is_empty() {
                    schema["required"] = required.into();
                }
                schema
            }
            TypeKind::TypeRef | TypeKind::EmbeddedResource | TypeKind::Resource => {
                self.of(type_, use_)
            }
            TypeKind::Term | TypeKind::Unknown => json!({}),
        }
    }
    fn part(&self, field: &TypeField, use_: Use) -> Json {
        let schema = nullable(self.of(&field.type_, use_), field.allow_nil);
        self.labelled(described(schema, field.description.as_deref()), &field.name, &field.labels)
    }
}

fn is_enum(type_: &Type) -> bool {
    type_.kind == TypeKind::Enum
}
/// `my_app::Blog::Post` and `MyApp.Blog.Post` as a name that every tool accepts.
fn full_name(name: &str) -> String {
    let parts = name.split(|char: char| !char.is_ascii_alphanumeric() && char != '_');
    parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join("_")
}
fn limit(schema: &mut Json, constraints: &Keyword, names: &[(&str, &str)]) {
    for (ours, theirs) in names {
        match constraints.get(*ours) {
            Some(value @ (Value::Int(_) | Value::Float(_))) => schema[*theirs] = value.to_json(),
            _ => continue,
        }
    }
}
/// The same schema for a value that can also be `null`.
fn nullable(mut schema: Json, allow_nil: bool) -> Json {
    if !allow_nil || schema == json!({}) {
        return schema;
    }
    match schema.get("type").cloned() {
        Some(Json::String(type_)) if schema.get("enum").is_none() => {
            schema["type"] = json!([type_, "null"]);
            schema
        }
        _ => json!({"anyOf": [schema, {"type": "null"}]}),
    }
}
/// A schema with a description. Next to a reference it is allowed as well.
fn described(mut schema: Json, description: Option<&str>) -> Json {
    if let Some(description) = description {
        schema["description"] = description.into();
    }
    schema
}
