//! Uploads and downloads over HTTP.

use crate::attachment::{Attachment, address, is_attachment};
use crate::change::StoreFile;
use crate::kind::{disposition, safe_name, said};
use crate::multipart::{self, Target};
use crate::send::{self, Sent};
use crate::storage::{About, Link, UploadLink, storage};
use crate::ticket::{Holder, TICKET_TIME, Ticket, WAITING};
use crate::token::{Purpose, sign, verify};
use ash::filter::Filter;
use ash::http::{RequestExt, RequestScope};
use ash::prelude::*;
use ash::resource::{Action, ActionType};
use ash::types::TypeRef;
use ash::types::file::File;
use ash_api::{
    Api, Call, ClientError, Entry, Exposed, Interface, Problem, Protocol, Reply, Selection, Status,
};
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::State;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Query as UrlQuery, Request};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, LOCATION, ORIGIN, RETRY_AFTER};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Map as JsonMap, Value as JsonValue, json};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// How long somebody has to begin to send a file to the storage.
const UPLOAD_TIME: Duration = Duration::from_secs(15 * 60);
/// How long the storage's own link works after a download was allowed.
const DOWNLOAD_TIME: Duration = Duration::from_secs(60);

/// The routes for the files of what an [`Api`] exposes, for axum. They belong under `/files`, or whatever
/// [`set_address`](crate::set_address) says.
///
/// ```no_run
/// # use ash::prelude::*;
/// # use ash_api::Api;
/// # use ash_files::{Disk, FileApi};
/// # use axum::Router;
/// # fn app(api: Api) -> ash::Result<Router> {
/// ash_files::set_storage(Disk::new("uploads"));
/// ash_files::set_secret(std::env::var("FILES_SECRET").unwrap_or_default())?;
/// Ok(Router::new().nest("/files", FileApi::new(api).router()))
/// # }
/// ```
///
/// | Route | |
/// |---|---|
/// | `POST /products/actions/{action}` | Calls a create or generic action with a form (`multipart/form-data`) |
/// | `POST /products/{key}/actions/{action}` | Calls an update or destroy with a form |
/// | `GET /products/{key}/{attribute}` | The file of a record, for everybody who can read the attribute |
/// | `POST /products/actions/{action}/uploads/{argument}` | Where to send a large file, and a ticket for it |
/// | `POST /products/{key}/actions/{action}/uploads/{argument}` | The same for an update |
/// | `GET /signed/{token}`, `PUT /signed/{token}` | Links that were signed, when the files are not in S3 |
///
/// Who asks comes from the [`RequestScope`] of the request, as in all APIs of Ash.
#[derive(Clone)]
pub struct FileApi {
    api: Api,
    max_size: u64,
    origins: Vec<String>,
}
impl FileApi {
    pub fn new(api: Api) -> FileApi {
        FileApi { api, max_size: 50_000_000, origins: vec![] }
    }
    /// The most bytes of a form with all its files. 50 MB by default. Actions can allow less for a file, see
    /// [`store_file`](crate::store_file).
    pub fn max_size(mut self, bytes: u64) -> FileApi {
        self.max_size = bytes;
        self
    }
    /// Other sites whose pages may send forms, like `https://app.example.com`. Browsers send the cookies of a user along
    /// with a form of any site, so all others are refused.
    pub fn origins(mut self, origins: impl IntoIterator<Item = impl Into<String>>) -> FileApi {
        self.origins = origins.into_iter().map(Into::into).collect();
        self
    }
    pub fn router(&self) -> Router {
        let limit = usize::try_from(self.max_size).unwrap_or(usize::MAX);
        Router::new()
            .route("/signed/{token}", get(read_signed).put(write_signed))
            .route("/{resource}/actions/{action}", post(act))
            .route("/{resource}/{key}/actions/{action}", post(act))
            .route("/{resource}/actions/{action}/uploads/{argument}", post(offer))
            .route("/{resource}/{key}/actions/{action}/uploads/{argument}", post(offer))
            .route("/{resource}/{key}/{attribute}", get(download))
            .fallback(async || Failure::from(ClientError::not_found()))
            .layer(DefaultBodyLimit::max(limit))
            .with_state(Arc::new(self.clone()))
    }
}

/// The routes for forms with files. Actions without a file are the business of other interfaces, although forms work for
/// them as well.
impl Interface for FileApi {
    fn entries(&self) -> Vec<Entry> {
        let entry = |exposed: &Exposed, action: &Action| {
            let is_file = |type_: &TypeRef| type_.array_inner().unwrap_or(type_).is("file");
            let has_file = action.arguments.iter().any(|argument| is_file(&argument.type_));
            let place = match action.type_ {
                ActionType::Read => return None,
                ActionType::Update | ActionType::Destroy => "/{key}",
                ActionType::Create | ActionType::Action => "",
            };
            has_file.then(|| Entry {
                protocol: Protocol::Files,
                method: "POST".to_owned(),
                target: format!("/{}{place}/actions/{}", exposed.name, action.name),
                resource: exposed.resource,
                action: action.name,
            })
        };
        let resources = self.api.resources().iter();
        let entries = |exposed: &Exposed| -> Vec<Entry> {
            let actions = exposed.actions.iter();
            let actions = actions.filter_map(|action| exposed.resource.action(action.name));
            actions.filter_map(|action| entry(exposed, action)).collect()
        };
        resources.flat_map(entries).collect()
    }
}

/// An error, with a status that can be one that only HTTP has.
pub(crate) struct Failure(StatusCode, ClientError);
impl Failure {
    pub fn new(code: StatusCode, problem: &'static str, message: &str) -> Self {
        Failure(code, ClientError::new(Status::Invalid, Problem::new(problem, message)))
    }
    pub fn too_large(message: &str) -> Self {
        Failure::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", message)
    }
}
impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        let code = StatusCode::from_u16(error.status.http_code());
        Failure(code.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error)
    }
}
impl From<AshError> for Failure {
    fn from(error: AshError) -> Self {
        ClientError::from(error).into()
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

type Names = Path<HashMap<String, String>>;

/// What a path leads to.
struct Goal<'a> {
    exposed: &'a Exposed,
    key: Option<JsonMap<String, JsonValue>>,
}
fn target<'a>(api: &'a Api, names: &HashMap<String, String>) -> Result<Goal<'a>, ClientError> {
    let exposed = names.get("resource").and_then(|name| api.resource(name));
    let exposed = exposed.ok_or_else(ClientError::not_found)?;
    let key = match names.get("key") {
        Some(key) => Some(exposed.key_from_text(key).ok_or_else(ClientError::not_found)?),
        None => None,
    };
    Ok(Goal { exposed, key })
}
fn action<'a>(
    target: &Goal<'a>,
    names: &HashMap<String, String>,
) -> Result<&'a ash::manifest::Action, ClientError> {
    let action = names.get("action").and_then(|name| target.exposed.action(name));
    let has_key = |type_| matches!(type_, ActionType::Update | ActionType::Destroy);
    let action = action.filter(|action| {
        action.type_ != ActionType::Read && has_key(action.type_) == target.key.is_some()
    });
    action.ok_or_else(ClientError::not_found)
}
/// Runs something in a thread for blocking code. A panic is an internal error.
async fn blocking<T: Send + 'static>(
    run: impl FnOnce() -> Result<T, ClientError> + Send + 'static,
) -> Result<T, ClientError> {
    let result = tokio::task::spawn_blocking(run).await;
    result.unwrap_or_else(|error| Err(ClientError::internal(error)))
}
/// Somebody who is not known can still sign in.
fn or_sign_in(scope: &RequestScope) -> impl Fn(ClientError) -> ClientError + use<> {
    let is_known = scope.actor.as_ref().is_some_and(|actor| !actor.is_nil());
    move |error| match error.status {
        Status::Forbidden if !is_known => {
            let problem = Problem::new("unauthenticated", "sign in first");
            ClientError::new(Status::Unauthenticated, problem)
        }
        _ => error,
    }
}

// --------------------------------------------------------------------------------------- Actions

async fn act(
    State(files): State<Arc<FileApi>>,
    Path(names): Names,
    request: Request,
) -> Result<Response, Failure> {
    if !is_allowed_origin(request.headers(), request.uri(), &files.origins) {
        let message = "pages of this site can not send forms";
        return Err(Failure::new(StatusCode::FORBIDDEN, "forbidden_origin", message));
    }
    let scope = request.scope();
    let query = UrlQuery::<HashMap<String, String>>::try_from_uri(request.uri());
    let fields = query.ok().and_then(|UrlQuery(mut pairs)| pairs.remove("fields"));
    let selection = Selection::parse(&fields.unwrap_or_default())?;
    let (exposed, action) = {
        let target = target(&files.api, &names)?;
        check_selection(&files.api, target.exposed, &selection)?;
        (target.exposed.resource, action(&target, &names)?.clone())
    };
    let form = Multipart::from_request(request, &()).await.map_err(|_| {
        let code = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        Failure::new(code, "unsupported_media_type", "the body has to be multipart/form-data")
    })?;
    let input = multipart::read(&files.api, exposed, &action, files.max_size, form).await?;
    let sign_in = or_sign_in(&scope);
    let reply = blocking(move || {
        let target = target(&files.api, &names)?;
        run(&files.api, target, &action, input, scope, &selection)
    });
    Ok(match reply.await.map_err(sign_in)? {
        (ActionType::Create, reply) => (StatusCode::CREATED, Json(reply)).into_response(),
        (_, JsonValue::Null) => StatusCode::NO_CONTENT.into_response(),
        (_, reply) => Json(reply).into_response(),
    })
}
/// Files are no JSON, so this can not be a [`Call`].
fn run(
    api: &Api,
    target: Goal<'_>,
    action: &ash::manifest::Action,
    input: Map,
    scope: RequestScope,
    selection: &Selection,
) -> Result<(ActionType, JsonValue), ClientError> {
    let Goal { exposed, key } = target;
    let opts = || opts! { scope: scope.clone() };
    let record = match (action.type_, key) {
        (ActionType::Create, _) => {
            ash::create_input(exposed.resource, input, opts().action(action.name))?
        }
        (ActionType::Update, Some(key)) => {
            let record = find(exposed, &key, opts())?;
            ash::update_input(&record, input, opts().action(action.name))?
        }
        (ActionType::Destroy, Some(key)) => {
            let record = find(exposed, &key, opts())?;
            let changeset = Changeset::for_destroy(&record, action.name, input, opts());
            ash::destroy(changeset, opts())?;
            return Ok((action.type_, JsonValue::Null));
        }
        (ActionType::Action, _) => {
            let input = ActionInput::for_action(exposed.resource, action.name, input, opts());
            let value = ash::run_action(input, opts())?;
            return Ok((action.type_, api.show_value(&value, &Selection::default())));
        }
        _ => return Err(ClientError::not_found()),
    };
    let shown = api.show(&record, &Selection::default());
    let read = exposed.primary(ActionType::Read).filter(|_| !selection.is_empty());
    let Some((read, key)) = read.zip(exposed.key_to_text(&shown)) else {
        return Ok((action.type_, shown));
    };
    // What is selected can have to be loaded, which a read does. When the actor can not read the record, the action
    // has worked nevertheless.
    let mut call = Call::new(exposed.resource, read.name.as_str());
    (call.scope, call.selection) = (scope, selection.clone());
    call.key = exposed.key_from_text(&key);
    Ok((action.type_, api.call_blocking(call).map_or(shown, Reply::into_json)))
}
/// Before the action, since it would be too late afterwards.
fn check_selection(api: &Api, exposed: &Exposed, selection: &Selection) -> Result<(), ClientError> {
    let is_known = |name: &str| {
        exposed.field(name).is_some()
            || api.relationships(exposed).any(|(related, _)| related.name.as_str() == name)
    };
    match selection.0.iter().find(|selected| !is_known(&selected.name)) {
        Some(unknown) => {
            let problem = Problem::new("unknown_field", "there is no such field");
            Err(ClientError::invalid(problem.field(&unknown.name)))
        }
        None => Ok(()),
    }
}
/// The record with a key, if the actor can read it.
fn find(
    exposed: &Exposed,
    key: &JsonMap<String, JsonValue>,
    opts: Opts,
) -> Result<Record, ClientError> {
    let query = Query::new(exposed.resource).filter(has_key(exposed, key)?);
    ash::read_one(query, opts)?.ok_or_else(ClientError::not_found)
}
/// A key that can not be one is not found, like any other that nobody has.
fn has_key(exposed: &Exposed, key: &JsonMap<String, JsonValue>) -> Result<Filter, ClientError> {
    let pairs = key.iter().filter_map(|(name, value)| {
        Some((Value::Atom(Atom::existing(name)?), Value::from(value.clone())))
    });
    let filter = Filter::parse(exposed.resource, pairs.collect::<Map>());
    filter.map_err(|_| ClientError::not_found())
}
/// See `ash-realtime`: browsers only say which site a page is from.
fn is_allowed_origin(headers: &HeaderMap, uri: &Uri, origins: &[String]) -> bool {
    let host = headers.get(HOST).and_then(|host| host.to_str().ok());
    // This is where HTTP/2 has it.
    let host = host.or_else(|| uri.authority().map(|authority| authority.as_str()));
    headers.get_all(ORIGIN).iter().all(|origin| {
        let Ok(origin) = origin.to_str() else { return false };
        let is_it = |other: &String| {
            other == "*" || other.trim_end_matches('/').eq_ignore_ascii_case(origin)
        };
        if origins.iter().any(is_it) {
            return true;
        }
        let Some((scheme, page)) = origin.split_once("://") else { return false };
        let port = if scheme == "https" { ":443" } else { ":80" };
        let host = host.map(|host| host.strip_suffix(port).unwrap_or(host));
        host.is_some_and(|host| host.eq_ignore_ascii_case(page))
    })
}

// ------------------------------------------------------------------------------------- Downloads

async fn download(
    State(files): State<Arc<FileApi>>,
    Path(names): Names,
    request: Request,
) -> Result<Response, Failure> {
    let (scope, headers) = (request.scope(), request.headers().clone());
    let sign_in = or_sign_in(&scope);
    let answer = blocking(move || {
        let Goal { exposed, key } = target(&files.api, &names)?;
        let read = exposed.primary(ActionType::Read).ok_or_else(ClientError::not_found)?;
        let name = names.get("attribute").map(String::as_str).unwrap_or_default();
        let attribute =
            exposed.field(name).and_then(|field| exposed.resource.attribute(field.name));
        let attribute = attribute.filter(|attribute| is_attachment(&attribute.type_));
        let attribute = attribute.ok_or_else(ClientError::not_found)?;
        let opts = || opts! { scope: scope.clone() };
        let query = Query::new(exposed.resource).select(&[attribute.name.as_str()]);
        let query = query.filter(has_key(exposed, &key.unwrap_or_default())?);
        let query = query.for_read(read.name, Map::new(), opts());
        let record = ash::read_one(query, opts())?.ok_or_else(ClientError::not_found)?;
        // Also when a policy hides the field.
        let file = Attachment::of(&record.value(attribute.name));
        let file = file.ok_or_else(ClientError::not_found)?;
        let disposition = disposition(&file.filename, &file.content_type);
        let link = Link { time: DOWNLOAD_TIME, content_type: file.content_type, disposition };
        if let Some(address) = storage()?.link(&file.key, &link)? {
            let headers = [(LOCATION, address), (CACHE_CONTROL, "no-store".into())];
            return Ok((StatusCode::FOUND, headers).into_response());
        }
        let Link { content_type, disposition, .. } = link;
        // A browser asks again each time, because somebody can lose the right to read it.
        let cache = "private, no-cache".to_owned();
        send::answer(&Sent { key: file.key, content_type, disposition, cache }, &headers)
    });
    Ok(answer.await.map_err(sign_in)?)
}
async fn read_signed(Path(names): Names, headers: HeaderMap) -> Result<Response, Failure> {
    let token = names.get("token").map(String::as_str).unwrap_or_default();
    let (about, left) = verify(Purpose::Read, token).ok_or_else(over)?;
    let text = |index: usize| about[index].as_str().unwrap_or_default().to_owned();
    let cache = format!("private, max-age={left}");
    let sent = Sent { key: text(0), content_type: text(1), disposition: text(2), cache };
    Ok(blocking(move || send::answer(&sent, &headers)).await?)
}
fn over() -> Failure {
    Failure::new(StatusCode::FORBIDDEN, "link_over", "this link is not valid any more")
}

// ----------------------------------------------------------------------------------- Large files

/// Says where to send a file, if the actor may call the action.
async fn offer(
    State(files): State<Arc<FileApi>>,
    Path(names): Names,
    request: Request,
) -> Result<Response, Failure> {
    let scope = request.scope();
    let type_ = request.headers().get(CONTENT_TYPE).and_then(|type_| type_.to_str().ok());
    let type_ = type_.unwrap_or_default().split(';').next().unwrap_or_default().trim();
    // A form of another site can not have this type.
    if !type_.eq_ignore_ascii_case("application/json") {
        let code = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        let message = "the body needs the content-type application/json";
        return Err(Failure::new(code, "unsupported_media_type", message));
    }
    let wrong = |message: &str| ClientError::invalid(Problem::new("invalid_json", message));
    let bytes = Bytes::from_request(request, &()).await;
    let bytes = bytes.map_err(|_| Failure::too_large("the body is too large"))?;
    let asked: JsonValue =
        serde_json::from_slice(&bytes).map_err(|_| wrong("the body is not JSON"))?;
    let sign_in = or_sign_in(&scope);
    let offer = blocking(move || {
        let target = target(&files.api, &names)?;
        let action = action(&target, &names)?;
        let Goal { exposed, key } = target;
        let argument = names.get("argument").map(String::as_str).unwrap_or_default();
        let store = StoreFile::of(exposed.resource, action.name, argument);
        let store = store.ok_or_else(ClientError::not_found)?;
        let takes_ticket = exposed.resource.action(action.name).and_then(|action| {
            action.argument(store.argument).map(|argument| argument.type_.is("string"))
        });
        if takes_ticket != Some(true) {
            return Err(ClientError::not_found());
        }
        let required =
            |name: &str| ClientError::invalid(Problem::new("required", "is required").field(name));
        let text = |name: &str| asked[name].as_str().ok_or_else(|| required(name));
        let size = asked["size"].as_u64().ok_or_else(|| required("size"))?;
        let type_ = asked["content_type"].as_str().unwrap_or_default();
        let filename = text("filename")?;
        store.check_size(size)?;
        let type_ = said(type_);
        store.check_type(&type_)?;

        let opts = || opts! { scope: scope.clone() };
        let input = Value::from(asked["input"].clone()).as_map().cloned().unwrap_or_default();
        let actor = scope.actor.clone().unwrap_or(Value::Nil);
        let is_allowed = match key {
            Some(key) => {
                let record = find(exposed, &key, opts())?;
                ash::can((&record, action.name.as_str(), input), actor, opts())?
            }
            None => ash::can((exposed.resource, action.name.as_str(), input), actor, opts())?,
        };
        if !is_allowed {
            let problem = Problem::new("forbidden", "you are not allowed to do that");
            return Err(ClientError::new(Status::Forbidden, problem));
        }
        let ticket = Ticket {
            key: format!("{WAITING}/{}", uuid::Uuid::new_v4()),
            filename: safe_name(filename, &type_),
            content_type: type_,
            size,
        };
        let holder = Holder {
            actor: scope.actor.as_ref(),
            tenant: scope.tenant.as_ref(),
            resource: exposed.resource,
            action: action.name,
            argument: store.argument,
        };
        let link = upload_link(&ticket)?;
        let headers: JsonMap<_, _> =
            link.headers.iter().map(|(name, value)| (name.to_string(), json!(value))).collect();
        Ok(json!({
            "ticket": ticket.sign(&holder),
            "upload": {"method": link.method, "url": link.url, "headers": headers},
            "upload_seconds": UPLOAD_TIME.as_secs(),
            "ticket_seconds": TICKET_TIME.as_secs(),
        }))
    });
    Ok(Json(offer.await.map_err(sign_in)?).into_response())
}
fn upload_link(ticket: &Ticket) -> Result<UploadLink> {
    let Ticket { key, content_type, size, .. } = ticket;
    if let Some(link) = storage()?.upload_link(key, UPLOAD_TIME, *size, content_type)? {
        return Ok(link);
    }
    let token = sign(Purpose::Write, json!([key, content_type, size]), UPLOAD_TIME);
    let url = format!("{}/signed/{token}", address());
    let headers = vec![("content-type", content_type.clone())];
    Ok(UploadLink { method: "PUT", url, headers })
}
async fn write_signed(Path(names): Names, body: Body) -> Result<Response, Failure> {
    let token = names.get("token").map(String::as_str).unwrap_or_default();
    let (about, _) = verify(Purpose::Write, token).ok_or_else(over)?;
    let size = about[2].as_u64().unwrap_or_default();
    let text = |index: usize| about[index].as_str().unwrap_or_default().to_owned();
    let (key, content_type) = (text(0), text(1));
    let other_size = || {
        let problem = Problem::new("invalid", "the file has another size than was said");
        Failure::from(ClientError::invalid(problem))
    };
    let mut target = Target::new()?;
    let mut body = body;
    while let Some(frame) =
        std::future::poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await
    {
        let broken =
            |_| Failure::new(StatusCode::BAD_REQUEST, "invalid", "the file could not be read");
        let Ok(chunk) = frame.map_err(broken)?.into_data() else { continue };
        target.write(&chunk).await?;
        if target.size > size {
            return Err(other_size());
        }
    }
    if target.size != size {
        return Err(other_size());
    }
    let file = File::new(target.finish().await?);
    let stored = blocking(move || {
        let about = About { size, content_type, sha256: crate::change::hash(&file)? };
        Ok(storage()?.put(&key, &file, &about)?)
    });
    stored.await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
