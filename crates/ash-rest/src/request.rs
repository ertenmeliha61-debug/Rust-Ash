//! From a request to an answer.

use crate::routes::{Route, encode};
use ash::http::RequestExt;
use ash::manifest::{Action, Argument, Type, TypeKind};
use ash::resource::ActionType;
use ash_api::{Api, Call, ClientError, Exposed, Problem, Reply, Selected, Selection, Status};
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, FromRequestParts, Path, Query, Request};
use axum::http::header::{CONTENT_TYPE, LOCATION, RETRY_AFTER};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{Map as JsonMap, Value, json};
use std::collections::{HashMap, HashSet};

/// The parameters that lists and answers have. An input with one of these names has another name in a
/// query, see [`parameter_name`].
const RESERVED: [&str; 8] =
    ["filter", "sort", "limit", "offset", "after", "before", "count", "fields"];

/// An error, with a status that can be one that only HTTP has.
pub(crate) struct Failure(StatusCode, ClientError);
impl Failure {
    pub fn new(code: StatusCode, problem: &'static str, message: &str) -> Self {
        Failure(code, ClientError::new(Status::Invalid, Problem::new(problem, message)))
    }
}
impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        let code = StatusCode::from_u16(error.status.http_code());
        Failure(code.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error)
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = (self.0, Json(self.1.to_json())).into_response();
        if let Some(after) = self.1.retry_after {
            response.headers_mut().insert(RETRY_AFTER, after.into());
        }
        response
    }
}

impl Route {
    pub async fn answer(&self, api: &Api, request: Request) -> Result<Response, Failure> {
        let (exposed, action) = self.target(api);
        let (mut parts, body) = request.into_parts();
        let mut call = Call::new(exposed.resource, action.name.as_str());
        call.scope = parts.scope();
        if self.has_key {
            // With the names, because a path that this is nested in can have parameters as well.
            let path = Path::<HashMap<String, String>>::from_request_parts(&mut parts, &()).await;
            let text = path.ok().and_then(|Path(mut values)| values.remove("key"));
            let key = text.and_then(|text| exposed.key_from_text(&text));
            call.key = Some(key.ok_or_else(ClientError::not_found)?);
        }
        self.read_query(api, action, &parts.uri, &mut call)?;
        if self.has_body() {
            call.input = read_body(parts, body).await?;
        }
        add_keys(api, exposed, &mut call.selection);
        let reply = api.call(call).await?;
        Ok(match reply {
            Reply::Page(page) => Json(json!({
                "data": page.records,
                "more": page.more,
                "after": page.after,
                "before": page.before,
                "count": page.count,
            }))
            .into_response(),
            Reply::Record(record) if action.type_ == ActionType::Create => {
                let location = self.location(exposed, &record);
                let location = location.map(|location| [(LOCATION, location)]);
                (StatusCode::CREATED, location, Json(record)).into_response()
            }
            Reply::Record(record) => Json(record).into_response(),
            Reply::Deleted(_) => StatusCode::NO_CONTENT.into_response(),
            Reply::Value(_) if action.returns.is_none() => StatusCode::NO_CONTENT.into_response(),
            Reply::Value(value) => Json(value).into_response(),
        })
    }
    /// Where the new record is, if it can be read. This is relative to the URL of the request: nobody here
    /// knows what is in front of it, since a proxy can have removed a part of the path.
    fn location(&self, exposed: &Exposed, record: &Value) -> Option<String> {
        exposed.primary(ActionType::Read)?;
        let key = exposed.key_to_text(record)?;
        // The values of a composite key can have commas themselves.
        exposed.key_from_text(&key)?;
        Some(match self.is_named {
            true => format!("../{}", encode(&key)),
            false => format!("{}/{}", encode(&exposed.name), encode(&key)),
        })
    }
    fn read_query(
        &self,
        api: &Api,
        action: &Action,
        uri: &Uri,
        call: &mut Call,
    ) -> Result<(), ClientError> {
        let Ok(Query(pairs)) = Query::<Vec<(String, String)>>::try_from_uri(uri) else {
            return Err(ClientError::invalid(Problem::new("invalid", "the query is invalid")));
        };
        let is_list = self.is_list(action);
        let inputs = if self.has_body() { &[] } else { &action.inputs[..] };
        let mut seen = HashSet::new();
        for (name, text) in pairs {
            let wrong = |code, message: &str| {
                ClientError::invalid(Problem::new(code, message).field(name.as_str()))
            };
            if !seen.insert(name.clone()) {
                return Err(wrong("invalid", "is given more than once"));
            }
            let number = |text: &str| match text.parse() {
                Ok(number) => Ok(Some(number)),
                Err(_) => Err(wrong("invalid_page", "has to be a whole number")),
            };
            let list = &mut call.list;
            match name.as_str() {
                "fields" if has_fields(action) => {
                    call.selection = Selection::parse(&text)?;
                }
                "filter" if is_list => {
                    let filter = serde_json::from_str(&text);
                    list.filter =
                        Some(filter.map_err(|_| wrong("invalid_filter", "has to be JSON"))?);
                }
                "sort" if is_list => list.sort = Some(text),
                "limit" if is_list => list.limit = number(&text)?,
                "offset" if is_list => list.offset = number(&text)?,
                "after" if is_list => list.after = Some(text),
                "before" if is_list => list.before = Some(text),
                "count" if is_list => {
                    list.count = match text.as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(wrong("invalid_page", "has to be true or false")),
                    }
                }
                _ => {
                    let input = inputs.iter().find(|input| parameter_name(input) == name);
                    let unknown = || wrong("unknown_input", "there is no such parameter");
                    let input = input.ok_or_else(unknown)?;
                    let value = match Text::of(api, &input.type_) {
                        Text::Plain => text.into(),
                        Text::Json => serde_json::from_str(&text)
                            .map_err(|_| wrong("invalid", "has to be JSON"))?,
                        Text::Either => serde_json::from_str(&text).unwrap_or(text.into()),
                    };
                    call.input.insert(input.name.to_string(), value);
                }
            }
        }
        Ok(())
    }
}

/// Whether a client can say what it gets. The result of a generic action is what the action returns, and
/// nothing can be loaded for it.
pub(crate) fn has_fields(action: &Action) -> bool {
    !matches!(action.type_, ActionType::Destroy | ActionType::Action)
}
/// What an input is called in a query: `limit` would be the size of the page, so an input with this name is
/// `input.limit`.
pub(crate) fn parameter_name(input: &Argument) -> String {
    match input.name.as_str() {
        name if RESERVED.contains(&name) => format!("input.{name}"),
        name => name.to_owned(),
    }
}
/// How a value is written in a query.
#[derive(PartialEq)]
pub(crate) enum Text {
    /// As it is. Ash makes numbers, booleans and dates of it.
    Plain,
    Json,
    /// JSON, or as it is when it is no JSON, for types that can have any values.
    Either,
}
impl Text {
    pub fn of(api: &Api, type_: &Type) -> Text {
        let definition = match type_.kind {
            TypeKind::TypeRef => api.manifest().types.iter().find(|t| t.module == type_.module),
            _ => None,
        };
        match definition.unwrap_or(type_).kind {
            TypeKind::Array
            | TypeKind::Map
            | TypeKind::Struct
            | TypeKind::Keyword
            | TypeKind::Tuple
            | TypeKind::Resource
            | TypeKind::EmbeddedResource => Text::Json,
            TypeKind::Union | TypeKind::Term | TypeKind::Unknown | TypeKind::TypeRef => {
                Text::Either
            }
            _ => Text::Plain,
        }
    }
}

/// Records always have their primary key, as the document says.
fn add_keys(api: &Api, exposed: &Exposed, selection: &mut Selection) {
    if selection.is_empty() {
        return;
    }
    for selected in &mut selection.0 {
        let mut related = api.relationships(exposed);
        let related = related.find(|(related, _)| related.name.as_str() == selected.name);
        if let Some((_, destination)) = related {
            add_keys(api, destination, &mut selected.nested);
        }
    }
    for name in exposed.shape.primary_key.iter().map(|name| name.as_str()) {
        let is_there = selection.0.iter().any(|selected| selected.name == name);
        if !is_there && exposed.field(name).is_some() {
            selection.0.push(Selected::new(name));
        }
    }
}

async fn read_body(parts: Parts, body: Body) -> Result<JsonMap<String, Value>, Failure> {
    let is_json = is_json(&parts.headers);
    let bytes = Bytes::from_request(Request::from_parts(parts, body), &()).await;
    let bytes = bytes.map_err(|rejection| match rejection.status() {
        code @ StatusCode::PAYLOAD_TOO_LARGE => {
            Failure::new(code, "too_large", "the body is too large")
        }
        code => Failure::new(code, "invalid_json", "the body could not be read"),
    })?;
    if bytes.is_empty() {
        return Ok(JsonMap::new());
    }
    // A form of another website can not send this type, unlike all others that would look like JSON.
    if !is_json {
        let code = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        let message = "the body needs the content-type application/json";
        return Err(Failure::new(code, "unsupported_media_type", message));
    }
    let invalid = |message: &str| ClientError::invalid(Problem::new("invalid_json", message));
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(fields)) => Ok(fields),
        Ok(_) => Err(invalid("the body has to be a JSON object").into()),
        Err(_) => Err(invalid("the body is not JSON").into()),
    }
}
fn is_json(headers: &HeaderMap) -> bool {
    let type_ = headers.get(CONTENT_TYPE).and_then(|type_| type_.to_str().ok());
    let type_ = type_.and_then(|type_| type_.split(';').next()).unwrap_or_default().trim();
    type_.eq_ignore_ascii_case("application/json")
}
