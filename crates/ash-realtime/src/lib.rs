//! Changes of Ash resources in real time, over WebSocket and over server-sent events.
//!
//! A client subscribes to a resource, with a filter if it likes, and hears of every record that is created,
//! updated or gone. It only gets what it could also read: each change is read again as the actor of the
//! connection, see [`Api::watch`](ash_api::Api::watch). Over a WebSocket it can call actions as well.
//!
//! ```no_run
//! use ash::http::RequestExt;
//! use ash::prelude::*;
//! use ash_api::{Api, Expose};
//! use ash_realtime::Realtime;
//! use axum::{Router, extract::Request, middleware, response::Response};
//!
//! resource! {
//!     pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
//!     api { actions [:read, :open, :close]  name "tickets" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, public?: true, allow_nil?: false
//!         attribute :status, :string, public?: true, default: "open"
//!         attribute :owner, :string, public?: true
//!     }
//!     actions {
//!         defaults [:read]
//!         create :open { accept [:subject]  change set_attribute(:owner, actor(:name)) }
//!         update :close { accept []  change set_attribute(:status, "closed") }
//!     }
//!     policies {
//!         policy action_type(:create) { authorize_if actor_present() }
//!         policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
//!     }
//! }
//! domain! { pub Support; resources { resource Ticket } }
//!
//! /// Finds out who it is. A real application looks up the session of a cookie.
//! async fn sign_in(mut request: Request, next: middleware::Next) -> Response {
//!     let cookie = request.headers().get("cookie").and_then(|cookie| cookie.to_str().ok());
//!     if let Some(name) = cookie.and_then(|cookie| cookie.strip_prefix("user=")) {
//!         let actor = map! { name: name };
//!         request.set_actor(actor);
//!     }
//!     next.run(request).await
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let realtime = Realtime::new(Api::of([Support::domain()])?);
//!     let app = Router::new()
//!         .nest("/live", realtime.router())
//!         .layer(middleware::from_fn(sign_in));
//!     let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
//!     axum::serve(listener, app).await?;
//!     Ok(())
//! }
//! ```
//!
//! The messages, how browsers sign in, and what is guaranteed is in `docs/realtime.md`.

mod events;
mod protocol;
mod socket;

use ash::http::RequestExt;
use ash::resource::ActionType;
use ash_api::{
    Api, Call, ClientError, Entry, Event, Exposed, Interface, List, Problem, Protocol, Status,
    Watch, Watching,
};
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::extract::ws::{WebSocketUpgrade, rejection::WebSocketUpgradeRejection};
use axum::http::{Extensions, HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::timeout;

const SOCKET: &str = "/socket";
/// In front of the name of a resource.
const EVENTS: &str = "/events";
/// How long to wait for a client to confirm the end of its connection.
const FAREWELL: Duration = Duration::from_secs(5);

/// What clients must not go beyond, and who may connect.
#[derive(Clone, Debug)]
pub struct Options {
    /// The subscriptions of one WebSocket. 50 by default.
    pub max_subscriptions: usize,
    /// The calls of one WebSocket that run at the same time. 8 by default, and 0 for none at all.
    pub max_calls: usize,
    /// The bytes of one message over a WebSocket. 64 KiB by default. A larger one ends the connection.
    pub max_message_size: usize,
    /// How long a connection can last. 4 hours by default.
    ///
    /// Who a client is gets decided when it connects. A session that has ended, or a role that was taken
    /// away, only matters when it connects again, so this is how long that can take.
    pub max_age: Duration,
    /// How often to ask a silent client whether it is still there. 30 seconds by default. A WebSocket is
    /// closed when there is no answer until the next time, or when sending one message takes longer.
    pub keep_alive: Duration,
    /// The origins of other sites whose pages may open a WebSocket, like `https://app.example.com`, or
    /// `*` for all sites. Pages from the host that is asked always can, and so can everything that is not
    /// a browser.
    pub origins: Vec<String>,
}
impl Default for Options {
    fn default() -> Self {
        Options {
            max_subscriptions: 50,
            max_calls: 8,
            max_message_size: 64 * 1024,
            max_age: Duration::from_secs(4 * 60 * 60),
            keep_alive: Duration::from_secs(30),
            origins: vec![],
        }
    }
}

/// Serves the changes of an [`Api`]. Cheap to clone.
#[derive(Clone)]
pub struct Realtime {
    api: Api,
    options: Arc<Options>,
    /// Whether everything has to end. Each connection has a receiver for as long as it lasts.
    closing: Arc<watch::Sender<bool>>,
}
impl Realtime {
    pub fn new(api: Api) -> Self {
        Realtime { api, options: Arc::default(), closing: Arc::new(watch::Sender::new(false)) }
    }
    pub fn with_options(mut self, options: Options) -> Self {
        self.options = Arc::new(options);
        self
    }
    /// The routes, to be nested under a path of the application:
    ///
    /// * `/socket` for WebSockets,
    /// * `/events/{resource}` for server-sent events.
    ///
    /// The scope of a connection is the [`RequestScope`](ash::http::RequestScope) of its request, which a
    /// middleware in front of these routes has to set.
    pub fn router(&self) -> Router {
        Router::new()
            // Not only GET: over HTTP/2 it is CONNECT.
            .route(SOCKET, any(open_socket))
            .route(&format!("{EVENTS}/{{resource}}"), get(events::stream))
            .with_state(self.clone())
    }
    /// Ends all connections, also those that still come. Returns when the clients know, which takes a few
    /// seconds at most.
    ///
    /// Call this when the server shuts down. The graceful shutdown of axum waits for all responses, and one
    /// with server-sent events does not end by itself before [`Options::max_age`].
    pub async fn close(&self) {
        self.closing.send_replace(true);
        // A client that takes nothing any more can hold up the end of its response.
        let _ = timeout(FAREWELL + Duration::from_secs(1), self.closing.closed()).await;
    }

    /// Starts to listen, and finds out about all mistakes. Returns the first events.
    ///
    /// [`Api::watch`] only checks names. Wrong values in a filter and missing permissions show when records
    /// are read, which could be hours later without a snapshot, so this reads one record then.
    async fn begin(&self, watch: Watch) -> Result<(Watching, Vec<Event>), ClientError> {
        let mut watching = self.api.watch(watch.clone())?;
        if watch.snapshot.is_some() {
            let events = watching.next().await?;
            return Ok((watching, events));
        }
        let exposed = self.api.of_resource(watch.resource);
        let action = exposed.and_then(|exposed| exposed.primary(ActionType::Read));
        let action = action.ok_or_else(ClientError::not_found)?.name.to_string();
        let mut call = Call::new(watch.resource, action);
        call.scope = watch.scope;
        call.selection = watch.selection;
        // As many keys as the watch reads at once. It finds out about the others itself.
        let keys = watch.known.into_iter().take(self.api.limits().max_page_size).collect();
        call.list = List { filter: watch.filter, keys, limit: Some(1), ..Default::default() };
        self.api.call(call).await?;
        Ok((watching, vec![]))
    }
}

/// The primary reads, whose records clients can watch in both ways.
impl Interface for Realtime {
    fn entries(&self) -> Vec<Entry> {
        let entries = |exposed: &Exposed| {
            let action = exposed.primary(ActionType::Read)?.name;
            let resource = exposed.resource;
            let entry = move |method: &str, target: String| Entry {
                protocol: Protocol::Realtime,
                method: method.to_owned(),
                target,
                resource,
                action,
            };
            let events = format!("{EVENTS}/{}", exposed.name);
            Some([entry("SSE", events), entry("WS", SOCKET.to_owned())])
        };
        self.api.resources().iter().filter_map(entries).flatten().collect()
    }
}

/// Waits until [`Realtime::close`] is called.
async fn closed(closing: &mut watch::Receiver<bool>) {
    let _ = closing.wait_for(|is_closing| *is_closing).await;
}

async fn open_socket(
    State(realtime): State<Realtime>,
    uri: Uri,
    headers: HeaderMap,
    extensions: Extensions,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if !is_allowed_origin(&headers, &uri, &realtime.options.origins) {
        let problem = Problem::new("forbidden_origin", "pages of this site can not connect");
        return refuse(&ClientError::new(Status::Forbidden, problem));
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let max_size = realtime.options.max_message_size;
    upgrade
        // Each connection has this buffer from the beginning, and most of them only listen.
        .read_buffer_size(8 * 1024)
        // What is a little too large is still read, since the client may not get to know the reason when
        // the connection ends in the middle of its message.
        .max_message_size(max_size.saturating_mul(4))
        .max_frame_size(max_size.saturating_mul(4))
        .on_upgrade(move |socket| socket::serve(realtime, extensions.scope(), socket))
}
/// Browsers let the page of any site open a WebSocket to any other, and send the cookies of the user along.
/// All they do is to say which site it is.
fn is_allowed_origin(headers: &HeaderMap, uri: &Uri, origins: &[String]) -> bool {
    let host = headers.get(header::HOST).and_then(|host| host.to_str().ok());
    // This is where HTTP/2 has it.
    let host = host.or_else(|| uri.authority().map(|authority| authority.as_str()));
    headers.get_all(header::ORIGIN).iter().all(|origin| {
        let Ok(origin) = origin.to_str() else { return false };
        let is_it = |other: &String| {
            other == "*" || other.trim_end_matches('/').eq_ignore_ascii_case(origin)
        };
        if origins.iter().any(is_it) {
            return true;
        }
        let Some((scheme, page)) = origin.split_once("://") else { return false };
        // An origin never has the usual port, but a proxy can add it to the host.
        let port = if scheme == "https" { ":443" } else { ":80" };
        let host = host.map(|host| host.strip_suffix(port).unwrap_or(host));
        host.is_some_and(|host| host.eq_ignore_ascii_case(page))
    })
}
fn refuse(error: &ClientError) -> Response {
    let status = StatusCode::from_u16(error.status.http_code());
    let status = status.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(error.to_json())).into_response()
}
