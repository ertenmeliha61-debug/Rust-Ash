//! One application with all web interfaces: REST with OpenAPI, GraphQL, MCP, and changes in real time.
//!
//! Run it with `cargo run -p ash-api --example web`, and ask it something:
//!
//! ```sh
//! curl localhost:4000/api/tickets/actions/open -H 'x-user: ada' --json '{"subject": "Printer"}'
//! curl localhost:4000/api/tickets -H 'x-user: ada'
//! curl localhost:4000/graphql -H 'x-user: ada' --json '{"query": "{ tickets { records { subject } } }"}'
//! curl -N 'localhost:4000/live/events/tickets?snapshot=true' -H 'x-user: ada'
//! ```

use ash::data_layer::ets::Ets;
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_graphql::GraphQl;
use ash_mcp::Mcp;
use ash_realtime::Realtime;
use ash_rest::Rest;
use axum::Router;
use axum::extract::Request;
use axum::middleware::{Next, from_fn};
use axum::response::Response;
use tokio::net::TcpListener;

enum_type! { pub TicketStatus { open: "Waiting for an answer", closed: "Done" } }

resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];

    // What clients can call. All interfaces follow it.
    api { actions [:read, :open, :close]  name "tickets" }

    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false, constraints: [min_length: 3]
        attribute :status, TicketStatus, public?: true, allow_nil?: false, default: :open
        // Not public, so no client ever sees it.
        attribute :owner, :string, allow_nil?: false
    }
    actions {
        defaults [:read]
        create :open {
            description "Asks for help"
            accept [:subject]
            change set_attribute(:owner, actor(:name))
        }
        update :close { accept []  change set_attribute(:status, :closed) }
    }
    policies {
        policy action_type(:create) { authorize_if actor_present() }
        policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
    }
}
domain! { pub Support; resources { resource Ticket } }

/// Who asks. A real application checks a session or token here, and never believes a header like this.
async fn sign_in(mut request: Request, next: Next) -> Response {
    let user = request.headers().get("x-user").and_then(|user| user.to_str().ok());
    if let Some(user) = user.map(str::to_owned) {
        request.set_actor(map! { name: user });
    }
    next.run(request).await
}

fn app() -> Result<(Router, Realtime)> {
    let api = Api::of([Support::domain()])?;
    let realtime = Realtime::new(api.clone());
    let router = Router::new()
        // The document is at /api/openapi.json
        .nest("/api", Rest::new(api.clone()).title("Support").servers(["/api"]).router())
        // Subscriptions are at /graphql/ws
        .nest("/graphql", GraphQl::new(api.clone())?.router())
        .nest("/mcp", Mcp::new(api)?.router())
        // /live/socket and /live/events/tickets
        .nest("/live", realtime.router())
        .layer(from_fn(sign_in));
    Ok((router, realtime))
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let (router, realtime) = app()?;
    let listener = TcpListener::bind("127.0.0.1:4000").await?;
    println!("Listening on http://{}", listener.local_addr()?);
    let stop = async move {
        let _ = tokio::signal::ctrl_c().await;
        // Otherwise the server would wait for clients that listen.
        realtime.close().await;
    };
    axum::serve(listener, router).with_graceful_shutdown(stop).await?;
    Ok(())
}
