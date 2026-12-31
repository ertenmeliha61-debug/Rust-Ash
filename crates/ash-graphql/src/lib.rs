//! A GraphQL API for the resources and actions that [`ash-api`](ash_api) exposes.
//!
//! ```no_run
//! use ash::http::RequestExt;
//! use ash::prelude::*;
//! use ash_api::{Api, Expose};
//! use ash_graphql::GraphQl;
//! use axum::{Router, extract::Request, middleware};
//!
//! resource! {
//!     /// Somebody asks for help.
//!     pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
//!     api { actions [:read, :open, :close]  name "tickets" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, public?: true, allow_nil?: false
//!         attribute :status, :atom, public?: true, allow_nil?: false, default: :open,
//!             constraints: [one_of: [:open, :closed]]
//!         attribute :owner, :string
//!     }
//!     actions {
//!         read :read { primary? true  pagination keyset?: true, countable: true, required?: false }
//!         create :open { accept [:subject]  change set_attribute(:owner, actor(:name)) }
//!         update :close { accept []  change set_attribute(:status, :closed) }
//!     }
//!     policies {
//!         policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
//!         policy action_type(:create) { authorize_if actor_present() }
//!     }
//! }
//! domain! { pub Support; resources { resource Ticket } }
//!
//! /// Finds out who asks. Check a session or a token here.
//! async fn sign_in(mut request: Request, next: middleware::Next) -> axum::response::Response {
//!     let token = request.headers().get("authorization").and_then(|value| value.to_str().ok());
//!     if token == Some("Bearer secret-of-ada") {
//!         request.set_actor(map! { name: "Ada" });
//!     }
//!     next.run(request).await
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let graphql = GraphQl::new(Api::of([Support::domain()])?)?;
//!     println!("{}", graphql.sdl());
//!     let app = Router::new()
//!         .nest("/graphql", graphql.router())
//!         .layer(middleware::from_fn(sign_in));
//!     let listener = tokio::net::TcpListener::bind("127.0.0.1:4000").await?;
//!     axum::serve(listener, app).await?;
//!     Ok(())
//! }
//! ```
//!
//! This has the queries `tickets` and `ticket`, the mutations `openTicket` and `closeTicket`, and the
//! subscription `ticketChanged`:
//!
//! ```graphql
//! query {
//!   tickets(filter: {subject: {contains: "Print"}}, sort: [{field: SUBJECT}], limit: 10) {
//!     records { id subject status }
//!     after
//!     count
//!   }
//! }
//! mutation { openTicket(input: {subject: "Printer"}) { id } }
//! ```
//!
//! What clients can call and see, and what errors tell them, is decided by `ash-api`. A field of a
//! root type is one call of an action, which loads everything that is selected below it.
//!
//! `docs/graphql.md` describes the schema, the errors and the limits.

mod build;
mod defs;
mod http;
mod names;
mod resolve;
mod schema;

use ash::Result;
use ash::http::RequestScope;
use ash_api::{Api, Entry, Interface};
use async_graphql::dynamic::Schema;
use async_graphql::{Request, Response};
use std::sync::Arc;
use std::time::Duration;

/// How a schema is made and served. Limits for the records and fields of a call are in
/// [`ash_api::Limits`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Whether clients can ask for the schema itself. Without it, they do not get suggestions for wrong
    /// names either. On by default.
    pub introspection: bool,
    /// How deep the fields of a request can nest. 20 by default, which is enough for the introspection
    /// of common tools.
    pub max_depth: usize,
    /// How many fields a request can have in total, with the ones of fragments wherever they are used.
    /// 500 by default.
    pub max_complexity: usize,
    /// How many fields of `Query` or `Mutation` a request can have. Each of them is a call of an action,
    /// and queries make theirs at the same time. 20 by default.
    pub max_calls: usize,
    /// Whether there are subscriptions. On by default.
    pub subscriptions: bool,
    /// The path of the WebSocket for subscriptions. `/ws` by default.
    pub subscription_path: String,
    /// How many subscriptions a connection can have at the same time. 50 by default. Each of them reads
    /// the records that change.
    pub max_subscriptions: usize,
    /// How long a WebSocket can last. 4 hours by default. Who a client is gets decided when it connects, so
    /// this is how long it can take until a session that has ended, or a role that was taken away, matters.
    pub max_age: Duration,
    /// Other origins whose pages can open the WebSocket, such as `https://app.example.com`. Browsers
    /// send cookies with it from any page, so without this, only the host of the request itself is
    /// allowed. Clients that are no browsers send no origin and are not affected.
    pub allowed_origins: Vec<String>,
}
impl Default for Options {
    fn default() -> Self {
        Options {
            introspection: true,
            max_depth: 20,
            max_complexity: 500,
            max_calls: 20,
            subscriptions: true,
            subscription_path: "/ws".to_owned(),
            max_subscriptions: 50,
            max_age: Duration::from_secs(4 * 60 * 60),
            allowed_origins: vec![],
        }
    }
}

/// A GraphQL schema for an [`Api`]. Cheap to clone.
#[derive(Clone)]
pub struct GraphQl {
    schema: Schema,
    entries: Arc<Vec<Entry>>,
    options: Arc<Options>,
}
impl GraphQl {
    /// Fails when two things would have the same name in GraphQL. The error says which.
    pub fn new(api: Api) -> Result<GraphQl> {
        GraphQl::with_options(api, Options::default())
    }
    pub fn with_options(api: Api, options: Options) -> Result<GraphQl> {
        let (schema, entries) = schema::schema(&api, &options)?;
        Ok(GraphQl { schema, entries: Arc::new(entries), options: Arc::new(options) })
    }
    /// The schema of `async-graphql`, for servers and tools of its own. It takes who asks from a
    /// [`RequestScope`] in the data of the request, see [`Request::data`].
    pub fn schema(&self) -> &Schema {
        &self.schema
    }
    /// The schema in the language of GraphQL, for generators of clients and for reviews.
    pub fn sdl(&self) -> String {
        self.schema.sdl()
    }
    /// Answers a query or mutation without HTTP.
    pub async fn execute(&self, request: impl Into<Request>, scope: RequestScope) -> Response {
        self.schema.execute(request.into().data(scope)).await
    }
    /// The routes: `POST` and `GET` at `/`, and the WebSocket at [`Options::subscription_path`]. Nest them
    /// where you like, and add middleware that sets the actor and tenant with
    /// [`RequestExt`](ash::http::RequestExt), to the WebSocket as well.
    pub fn router(&self) -> axum::Router {
        http::router(self)
    }
}
/// The fields of `Query`, `Mutation` and `Subscription`.
impl Interface for GraphQl {
    fn entries(&self) -> Vec<Entry> {
        self.entries.to_vec()
    }
}
impl std::fmt::Debug for GraphQl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphQl").field("options", &self.options).finish_non_exhaustive()
    }
}
