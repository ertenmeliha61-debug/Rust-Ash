//! TypeScript types of what clients send and get, for people and for AI models that write a client.
//!
//! They are made from the same schemas as the OpenAPI document. The comment of each field has its names in all
//! languages, so that nobody has to translate them again.

use crate::known::is_file;
use ash::resource::ActionType;
use ash::{Atom, Resource, manifest};
use ash_api::schema::Schemas;
use ash_api::{Api, Exposed};
use serde_json::{Map, Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const PREFIX: &str = "#/";
/// What a page has, in the order in which it is useful.
const PAGE: [&str; 5] = ["data", "more", "after", "before", "count"];
const LANGUAGES: [&str; 5] = ["ko", "ja", "en", "zh-TW", "zh-CN"];

/// Marks a file in a schema.
const FILE: &str = "x-file";
const SENT_AS_FORM: &str = "Sent as a form (`multipart/form-data`)";

/// The types of all actions, and of everything in them.
pub(crate) fn file(api: &Api) -> String {
    let writer = Writer::new(api);
    let mut out = String::from(
        "// Made by Ash Studio from the definitions of the backend. Names for people are given by language.\n",
    );
    for name in writer.definitions.keys() {
        out.push('\n');
        writer.definition(&mut out, name, Extent::All);
    }
    for exposed in api.resources() {
        for action in &exposed.actions {
            out.push('\n');
            writer.action(&mut out, exposed, action);
        }
    }
    out
}
/// The types of one action, with those that it uses but not the related records. Nothing when clients can not
/// call it.
pub(crate) fn action(api: &Api, resource: Resource, name: Atom) -> Option<String> {
    let exposed = api.of_resource(resource)?;
    let action = exposed.action(&name)?;
    let writer = Writer::new(api);
    let mut out = String::new();
    writer.action(&mut out, exposed, action);
    let mut used = BTreeSet::new();
    writer.used(&writer.inputs(exposed, action), &mut used);
    writer.used(&writer.answer(exposed, action), &mut used);
    // What an action returns itself is all that there is.
    let extent = match action.type_ {
        ActionType::Action => Extent::Always,
        _ => Extent::Own,
    };
    for name in used {
        out.push('\n');
        writer.definition(&mut out, &name, extent);
    }
    Some(out)
}

struct Writer<'a> {
    api: &'a Api,
    definitions: BTreeMap<String, Json>,
    /// The definitions of records, with the fields that are there when nothing else is asked for, and the
    /// relationships.
    records: BTreeMap<String, Record>,
}
struct Record {
    /// All fields and relationships, in the order in which they are defined.
    names: Vec<String>,
    always: BTreeSet<String>,
    related: BTreeSet<String>,
}
/// Which fields of a record are written.
#[derive(Clone, Copy, PartialEq)]
enum Extent {
    All,
    /// Not the related records.
    Own,
    /// Only what is there when nothing else is asked for.
    Always,
}
impl<'a> Writer<'a> {
    fn new(api: &'a Api) -> Self {
        let schemas = Schemas::new(api, PREFIX).with_labels();
        let record = |exposed: &Exposed| {
            let fields = exposed.shape.all_fields();
            let always = fields
                .filter(|field| field.kind == manifest::FieldKind::Attribute)
                .filter(|field| field.select_by_default || field.primary_key)
                .map(|field| field.name.to_string());
            let related = api.relationships(exposed).map(|(related, _)| related.name.to_string());
            let record = Record {
                names: exposed
                    .resource
                    .fields()
                    .iter()
                    .map(|field| field.name().to_string())
                    .collect(),
                always: always.collect(),
                related: related.collect(),
            };
            (name_of(&schemas.record(exposed)).unwrap_or_default().to_owned(), record)
        };
        let records = api.resources().iter().map(record).collect();
        Writer { api, definitions: schemas.definitions(), records }
    }
    fn schemas(&self) -> Schemas<'a> {
        Schemas::new(self.api, PREFIX).with_labels()
    }
    /// What clients send. A file of a form is a `File` in browsers.
    fn inputs(&self, exposed: &Exposed, action: &manifest::Action) -> Json {
        let mut inputs = self.schemas().inputs(action);
        for file in files(exposed, action) {
            inputs["properties"][&file][FILE] = true.into();
        }
        inputs
    }
    /// The answer of REST. Nothing (`null`) when there is no body.
    fn answer(&self, exposed: &Exposed, action: &manifest::Action) -> Json {
        let record = self.schemas().record(exposed);
        match action.type_ {
            ActionType::Read if !action.get => json!({
                "type": "object",
                "required": PAGE,
                "properties": {
                    "data": {"type": "array", "items": record},
                    "more": {"type": "boolean", "description": "Whether there are more records"},
                    "after": {"type": ["string", "null"], "description": "Give it as `after` for the next page"},
                    "before": {"type": ["string", "null"], "description": "Give it as `before` for the previous page"},
                    "count": {"type": ["integer", "null"], "description": "Only with `count=true`"},
                },
            }),
            ActionType::Destroy => Json::Null,
            ActionType::Action => match &action.returns {
                Some(returns) => self.schemas().output(returns),
                None => Json::Null,
            },
            _ => record,
        }
    }
    fn action(&self, out: &mut String, exposed: &Exposed, action: &manifest::Action) {
        let name = pascal(&format!("{}_{}", exposed.name, action.name));
        let place = format!("{}.{}", exposed.name, action.name);
        let labels = action.labels.or_usual_action(&action.name).to_json();
        let known = about(&json!({"x-labels": labels, "description": action.description}));
        let form = (!files(exposed, action).is_empty()).then(|| SENT_AS_FORM.to_owned());
        let about: Vec<String> = std::iter::once(place).chain(known).chain(form).collect();
        let _ = writeln!(out, "{}", comment(&about.join(". "), ""));
        let inputs = self.inputs(exposed, action);
        let names: Vec<String> = action.inputs.iter().map(|input| input.name.to_string()).collect();
        match action.inputs.is_empty() {
            true => _ = writeln!(out, "export type {name}Request = Record<string, never>"),
            false => {
                let _ = writeln!(
                    out,
                    "export interface {name}Request {}",
                    self.object(&inputs, None, &names, "")
                );
            }
        }
        match self.answer(exposed, action) {
            Json::Null => {
                _ = writeln!(out, "/** 204, without a body */\nexport type {name}Response = void")
            }
            answer if answer.get("properties").is_some() => {
                let _ = writeln!(
                    out,
                    "export interface {name}Response {}",
                    self.object(&answer, None, &PAGE.map(str::to_owned), "")
                );
            }
            answer => _ = writeln!(out, "export type {name}Response = {}", self.type_(&answer, "")),
        }
    }
    fn definition(&self, out: &mut String, name: &str, extent: Extent) {
        let Some(schema) = self.definitions.get(name) else { return };
        let about = about(schema);
        if !about.is_empty() {
            let _ = writeln!(out, "{}", comment(&about.join(". "), ""));
        }
        let mut schema = schema.clone();
        let record = self.records.get(name);
        let properties = schema.get_mut("properties").and_then(Json::as_object_mut);
        if let (Some(record), Some(properties)) = (record, properties) {
            properties.retain(|name, _| match extent {
                Extent::All => true,
                Extent::Own => !record.related.contains(name),
                Extent::Always => record.always.contains(name),
            });
        }
        let names = record.map(|record| record.names.as_slice()).unwrap_or_default();
        let _ = match schema.get("properties") {
            Some(_) => {
                writeln!(out, "export interface {name} {}", self.object(&schema, record, names, ""))
            }
            None => writeln!(out, "export type {name} = {}", self.type_(&schema, "")),
        };
    }

    /// `names` says in which order. What is not in it comes after them.
    fn object(
        &self,
        schema: &Json,
        record: Option<&Record>,
        names: &[String],
        indent: &str,
    ) -> String {
        let none = Map::new();
        let mut properties: Vec<(&String, &Json)> =
            schema["properties"].as_object().unwrap_or(&none).iter().collect();
        let place = |name: &String| names.iter().position(|other| other == name);
        properties.sort_by_key(|(name, _)| place(name).unwrap_or(names.len()));
        let required = schema["required"].as_array().map(Vec::as_slice).unwrap_or_default();
        let inner = format!("{indent}  ");
        let mut out = String::from("{\n");
        for (name, property) in properties {
            let is_there = match record {
                Some(record) => record.always.contains(name),
                None => required.iter().any(|required| required == name),
            };
            let mut about = about(property);
            if record.is_some() && !is_there {
                about.push(format!("Only with `fields={name}`"));
            }
            if !about.is_empty() {
                let _ = writeln!(out, "{}", comment(&about.join(". "), &inner));
            }
            let mark = if is_there { "" } else { "?" };
            let _ = writeln!(out, "{inner}{}{mark}: {}", key(name), self.type_(property, &inner));
        }
        let _ = write!(out, "{indent}}}");
        out
    }
    fn type_(&self, schema: &Json, indent: &str) -> String {
        if let Some(name) = name_of(schema) {
            return name.to_owned();
        }
        if schema.get(FILE).is_some() {
            return if schema["type"] == "array" { "File[]" } else { "File" }.to_owned();
        }
        if let Some(value) = schema.get("const") {
            return literal(value);
        }
        if let Some(values) = schema["enum"].as_array() {
            return values.iter().map(literal).collect::<Vec<_>>().join(" | ");
        }
        for name in ["anyOf", "oneOf"] {
            if let Some(schemas) = schema[name].as_array() {
                let types = schemas.iter().map(|schema| self.type_(schema, indent));
                return types.collect::<Vec<_>>().join(" | ");
            }
        }
        let one = |name: &str| match name {
            "string" => "string".to_owned(),
            "integer" | "number" => "number".to_owned(),
            "boolean" => "boolean".to_owned(),
            "null" => "null".to_owned(),
            "array" => match (schema["prefixItems"].as_array(), schema.get("items")) {
                (Some(items), _) => {
                    let items = items.iter().map(|item| self.type_(item, indent));
                    format!("[{}]", items.collect::<Vec<_>>().join(", "))
                }
                (None, Some(item)) => match self.type_(item, indent) {
                    item if item.contains(' ') && !item.starts_with('{') => format!("({item})[]"),
                    item => format!("{item}[]"),
                },
                (None, None) => "unknown[]".to_owned(),
            },
            "object" if schema.get("properties").is_some() => {
                self.object(schema, None, &[], indent)
            }
            "object" => "Record<string, unknown>".to_owned(),
            _ => "unknown".to_owned(),
        };
        match &schema["type"] {
            Json::String(name) => one(name),
            Json::Array(names) => {
                let names = names.iter().filter_map(Json::as_str).map(one);
                names.collect::<Vec<_>>().join(" | ")
            }
            _ => "unknown".to_owned(),
        }
    }
    /// The names of the definitions that a schema needs, without those of related records.
    fn used(&self, schema: &Json, found: &mut BTreeSet<String>) {
        if let Some(name) = name_of(schema)
            && found.insert(name.to_owned())
            && let Some(definition) = self.definitions.get(name)
        {
            let record = self.records.get(name);
            for (field, property) in definition["properties"].as_object().into_iter().flatten() {
                if record.is_none_or(|record| !record.related.contains(field)) {
                    self.used(property, found);
                }
            }
            return;
        }
        match schema {
            Json::Object(entries) => entries.values().for_each(|inner| self.used(inner, found)),
            Json::Array(items) => items.iter().for_each(|inner| self.used(inner, found)),
            _ => {}
        }
    }
}

/// The names of the arguments that are files.
fn files(exposed: &Exposed, action: &manifest::Action) -> Vec<String> {
    let action = exposed.resource.action(action.name);
    let arguments = action.into_iter().flat_map(|action| &action.arguments);
    let files = arguments.filter(|argument| is_file(&argument.type_));
    files.map(|argument| argument.name.to_string()).collect()
}
fn name_of(schema: &Json) -> Option<&str> {
    schema["$ref"].as_str()?.strip_prefix(PREFIX)
}
/// The names in all languages, the description, and what the type does not say.
fn about(schema: &Json) -> Vec<String> {
    let labels = schema.get("x-labels").and_then(Json::as_object);
    let known = LANGUAGES.iter().filter_map(|name| Some((*name, labels?.get(*name)?.as_str()?)));
    let others = labels.into_iter().flatten();
    let others = others.filter(|(name, _)| !LANGUAGES.contains(&name.as_str()));
    let others = others.filter_map(|(name, text)| Some((name.as_str(), text.as_str()?)));
    let names: Vec<String> =
        known.chain(others).map(|(name, text)| format!("{name}: {text}")).collect();
    let names = (!names.is_empty()).then(|| names.join(" · "));
    let description =
        schema["description"].as_str().map(|text| text.trim().trim_end_matches('.').to_owned());
    let limits = [
        ("minimum", "at least", ""),
        ("maximum", "at most", ""),
        ("minLength", "at least", " character"),
        ("maxLength", "at most", " character"),
        ("minItems", "at least", " item"),
        ("maxItems", "at most", " item"),
    ];
    let limits = limits.iter().filter_map(|(name, text, unit)| {
        let value = schema.get(*name)?;
        let plural = if unit.is_empty() || value == 1 { "" } else { "s" };
        Some(format!("{text} {value}{unit}{plural}"))
    });
    let format = schema["format"].as_str().map(str::to_owned);
    let limits: Vec<String> = format.into_iter().chain(limits).collect();
    let limits = (!limits.is_empty()).then(|| limits.join(", "));
    names.into_iter().chain(description).chain(limits).collect()
}
fn comment(text: &str, indent: &str) -> String {
    let text = text.replace("*/", "*\\/");
    match text.contains('\n') {
        false => format!("{indent}/** {text} */"),
        true => {
            let lines = text
                .lines()
                .map(|line| format!("{indent} * {}", line.trim()).trim_end().to_owned());
            format!("{indent}/**\n{}\n{indent} */", lines.collect::<Vec<_>>().join("\n"))
        }
    }
}
fn literal(value: &Json) -> String {
    match value {
        Json::String(text) => format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'")),
        value => value.to_string(),
    }
}
/// A name of a property, with quotes when it needs them.
fn key(name: &str) -> String {
    let is_plain = !name.starts_with(|char: char| char.is_ascii_digit())
        && name.chars().all(|char| char.is_ascii_alphanumeric() || char == '_');
    if is_plain { name.to_owned() } else { literal(&name.into()) }
}
fn pascal(name: &str) -> String {
    let words =
        name.split(|char: char| !char.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.map(crate::text::sentence).collect()
}
