//! What happens around every request.

use crate::address::{Peer, peer, request_id};
use crate::options::Options;
use crate::{Shared, idempotency, protect, refuse};
use ash::config::{LogLevel, log, log_with};
use ash::http::RequestExt;
use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use std::any::Any;
use std::future::poll_fn;
use std::net::IpAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

const REQUEST_ID: &str = "x-request-id";

/// What has to be known about a request when it is over.
struct Seen {
    begin: Instant,
    id: String,
    client: Option<IpAddr>,
    method: Method,
    path: String,
    /// `/api/orders/{key}`
    route: Option<String>,
}
impl Seen {
    fn of(request: &mut Request, options: &Options) -> Seen {
        let Peer { client, is_trusted } = peer(request.extensions(), request.headers(), options);
        let id = request_id(request.headers(), is_trusted);
        if let Ok(id) = HeaderValue::from_str(&id) {
            request.headers_mut().insert(REQUEST_ID, id);
        }
        request.share("request_id", id.as_str());
        if let Some(client) = client {
            request.share("client_ip", client.to_string());
        }
        let route = request.extensions().get::<MatchedPath>();
        Seen {
            begin: Instant::now(),
            id,
            client,
            method: request.method().clone(),
            path: request.uri().path().to_owned(),
            route: route.map(|route| route.as_str().to_owned()),
        }
    }
    fn log(&self, status: StatusCode) {
        let level = if status.is_server_error() { LogLevel::Warn } else { LogLevel::Info };
        log_with(level, || {
            let path = without_secrets(&self.path, self.route.as_deref());
            let client = self.client.map(|ip| ip.to_string()).unwrap_or_else(|| "-".to_owned());
            let time = self.begin.elapsed().as_secs_f64() * 1000.0;
            format!("{} {path} {} {time:.1}ms {client} {}", self.method, status.as_u16(), self.id)
        });
    }
}
/// `/reset/{token}` in place of what the token is.
fn without_secrets(path: &str, route: Option<&str>) -> String {
    let is_secret = |part: &str| {
        let words = ["token", "secret", "password", "code", "signature"];
        part.starts_with('{') && words.iter().any(|word| part.contains(word))
    };
    let Some(route) = route.filter(|route| is_secret_route(route, is_secret)) else {
        return path.to_owned();
    };
    let mut parts = route.split('/');
    let shown = path.split('/').map(|part| match parts.next() {
        Some(name) if is_secret(name) => name,
        _ => part,
    });
    shown.collect::<Vec<_>>().join("/")
}
fn is_secret_route(route: &str, is_secret: impl Fn(&str) -> bool) -> bool {
    route.split('/').any(is_secret)
}

pub(crate) async fn handle(
    State(shared): State<Arc<Shared>>,
    mut request: Request,
    next: Next,
) -> Response {
    let options = &shared.options;
    let seen = Seen::of(&mut request, options);
    let origin = protect::allowed_origin(request.headers(), options);
    let mut response = match catching(answer(options, &seen, request, next)).await {
        Ok(response) => response,
        Err(panic) => {
            let text = panic.downcast_ref::<String>().map(String::as_str);
            let text = text.or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("?");
            let (method, id) = (&seen.method, &seen.id);
            let route = seen.route.as_deref().unwrap_or("an unknown path");
            log(LogLevel::Error, &format!("{method} {route} {id} panicked: {text}"));
            refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", "something went wrong")
        }
    };
    let status = response.status();
    let headers = response.headers_mut();
    if let Ok(id) = HeaderValue::from_str(&seen.id) {
        headers.insert(REQUEST_ID, id);
    }
    protect::add_origin(headers, origin, options);
    protect::add_security_headers(headers, &seen.path, options);
    if let Some(metrics) = &shared.metrics {
        metrics.add(&seen.method, seen.route.as_deref(), status, seen.begin.elapsed());
    }
    if options.request_log {
        seen.log(status);
    }
    response
}

async fn answer(options: &Options, seen: &Seen, request: Request, next: Next) -> Response {
    if let Some(response) = protect::preflight(&request, options) {
        return response;
    }
    if let Some(response) = protect::too_often(seen.client, options).await {
        return response;
    }
    if protect::is_from_other_site(&request, options) {
        return protect::other_site();
    }
    let response = async {
        match idempotency::applies(&request, options) {
            true => idempotency::once(request, next, seen.client, options).await,
            false => next.run(request).await,
        }
    };
    if options.timeout == 0 {
        return response.await;
    }
    // A stream of events or a WebSocket has answered long before it ends.
    match tokio::time::timeout(Duration::from_secs(options.timeout), response).await {
        Ok(response) => response,
        Err(_) => refuse(StatusCode::GATEWAY_TIMEOUT, "timeout", "it took too long"),
    }
}

/// The result of a future, or what it panicked with.
async fn catching<T>(future: impl Future<Output = T>) -> Result<T, Box<dyn Any + Send>> {
    let mut future = Box::pin(future);
    poll_fn(move |context| match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(context))) {
        Ok(Poll::Pending) => Poll::Pending,
        Ok(Poll::Ready(result)) => Poll::Ready(Ok(result)),
        Err(panic) => Poll::Ready(Err(panic)),
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_in_paths_are_not_logged() {
        let shown = |path, route| without_secrets(path, Some(route));
        assert_eq!(shown("/reset/abc/new", "/reset/{token}/new"), "/reset/{token}/new");
        assert_eq!(shown("/orders/7", "/orders/{key}"), "/orders/7");
        assert_eq!(without_secrets("/nothing", None), "/nothing");
    }
}
