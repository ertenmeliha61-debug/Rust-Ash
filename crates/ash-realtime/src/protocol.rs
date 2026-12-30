//! The messages over a WebSocket.

use ash::http::RequestScope;
use ash_api::{
    Api, Call, ClientError, Event, Exposed, List, Problem, Reply, Selection, Status, Watch,
};
use serde_json::{Map as JsonMap, Value as Json, json};

/// What a client wants.
pub(crate) enum Request {
    Subscribe { id: String, watch: Watch },
    Unsubscribe { id: String },
    Call { id: String, call: Call },
    Ping { id: Option<String> },
}
impl Request {
    /// Reads a message. With an error comes the id of the message, when that much is clear.
    pub fn read(
        api: &Api,
        scope: &RequestScope,
        text: &str,
    ) -> Result<Request, (Option<String>, ClientError)> {
        let Ok(Json::Object(fields)) = serde_json::from_str(text) else {
            return Err((None, no_message()));
        };
        let mut fields = Fields(fields);
        let id = fields.text("id").map_err(|error| (None, error))?;
        Request::of(api, scope, id.clone(), fields).map_err(|error| (id, error))
    }
    fn of(
        api: &Api,
        scope: &RequestScope,
        id: Option<String>,
        mut fields: Fields,
    ) -> Result<Request, ClientError> {
        let type_ = required("type", fields.text("type")?)?;
        if type_ == "ping" {
            fields.end()?;
            return Ok(Request::Ping { id });
        }
        let id = required("id", id);
        let request = match type_.as_str() {
            "subscribe" => {
                let exposed = resource(api, &required("resource", fields.text("resource")?)?)?;
                let mut watch = Watch::new(exposed.resource);
                watch.scope = scope.clone();
                watch.filter = fields.take("filter");
                watch.selection = Selection::parse(&fields.text("fields")?.unwrap_or_default())?;
                watch.snapshot = match fields.take("snapshot") {
                    None | Some(Json::Bool(false)) => None,
                    Some(Json::Bool(true)) => Some(List::default()),
                    Some(Json::Object(list)) => {
                        let mut list = Fields(list);
                        let (sort, limit) = (list.text("sort")?, list.number("limit")?);
                        list.end()?;
                        Some(List { sort, limit, ..Default::default() })
                    }
                    Some(_) => return Err(wrong("snapshot", "has to be an object or a boolean")),
                };
                watch.known = match fields.take("known") {
                    None => vec![],
                    Some(Json::Array(keys)) => keys
                        .into_iter()
                        .map(|given| key(exposed, given))
                        .collect::<Result<_, _>>()?,
                    Some(_) => return Err(wrong("known", "has to be a list")),
                };
                Request::Subscribe { id: id?, watch }
            }
            "unsubscribe" => Request::Unsubscribe { id: id? },
            "call" => {
                let exposed = resource(api, &required("resource", fields.text("resource")?)?)?;
                let action = required("action", fields.text("action")?)?;
                let mut call = Call::new(exposed.resource, action);
                call.scope = scope.clone();
                call.key = fields.take("key").map(|given| key(exposed, given)).transpose()?;
                call.input = fields.object("input")?.unwrap_or_default();
                call.selection = Selection::parse(&fields.text("fields")?.unwrap_or_default())?;
                if let Some(list) = fields.object("list")? {
                    let mut list = Fields(list);
                    call.list = List {
                        filter: list.take("filter"),
                        sort: list.text("sort")?,
                        limit: list.number("limit")?,
                        offset: list.number("offset")?,
                        after: list.text("after")?,
                        before: list.text("before")?,
                        count: list.flag("count")?,
                        keys: vec![],
                    };
                    list.end()?;
                }
                Request::Call { id: id?, call }
            }
            _ => return Err(wrong("type", "there is no such message")),
        };
        fields.end()?;
        Ok(request)
    }
}

/// The parts of a message. What is left in the end is a mistake: with a misspelled `filter`, a client would
/// otherwise get everything.
struct Fields(JsonMap<String, Json>);
impl Fields {
    fn take(&mut self, name: &str) -> Option<Json> {
        self.0.remove(name).filter(|value| !value.is_null())
    }
    fn text(&mut self, name: &str) -> Result<Option<String>, ClientError> {
        match self.take(name) {
            None => Ok(None),
            Some(Json::String(text)) => Ok(Some(text)),
            Some(_) => Err(wrong(name, "has to be a text")),
        }
    }
    fn number(&mut self, name: &str) -> Result<Option<usize>, ClientError> {
        let Some(value) = self.take(name) else { return Ok(None) };
        let number = value.as_u64().and_then(|number| usize::try_from(number).ok());
        number.map(Some).ok_or_else(|| wrong(name, "has to be a positive number"))
    }
    fn flag(&mut self, name: &str) -> Result<bool, ClientError> {
        let value = self.take(name).unwrap_or(Json::Bool(false));
        value.as_bool().ok_or_else(|| wrong(name, "has to be a boolean"))
    }
    fn object(&mut self, name: &str) -> Result<Option<JsonMap<String, Json>>, ClientError> {
        match self.take(name) {
            None => Ok(None),
            Some(Json::Object(object)) => Ok(Some(object)),
            Some(_) => Err(wrong(name, "has to be an object")),
        }
    }
    fn end(self) -> Result<(), ClientError> {
        let Some(name) = self.0.keys().next() else { return Ok(()) };
        let problem = Problem::new("unknown_input", "there is no such input");
        Err(ClientError::invalid(problem.field(name)))
    }
}
fn required<T>(name: &str, value: Option<T>) -> Result<T, ClientError> {
    value.ok_or_else(|| ClientError::invalid(Problem::new("required", "is required").field(name)))
}
pub(crate) fn wrong(name: &str, message: &str) -> ClientError {
    ClientError::invalid(Problem::new("invalid", message).field(name))
}
pub(crate) fn no_message() -> ClientError {
    let text = "a message has to be a text with a JSON object";
    ClientError::invalid(Problem::new("invalid_message", text))
}
pub(crate) fn resource<'a>(api: &'a Api, name: &str) -> Result<&'a Exposed, ClientError> {
    let problem = || Problem::new("not_found", "there is no such resource").field("resource");
    api.resource(name).ok_or_else(|| ClientError::new(Status::NotFound, problem()))
}
/// A primary key: its fields, or the text for a URL.
pub(crate) fn key(exposed: &Exposed, given: Json) -> Result<JsonMap<String, Json>, ClientError> {
    let key = match given {
        Json::Object(key) => Some(key),
        Json::String(text) => exposed.key_from_text(&text),
        Json::Number(number) => exposed.key_from_text(&number.to_string()),
        _ => None,
    };
    key.ok_or_else(|| wrong("key", "is not a primary key"))
}
pub(crate) fn subscribed(id: &str) -> String {
    json!({"type": "subscribed", "id": id}).to_string()
}
pub(crate) fn ended(id: &str) -> String {
    json!({"type": "closed", "id": id}).to_string()
}
pub(crate) fn pong(id: Option<&str>) -> String {
    let mut message = json!({"type": "pong"});
    if let Some(id) = id {
        message["id"] = id.into();
    }
    message.to_string()
}
pub(crate) fn event(id: &str, event: Event) -> String {
    let message = match event {
        Event::Snapshot { records, more } => {
            json!({"type": "snapshot", "id": id, "records": records, "more": more})
        }
        Event::Created(record) => json!({"type": "created", "id": id, "record": record}),
        Event::Updated(record) => json!({"type": "updated", "id": id, "record": record}),
        Event::Gone(key) => json!({"type": "gone", "id": id, "key": key}),
        Event::Missed => json!({"type": "missed", "id": id}),
    };
    message.to_string()
}
pub(crate) fn result(id: &str, reply: Reply) -> String {
    let mut message = json!({"type": "result", "id": id});
    if let Reply::Page(page) = &reply {
        let mut about = json!({"more": page.more, "after": page.after, "before": page.before});
        if let Some(count) = page.count {
            about["count"] = count.into();
        }
        message["page"] = about;
    }
    message["result"] = reply.into_json();
    message.to_string()
}
/// `id` is that of the message or subscription that it is about.
pub(crate) fn error(id: Option<&str>, error: &ClientError) -> String {
    let mut message = error.to_json();
    message["type"] = "error".into();
    message["status"] = error.status.http_code().into();
    if let Some(id) = id {
        message["id"] = id.into();
    }
    message.to_string()
}
