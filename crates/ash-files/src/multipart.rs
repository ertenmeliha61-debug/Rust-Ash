//! The parts of a form, as input of an action.

use crate::change::StoreFile;
use crate::routes::Failure;
use crate::temporary::Temporary;
use ash::manifest::{Action, Type, TypeKind};
use ash::types::file::File;
use ash::{AshError, Map, Resource, Value};
use ash_api::{Api, ClientError, Problem};
use axum::body::Bytes;
use axum::extract::Multipart;
use axum::extract::multipart::{Field, MultipartError};
use axum::http::StatusCode;
use tokio::io::AsyncWriteExt;

/// More than any form needs.
const MAX_PARTS: usize = 200;
const MAX_TEXT: usize = 1_000_000;

/// Reads all parts. Files are kept on the disk until the action is over.
pub(crate) async fn read(
    api: &Api,
    resource: Resource,
    action: &Action,
    max_size: u64,
    mut form: Multipart,
) -> Result<Map, Failure> {
    let mut input: Vec<(String, Value)> = vec![];
    let mut count = 0;
    while let Some(part) = form.next_field().await.map_err(broken)? {
        count += 1;
        if count > MAX_PARTS {
            return Err(Failure::too_large("the form has too many parts"));
        }
        let Some(name) = part.name().map(str::to_owned) else {
            let problem = Problem::new("invalid_form", "a part of the form has no name");
            return Err(ClientError::invalid(problem).into());
        };
        let type_ = action.inputs.iter().find(|input| input.name.as_str() == name);
        let type_ = type_.map(|input| definition(api, &input.type_));
        let is_list = type_.is_some_and(|type_| type_.kind == TypeKind::Array);
        // A field for a file has a name for it, also when nobody has chosen one. Then it is empty.
        let value = match part.file_name() {
            Some("") => continue,
            Some(_) => {
                let rule = StoreFile::of(resource, action.name, &name);
                Some(file(part, rule, max_size).await?.into())
            }
            None => {
                let text = text(part).await?;
                match type_.is_some_and(|type_| is_structured(type_.kind)) {
                    true => match serde_json::from_str::<serde_json::Value>(&text) {
                        Ok(json) => Some(json.into()),
                        Err(_) if is_list => Some(text.into()),
                        Err(_) => return Err(invalid(&name, "has to be JSON").into()),
                    },
                    false => Some(text.into()),
                }
            }
        };
        let Some(value) = value else { continue };
        match input.iter_mut().find(|(other, _)| *other == name) {
            Some((_, earlier)) if is_list => {
                let more = [earlier.clone(), value].into_iter().flat_map(items);
                *earlier = Value::list(more.collect::<Vec<_>>());
            }
            Some(_) => return Err(invalid(&name, "is given more than once").into()),
            None if is_list => input.push((name, Value::list(items(value)))),
            None => input.push((name, value)),
        }
    }
    Ok(input.into_iter().map(|(name, value)| (Value::from(name), value)).collect())
}
fn items(value: Value) -> Vec<Value> {
    value.as_list().map_or_else(|| vec![value.clone()], <[Value]>::to_vec)
}
fn invalid(name: &str, message: &str) -> ClientError {
    ClientError::invalid(Problem::new("invalid", message).field(name))
}
/// Enums and new types are described at another place.
fn definition<'a>(api: &'a Api, type_: &'a Type) -> &'a Type {
    let known = match type_.kind {
        TypeKind::TypeRef => api.manifest().types.iter().find(|other| other.module == type_.module),
        _ => None,
    };
    known.unwrap_or(type_)
}
fn is_structured(kind: TypeKind) -> bool {
    use TypeKind::*;
    matches!(kind, Array | Map | Struct | Keyword | Tuple | Resource | EmbeddedResource | Union)
}

async fn text(mut part: Field<'_>) -> Result<String, Failure> {
    let mut text = vec![];
    while let Some(chunk) = part.chunk().await.map_err(broken)? {
        text.extend_from_slice(&chunk);
        if text.len() > MAX_TEXT {
            return Err(Failure::too_large("a part of the form is too large"));
        }
    }
    String::from_utf8(text).map_err(|_| {
        ClientError::invalid(Problem::new("invalid_form", "the form has to be UTF-8")).into()
    })
}
async fn file(
    mut part: Field<'_>,
    rule: Option<&StoreFile>,
    max_size: u64,
) -> Result<File, Failure> {
    let filename = part.file_name().map(str::to_owned);
    let content_type = part.content_type().map(str::to_owned);
    let mut target = Target::new()?;
    while let Some(chunk) = part.chunk().await.map_err(broken)? {
        target.write(&chunk).await?;
        // The action would refuse it as well, but only after all of it was sent.
        if let Some(rule) = rule {
            rule.check_size(target.size).map_err(ClientError::from)?;
        } else if target.size > max_size {
            return Err(Failure::too_large("a file is too large"));
        }
    }
    let mut file = target.finish().await?;
    (file.filename, file.content_type) = (filename, content_type);
    Ok(File::new(file))
}

/// A file on the disk for something that is being sent.
pub(crate) struct Target {
    file: Temporary,
    writer: tokio::fs::File,
    pub size: u64,
}
impl Target {
    pub fn new() -> Result<Target, ClientError> {
        let (file, writer) = Temporary::new().map_err(no_place)?;
        Ok(Target { file, writer: tokio::fs::File::from_std(writer), size: 0 })
    }
    pub async fn write(&mut self, chunk: &Bytes) -> Result<(), ClientError> {
        self.size += chunk.len() as u64;
        self.writer.write_all(chunk).await.map_err(no_place)
    }
    pub async fn finish(mut self) -> Result<Temporary, ClientError> {
        self.writer.flush().await.map_err(no_place)?;
        Ok(self.file)
    }
}
fn no_place(error: std::io::Error) -> ClientError {
    AshError::unavailable(format!("an upload could not be written to the disk: {error}")).into()
}
fn broken(error: MultipartError) -> Failure {
    match error.status() {
        StatusCode::PAYLOAD_TOO_LARGE => Failure::too_large("the form is too large"),
        code => Failure::new(code, "invalid_form", "the form could not be read"),
    }
}
