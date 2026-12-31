//! The OpenAPI document.

use crate::Rest;
use crate::request::{Text, has_fields, parameter_name};
use crate::routes::Route;
use ash::manifest::Action;
use ash::resource::ActionType;
use ash_api::schema::Schemas;
use ash_api::{Api, Exposed};
use axum::http::Method;
use serde_json::{Map as JsonMap, Value as Json, json};

const SCHEMAS: &str = "#/components/schemas/";
/// The status, the name of the answer in the document, and what it means.
const ERRORS: [(u16, &str, &str); 9] = [
    (401, "Unauthenticated", "Nobody is signed in, and that is why it is forbidden"),
    (403, "Forbidden", "It is not allowed"),
    (404, "NotFound", "There is no such record, or it is not for the one who asks"),
    (409, "Conflict", "Somebody else has changed the record in the meantime"),
    (413, "TooLarge", "The body is too large"),
    (415, "UnsupportedMediaType", "The body does not have the content-type application/json"),
    (422, "Invalid", "The input is wrong"),
    (500, "Internal", "Something went wrong, and the client can not do anything about it"),
    (504, "Timeout", "It took too long"),
];

pub(crate) fn document(rest: &Rest, routes: &[Route]) -> Json {
    let api = &rest.api;
    let schemas = Schemas::new(api, SCHEMAS).with_labels();
    let mut paths = JsonMap::new();
    for route in routes {
        let path = paths.entry(route.path.clone()).or_insert_with(|| json!({}));
        path[route.method.as_str().to_lowercase()] = operation(api, &schemas, route);
    }
    let mut definitions = schemas.definitions();
    let mut errors = "Errors".to_owned();
    while definitions.contains_key(&errors) {
        errors.push('_');
    }
    let response = |(_, name, description): &(u16, &str, &str)| {
        let schema = json!({"$ref": format!("{SCHEMAS}{errors}")});
        ((*name).to_owned(), json!({"description": description, "content": content(schema)}))
    };
    let responses: JsonMap<_, _> = ERRORS.iter().map(response).collect();
    definitions.insert(errors.clone(), Schemas::errors());

    let mut document = json!({
        "openapi": "3.1.0",
        "info": {"title": rest.title, "version": rest.version},
        "tags": api.resources().iter().map(tag).collect::<Vec<_>>(),
        "paths": paths,
        "components": {"schemas": definitions, "responses": responses},
    });
    if let Some(description) = &rest.description {
        document["info"]["description"] = description.as_str().into();
    }
    if !rest.servers.is_empty() {
        document["servers"] = rest.servers.iter().map(|url| json!({"url": url})).collect();
    }
    if !rest.security.is_empty() {
        document["components"]["securitySchemes"] = rest.security.clone().into();
        document["security"] = rest.security.keys().map(|name| json!({name: []})).collect();
    }
    document
}
fn tag(exposed: &Exposed) -> Json {
    let mut tag = json!({"name": exposed.name});
    if let Some(description) = &exposed.shape.description {
        tag["description"] = description.as_str().into();
    }
    if !exposed.shape.labels.is_empty() {
        tag["x-labels"] = exposed.shape.labels.to_json();
    }
    tag
}
fn content(schema: Json) -> Json {
    json!({"application/json": {"schema": schema}})
}

fn operation(api: &Api, schemas: &Schemas, route: &Route) -> Json {
    let (exposed, action) = route.target(api);
    let mut operation = json!({
        "operationId": route.id,
        "tags": [exposed.name],
        "responses": responses(schemas, route, exposed, action),
    });
    let description = action.description.as_deref().map(str::trim).unwrap_or_default();
    let summary = description.lines().next().unwrap_or_default().trim_end_matches('.');
    operation["summary"] = match summary {
        "" => fallback_summary(route, exposed, action).into(),
        summary => summary.into(),
    };
    if description.lines().count() > 1 {
        operation["description"] = description.into();
    }
    let labels = action.labels.or_usual_action(&action.name);
    if !labels.is_empty() {
        operation["x-labels"] = labels.to_json();
    }
    let parameters = parameters(api, schemas, route);
    if !parameters.is_empty() {
        operation["parameters"] = parameters.into();
    }
    if route.has_body() && !action.inputs.is_empty() {
        let is_required = action.inputs.iter().any(|input| input.required == Some(true));
        let content = content(schemas.inputs(action));
        operation["requestBody"] = json!({"required": is_required, "content": content});
    }
    operation
}
/// `Mark done (Ticket)` for an action without a description.
fn fallback_summary(route: &Route, exposed: &Exposed, action: &Action) -> String {
    let record = &exposed.shape.name;
    if !route.is_named {
        return match action.type_ {
            ActionType::Read if route.has_key => format!("Get one record ({record})"),
            ActionType::Read => format!("List records ({record})"),
            ActionType::Create => format!("Create a record ({record})"),
            ActionType::Update => format!("Update a record ({record})"),
            _ => format!("Delete a record ({record})"),
        };
    }
    let words = action.name.as_str().replace('_', " ");
    let mut chars = words.chars();
    let first = chars.next().map(|char| char.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{} ({record})", chars.as_str())
}

fn parameters(api: &Api, schemas: &Schemas, route: &Route) -> Vec<Json> {
    let (exposed, action) = route.target(api);
    let mut parameters = vec![];
    if route.has_key {
        let names: Vec<&str> = exposed.shape.primary_key.iter().map(|name| name.as_str()).collect();
        let field = match names[..] {
            [name] => exposed.field(name),
            _ => None,
        };
        let schema = field.map(|field| schemas.input(&field.type_));
        let description = match names[..] {
            [_] => "The primary key of the record",
            _ => "The values of the primary key of the record, separated by commas",
        };
        parameters.push(json!({
            "name": "key", "in": "path", "required": true, "description": description,
            "schema": schema.unwrap_or_else(|| json!({"type": "string"})),
        }));
    }
    let mut add = |name: &str, schema: Json, description: String| {
        parameters.push(json!({
            "name": name, "in": "query", "schema": schema, "description": description,
        }));
    };
    if has_fields(action) {
        let description = "The fields of the answer, separated by commas, and with dots those of related \
                           records: `id,author.name`. All attributes when it is missing, but nothing that \
                           has to be loaded. The primary key is always there.";
        add("fields", json!({"type": "string"}), description.to_owned());
    }
    if route.is_list(action) {
        let limits = api.limits();
        let pages = action.pagination.as_ref();
        let max = pages.and_then(|pages| pages.max_page_size).unwrap_or(limits.max_page_size);
        let max = max.min(limits.max_page_size);
        let default = limits.default_page_size.min(max);
        add(
            "limit",
            json!({"type": "integer", "minimum": 1, "default": default}),
            format!("The most records of the page. More than {max} counts as {max}."),
        );
        if pages.is_none_or(|pages| pages.offset) {
            let schema = json!({"type": "integer", "minimum": 0});
            add("offset", schema, "How many records to skip.".to_owned());
        }
        if pages.is_some_and(|pages| pages.keyset) {
            for name in ["after", "before"] {
                let description = format!(
                    "Only the records {name} a page: the `{name}` of its answer. Not together with \
                     `offset`."
                );
                add(name, json!({"type": "string"}), description);
            }
        }
        if pages.is_some_and(|pages| pages.countable) {
            let schema = json!({"type": "boolean", "default": false});
            add("count", schema, "Whether to count all records, not only this page.".to_owned());
        }
        let sortable = exposed.shape.all_fields().filter(|field| field.sortable);
        let sortable: Vec<String> = sortable.map(|field| format!("`{}`", field.name)).collect();
        let description = format!(
            "The fields to sort by, separated by commas, with a `-` in front for the other direction: \
             {}. The path of a related field has dots.",
            sortable.join(", ")
        );
        add("sort", json!({"type": "string"}), description);
        // OpenAPI has `content` for parameters that are JSON.
        parameters.push(json!({
            "name": "filter", "in": "query", "content": content(json!({"type": "object"})),
            "description": "Which records to list, as JSON: the values of fields, or operators such as \
                `{\"name\": {\"contains\": \"a\"}}`, those of related records, and `and`, `or` and `not`.",
        }));
    }
    if !route.has_body() {
        for input in &action.inputs {
            let schema = schemas.input(&input.type_);
            let mut parameter = json!({
                "name": parameter_name(input), "in": "query", "required": input.required == Some(true),
            });
            if let Some(description) = &input.description {
                parameter["description"] = description.as_str().into();
            }
            let labels = input.labels.or_usual(&input.name);
            if !labels.is_empty() {
                parameter["x-labels"] = labels.to_json();
            }
            match Text::of(api, &input.type_) {
                Text::Plain => parameter["schema"] = schema,
                _ => parameter["content"] = content(schema),
            }
            parameters.push(parameter);
        }
    }
    parameters
}

fn responses(schemas: &Schemas, route: &Route, exposed: &Exposed, action: &Action) -> Json {
    let record = schemas.record(exposed);
    let (code, answer) = match action.type_ {
        ActionType::Read if route.is_list(action) => {
            let text = json!({"type": ["string", "null"]});
            let schema = json!({
                "type": "object",
                "required": ["data", "more", "after", "before", "count"],
                "properties": {
                    "data": {"type": "array", "items": record},
                    "more": {"type": "boolean", "description": "Whether there are more records"},
                    "after": text,
                    "before": text,
                    "count": {"type": ["integer", "null"]},
                },
            });
            ("200", json!({"description": "A page of records", "content": content(schema)}))
        }
        ActionType::Read | ActionType::Update => {
            ("200", json!({"description": "The record", "content": content(record)}))
        }
        ActionType::Create => {
            let mut answer = json!({"description": "The new record", "content": content(record)});
            if exposed.primary(ActionType::Read).is_some() {
                answer["headers"]["Location"] = json!({
                    "description": "Where the record is, relative to the URL of the request",
                    "schema": {"type": "string", "format": "uri-reference"},
                });
            }
            ("201", answer)
        }
        ActionType::Destroy => ("204", json!({"description": "The record is gone"})),
        ActionType::Action => match &action.returns {
            None => ("204", json!({"description": "It is done"})),
            Some(type_) => {
                let mut schema = schemas.output(type_);
                let action = exposed.resource.action(action.name);
                if action.is_some_and(|action| action.allow_nil) {
                    schema = json!({"anyOf": [schema, {"type": "null"}]});
                }
                ("200", json!({"description": "The result", "content": content(schema)}))
            }
        },
    };
    let mut responses = JsonMap::new();
    responses.insert(code.to_owned(), answer);
    let is_possible = |code: u16| match code {
        409 => route.method != Method::GET,
        413 | 415 => route.has_body(),
        _ => true,
    };
    for (code, name, _) in ERRORS.iter().filter(|(code, ..)| is_possible(*code)) {
        let reference = json!({"$ref": format!("#/components/responses/{name}")});
        responses.insert(code.to_string(), reference);
    }
    responses.into()
}
