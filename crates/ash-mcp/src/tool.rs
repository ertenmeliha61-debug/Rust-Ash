//! Tools: how actions are described to a model, and how its calls are read.
//!
//! The inputs of an action are always together in `input`, and never next to `filter`, `fields` and the
//! like. So they can have any name, all tools look the same, and a new argument of an action never moves
//! the others.

use crate::{Mcp, Offer};
use ash::http::RequestScope;
use ash::manifest::{Action, Applicable, Field, FieldKind};
use ash::resource::ActionType;
use ash::{Atom, Resource};
use ash_api::schema::Schemas;
use ash_api::{Api, Call, ClientError, Exposed, Selected, Selection, Status};
use rmcp::model::ToolAnnotations;
use serde_json::{Map as JsonMap, Value as Json, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

type Object = JsonMap<String, Json>;
/// Where the schema of a tool has its definitions.
const DEFINITIONS: &str = "#/$defs/";
/// These work in filters, but only make their description longer: `not_eq` and `is_nil` do the same.
const UNMENTIONED: [&str; 2] = ["is_distinct_from", "is_not_distinct_from"];

pub(crate) struct Tool {
    pub definition: rmcp::model::Tool,
    resource: Resource,
    action: Action,
    /// The names of its arguments.
    arguments: Vec<&'static str>,
    page_size: usize,
}

impl Tool {
    /// The tools for all offered actions.
    pub fn all(mcp: &Mcp) -> Vec<Tool> {
        let describe = Describe::new(mcp);
        mcp.offers.iter().map(|offer| describe.tool(offer)).collect()
    }
    /// Whether the action returns anything.
    pub fn has_result(&self) -> bool {
        self.action.type_ != ActionType::Action || self.action.returns.is_some()
    }

    /// Reads the arguments of a call. The error is for the model.
    pub fn call(&self, api: &Api, given: Object, scope: RequestScope) -> Result<Call, String> {
        if let Some(name) = given.keys().find(|name| !self.arguments.contains(&name.as_str())) {
            let known = match self.arguments.is_empty() {
                true => "no arguments".to_owned(),
                false => code(self.arguments.iter()),
            };
            let nested = match self.action.inputs.iter().any(|input| input.name.as_str() == name) {
                true => format!(" Put `{name}` into `input`."),
                false => String::new(),
            };
            return Err(format!(
                "`{name}` is not an argument of this tool. It has: {known}.{nested}"
            ));
        }
        let mut given = Given(given);
        let mut call = Call::new(self.resource, self.action.name.as_str());
        call.scope = scope;
        call.key = given.take("key", "an object", object)?;
        call.input = given.take("input", "an object", object)?.unwrap_or_default();
        let is_page = self.action.type_ == ActionType::Read && !self.action.get;
        if is_page {
            let number = |value: Json| value.as_u64().and_then(|number| number.try_into().ok());
            let list = &mut call.list;
            list.filter =
                given.take("filter", "an object", |value| object(value).map(Json::from))?;
            list.sort = given.take("sort", "a string", text)?;
            list.limit = given.take("limit", "a positive integer", number)?;
            list.limit = list.limit.or(Some(self.page_size));
            list.after = given.take("after", "a string", text)?;
            list.offset = given.take("offset", "a positive integer", number)?;
            list.count = given.take("count", "true or false", |v| v.as_bool())?.unwrap_or(false);
            check_size(api, "sort", list.sort.as_deref().unwrap_or_default())?;
        }
        let texts = |value: Json| match value {
            Json::Array(items) => items.into_iter().map(text).collect::<Option<Vec<_>>>(),
            _ => None,
        };
        if let Some(fields) = given.take("fields", "a list of strings", texts)? {
            let fields = fields.join(",");
            check_size(api, "fields", &fields)?;
            call.selection = Selection::parse(&fields).map_err(|error| error.to_string())?;
            if let Some(exposed) = api.of_resource(self.resource) {
                add_keys(api, exposed, &mut call.selection);
            }
        }
        Ok(call)
    }

    /// What went wrong, and what the model can do about it.
    pub fn explain(&self, api: &Api, error: &ClientError) -> String {
        let mut text = String::new();
        for problem in &error.problems {
            let part = |part: &Json| part.as_str().map_or_else(|| part.to_string(), str::to_owned);
            let path: Vec<String> = problem.path.iter().map(part).collect();
            let at = |name: &String| [&path[..], std::slice::from_ref(name)].concat().join(".");
            let mut places: Vec<String> =
                problem.field.iter().chain(&problem.fields).map(at).collect();
            if places.is_empty() && !path.is_empty() {
                places.push(path.join("."));
            }
            if !places.is_empty() {
                text += &format!("{}: ", code(places));
            }
            text += &format!("{} ({})\n", problem.message, problem.code);
        }
        let has = |code: &str| error.problems.iter().any(|problem| problem.code == code);
        text += &match error.status {
            Status::Invalid if has("unknown_input") => {
                let inputs = code(self.action.inputs.iter().map(|input| input.name));
                format!("`input` can have: {inputs}.")
            }
            Status::Invalid if has("unknown_field") => {
                let exposed = api.of_resource(self.resource);
                let fields = exposed.map(|exposed| code(names(api, exposed))).unwrap_or_default();
                format!("`{}` have the fields: {fields}.", exposed.map_or("They", |e| &e.name))
            }
            Status::Invalid if has("invalid_filter") => {
                "The description of `filter` says what each field can be compared with.".into()
            }
            Status::Invalid => "Correct the arguments and call the tool again.".into(),
            Status::NotFound => "There is no such record, or the user can not see it.".into(),
            Status::Conflict => "Read the record again before the next try.".into(),
            Status::Unauthenticated => "It will not work before the user has signed in.".into(),
            Status::Forbidden => "It will not work with other arguments, or another try.".into(),
            Status::Timeout if self.action.type_ == ActionType::Read => "Ask for less.".into(),
            Status::TooManyRequests => match error.retry_after {
                Some(after) => format!("Wait for {after} seconds before the next try."),
                None => "Wait before the next try.".into(),
            },
            Status::Unavailable => "Try it again later.".into(),
            Status::Timeout | Status::Internal => {
                "This is a problem of the server, and not of the arguments.".into()
            }
        };
        text
    }
}

struct Given(Object);
impl Given {
    /// An argument that can be left out, or be `null`.
    fn take<T>(
        &mut self,
        name: &str,
        kind: &str,
        read: impl Fn(Json) -> Option<T>,
    ) -> Result<Option<T>, String> {
        match self.0.remove(name) {
            None | Some(Json::Null) => Ok(None),
            Some(value) => match read(value) {
                Some(value) => Ok(Some(value)),
                None => Err(format!("`{name}` has to be {kind}.")),
            },
        }
    }
}
fn object(value: Json) -> Option<Object> {
    match value {
        Json::Object(fields) => Some(fields),
        _ => None,
    }
}
fn text(value: Json) -> Option<String> {
    match value {
        Json::String(text) => Some(text),
        _ => None,
    }
}
/// Refuses long lists and paths before anything is built from them.
fn check_size(api: &Api, name: &str, paths: &str) -> Result<(), String> {
    let limits = api.limits();
    let is_deep = |path: &str| path.split('.').nth(limits.max_depth).is_some();
    if paths.split(',').nth(limits.max_fields).is_some() || paths.split(',').any(is_deep) {
        return Err(format!("`{name}` has too many fields, or goes too deep."));
    }
    Ok(())
}
/// Adds the primary keys of the records and of all related ones. The model needs them to go on, and the
/// schema of the result promises them.
fn add_keys(api: &Api, exposed: &Exposed, selection: &mut Selection) {
    // An empty selection has them already.
    if selection.is_empty() {
        return;
    }
    for selected in &mut selection.0 {
        let mut relationships = api.relationships(exposed);
        let found = relationships.find(|(related, _)| related.name.as_str() == selected.name);
        if let Some((_, destination)) = found {
            add_keys(api, destination, &mut selected.nested);
        }
    }
    for name in &exposed.shape.primary_key {
        let is_there = selection.0.iter().any(|selected| selected.name == name.as_str());
        if !is_there && exposed.shape.has_field(*name) {
            selection.0.push(Selected::new(name.as_str()));
        }
    }
}

/// Builds the descriptions of tools.
struct Describe<'a> {
    mcp: &'a Mcp,
    api: &'a Api,
    schemas: Schemas<'a>,
    definitions: BTreeMap<String, Json>,
    /// What an operator is called in a filter, by its symbol.
    operators: HashMap<Atom, Atom>,
}
impl<'a> Describe<'a> {
    fn new(mcp: &'a Mcp) -> Self {
        let api = &mcp.api;
        let schemas = Schemas::new(api, DEFINITIONS);
        let definitions = schemas.definitions();
        let operators = api.manifest().operator_lookup().into_iter();
        let operators = operators.filter_map(|(symbol, o)| Some((symbol, *o.aliases.first()?)));
        Describe { mcp, api, schemas, definitions, operators: operators.collect() }
    }
    fn tool(&self, offer: &Offer) -> Tool {
        let Offer { exposed, action, name, read_only } = offer;
        let limits = self.api.limits();
        let most = action.pagination.as_ref().and_then(|pagination| pagination.max_page_size);
        let most = most.unwrap_or(limits.max_page_size).min(limits.max_page_size);
        let page_size = self.mcp.page_size.min(most);

        let arguments = self.arguments(exposed, action, page_size, most);
        let required = arguments.iter().filter(|argument| argument.required);
        let required: Vec<&str> = required.map(|argument| argument.name).collect();
        let names = arguments.iter().map(|argument| argument.name).collect();
        let mut input = json!({"type": "object", "additionalProperties": false});
        if !required.is_empty() {
            input["required"] = required.into();
        }
        let properties = arguments.into_iter().map(|a| (a.name.to_owned(), a.schema));
        input["properties"] = Json::Object(properties.collect());

        // An upsert can replace what is there.
        let is_upsert = exposed.resource.action(action.name).is_some_and(|action| action.upsert);
        let annotations = match action.type_ {
            ActionType::Read => ToolAnnotations::new().read_only(true),
            ActionType::Action if *read_only => ToolAnnotations::new().read_only(true),
            type_ => ToolAnnotations::new()
                .read_only(false)
                .destructive(type_ != ActionType::Create || is_upsert)
                .idempotent(type_ == ActionType::Destroy),
        };
        let definition =
            rmcp::model::Tool::new(name.clone(), about(exposed, action), self.complete(input))
                .with_title(title(exposed, action))
                .with_annotations(annotations);
        let output = self.mcp.output_schemas.then(|| self.output(exposed, action)).flatten();
        let definition = match output {
            Some(output) => definition.with_raw_output_schema(self.complete(output)),
            None => definition,
        };
        let (resource, action) = (exposed.resource, action.clone());
        Tool { definition, resource, action, arguments: names, page_size }
    }

    fn arguments(
        &self,
        exposed: &Exposed,
        action: &Action,
        page_size: usize,
        most: usize,
    ) -> Vec<Argument> {
        let is_page = action.type_ == ActionType::Read && !action.get;
        let needs_input = action.inputs.iter().any(|input| input.required == Some(true));
        let mut arguments = vec![];
        let mut add = |name, required, schema| arguments.push(Argument { name, required, schema });
        match action.type_ {
            ActionType::Update | ActionType::Destroy => add("key", true, self.key(exposed)),
            // Others find their record by their inputs.
            ActionType::Read if action.get && !needs_input => add("key", false, self.key(exposed)),
            _ => {}
        }
        if !action.inputs.is_empty() {
            add("input", needs_input, self.schemas.inputs(action));
        }
        if is_page {
            let pagination = action.pagination.as_ref();
            let filter = json!({"type": "object", "description": self.filter(exposed)});
            add("filter", false, filter);
            let sort = "The fields to sort by, separated by commas, with `-` in front for descending: \
                        `-priority,name`. Accepts the fields of `filter`, and those of a relationship to \
                        one record as `author.name`.";
            add("sort", false, json!({"type": "string", "description": sort}));
            let limit = format!("The most records to return. {page_size} by default.");
            let limit =
                json!({"type": "integer", "minimum": 1, "maximum": most, "description": limit});
            add("limit", false, limit);
            if pagination.is_some_and(|pagination| pagination.keyset) {
                let after = "For the next page: `after` of the last result, with the same `filter` and \
                             `sort`.";
                add("after", false, json!({"type": "string", "description": after}));
            } else {
                let offset = "How many records to skip, for the next page.";
                let offset = json!({"type": "integer", "minimum": 0, "description": offset});
                add("offset", false, offset);
            }
            if pagination.is_some_and(|pagination| pagination.countable) {
                let count = "Also return the number of all matching records.";
                add("count", false, json!({"type": "boolean", "description": count}));
            }
        }
        if !matches!(action.type_, ActionType::Destroy | ActionType::Action) {
            let fields = json!({
                "type": "array",
                "items": {"type": "string"},
                "description": self.fields(exposed),
            });
            add("fields", false, fields);
        }
        arguments
    }
    /// The primary key.
    fn key(&self, exposed: &Exposed) -> Json {
        let property = |name: &Atom| {
            let field = exposed.shape.field(*name);
            let schema = field.map_or_else(|| json!({}), |f| self.schemas.input(&f.type_));
            (name.to_string(), schema)
        };
        let names = &exposed.shape.primary_key;
        json!({
            "type": "object",
            "description": "The primary key of the record.",
            "properties": names.iter().map(property).collect::<Object>(),
            "required": names.iter().map(Atom::as_str).collect::<Vec<_>>(),
            "additionalProperties": false,
        })
    }
    fn filter(&self, exposed: &Exposed) -> String {
        // Most fields can be compared in the same ways, so these are only written once.
        let mut groups: Vec<(String, Vec<String>)> = vec![];
        for field in usable(exposed).filter(|field| field.filterable) {
            let operator = |o: &Applicable| self.operators.get(&o.name).copied().unwrap_or(o.name);
            let operators = field.filter_operators.iter().flatten().map(operator);
            let functions = field.filter_functions.iter().flatten().map(|function| function.name);
            let operators: Vec<String> = operators
                .chain(functions)
                .filter(|name| !UNMENTIONED.contains(&name.as_str()))
                .map(|name| name.to_string())
                .collect();
            let operators = operators.join(", ");
            let field = format!("{} ({})", field.name, self.kind(field));
            match groups.iter_mut().find(|(other, _)| *other == operators) {
                Some((_, fields)) => fields.push(field),
                None => groups.push((operators, vec![field])),
            }
        }
        let mut text = "Which records to return. `{\"a\": 1}` compares a field, `{\"a\": {\"not_eq\": 1}}` uses \
                        an operator, all fields have to match, and `and`, `or` and `not` combine filters: \
                        `{\"or\": [{\"a\": 1}, {\"b\": {\"is_nil\": true}}]}`. Fields and operators:"
            .to_owned();
        for (operators, fields) in groups {
            text += &format!("\n- {}: {operators}", fields.join(", "));
        }
        let related = self.related(exposed);
        if !related.is_empty() {
            text += &format!(
                "\nRelated records have a filter of their own, `{{\"relationship\": {{\"field\": 1}}}}`:{related}"
            );
        }
        text
    }
    fn fields(&self, exposed: &Exposed) -> String {
        let is_default =
            |field: &&Field| field.kind == FieldKind::Attribute && field.select_by_default;
        let default = usable(exposed).filter(is_default).map(|field| field.name);
        let more: Vec<Atom> =
            usable(exposed).filter(|field| !is_default(field)).map(|field| field.name).collect();
        let mut text =
            format!("The fields to return, with the primary key. By default: {}.", code(default));
        if !more.is_empty() {
            text += &format!(" There are also: {}.", code(more));
        }
        let related = self.related(exposed);
        if !related.is_empty() {
            let most = self.api.limits().default_page_size;
            text += &format!(
                " Fields of related records are written as `relationship.field`, at most {most} records \
                 each:{related}"
            );
        }
        text
    }
    fn related(&self, exposed: &Exposed) -> String {
        let line = |(relationship, destination): (&ash::manifest::Relationship, &Exposed)| {
            let fields = usable(destination).map(|field| field.name.as_str());
            let fields = fields.collect::<Vec<_>>().join(", ");
            format!("\n- {} ({fields})", relationship.name)
        };
        self.api.relationships(exposed).map(line).collect()
    }
    /// The type of a field in a few words, or its values.
    fn kind(&self, field: &Field) -> String {
        let schema = self.resolve(self.schemas.output(&field.type_));
        if let Some(values) = schema["enum"].as_array() {
            let text =
                |value: &Json| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            return values.iter().map(text).collect::<Vec<_>>().join(" | ");
        }
        let kind = schema["format"].as_str().or_else(|| schema["type"].as_str());
        kind.unwrap_or("any").to_owned()
    }

    /// The schema of what [`shown`](crate::server) returns. `None` when it is not always an object,
    /// because the protocol wants one.
    fn output(&self, exposed: &Exposed, action: &Action) -> Option<Json> {
        match action.type_ {
            ActionType::Read if !action.get => Some(json!({
                "type": "object",
                "required": ["records", "more"],
                "properties": {
                    "records": {"type": "array", "items": self.schemas.record(exposed)},
                    "more": {"type": "boolean", "description": "Whether there are more records"},
                    "after": {"type": "string", "description": "For the next page"},
                    "count": {"type": "integer", "description": "The number of all matching records"},
                },
            })),
            ActionType::Read | ActionType::Create | ActionType::Update => {
                Some(self.resolve(self.schemas.record(exposed)))
            }
            ActionType::Destroy => Some(json!({
                "type": "object",
                "required": ["destroyed"],
                "properties": {"destroyed": self.key(exposed)},
            })),
            ActionType::Action => {
                let can_be_nil =
                    exposed.resource.action(action.name).is_none_or(|action| action.allow_nil);
                let schema = self.resolve(self.schemas.output(action.returns.as_ref()?));
                (!can_be_nil && schema["type"] == "object").then_some(schema)
            }
        }
    }
    /// The definition instead of a reference to it.
    fn resolve(&self, schema: Json) -> Json {
        let definition = reference(&schema).and_then(|name| self.definitions.get(name));
        definition.cloned().unwrap_or(schema)
    }
    /// Adds the definitions that a schema needs, and those that they need.
    fn complete(&self, mut schema: Json) -> Arc<Object> {
        let mut needed = Object::new();
        let mut open = vec![];
        references(&schema, &mut open);
        while let Some(name) = open.pop() {
            let Some(definition) = self.definitions.get(&name) else { continue };
            if !needed.contains_key(&name) {
                references(definition, &mut open);
                needed.insert(name, definition.clone());
            }
        }
        if !needed.is_empty() {
            schema["$defs"] = needed.into();
        }
        Arc::new(object(schema).unwrap_or_default())
    }
}
struct Argument {
    name: &'static str,
    required: bool,
    schema: Json,
}

/// The name that a schema refers to, if it is a reference.
fn reference(schema: &Json) -> Option<&str> {
    schema.get("$ref")?.as_str()?.strip_prefix(DEFINITIONS)
}
fn references(schema: &Json, found: &mut Vec<String>) {
    found.extend(reference(schema).map(str::to_owned));
    match schema {
        Json::Object(fields) => fields.values().for_each(|schema| references(schema, found)),
        Json::Array(items) => items.iter().for_each(|schema| references(schema, found)),
        _ => {}
    }
}
/// The fields that can be asked for by name. Arguments of calculations can not be given.
fn usable(exposed: &Exposed) -> impl Iterator<Item = &Field> {
    exposed.shape.all_fields().filter(|field| {
        let arguments = field.arguments.iter().flatten();
        arguments.into_iter().all(|argument| argument.required != Some(true))
    })
}
fn names<'a>(api: &'a Api, exposed: &'a Exposed) -> impl Iterator<Item = Atom> {
    let related = api.relationships(exposed).map(|(relationship, _)| relationship.name);
    usable(exposed).map(|field| field.name).chain(related)
}
fn code(names: impl IntoIterator<Item = impl std::fmt::Display>) -> String {
    names.into_iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}
/// `Tickets: open`
fn title(exposed: &Exposed, action: &Action) -> String {
    let resource = exposed.name.replace('_', " ");
    let mut chars = resource.chars();
    let first: String = chars.next().into_iter().flat_map(char::to_uppercase).collect();
    format!("{first}{}: {}", chars.as_str(), action.name.as_str().replace('_', " "))
}
fn about(exposed: &Exposed, action: &Action) -> String {
    let name = &exposed.name;
    let what = action.description.clone().unwrap_or_else(|| match action.type_ {
        ActionType::Read if action.get => format!("Reads one of the {name}."),
        ActionType::Read => format!("Reads the {name}, one page at a time."),
        ActionType::Create => format!("Creates one of the {name}."),
        ActionType::Update => format!("Changes one of the {name}."),
        ActionType::Destroy => format!("Destroys one of the {name}."),
        ActionType::Action => format!("Runs `{}` of the {name}.", action.name),
    });
    match &exposed.shape.description {
        Some(resource) => format!("{}\n\nAbout {name}: {}", what.trim(), resource.trim()),
        None => what.trim().to_owned(),
    }
}
