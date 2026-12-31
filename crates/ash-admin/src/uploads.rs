//! Actions with files. They come as a form: first the part `call`, which is what `data/call` gets as JSON, and then the
//! files, each with the name of its input.

use crate::records::{self, CallWanted};
use crate::{Pages, schema};
use ash::filter::Filter;
use ash::http::RequestScope;
use ash::manifest::Action;
use ash::prelude::*;
use ash::resource::ActionType;
use ash::types::file::{File, FileSource};
use ash::{ActionInput, UtcDateTime};
use ash_api::{ClientError, Exposed, Problem};
use axum::body::Bytes;
use axum::extract::Multipart;
use axum::extract::multipart::MultipartError;
use serde_json::{Map as JsonMap, Value as Json, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// How large a file can be when nothing else is said.
pub(crate) const MAX_SIZE: usize = 20_000_000;
/// What a form can have beside its files.
pub(crate) const ROOM: usize = 1_000_000;
/// More than any form needs.
const MAX_FILES: usize = 50;

pub(crate) struct Form {
    call: CallWanted,
    files: Vec<Sent>,
}
struct Sent {
    input: String,
    filename: Option<String>,
    content_type: Option<String>,
    content: Bytes,
}
/// Reads a form. The limit for the whole body is that of the route.
pub(crate) async fn read(mut form: Multipart, max_size: usize) -> Result<Form, ClientError> {
    let wrong = |message: &str| ClientError::invalid(Problem::new("invalid", message));
    let mut call = None;
    let mut files: Vec<Sent> = vec![];
    while let Some(part) = form.next_field().await.map_err(broken)? {
        let name = part.name().unwrap_or_default().to_owned();
        let filename = part.file_name().map(str::to_owned);
        let content_type = part.content_type().map(str::to_owned);
        let content = part.bytes().await.map_err(broken)?;
        if name == "call" && filename.is_none() {
            call = Some(serde_json::from_slice(&content).map_err(|_| wrong("this is no call"))?);
        } else if content.len() > max_size {
            return Err(too_large().map_field(name));
        } else if files.len() == MAX_FILES {
            return Err(wrong("there are too many files"));
        } else {
            files.push(Sent { input: name, filename, content_type, content });
        }
    }
    let call = call.ok_or_else(|| wrong("the part `call` is missing"))?;
    Ok(Form { call, files })
}
fn too_large() -> ClientError {
    ClientError::invalid(Problem::new("too_large", "the file is too large"))
}
fn broken(error: MultipartError) -> ClientError {
    match error.status().as_u16() {
        413 => too_large(),
        _ => ClientError::invalid(Problem::new("invalid", "the form could not be read")),
    }
}
trait MapField {
    fn map_field(self, name: String) -> Self;
}
impl MapField for ClientError {
    fn map_field(mut self, name: String) -> Self {
        self.problems.iter_mut().for_each(|problem| problem.field = Some(name.clone()));
        self
    }
}

/// Files are no JSON, so this can not be an [`ash_api::Call`].
pub(crate) fn call(pages: &Pages, scope: RequestScope, form: Form) -> Result<Json, ClientError> {
    let api = &pages.admin.api;
    let CallWanted { resource, action, key, input } = form.call;
    let exposed = records::resource(pages, &resource)?;
    let action = exposed.action(&action).ok_or_else(ClientError::not_found)?;
    let input = input.into_iter().map(|(name, value)| (Value::from(name), Value::from(value)));
    let mut input: Map = input.collect();
    add_files(pages, action, form.files, &mut input)?;
    let opts = || {
        let opts = opts! { scope: scope.clone() };
        match api.limits().timeout {
            Some(timeout) => opts.timeout(timeout),
            None => opts,
        }
    };
    let record = match action.type_ {
        ActionType::Create => {
            ash::create_input(exposed.resource, input, opts().action(action.name))?
        }
        ActionType::Update => {
            let record = find(exposed, key, opts())?;
            ash::update_input(&record, input, opts().action(action.name))?
        }
        ActionType::Action => {
            let input = ActionInput::for_action(exposed.resource, action.name, input, opts());
            let value = ash::run_action(input, opts())?;
            return Ok(json!({"value": api.show_value(&value, &records::returned(action))}));
        }
        ActionType::Read | ActionType::Destroy => return Err(ClientError::not_found()),
    };
    // What the page shows has to be loaded, which a read does. When the actor can not read the record, the action has
    // worked nevertheless.
    let shown = api.show(&record, &schema::short(exposed));
    let key: JsonMap<String, Json> = (exposed.shape.primary_key.iter())
        .filter_map(|name| Some((name.to_string(), shown.get(name.as_str())?.clone())))
        .collect();
    Ok(records::read(pages, scope, exposed, key).unwrap_or(json!({"record": shown})))
}
fn add_files(
    pages: &Pages,
    action: &Action,
    files: Vec<Sent>,
    input: &mut Map,
) -> Result<(), ClientError> {
    for sent in files {
        let known = action.inputs.iter().find(|one| one.name.as_str() == sent.input);
        let known = known
            .and_then(|one| Some((one.name, schema::file_input(&pages.admin.api, &one.type_)?)));
        let Some((name, is_list)) = known else {
            let problem = Problem::new("unknown_input", "there is no such input for a file");
            return Err(ClientError::invalid(problem.field(sent.input)));
        };
        let file = Temporary::of(sent).map_err(|error| {
            ClientError::from(AshError::unavailable(format!("a file can not be kept: {error}")))
        })?;
        let file = Value::from(File::new(file));
        if !is_list {
            input.put(name, file);
            continue;
        }
        let earlier = input.get_atom(name).and_then(Value::as_list).unwrap_or_default().to_vec();
        input.put(name, Value::list(earlier.into_iter().chain([file])));
    }
    Ok(())
}
/// The record to change, if the actor can read it.
fn find(
    exposed: &Exposed,
    key: Option<JsonMap<String, Json>>,
    opts: Opts,
) -> Result<Record, ClientError> {
    let key = records::key_from(&exposed.shape.primary_key, &key.unwrap_or_default())?;
    let filter = Filter::parse(exposed.resource, key).map_err(|_| ClientError::not_found())?;
    let query = Query::new(exposed.resource).filter(filter);
    ash::read_one(query, opts)?.ok_or_else(ClientError::not_found)
}

/// A file on the disk that is gone when the action is over.
struct Temporary {
    path: PathBuf,
    filename: Option<String>,
    content_type: Option<String>,
}
impl Temporary {
    fn of(sent: Sent) -> io::Result<Temporary> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let time = UtcDateTime::now().to_string().replace([':', '.'], "-");
        let name = format!("ash-admin-{}-{time}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // Others who use this computer can not read it.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut target = options.open(&path)?;
        let Sent { filename, content_type, content, .. } = sent;
        let temporary = Temporary { path, filename, content_type };
        target.write_all(&content)?;
        Ok(temporary)
    }
}
impl FileSource for Temporary {
    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        self.path.open()
    }
    fn path(&self) -> Option<PathBuf> {
        Some(self.path.clone())
    }
    fn filename(&self) -> Option<String> {
        self.filename.clone()
    }
    fn content_type(&self) -> Option<String> {
        self.content_type.clone()
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.path);
    }
}
