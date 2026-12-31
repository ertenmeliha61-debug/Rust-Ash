//! Requests from pages of other sites, and headers that tell browsers what they must not do.

use crate::address::network_of;
use crate::options::{Options, is_below};
use crate::{refuse, with_store};
use ash_api::ClientError;
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE,
    ACCESS_CONTROL_REQUEST_HEADERS, ACCESS_CONTROL_REQUEST_METHOD, CONTENT_SECURITY_POLICY, HOST,
    HeaderName, ORIGIN, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, VARY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use std::net::IpAddr;
use std::time::Duration;

/// The answer to a browser that asks what a page of another site may do.
pub(crate) fn preflight<B>(request: &Request<B>, options: &Options) -> Option<Response> {
    let headers = request.headers();
    let is_one = request.method() == Method::OPTIONS
        && headers.contains_key(ACCESS_CONTROL_REQUEST_METHOD)
        && allowed_origin(headers, options).is_some();
    is_one.then(|| {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let answer = response.headers_mut();
        let methods = HeaderValue::from_static("GET, HEAD, POST, PUT, PATCH, DELETE");
        answer.insert(ACCESS_CONTROL_ALLOW_METHODS, methods);
        answer.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("7200"));
        if let Some(wanted) = headers.get(ACCESS_CONTROL_REQUEST_HEADERS) {
            answer.insert(ACCESS_CONTROL_ALLOW_HEADERS, wanted.clone());
        }
        answer.append(VARY, HeaderValue::from_static("access-control-request-headers"));
        response
    })
}
/// The origin of the page, when it is one that may read answers.
pub(crate) fn allowed_origin(headers: &HeaderMap, options: &Options) -> Option<HeaderValue> {
    let origin = headers.get(ORIGIN)?;
    if options.origins.iter().any(|allowed| allowed.as_bytes() == origin.as_bytes()) {
        return Some(origin.clone());
    }
    options.origins.iter().any(|allowed| allowed == "*").then(|| HeaderValue::from_static("*"))
}
pub(crate) fn add_origin(headers: &mut HeaderMap, origin: Option<HeaderValue>, options: &Options) {
    if options.origins.is_empty() {
        return;
    }
    // Otherwise a cache gives the answer for one site to another one.
    headers.append(VARY, HeaderValue::from_static("origin"));
    let Some(origin) = origin else { return };
    headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    let shown = "x-request-id, retry-after, location, etag, idempotency-replayed";
    headers.insert(ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static(shown));
    if options.credentials {
        headers.insert(ACCESS_CONTROL_ALLOW_CREDENTIALS, HeaderValue::from_static("true"));
    }
}

/// A page of another site can make a browser send a request with the cookies of this one. Programs that are no
/// browser send neither of the headers.
pub(crate) fn is_from_other_site<B>(request: &Request<B>, options: &Options) -> bool {
    let (headers, uri) = (request.headers(), request.uri());
    let is_safe = matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !options.check_site || is_safe || is_below(uri.path(), &options.other_sites) {
        return false;
    }
    let origin = headers.get(ORIGIN).map(HeaderValue::as_bytes);
    if options.origins.iter().any(|allowed| Some(allowed.as_bytes()) == origin) {
        return false;
    }
    match (headers.get("sec-fetch-site"), origin) {
        (Some(site), _) => !matches!(site.as_bytes(), b"same-origin" | b"none"),
        (None, Some(origin)) => !is_own(origin, headers, uri),
        (None, None) => false,
    }
}
fn is_own(origin: &[u8], headers: &HeaderMap, uri: &Uri) -> bool {
    let host = headers.get(HOST).and_then(|host| host.to_str().ok());
    let host = uri.authority().map(|authority| authority.as_str()).or(host);
    let origin = std::str::from_utf8(origin).ok();
    let origin = origin.and_then(|origin| origin.split_once("://")).map(|(_, host)| host);
    origin.is_some_and(|origin| host.is_some_and(|host| host.eq_ignore_ascii_case(origin)))
}
pub(crate) fn other_site() -> Response {
    let message = "requests from pages of other sites are not allowed";
    refuse(StatusCode::FORBIDDEN, "forbidden_origin", message)
}

pub(crate) fn add_security_headers(headers: &mut HeaderMap, path: &str, options: &Options) {
    let mut add = |name: HeaderName, value: HeaderValue| {
        headers.entry(name).or_insert(value);
    };
    if options.security_headers {
        add(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        add(X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
        add(REFERRER_POLICY, HeaderValue::from_static("strict-origin-when-cross-origin"));
    }
    if let Some(policy) = &options.content_security_policy
        && !is_below(path, &options.without_policy)
    {
        add(CONTENT_SECURITY_POLICY, policy.0.clone());
    }
    if options.https_only > 0
        && let Ok(value) = HeaderValue::from_str(&format!("max-age={}", options.https_only))
    {
        add(STRICT_TRANSPORT_SECURITY, value);
    }
}

/// The answer when an address asks too often.
pub(crate) async fn too_often(client: Option<IpAddr>, options: &Options) -> Option<Response> {
    let to = options.rate_limit;
    if to == 0 {
        return None;
    }
    let name = format!("server:{}", network_of(client));
    let checked = with_store(move || ash_limits::check(&name, to, Duration::from_secs(60))).await;
    checked.err().map(|error| crate::answer_error(ClientError::from(error)))
}
