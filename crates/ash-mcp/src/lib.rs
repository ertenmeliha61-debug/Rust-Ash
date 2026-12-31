//! Lets AI tools call the actions of an Ash application, with the Model Context Protocol.
//!
//! Every action that an [`Api`] exposes is a tool. A model calls it as an actor of the application, so
//! the policies decide what it can do. [`Mcp::router`] serves the tools over HTTP, and
//! [`Mcp::serve_stdio`] for a program on the same computer.
//!
//! ```no_run
//! use ash::http::RequestExt;
//! use ash::prelude::*;
//! use ash_api::{Api, Expose};
//! use ash_mcp::Mcp;
//! use axum::extract::Request;
//! use axum::http::StatusCode;
//! use axum::middleware::{Next, from_fn};
//! use axum::response::{IntoResponse, Response};
//!
//! resource! {
//!     /// Somebody asks for help.
//!     pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
//!     api { actions [:read, :open]  name "tickets" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, public?: true, allow_nil?: false
//!         attribute :owner, :string, public?: true
//!     }
//!     actions {
//!         read :read { primary? true  pagination keyset?: true, required?: false }
//!         create :open {
//!             description "Opens a ticket for the user."
//!             accept [:subject]
//!             change set_attribute(:owner, actor(:name))
//!         }
//!     }
//!     policies {
//!         policy action_type(:read) { authorize_if expr(owner == ^actor(:name)) }
//!         policy action_type(:create) { authorize_if actor_present() }
//!     }
//! }
//! domain! { pub Support; resources { resource Ticket } }
//!
//! /// Finds out who asks. What this does is up to the application.
//! async fn sign_in(mut request: Request, next: Next) -> Response {
//!     let header = request.headers().get("authorization").and_then(|value| value.to_str().ok());
//!     match header.and_then(|header| header.strip_prefix("Bearer ")) {
//!         Some("token-of-ada") => request.set_actor(map! { name: "Ada" }),
//!         _ => return StatusCode::UNAUTHORIZED.into_response(),
//!     }
//!     next.run(request).await
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let mcp = Mcp::new(Api::of([Support::domain()])?)?
//!         .name("support")
//!         .instructions("Tickets of the support team.")
//!         .allow_host("support.example.com");
//!     let app = axum::Router::new().nest("/mcp", mcp.router()).layer(from_fn(sign_in));
//!     let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
//!     axum::serve(listener, app).await?;
//!     Ok(())
//! }
//! ```
//!
//! The document `docs/mcp.md` describes the tools, all options and the limits.

mod server;
mod tool;

use ash::http::RequestScope;
use ash::manifest::Action;
use ash::{AshError, Result};
use ash_api::{Api, Entry, Exposed, Interface, Protocol};
use axum::Router;
use rmcp::service::{QuitReason, ServerInitializeError};
use rmcp::transport::async_rw::TransportAdapterAsyncRW;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use server::Server;
use std::io;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};

/// The longest name of a tool that the protocol allows.
const MAX_NAME: usize = 128;

/// A server for the Model Context Protocol, with a tool for every action of an [`Api`].
#[derive(Clone)]
pub struct Mcp {
    api: Api,
    offers: Vec<Offer>,
    name: String,
    version: String,
    instructions: Option<String>,
    page_size: usize,
    output_schemas: bool,
    hosts: Option<Vec<String>>,
    origins: Option<Vec<String>>,
    max_body: usize,
}
/// An action that is offered as a tool.
#[derive(Clone)]
struct Offer {
    exposed: Exposed,
    action: Action,
    name: String,
    /// Whether the application says that a generic action changes nothing.
    read_only: bool,
}

impl Mcp {
    /// Offers all actions of an [`Api`]. The tools are called like the resource and the action:
    /// `tickets_open`. Fails when two of them would have the same name.
    pub fn new(api: Api) -> Result<Mcp> {
        let mut offers: Vec<Offer> = vec![];
        for exposed in api.resources() {
            for action in exposed.actions.iter().filter(|action| !exposed.needs_file(action)) {
                let name = tool_name(&format!("{}_{}", exposed.name, action.name));
                if let Some(other) = offers.iter().find(|other| other.name == name) {
                    return Err(AshError::framework(format!(
                        "`{}` of `{}` and `{}` of `{}` would both be the tool `{name}`. Give one of the \
                         resources another `name` in its section `api`",
                        other.action.name, other.exposed.name, action.name, exposed.name
                    )));
                }
                check_length(&name)?;
                let (exposed, action) = (exposed.clone(), action.clone());
                offers.push(Offer { exposed, action, name, read_only: false });
            }
        }
        Ok(Mcp {
            api,
            offers,
            name: "ash".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            instructions: None,
            page_size: 20,
            output_schemas: true,
            hosts: Some(vec!["localhost".into(), "127.0.0.1".into(), "::1".into()]),
            origins: Some(vec![]),
            max_body: 4 * 1024 * 1024,
        })
    }
    /// What the server is called. Clients show it to their users.
    pub fn name(mut self, name: impl Into<String>) -> Mcp {
        self.name = name.into();
        self
    }
    /// The version of the application.
    pub fn version(mut self, version: impl Into<String>) -> Mcp {
        self.version = version.into();
        self
    }
    /// What a model should know before it uses the tools.
    pub fn instructions(mut self, instructions: impl Into<String>) -> Mcp {
        self.instructions = Some(instructions.into());
        self
    }
    /// Puts this in front of the names of all tools, for clients that use several servers. With
    /// `support_` they are called like `support_tickets_open`. Only has ASCII letters, digits, `_` and
    /// `-`, because that is what all models accept.
    pub fn prefix(mut self, prefix: &str) -> Result<Mcp> {
        if tool_name(prefix) != prefix {
            let message = format!("the prefix `{prefix}` can not be a part of the name of a tool");
            return Err(AshError::framework(message));
        }
        for offer in &mut self.offers {
            offer.name.insert_str(0, prefix);
            check_length(&offer.name)?;
        }
        Ok(self)
    }
    /// Only offers some of the actions. Models still see the related records of all resources that the
    /// [`Api`] exposes for reading. To hide these as well, give [`Mcp::new`] an [`Api`] without them.
    pub fn only(mut self, is_offered: impl Fn(&Exposed, &Action) -> bool) -> Mcp {
        self.offers.retain(|offer| is_offered(&offer.exposed, &offer.action));
        self
    }
    /// Says which generic actions change nothing, so that clients can call them without asking the
    /// user. Without this they count as destructive, since Ash can not know what they do.
    pub fn read_only(mut self, is_read_only: impl Fn(&Exposed, &Action) -> bool) -> Mcp {
        for offer in &mut self.offers {
            offer.read_only |= is_read_only(&offer.exposed, &offer.action);
        }
        self
    }
    /// How many records a page has when the model does not say it. 20 by default. The most that it can
    /// ask for is [`Limits::max_page_size`](ash_api::Limits::max_page_size) of the [`Api`].
    pub fn page_size(mut self, records: usize) -> Mcp {
        self.page_size = records.max(1);
        self
    }
    /// Whether tools describe their results. They do by default. Without it the list of tools is a lot
    /// shorter, which matters for models that get to see all of it.
    pub fn output_schemas(mut self, output_schemas: bool) -> Mcp {
        self.output_schemas = output_schemas;
        self
    }
    /// The largest request over HTTP in bytes. 4 MiB by default.
    pub fn max_body(mut self, bytes: usize) -> Mcp {
        self.max_body = bytes;
        self
    }
    /// Accepts requests over HTTP to this host, `example.com` or `example.com:8080`, in addition to
    /// `localhost`, `127.0.0.1` and `::1`. All others are refused, so that no website can reach a server
    /// on the computer of its visitors by giving its own name the address of that computer.
    pub fn allow_host(mut self, host: impl Into<String>) -> Mcp {
        if let Some(hosts) = &mut self.hosts {
            hosts.push(host.into());
        }
        self
    }
    /// Accepts requests to any host. Only for servers behind a proxy that checks the host.
    pub fn allow_any_host(mut self) -> Mcp {
        self.hosts = None;
        self
    }
    /// Accepts requests from the pages of this website, such as `https://chat.example.com`. Browsers say
    /// where a request comes from, and by default none of these are accepted. Other clients do not say
    /// it, and are not concerned. `http://localhost:*` stands for all ports.
    pub fn allow_origin(mut self, origin: impl Into<String>) -> Mcp {
        if let Some(origins) = &mut self.origins {
            origins.push(with_port(origin.into()));
        }
        self
    }
    /// Accepts requests from all websites.
    pub fn allow_any_origin(mut self) -> Mcp {
        self.origins = None;
        self
    }

    /// The names of the tools, for example to test that nothing else is offered.
    pub fn tool_names(&self) -> Vec<&str> {
        self.offers.iter().map(|offer| offer.name.as_str()).collect()
    }

    /// The server for HTTP (the transport "Streamable HTTP"), to be nested under a path like `/mcp`.
    ///
    /// Each call runs with the [`RequestScope`] in the extensions of its own request, where a middleware of
    /// the application has to put it. Without one it runs without an actor. The server has no sessions,
    /// so there is nothing that somebody else could take over.
    pub fn router(&self) -> Router {
        let mut config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            // A tool has one answer, and nothing to stream.
            .with_json_response(true)
            .with_max_request_body_bytes(self.max_body);
        config = match &self.hosts {
            Some(hosts) => config.with_allowed_hosts(hosts),
            None => config.disable_allowed_hosts(),
        };
        config = match &self.origins {
            // Without `enforce_origin_validation`, an empty list would allow all.
            Some(origins) => config.with_allowed_origins(origins).enforce_origin_validation(),
            None => config.disable_allowed_origins(),
        };
        let server = self.server(None);
        let sessions = Arc::new(NeverSessionManager::default());
        let service = StreamableHttpService::new(move || Ok(server.clone()), sessions, config);
        Router::new().route_service("/", service)
    }
    /// Serves one client over stdin and stdout, until it closes them. All calls run with this scope.
    ///
    /// Nothing else must write to stdout. The messages of Ash go to stderr, unless the configured logger
    /// does something else.
    pub async fn serve_stdio(&self, scope: RequestScope) -> io::Result<()> {
        let (input, output) = rmcp::transport::stdio();
        self.serve(input, output, scope).await
    }
    /// [`serve_stdio`](Self::serve_stdio) for any other connection, such as a Unix socket.
    pub async fn serve<R, W>(&self, input: R, output: W, scope: RequestScope) -> io::Result<()>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let server = self.server(Some(scope));
        let started =
            rmcp::serve_server::<_, _, _, TransportAdapterAsyncRW>(server, (input, output)).await;
        let running = match started {
            Ok(running) => running,
            Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            Err(error) => return Err(io::Error::other(error)),
        };
        match running.waiting().await {
            Err(error) | Ok(QuitReason::JoinError(error)) => Err(io::Error::other(error)),
            Ok(_) => Ok(()),
        }
    }
    fn server(&self, scope: Option<RequestScope>) -> Server {
        Server::new(self, scope)
    }
}

/// The tools that are offered.
impl Interface for Mcp {
    fn entries(&self) -> Vec<Entry> {
        let entry = |offer: &Offer| Entry {
            protocol: Protocol::Mcp,
            method: "tool".to_owned(),
            target: offer.name.clone(),
            resource: offer.exposed.resource,
            action: offer.action.name,
        };
        self.offers.iter().map(entry).collect()
    }
}

/// Only leaves what every model accepts in the name of a tool. The protocol also allows dots.
fn tool_name(text: &str) -> String {
    let allowed = |char: char| char.is_ascii_alphanumeric() || char == '_' || char == '-';
    text.chars().map(|char| if allowed(char) { char } else { '_' }).collect()
}
fn check_length(name: &str) -> Result<()> {
    match name.len() > MAX_NAME {
        true => {
            let message =
                format!("`{name}` is longer than the {MAX_NAME} characters of a tool name");
            Err(AshError::framework(message))
        }
        false => Ok(()),
    }
}
/// An origin without a port is the one with the default port. For rmcp it would be any port.
fn with_port(origin: String) -> String {
    let port = origin.rsplit_once(':').map(|(_, port)| port);
    if port.is_some_and(|port| port == "*" || port.parse::<u16>().is_ok()) {
        return origin;
    }
    match origin.split_once("://") {
        Some(("https", _)) => format!("{origin}:443"),
        Some(("http", _)) => format!("{origin}:80"),
        _ => origin,
    }
}
