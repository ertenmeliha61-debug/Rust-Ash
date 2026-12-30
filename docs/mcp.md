# AI tools

`ash-mcp` lets AI tools call the actions of an application, with the [Model Context Protocol](https://modelcontextprotocol.io).
Each exposed action is a tool that a model can call. The calls run as an actor of the application, so its policies decide
what a model can read and change, like for everybody else.

The resources and actions are the ones of an `ash_api::Api`, as for the other web interfaces. The protocol itself comes from
the official SDK `rmcp`, with its versions from 2024-11-05 to 2026-07-28.

## A complete program

```rust,no_run
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_mcp::Mcp;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};

resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :open]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false
        attribute :owner, :string, public?: true
    }
    actions {
        read :read { primary? true  pagination keyset?: true, required?: false }
        create :open {
            description "Opens a ticket for the user."
            accept [:subject]
            change set_attribute(:owner, actor(:name))
        }
    }
    policies {
        policy action_type(:read) { authorize_if expr(owner == ^actor(:name)) }
        policy action_type(:create) { authorize_if actor_present() }
    }
}
domain! { pub Support; resources { resource Ticket } }

/// Finds out who asks. What this does is up to the application.
async fn sign_in(mut request: Request, next: Next) -> Response {
    let header = request.headers().get("authorization").and_then(|value| value.to_str().ok());
    match header.and_then(|header| header.strip_prefix("Bearer ")) {
        Some("token-of-ada") => request.set_actor(map! { name: "Ada" }),
        _ => return StatusCode::UNAUTHORIZED.into_response(),
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mcp = Mcp::new(Api::of([Support::domain()])?)?
        .name("support")
        .instructions("Tickets of the support team.")
        .allow_host("support.example.com");
    let app = axum::Router::new().nest("/mcp", mcp.router()).layer(from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

It needs the crates `ash` with the feature `http`, `ash-api`, `ash-mcp`, `axum` and `tokio`. The address for clients is
`http://localhost:3000/mcp`, without a slash at the end. This shows the tools:

```sh
curl http://localhost:3000/mcp -H 'authorization: Bearer token-of-ada' -H 'content-type: application/json' \
  -H 'accept: application/json, text/event-stream' -d '{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}'
```

## What to expose

A model makes mistakes, and it can be talked into something by the texts that it reads, such as the subject of a ticket.
Policies keep it from doing what the user is not allowed to do, but not from doing what the user did not want. So only expose
what should happen without anybody looking, and leave out actions like `destroy` when that is not the case. Clients can ask
their users before they call a tool, but the server can not rely on it.

There are two ways to offer less than the other interfaces of the application:

```rust
// Only these exist for models. Everything else can not be read or filtered by either.
let api = Api::new([(Ticket::resource(), "read"), (Comment::resource(), "read")])?;
let mcp = Mcp::new(api)?;

// All that is exposed, but only the tools that read.
let mcp = Mcp::new(api)?.only(|_, action| action.type_ == ActionType::Read);
```

With `only`, models still see related records of all resources that the `Api` exposes for reading. Test `mcp.tool_names()` to
notice when a new action turns up. Few tools with good descriptions work better than many: write a `description` for each
action and argument, because this is all that a model knows about them.

## Signing in

Over HTTP, each call runs with the `ash::http::RequestScope` in the extensions of its own request: the actor, the tenant and
the context. A middleware of the application puts it there, as `sign_in` does above. Without one, a call runs without an
actor, and what needs one is refused with "sign in first".

The server has no sessions, also not for clients of older versions. So there is no session that could be used by
somebody else, and any number of servers can run behind a load balancer.

Clients that sign in with OAuth expect the status 401 with a header `WWW-Authenticate` that says where. This is up to the
middleware, `ash-mcp` has nothing for it.

## A local server

`serve_stdio` serves a single client that has started the program, as one fixed user:

```rust
let scope = RequestScope { actor: Some(user), ..Default::default() };
mcp.serve_stdio(scope).await?;
```

It returns when the client closes the connection. Nothing else must write to stdout. The messages of Ash go to stderr, unless
the configured logger does something else. `serve` does the same over any other connection.

## The tools

The names are the ones of the resource and the action: `tickets_open`. Everything but ASCII letters, digits, `_` and `-` becomes
`_`. `Mcp::new` fails when two tools would have the same name. The title and description come from the action and the
resource. The hints say that reads change nothing, that updates, destroys, upserts and generic actions may destroy something,
and that a destroy can be repeated.

| Argument | For | |
|---|---|---|
| `key` | update, destroy, reads with `get?` that need no input | The primary key: `{"id": "..."}` |
| `input` | all actions with inputs | The attributes and arguments of the action |
| `filter` | reads | `{"status": "open", "comments": {"text": {"contains": "x"}}}` |
| `sort` | reads | `-status,subject` |
| `limit` | reads | The size of the page |
| `after` | reads with pages by keyset | `after` of the last result |
| `offset` | all other reads | How many records to skip |
| `count` | reads that are `countable` | `true` to count all matching records |
| `fields` | reads, creates and updates | `["subject", "comment_count", "comments.text"]` |

Inputs are always inside of `input`, and not next to the other arguments. So an action can have an argument called `filter`,
all tools look the same, and a new argument of an action never changes where the others are.

The description of `filter` lists the fields of the resource with their types and operators, and its relationships. `fields`
says what is returned by default, and what else there is. Primary keys are always returned, so that the model can go on.

Results are JSON, as `structuredContent` and as text:

* A read returns `{"records": [..], "more": true, "after": "..", "count": 3}`. `after` is only there when there are more
  records, and `count` when it was asked for.
* A read with `get?`, a create and an update return the record.
* A destroy returns `{"destroyed": {"id": ".."}}`.
* A generic action returns its result. Older clients only get the text when it is not an object.

The tools describe this with an `outputSchema`, except for generic actions whose result can be something other than an object.

What goes wrong in an action is a result with `isError`, and a text that says what to change: the inputs that are wrong, the
ones that exist, or that the record was not found. It has nothing about the program or about private fields. Only an unknown
tool and a broken request are errors of the protocol.

## Options

| | Default | |
|---|---|---|
| `name`, `version` | `ash` and the version of `ash-mcp` | What the server says about itself |
| `instructions` | | What a model should know before it uses the tools |
| `only` | all actions | Which actions are offered |
| `prefix` | | In front of the names of all tools: `support_` for `support_tickets_open` |
| `read_only` | none | Which generic actions change nothing |
| `page_size` | 20 | The records of a page when the model does not say it |
| `output_schemas` | `true` | Whether tools describe their results. Without it the list of tools is a lot shorter |
| `max_body` | 4 MiB | The largest request over HTTP |
| `allow_host`, `allow_any_host` | `localhost`, `127.0.0.1`, `::1` | The hosts that requests can be for |
| `allow_origin`, `allow_any_origin` | none | The websites that requests can come from |

A website can give its own name the address of a server in the network of its visitors, and then send requests to that server
(DNS rebinding). So requests for a host that is not allowed get the status 403. **Call `allow_host` with the name of your
server**, otherwise it only answers on the computer that it runs on. Behind a proxy it is the host that the proxy passes on.

Requests with an `Origin` come from a browser, and get the status 403 unless the website is allowed. Clients that are
programs do not send it. For a website that is allowed, the application also needs a middleware for CORS.

## Limits

The `Limits` of the `Api` apply, see `Api::with_limits`: the largest page, how deep and how many fields can be selected, and
the timeout. Related records in `fields` are cut off at `default_page_size` without saying so. The description of `fields`
tells it to the model.

When a client goes away, an action that has started runs to its end.

## What is not supported

* Resources, prompts and tasks of the protocol, and messages about changes of records.
* Arguments of calculations. Calculations that need some are not offered.
* Hiding tools that the actor is not allowed to use. The list is the same for everybody.
* Loading fields for the result of a generic action.
