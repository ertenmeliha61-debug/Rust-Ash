# GraphQL

`ash-graphql` makes a GraphQL API out of the resources that `ash-api` exposes: a schema with queries, mutations and
subscriptions, and the routes to serve it with axum. There is nothing to write for each resource, but names and types
follow from what a resource declares.

What clients can call and see is decided by `ash-api`, the same way as for the other web interfaces: only the actions
in the section `api`, only public fields, and only relationships to resources that are exposed with a read action.
Policies decide about the rest, for the actor of the request.

## A complete program

```rust,no_run
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_graphql::GraphQl;
use axum::{Router, extract::Request, middleware};

resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :open, :close]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false
        attribute :status, :atom, public?: true, allow_nil?: false, default: :open,
            constraints: [one_of: [:open, :closed]]
        attribute :owner, :string
    }
    actions {
        read :read { primary? true  pagination keyset?: true, countable: true, required?: false }
        create :open { accept [:subject]  change set_attribute(:owner, actor(:name)) }
        update :close { accept []  change set_attribute(:status, :closed) }
    }
    policies {
        policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
        policy action_type(:create) { authorize_if actor_present() }
    }
}
domain! { pub Support; resources { resource Ticket } }

/// Finds out who asks. Check a session or a token here.
async fn sign_in(mut request: Request, next: middleware::Next) -> axum::response::Response {
    let token = request.headers().get("authorization").and_then(|value| value.to_str().ok());
    if token == Some("Bearer secret-of-ada") {
        request.set_actor(map! { name: "Ada" });
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graphql = GraphQl::new(Api::of([Support::domain()])?)?;
    println!("{}", graphql.sdl());
    let app = Router::new()
        .nest("/graphql", graphql.router())
        .layer(middleware::from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:4000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

Put this into `Cargo.toml`: `ash` with the feature `http`, `ash-api`, `ash-graphql`, `axum` and `tokio`. Then:

```sh
curl localhost:4000/graphql -H 'authorization: Bearer secret-of-ada' -H 'content-type: application/json' \
  -d '{"query": "mutation { openTicket(input: {subject: \"Printer\"}) { id status } }"}'
```

`GraphQl::sdl` returns the schema as text, for generators of clients. Keep it in a file and compare it in a test to see
in reviews what a change does to clients. `GraphQl::execute` answers a request without HTTP, and `GraphQl::schema` is the
schema of `async-graphql`, for everything else.

## Signing in

A middleware of the application finds out who asks, and puts it into the request with `ash::http::RequestExt`:
`set_actor`, `set_tenant`, `set_context`. The routes pass that on to every action, and nothing that a client writes into
its GraphQL request can change it. Without an actor, what needs one fails with the code `unauthenticated`.

The WebSocket goes through the same middleware when it is opened, and keeps this actor and tenant until it is closed.
Browsers can not set headers for a WebSocket, so use a cookie there, or a short-lived token in the URL. The payload of
`connection_init` is ignored. When somebody signs out, close their connections, or limit how long one can be open.

Cookies are sent from other pages as well, so:

* `POST` only takes `application/json`, which other pages can not send without CORS. Do not allow that for all origins.
* `GET` only takes queries.
* The WebSocket only accepts pages from its own host, or from `Options::allowed_origins`. The host is the header `Host`, so
  a proxy has to pass it on unchanged.

## The schema

Fields and arguments are in `camelCase`, types in `PascalCase`, and values of enums in `UPPER_CASE`. Characters that
GraphQL does not allow, such as the `?` of `is_open?`, are left out. When two things end up with the same name,
`GraphQl::new` fails, and the error says what to rename. For a resource that is exposed as `tickets`, with the short name
`ticket`:

| In Ash                                | In GraphQL                                                                   |
|---------------------------------------|------------------------------------------------------------------------------|
| The primary read action               | `tickets(filter, sort, limit, offset, after, before): TicketPage`            |
|                                       | `ticket(id): Ticket`, by the primary key, `null` when there is none          |
| Another read action `urgent`          | `ticketsUrgent(..)`, like `tickets`                                          |
| A read action `newest` with `get?`    | `ticketNewest(..): Ticket`                                                   |
| A create action `open`                | `openTicket(input): Ticket`                                                  |
| An update action `close`              | `closeTicket(id, input): Ticket`                                             |
| A destroy action `delete`             | `deleteTicket(id): TicketKey`, the primary key of what was destroyed         |
| A generic action `greet`              | The mutation `greetTicket(input)`, with its result, or `true` if it has none |
| Changes, with a primary read action   | `ticketChanged(filter, known): TicketChange!`                                |

* The inputs of a read action are arguments next to `filter` and `sort`. The inputs of all other actions are in `input`,
  which is missing when there are none.
* A primary key with several attributes has an argument for each of them.
* `offset`, `after` and `before` are only there when the action has pages of that kind.
* A name that ends with the one of the resource, like `open_ticket`, does not get it twice.
* All fields of `Query` and `Mutation` can be `null`, so that an error of one leaves the results of the others alone.
* GraphQL can not do without queries, so at least one read action has to be exposed.
* A resource needs a `plural_name`, or a `name` in its section `api`: one record and many can not have the same name.

### Reading

```graphql
query($after: String) {
  tickets(filter: {status: {eq: OPEN}, comments: {text: {contains: "paper"}}}, sort: [{field: SUBJECT}], after: $after) {
    records {
      subject
      loud: shout(endMark: "!!")
      commentCount
      comments(sort: {field: TEXT, order: DESC}, limit: 3) { text }
    }
    more
    after
    count
  }
}
```

Each field of `Query` and `Mutation` is one call of an action. It loads everything that is selected below it, however
deep, so a relationship is one query of the data layer and not one for each record. `count` makes Ash count all records
that match, so only ask for it when you need it. It is `null` for actions that are not `countable`.

* **Filters** have the fields and relationships of the resource, and `and`, `or` and `not`. Several entries all have to
  match. The operators are the ones that Ash has for the type: `eq`, `notEq`, `in`, `isNil`, `lessThan`, `contains`, and
  the functions of the data layer. Embedded resources, unions and maps only have `isNil`. A relationship to many matches
  when one of the related records does.
* A filter without anything in it, or `null`, does not ask for anything. But `{owner: {eq: null}}` never matches. Use
  `isNil`.
* **Sorts** are a list of `{field, order}`. `ASC` has `null` at the end and `DESC` at the beginning. There are also
  `ASC_NULLS_FIRST` and `DESC_NULLS_LAST`.
* **Calculations** have their arguments, and can be selected several times with different ones, under aliases.
* **Relationships** to many have `filter`, `sort`, `limit` and `offset`. Ash reads a relationship once for each call, so it
  can be there several times only with the same arguments. Use two fields of the query for something else.

### Changing

```graphql
mutation($id: ID!, $subject: String) {
  renameTicket(id: $id, input: {subject: $subject}) { id subject }
}
```

The fields of a mutation run one after the other. They are not in one transaction: when the second one fails, the first
one has still happened. Put what belongs together into one action. An update leaves everything as it is that is not
mentioned, which includes variables that were not given. `null` clears a field.

### Types

| In Ash                              | In GraphQL                                                                         |
|-------------------------------------|------------------------------------------------------------------------------------|
| UUIDs                               | `ID`                                                                               |
| Strings and atoms                   | `String`                                                                           |
| Integers                            | `BigInt`, or `Int` when `min` and `max` are given and fit into 32 bits, and counts |
| `:decimal`                          | `Decimal`, sent as a string                                                        |
| Dates and times                     | `Date`, `Time`, `DateTime`, `NaiveDateTime`, `Duration`                            |
| Binaries                            | `Binary`, in Base64                                                                |
| Enums, atoms with `one_of`          | An enum                                                                            |
| Embedded resources                  | `Address`, and `AddressInput` for inputs                                           |
| Maps and structs with `fields`      | `TicketSize`, and `TicketSizeInput` for inputs                                     |
| Unions                              | A union, and an input with one field for each member                               |
| Tuples, maps without `fields`, rest | `JSON`                                                                             |

* `BigInt` is a number in JSON. JavaScript rounds numbers above 2^53 unless its parser is told not to.
* Types without a name of their own are called after where they are: `TicketSize` is the type of the field `size`. An
  argument has the name of its action in front.
* Types with a name have that one, or the full path when something else has the same name.
* The members of a union that are objects can be selected directly. All others, and a second one with the same type,
  have a type with a field `value`:

  ```graphql
  contact {
    ... on Address { city }
    ... on TicketContactPhone { value }
  }
  ```

  In inputs, give exactly one member: `contact: {phone: 5}` or `contact: {visit: {city: "Taipei"}}`.
* Fields that can not be `nil` are not `null` either. With field policies, all fields except the primary key can be
  `null`, because that is what those get who may not see them.
* All fields of the inputs for embedded resources are optional in the schema, since updates do not need all of them. Ash
  says what is missing.

### Subscriptions

```graphql
subscription($known: [ID!]) {
  ticketChanged(filter: {status: {eq: OPEN}}, known: $known) {
    kind
    key { id }
    record { subject }
  }
}
```

Subscriptions use the protocol `graphql-transport-ws`, which most clients have (`graphql-ws` for JavaScript), at `/ws` below
the other route. Each record is read again for each subscription, as the one who listens, so policies apply to every event.
The `kind` is:

* `CREATED` or `UPDATED`, with the record. An update can be the first time that a client hears of a record.
* `GONE`, without the record. It was destroyed, does not match the filter any more, or may not be seen any more. Only
  those hear of it who knew the record: from an event of this subscription, or because it was in `known`.
* `MISSED`, without a key. There were too many changes at once. Read everything again.

Start the subscription before you read what is there, and give the keys of what you have as `known`. Those that are gone
already are the first events, so this is also what to do after a connection was lost. With several servers,
`ash_api::set_relay` passes changes on between them.

## Errors

Problems with a request are in `errors`, next to the results of the other fields:

```json
{
  "data": {"openTicket": null},
  "errors": [{
    "message": "length must be greater than or equal to 3",
    "path": ["openTicket"],
    "locations": [{"line": 1, "column": 12}],
    "extensions": {"code": "invalid", "field": "subject"}
  }]
}
```

* There is an error for each problem. `code` is for programs and the same as in the other interfaces: `invalid`, `required`,
  `not_found`, `forbidden`, `unauthenticated`, `conflict`, `internal` and so on. `field` is the input that it is about,
  or `fields` when it is about several together, and `extensions.path` says where that is inside of another one.
* Texts come from `ash_api::ClientError`, which has nothing about the program. The reason of `internal` is in the log.
* Mistakes in the query itself, such as a field that does not exist, are found before anything runs. They come from
  `async-graphql` and have no code.
* The status of HTTP is 200 for everything that GraphQL has answered. Only what is no GraphQL request has another one.

Many schemas have a result type for each mutation instead, with a list of errors next to the record. Here every
operation can fail in the same few ways, so that type would say the same everywhere, clients would have to select it each
time, and those who forget would take a failure for a success. Errors at the top can not be overlooked, and they work the
same for queries, mutations and subscriptions.

## Options

`GraphQl::with_options(api, Options { max_depth: 10, ..Default::default() })`:

| Option              | Default | Meaning                                                                                 |
|---------------------|---------|-----------------------------------------------------------------------------------------|
| `introspection`     | `true`  | Whether clients can ask for the schema. Without it, there are no suggestions either     |
| `max_depth`         | 20      | How deep fields can nest                                                                |
| `max_complexity`    | 500     | How many fields a request can have in total                                             |
| `max_calls`         | 20      | How many fields of `Query` or `Mutation` a request can have                             |
| `subscriptions`     | `true`  | Whether there are subscriptions                                                         |
| `subscription_path` | `/ws`   | Where the WebSocket is                                                                  |
| `max_subscriptions` | 50      | How many subscriptions a connection can have at the same time                           |
| `max_age`           | 4 hours | How long a WebSocket can last. Until then, a session that has ended does not end it     |
| `allowed_origins`   | none    | Other origins whose pages can open the WebSocket, such as `https://app.example.com`     |

`ash_api::Limits` (`Api::with_limits`) are about each call: the size of pages and related lists, how deep relationships
and filters can nest, how many fields can be selected, and the timeout. A request has to stay within both. Pages
have 50 records if nothing is said, and 250 at most.

Bodies can have 2 MB, as always with axum. Its `DefaultBodyLimit` changes that. Limit the number of requests and
connections of a client in front of the application.

## Not supported

* Sorting by fields of related records, and filters and sorts by calculations that need arguments.
* Filters on fields inside of embedded resources, unions and maps.
* Calculations of embedded resources.
* Calculations, aggregates and relationships of records that a *generic action* returns. They are `null`, with the error
  `not_loaded`.
* The metadata of actions, uploads, several requests in one body, persisted queries, `@defer`, Relay's connections and
  global ids, and federation.
* The older protocol of WebSockets, `subscriptions-transport-ws`.
