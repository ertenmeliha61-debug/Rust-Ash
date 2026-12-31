# A REST API

The crate `ash-rest` makes a REST API with plain JSON of the actions that you expose, for
[axum](https://docs.rs/axum) 0.8. It also writes an OpenAPI 3.1 document, from which clients in other languages can be
generated. What clients can call and see is decided by `ash-api`, in the same way for all web interfaces: only actions
that a resource lists in its section `api`, only public fields, and always with the policies of the resource.

## A complete program

```rust,no_run
use ash::data_layer::ets::Ets;
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_rest::Rest;
use axum::extract::Request;
use axum::middleware::{Next, from_fn};
use axum::{Router, response::Response};

resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :open, :close]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false
        attribute :closed, :boolean, public?: true, allow_nil?: false, default: false
        attribute :owner, :string
    }
    actions {
        read :read { primary? true  pagination keyset?: true, required?: false, countable: true }
        create :open { primary? true  accept [:subject]  change set_attribute(:owner, actor(:name)) }
        update :close { accept []  change set_attribute(:closed, true) }
    }
    policies {
        policy action_type(:create) { authorize_if actor_present() }
        policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
    }
}
domain! { pub Support; resources { resource Ticket } }

/// Finds out who asks, for all routes behind it.
async fn sign_in(mut request: Request, next: Next) -> Response {
    let header = request.headers().get("authorization").and_then(|value| value.to_str().ok());
    let user = header.and_then(|value| value.strip_prefix("Bearer ")).and_then(user_of);
    if let Some(user) = user {
        request.set_actor(user);
    }
    next.run(request).await
}
/// A real program looks for the token in its sessions, or verifies its signature.
fn user_of(token: &str) -> Option<Map> {
    (token == "secret-of-ada").then(|| map! { name: "ada" })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rest = Rest::new(Api::of([Support::domain()])?)
        .title("Support")
        .version("1.0.0")
        .servers(["/api"])
        .security("token", serde_json::json!({"type": "http", "scheme": "bearer"}));
    let app = Router::new().nest("/api", rest.router()).layer(from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    Ok(axum::serve(listener, app).await?)
}
```

```sh
curl -H 'authorization: Bearer secret-of-ada' -H 'content-type: application/json' \
     -d '{"subject": "Printer"}' localhost:3000/api/tickets
curl -H 'authorization: Bearer secret-of-ada' 'localhost:3000/api/tickets?sort=subject&fields=id,subject'
```

```toml
[dependencies]
ash = { path = "../ash/crates/ash", features = ["http"] }
ash-api = { path = "../ash/crates/ash-api" }
ash-rest = { path = "../ash/crates/ash-rest" }
axum = "0.8"
serde_json = "1"
tokio = { version = "1", features = ["full"] }
```

## Signing in

The API never looks at who asks by itself. A middleware of your application finds that out, from a session, a token or
anything else, and puts it into the request with `ash::http::RequestExt`: `set_actor`, `set_tenant` and `set_context`.
The policies of the resources do the rest. Never take the actor or tenant from a parameter or header that the client can
choose freely.

* Put the middleware in front of the router: `Router::new().nest("/api", rest.router()).layer(from_fn(sign_in))`. It is
  then in front of the document as well.
* Without an actor, everything that is forbidden is answered with 401 instead of 403.
* When you sign in with cookies, other websites can send requests in the name of your users. The body has to have the
  type `application/json`, which a form can not send, but actions without inputs need no body. Give the cookie
  `SameSite=Lax` or `Strict`, or check the header `Origin` in your middleware.
* CORS, limits for the number of requests, and compression are middleware as well, for example from `tower-http`.

## Routes

For a resource with the `name` `tickets`:

| Route | Action | Answer |
|---|---|---|
| `GET /tickets` | the primary read | 200 with a page |
| `GET /tickets/{key}` | the primary read | 200 with the record |
| `POST /tickets` | the primary create | 201 with the record |
| `PATCH /tickets/{key}` | the primary update | 200 with the record |
| `DELETE /tickets/{key}` | the primary destroy | 204 |
| `GET /tickets/actions/{name}` | any read | 200 with a page, or a record for an action with `get?: true` |
| `POST /tickets/actions/{name}` | any create or generic action | 201 with the record, or 200 with the result |
| `POST /tickets/{key}/actions/{name}` | any update or destroy | 200 with the record, or 204 |
| `GET /openapi.json` | | the document |

* There are only routes for actions that are exposed. The first five need the primary action of their type, which can
  also be called by its name.
* `{key}` is the primary key. With several attributes it has their values in the order of the resource, separated by
  commas: `/seats/A,7`. Percent-encode what has a meaning in URLs. Values of such a key can not have commas themselves.
* `Location` says where a new record is, when it can be read by its key. It is relative to the URL of the request, since
  the API does not know what is in front of it: `new URL(response.headers.get("location"), response.url)`.
* A generic action without a result is answered with 204.

## Requests

`POST` and `PATCH` have the inputs of the action in the body, as a JSON object with the type `application/json`. An
action without required inputs needs no body. `GET` and `DELETE` have them in the query, see below.

The answers with records can be shaped with `fields=id,subject,author.name`: names of attributes, calculations and
aggregates, and paths over relationships to resources that are exposed with a read action. Without it, records have all
public attributes that are selected by default. The primary key is always there, also in related records.

Lists have these parameters:

| Parameter | |
|---|---|
| `filter` | JSON such as `{"status": "open", "author": {"name": {"contains": "A"}}, "or": [...]}`, percent-encoded |
| `sort` | `-priority,subject`, with a `-` for the other direction |
| `limit` | The size of the page: 50 by default, and 250 at most |
| `offset` | How many records to skip |
| `after`, `before` | The `after` or `before` of another page, for actions with `keyset?: true` |
| `count` | `true` to count all records, for actions with `countable: true` |

### Arguments in a query

The arguments of a read or destroy action are parameters with their names: `?min_priority=5`.

* **An argument that is called like one of the parameters above, or `fields`, gets `input.` in front.** `limit` is
  always the size of the page, and `input.limit` is the argument `limit`. The document has the names as they have to be
  sent.
* Numbers, booleans, dates and other simple values are written as they are.
* Lists, maps and embedded resources are JSON: `?tags=["a","b"]`, percent-encoded. In the document these parameters have
  a `content` instead of a `schema`.
* Unions and types that nothing is known about are JSON if it can be read as JSON, and else a text. The text `5` for
  them is `"5"`, with the quotes.
* A parameter that does not exist, or is given twice, is an error.

URLs end up in logs. For a destroy with a secret argument, use `POST /tickets/{key}/actions/{name}`.

## Answers

A page is `{"data": [...], "more": true, "after": "...", "before": "...", "count": 12}`. `more` says whether there are
more records in the direction of the page, `after` and `before` are `null` for actions without keysets, and `count` when
it was not asked for. Everything else is just the record or value.

Errors are always JSON, also those for unknown paths:

```json
{"errors": [{"code": "invalid", "message": "length must be greater than or equal to 3", "field": "subject"}]}
```

`code` is for programs and `message` for people. `field` and `path` are there when it is known what the error is about;
for an argument, `field` is its name without `input.`. When it is about several fields together, such as a combination that has to be
unique, there is a list `fields` instead: `{"code": "invalid", "message": "has already been taken", "fields": ["room", "day"]}`.
Private attributes are left out of both.

| Status | When |
|---|---|
| 401 | It is forbidden, and nobody is signed in |
| 403 | It is forbidden |
| 404 | There is no such route or record, or the record is not for the one who asks |
| 405 | The path has other methods, which are in the header `Allow` |
| 409 | Somebody else has changed the record in the meantime |
| 413 | The body is too large |
| 415 | The body has another type than `application/json` |
| 422 | The input is wrong, or the body is not JSON |
| 500 | Something went wrong. The reason is in the log of the server, not in the answer |
| 504 | The action took longer than the timeout |

## The document

`GET /openapi.json` serves it, and `Rest::openapi()` returns it without a server. A small program or a test can write it
to a file, to be checked in or given to a generator:

```rust,no_run
# fn write(rest: ash_rest::Rest) -> std::io::Result<()> {
std::fs::write("openapi.json", format!("{:#}", rest.openapi()))
# }
```

* The `operationId` has the names of the resource and of the action: `tickets_open`. The first five routes are
  `tickets_list`, `tickets_get`, `tickets_create`, `tickets_update` and `tickets_delete`. An action that is itself
  called `create`, or like one of the others, is `tickets_create_action` under `/actions/`. Exposing more actions does
  not rename what is there.
* The first line of the `description` of an action is its summary. Descriptions of resources, attributes and arguments
  are in the document too, so do not write anything into those that clients must not know.
* The [names](dsl.md#names-for-people) of fields, records and actions are `x-labels`, by language: `{"en": "Price", "zh-TW": "售價"}`.
* Everybody who gets through your middleware can read the document, and it lists every exposed action. Turn it off with
  `document_path(None)` when that is too much.

## Options

| `Rest` | |
|---|---|
| `title`, `version`, `description` | About the API as a whole, for the document. `API` and `1.0.0` by default |
| `servers(["/api"])` | The URLs that the paths belong to. A nested router can not know where it is |
| `security(name, scheme)` | How to sign in, as a [security scheme][scheme]. With several, clients use one of them |
| `document_path("/docs.json")` | Where the document is. `/openapi.json` by default, `None` for nowhere |

[scheme]: https://spec.openapis.org/oas/v3.1.0#security-scheme-object

`security` only describes how to sign in, the middleware has to do it.

The limits are those of the `Api`, and the same for every interface: `Api::with_limits(Limits { .. })` has the default
and largest size of a page (50 and 250), the depth and number of `fields` (8 and 200), and the timeout (30 seconds). A
body can have 2 MB, unless a layer in front says something else: `axum::extract::DefaultBodyLimit::max(bytes)`.

## What is not supported

* JSON:API, and other formats than JSON. Actions that need a file have no route here: [`ash-files`](files.md) has them.
* Calculations with arguments other than their defaults, and filters, sorts and pages for related records. GraphQL has
  these.
* `fields` for generic actions: their results have the fields that records have by default.
* Several records in one request, `PUT`, `ETag` and conditional requests.
* The metadata of actions.
* The document describes filters only as an object, not which operators each field has.
