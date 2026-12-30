//! GraphQL over HTTP, and over a WebSocket for subscriptions.

use crate::GraphQl;
use crate::resolve::Room;
use ash::http::RequestExt;
use async_graphql::parser::types::OperationType;
use async_graphql::{Data, Request as GraphQlRequest};
use async_graphql_axum::{GraphQLProtocol, GraphQLWebSocket};
use axum::extract::rejection::JsonRejection;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{FromRequest, FromRequestParts, Request, State};
use axum::http::header::{HOST, ORIGIN, SEC_WEBSOCKET_PROTOCOL};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::time::timeout;

const PROTOCOL: &str = "graphql-transport-ws";
/// A longer message closes the connection. It is the same limit as the one of axum for bodies.
const MAX_MESSAGE: usize = 2 * 1024 * 1024;

pub(crate) fn router(graphql: &GraphQl) -> Router {
    let mut router = Router::new().route("/", get(by_get).post(by_post));
    if graphql.options.subscriptions {
        router = router.route(&graphql.options.subscription_path, any(subscribe));
    }
    router.with_state(graphql.clone())
}
/// An error of the request itself, in the form of all others.
fn refused(status: StatusCode, message: &str) -> Response {
    let error = json!({"message": message, "extensions": {"code": "bad_request"}});
    (status, Json(json!({"errors": [error]}))).into_response()
}

/// Only takes `application/json`. A form of another page can not send that, so cookies are safe here.
async fn by_post(State(graphql): State<GraphQl>, request: Request) -> Response {
    let scope = request.scope();
    let body: Result<Json<GraphQlRequest>, JsonRejection> = Json::from_request(request, &()).await;
    match body {
        Ok(Json(request)) => Json(graphql.execute(request, scope).await).into_response(),
        Err(error) => refused(error.status(), &error.body_text()),
    }
}
/// Only for queries: any page can make a browser send a `GET`.
async fn by_get(State(graphql): State<GraphQl>, request: Request) -> Response {
    // `async-graphql` calls the parameter `operation_name`, unlike the specification.
    let query = request.uri().query().unwrap_or_default().split('&').map(|part| {
        let name = part.strip_prefix("operationName=");
        name.map_or(part.to_owned(), |name| format!("operation_name={name}"))
    });
    let query = query.collect::<Vec<_>>().join("&");
    let mut parsed = match async_graphql::http::parse_query_string(&query) {
        Ok(parsed) => parsed,
        Err(error) => return refused(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    // Mistakes in the document are reported when it is executed.
    let changes = parsed.parsed_query().is_ok_and(|document| {
        document.operations.iter().any(|(_, operation)| operation.node.ty != OperationType::Query)
    });
    if changes {
        return refused(StatusCode::METHOD_NOT_ALLOWED, "only queries can be sent with GET");
    }
    Json(graphql.execute(parsed, request.scope()).await).into_response()
}

async fn subscribe(State(graphql): State<GraphQl>, request: Request) -> Response {
    let (mut parts, _) = request.into_parts();
    if !is_allowed(&parts.headers, &graphql.options.allowed_origins) {
        return refused(StatusCode::FORBIDDEN, "this origin is not allowed");
    }
    let offered = parts.headers.get(SEC_WEBSOCKET_PROTOCOL).and_then(|value| value.to_str().ok());
    if !offered.is_some_and(|all| all.split(',').any(|protocol| protocol.trim() == PROTOCOL)) {
        let message = format!("the subprotocol has to be {PROTOCOL}");
        return refused(StatusCode::BAD_REQUEST, &message);
    }
    // Clients can offer several. Everything from here on should agree on this one.
    parts.headers.insert(SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static(PROTOCOL));
    let protocol = match GraphQLProtocol::from_request_parts(&mut parts, &()).await {
        Ok(protocol) => protocol,
        Err(status) => return status.into_response(),
    };
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(upgrade) => upgrade,
        Err(error) => return error.into_response(),
    };
    let mut data = Data::default();
    data.insert(parts.scope());
    data.insert(Room(Arc::new(Semaphore::new(graphql.options.max_subscriptions))));
    upgrade.protocols([PROTOCOL]).max_message_size(MAX_MESSAGE).on_upgrade(async move |socket| {
        let connection = GraphQLWebSocket::new(socket, graphql.schema, protocol).with_data(data);
        // The connection is closed when it is dropped. Clients connect again by themselves.
        let _ = timeout(graphql.options.max_age, connection.serve()).await;
    })
}
/// Whether a page from this origin may use the connection.
fn is_allowed(headers: &HeaderMap, allowed: &[String]) -> bool {
    let Some(origin) = headers.get(ORIGIN) else { return true };
    let Ok(origin) = origin.to_str() else { return false };
    let host = headers.get(HOST).and_then(|host| host.to_str().ok());
    let is_same = origin.split_once("://").is_some_and(|(_, name)| Some(name) == host);
    is_same || allowed.iter().any(|allowed| allowed.trim_end_matches('/') == origin)
}
