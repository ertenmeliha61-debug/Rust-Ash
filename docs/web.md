# Web interfaces

Resources know their fields, types, actions and policies, so an API does not have to repeat them. These crates make one
from the definitions, for [axum](https://docs.rs/axum) 0.8:

| Crate | What clients get | Guide |
| --- | --- | --- |
| `ash-rest` | REST with plain JSON, and an OpenAPI 3.1 document | [REST](rest.md) |
| `ash-graphql` | GraphQL with queries, mutations and subscriptions | [GraphQL](graphql.md) |
| `ash-realtime` | Changes as they happen, over WebSocket or server-sent events | [Realtime](realtime.md) |
| `ash-mcp` | Tools for AI models, with the Model Context Protocol | [MCP](mcp.md) |

[Ash Studio](studio.md) shows all of them on a page, with the logic behind each action.

They can be used alone or together. [`crates/ash-api/examples/web.rs`](../crates/ash-api/examples/web.rs) is a complete
application with all of them, which `cargo run -p ash-api --example web` starts.

## What clients can use

Nothing, unless a resource says so with the extension `Expose` of `ash-api`:

```rust,ignore
resource! {
    pub Ticket, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :open, :close]  name "tickets" }
    // ...
}
let api = ash_api::Api::of([Support::domain()])?;
```

* `actions` are the actions that clients can call. They have to be public.
* `name` is what clients call the resource. The default is its `plural_name`, and then its `short_name`.
* `Api::new([(Ticket, "read"), (Ticket, "open")])` exposes single actions instead. This is how to give one interface less
  than another, for example only reads to AI models.

`ash-api` is the layer below all four, and decides the same for all of them:

* **Fields.** Only those with `public?: true` are shown, selected, filtered or sorted by. A relationship can only be
  followed when the resource at its end is exposed with a read action as well.
* **Policies** apply to everything, and field policies turn a field into `null`. A record that somebody may not read is
  not found, also when they try to change it.
* **Errors** say what is wrong with the input, with the messages of your validations. They never name private fields,
  show policies, or repeat what a database has said. What is not the fault of the client is a 500, and in the log.
* **Limits** (`Api::with_limits`): 50 records on a page and at most 250, 8 levels and 200 fields in a selection, and 30
  seconds for an action.
* **Threads.** Actions block, so each runs in a thread of `tokio::task::spawn_blocking`, see [Async programs](async.md).

## Who asks

A middleware of the application finds out who sends a request, and sets the actor and tenant with
`ash::http::RequestExt`. It has to be in front of all routes, also of those for WebSockets:

```rust,ignore
async fn sign_in(mut request: Request, next: Next) -> Response {
    if let Some(user) = user_of(&request).await {
        request.set_actor(user);
    }
    next.run(request).await
}
```

Without an actor, an action that needs one is refused with 401. Nothing that a client sends is ever taken for the actor or
tenant.

These crates do not sign anybody in, have no CORS, and do not limit how often somebody asks. That is what
[`ash-auth`](auth.md), [`ash-server`](server.md) and [`ash-limits`](limits.md) do, or middleware such as `tower-http`. Files are sent and
read through [`ash-files`](files.md), and [`ash-admin`](admin.md) has pages for the people who look after the records.
