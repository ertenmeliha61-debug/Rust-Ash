//! A REST API with plain JSON and an OpenAPI 3.1 document, for axum.
//!
//! [`Rest`] makes routes of all that an [`Api`] exposes. This is a complete program:
//!
//! ```no_run
//! use ash::data_layer::ets::Ets;
//! use ash::http::RequestExt;
//! use ash::prelude::*;
//! use ash_api::{Api, Expose};
//! use ash_rest::Rest;
//! use axum::extract::Request;
//! use axum::middleware::{Next, from_fn};
//! use axum::{Router, response::Response};
//!
//! resource! {
//!     /// Somebody asks for help.
//!     pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
//!     api { actions [:read, :open, :close]  name "tickets" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, public?: true, allow_nil?: false
//!         attribute :closed, :boolean, public?: true, allow_nil?: false, default: false
//!         attribute :owner, :string
//!     }
//!     actions {
//!         read :read { primary? true  pagination keyset?: true, required?: false, countable: true }
//!         create :open { primary? true  accept [:subject]  change set_attribute(:owner, actor(:name)) }
//!         update :close { accept []  change set_attribute(:closed, true) }
//!     }
//!     policies {
//!         policy action_type(:create) { authorize_if actor_present() }
//!         policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
//!     }
//! }
//! domain! { pub Support; resources { resource Ticket } }
//!
//! /// Finds out who asks, for all routes behind it.
//! async fn sign_in(mut request: Request, next: Next) -> Response {
//!     let header = request.headers().get("authorization").and_then(|value| value.to_str().ok());
//!     let user = header.and_then(|value| value.strip_prefix("Bearer ")).and_then(user_of);
//!     if let Some(user) = user {
//!         request.set_actor(user);
//!     }
//!     next.run(request).await
//! }
//! /// A real program looks for the token in its sessions, or verifies its signature.
//! fn user_of(token: &str) -> Option<Map> {
//!     (token == "secret-of-ada").then(|| map! { name: "ada" })
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let rest = Rest::new(Api::of([Support::domain()])?)
//!         .title("Support")
//!         .version("1.0.0")
//!         .servers(["/api"])
//!         .security("token", serde_json::json!({"type": "http", "scheme": "bearer"}));
//!     let app = Router::new().nest("/api", rest.router()).layer(from_fn(sign_in));
//!     let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
//!     Ok(axum::serve(listener, app).await?)
//! }
//! ```
//!
//! | Route | Action |
//! |---|---|
//! | `GET /tickets` | the primary read, for a page of records |
//! | `GET /tickets/{key}` | the primary read, for one record |
//! | `POST /tickets` | the primary create |
//! | `PATCH /tickets/{key}` | the primary update |
//! | `DELETE /tickets/{key}` | the primary destroy |
//! | `GET /tickets/actions/{name}` | any read |
//! | `POST /tickets/actions/{name}` | any create or generic action |
//! | `POST /tickets/{key}/actions/{name}` | any update or destroy |
//! | `GET /openapi.json` | the document |
//!
//! The guide `docs/rest.md` has all parameters, answers and limits.

mod document;
mod request;
mod routes;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/rest.md")]
struct Guide;

use crate::request::Failure;
use ash_api::{Api, ClientError, Entry, Interface, Protocol};
use axum::Router;
use axum::http::{Method, StatusCode, header::CONTENT_TYPE};
use axum::response::IntoResponse;
use axum::routing::{MethodFilter, get, on};
use serde_json::{Map as JsonMap, Value as Json};
use std::sync::Arc;

/// A REST API for what an [`Api`] exposes.
#[derive(Clone)]
pub struct Rest {
    api: Api,
    title: String,
    version: String,
    description: Option<String>,
    servers: Vec<String>,
    security: JsonMap<String, Json>,
    document_path: Option<String>,
}
impl Rest {
    pub fn new(api: Api) -> Self {
        Rest {
            api,
            title: "API".to_owned(),
            version: "1.0.0".to_owned(),
            description: None,
            servers: vec![],
            security: JsonMap::new(),
            document_path: Some("/openapi.json".to_owned()),
        }
    }
    /// The title of the document. `API` by default.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
    /// The version of the API that the document describes. `1.0.0` by default.
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }
    /// What the document says about the API as a whole. It can have Markdown.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// The URLs that the paths of the document belong to. A router can not know where it is nested, so say
    /// it here: `/api`, or `https://example.com/api`.
    pub fn servers(mut self, urls: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.servers = urls.into_iter().map(Into::into).collect();
        self
    }
    /// A way to sign in, as a [security scheme](https://spec.openapis.org/oas/v3.1.0#security-scheme-object)
    /// of OpenAPI, such as `{"type": "http", "scheme": "bearer"}`. With several of them, clients use one.
    ///
    /// This is only for the document. A middleware of the application has to find out who asks.
    pub fn security(mut self, name: impl Into<String>, scheme: Json) -> Self {
        self.security.insert(name.into(), scheme);
        self
    }
    /// Where the router serves the document. `/openapi.json` by default, and nowhere with `None`.
    pub fn document_path<'a>(mut self, path: impl Into<Option<&'a str>>) -> Self {
        self.document_path = path.into().map(str::to_owned);
        self
    }

    /// The OpenAPI document. It needs no server, so a program can also write it to a file.
    pub fn openapi(&self) -> Json {
        document::document(self, &routes::routes(&self.api))
    }
    /// The routes, to be nested under any path.
    ///
    /// Who asks comes from the [`RequestScope`](ash::http::RequestScope) in the extensions of the request. A
    /// middleware in front of this has to put it there.
    pub fn router(&self) -> Router {
        let mut router = Router::new();
        for route in routes::routes(&self.api) {
            let filter = match route.method {
                Method::POST => MethodFilter::POST,
                Method::PATCH => MethodFilter::PATCH,
                Method::DELETE => MethodFilter::DELETE,
                _ => MethodFilter::GET,
            };
            let path = route.path.clone();
            let (api, route) = (self.api.clone(), Arc::new(route));
            let answer = move |request| async move { route.answer(&api, request).await };
            router = router.route(&path, on(filter, answer));
        }
        if let Some(path) = &self.document_path {
            let document: Arc<str> = self.openapi().to_string().into();
            let answer = async move || {
                ([(CONTENT_TYPE, "application/json")], document.to_string()).into_response()
            };
            router = router.route(path, get(answer));
        }
        router
            .fallback(async || Failure::from(ClientError::not_found()))
            .method_not_allowed_fallback(async || {
                let code = StatusCode::METHOD_NOT_ALLOWED;
                Failure::new(code, "method_not_allowed", "this method is not allowed here")
            })
    }
}
/// The list of routes that the router is made from.
impl Interface for Rest {
    fn entries(&self) -> Vec<Entry> {
        let entry = |route: routes::Route| {
            let (exposed, action) = route.target(&self.api);
            Entry {
                protocol: Protocol::Rest,
                method: route.method.to_string(),
                resource: exposed.resource,
                action: action.name,
                target: route.path,
            }
        };
        routes::routes(&self.api).into_iter().map(entry).collect()
    }
}
