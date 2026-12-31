//! Running a request with an `Idempotency-Key` only once, however often it is sent.

use crate::options::Options;
use crate::{answer_error, refuse, with_store};
use ash::config::{LogLevel, log};
use ash::{AshError, ErrorKind, Result};
use ash_api::ClientError;
use ash_limits::Lock;
use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::extract::Request;
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, COOKIE, DATE, HeaderName, RETRY_AFTER, SET_COOKIE,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::error::Error as _;
use std::net::IpAddr;
use std::panic::resume_unwind;
use std::time::Duration;

const KEY: &str = "idempotency-key";
/// How long an answer is kept.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a request counts as running after its server has died.
const RUNNING: Duration = Duration::from_secs(30);

pub(crate) fn applies(request: &Request, options: &Options) -> bool {
    let changes = [Method::POST, Method::PUT, Method::PATCH, Method::DELETE];
    options.idempotency && changes.contains(request.method()) && request.headers().contains_key(KEY)
}

/// Runs the request, unless it has already run. Goes on when the client has gone, so that it finds the answer when
/// it comes back.
pub(crate) async fn once(
    request: Request,
    next: Next,
    client: Option<IpAddr>,
    options: &Options,
) -> Response {
    let key = request.headers().get(KEY).map(HeaderValue::as_bytes).unwrap_or_default();
    if key.is_empty() || key.len() > 255 {
        let message = "Idempotency-Key has to have 1 to 255 characters";
        return refuse(StatusCode::BAD_REQUEST, "invalid_idempotency_key", message);
    }
    let name = hash(&[key, &caller(request.headers(), client, options)]);
    let (parts, body) = request.into_parts();
    let most = if options.max_body == 0 { usize::MAX } else { options.max_body };
    let body = match to_bytes(body, most).await {
        Ok(body) => body,
        Err(error) => return unreadable(&error),
    };
    let target = parts.uri.path_and_query().map(|target| target.as_str()).unwrap_or_default();
    let request_hash = hash(&[parts.method.as_str().as_bytes(), target.as_bytes(), &body]);
    let request = Request::from_parts(parts, Body::from(body));
    let max_size = options.idempotency_max_size;
    let running = tokio::spawn(async move {
        run(name, request_hash, request, next, max_size).await.unwrap_or_else(|error| {
            // Without the store nobody knows whether it has already run.
            answer_error(ClientError::from(error))
        })
    });
    match running.await {
        Ok(response) => response,
        Err(error) if error.is_panic() => resume_unwind(error.into_panic()),
        Err(error) => answer_error(ClientError::internal(error)),
    }
}
async fn run(
    name: String,
    request_hash: String,
    request: Request,
    next: Next,
    max_size: usize,
) -> Result<Response> {
    let key = format!("server:answer:{name}");
    if let Some(answer) = find(&key).await? {
        return Ok(answer.replay(&request_hash));
    }
    let lock = with_store(move || Lock::take(&format!("server:{name}"), RUNNING, Duration::ZERO));
    let lock = match lock.await {
        Ok(lock) => lock,
        Err(error) if error.kind() == ErrorKind::TOO_MANY_REQUESTS => return Ok(still_running()),
        Err(error) => return Err(error),
    };
    // It can have ended between the two.
    let response = match find(&key).await? {
        Some(answer) => answer.replay(&request_hash),
        None => keep(key, request_hash, next.run(request).await, max_size).await,
    };
    let _ = with_store(move || {
        drop(lock);
        Ok(())
    })
    .await;
    Ok(response)
}
fn still_running() -> Response {
    let message = "a request with this Idempotency-Key still runs";
    let mut response = refuse(StatusCode::CONFLICT, "still_running", message);
    response.headers_mut().insert(RETRY_AFTER, HeaderValue::from_static("1"));
    response
}
fn unreadable(error: &axum::Error) -> Response {
    // The error of the limit itself is of a crate that is not a dependency.
    let is_limit = error.source().is_some_and(|source| source.to_string().contains("limit"));
    match is_limit || error.to_string().contains("limit") {
        true => refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "the request is too large"),
        false => refuse(StatusCode::BAD_REQUEST, "invalid", "the request can not be read"),
    }
}

/// Who asks. Another one with the same key must not see the answer.
fn caller(headers: &HeaderMap, client: Option<IpAddr>, options: &Options) -> Vec<u8> {
    let keys = headers.get_all(AUTHORIZATION).iter().chain(headers.get_all("x-api-key"));
    let authorization = keys.map(HeaderValue::as_bytes);
    let cookies = headers.get_all(COOKIE).iter().filter_map(|line| line.to_str().ok());
    let cookies = cookies.flat_map(|line| line.split(';')).map(str::trim);
    let is_it = |cookie: &&str| match &options.session_cookie {
        Some(name) => cookie.split_once('=').is_some_and(|(other, _)| other == name),
        None => true,
    };
    let known: Vec<&[u8]> = authorization.chain(cookies.filter(is_it).map(str::as_bytes)).collect();
    match known.is_empty() {
        true => format!("address {client:?}").into_bytes(),
        false => hash(&known).into_bytes(),
    }
}
/// Of all parts, with their lengths, so that nothing can move from one to another.
fn hash(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Answer {
    request_hash: String,
    response: Response,
}
impl Answer {
    fn replay(self, request_hash: &str) -> Response {
        if self.request_hash != request_hash {
            let message = "this Idempotency-Key was already used for another request";
            return refuse(StatusCode::UNPROCESSABLE_ENTITY, "idempotency_key_reused", message);
        }
        let mut response = self.response;
        let replayed = HeaderValue::from_static("true");
        response.headers_mut().insert("idempotency-replayed", replayed);
        response
    }
    /// A line of JSON, and then the body.
    fn read(bytes: Vec<u8>) -> Option<Answer> {
        let end = bytes.iter().position(|byte| *byte == b'\n')?;
        let head: Value = serde_json::from_slice(&bytes[..end]).ok()?;
        let body = Bytes::from(bytes).slice(end + 1..);
        let mut response = Response::new(Body::from(body));
        *response.status_mut() =
            StatusCode::from_u16(head["status"].as_u64()?.try_into().ok()?).ok()?;
        for header in head["headers"].as_array()? {
            let name = HeaderName::from_bytes(header[0].as_str()?.as_bytes()).ok()?;
            response.headers_mut().append(name, HeaderValue::from_str(header[1].as_str()?).ok()?);
        }
        Some(Answer { request_hash: head["request"].as_str()?.to_owned(), response })
    }
}
async fn find(key: &str) -> Result<Option<Answer>> {
    let own = key.to_owned();
    let kept = with_store(move || ash_store::get().get(&own)).await?;
    kept.map(|bytes| {
        Answer::read(bytes).ok_or_else(|| AshError::unavailable(format!("`{key}` is no answer")))
    })
    .transpose()
}
/// Keeps the answer, when it is one that another try would not change.
async fn keep(key: String, request_hash: String, response: Response, max_size: usize) -> Response {
    let size = response.body().size_hint().exact();
    if response.status().is_server_error() || response.status() == StatusCode::TOO_MANY_REQUESTS {
        return response;
    }
    // Such as tokens, which must not stay anywhere
    let caching = response.headers().get_all(CACHE_CONTROL).iter();
    if caching.filter_map(|value| value.to_str().ok()).any(|value| value.contains("no-store")) {
        return response;
    }
    if !size.is_some_and(|size| size <= max_size as u64) {
        let message = "an answer was not kept for its Idempotency-Key, it is too long or a stream";
        log(LogLevel::Warn, message);
        return response;
    }
    let (parts, body) = response.into_parts();
    let body = match to_bytes(body, max_size).await {
        Ok(body) => body,
        Err(error) => return answer_error(ClientError::internal(error)),
    };
    let headers = parts.headers.iter().filter(|(name, _)| ![SET_COOKIE, DATE].contains(name));
    let headers: Vec<Value> = headers
        .filter_map(|(name, value)| Some(json!([name.as_str(), value.to_str().ok()?])))
        .collect();
    let head =
        json!({"request": request_hash, "status": parts.status.as_u16(), "headers": headers});
    let mut bytes = head.to_string().into_bytes();
    bytes.push(b'\n');
    bytes.extend_from_slice(&body);
    if let Err(error) = with_store(move || ash_store::get().put(&key, &bytes, DAY)).await {
        let message = format!("an answer was not kept for its Idempotency-Key: {error}");
        log(LogLevel::Error, &message);
    }
    Response::from_parts(parts, Body::from(body))
}
