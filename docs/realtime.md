# Changes in real time

`ash-realtime` tells clients which records are created, updated or gone, over WebSocket and over server-sent events
(SSE). It is built on `ash-api` and axum 0.8. A client subscribes to a resource, with a filter if it likes, and every
change is read again as the actor of the connection. So policies, private fields and tenants apply like in any other
read, and nobody hears of a record that they can not see.

* [A complete program](#a-complete-program)
* [WebSocket](#websocket): any number of subscriptions, and calls of actions
* [Server-sent events](#server-sent-events): one subscription for each request
* [What is guaranteed](#what-is-guaranteed)
* [Signing in](#signing-in) and [other sites](#pages-of-other-sites)
* [Options](#options), [slow clients](#slow-clients) and [shutting down](#shutting-down)
* [Several servers](#several-servers)
* [What is not supported](#what-is-not-supported)

## A complete program

```rust,no_run
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_realtime::Realtime;
use axum::{Router, extract::Request, middleware, response::Response};

resource! {
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :open, :close]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false
        attribute :status, :string, public?: true, default: "open"
        attribute :owner, :string, public?: true
    }
    actions {
        defaults [:read]
        create :open { accept [:subject]  change set_attribute(:owner, actor(:name)) }
        update :close { accept []  change set_attribute(:status, "closed") }
    }
    policies {
        policy action_type(:create) { authorize_if actor_present() }
        policy action_type([:read, :update]) { authorize_if expr(owner == ^actor(:name)) }
    }
}
domain! { pub Support; resources { resource Ticket } }

/// Finds out who it is. A real application looks up the session of a cookie.
async fn sign_in(mut request: Request, next: middleware::Next) -> Response {
    let cookie = request.headers().get("cookie").and_then(|cookie| cookie.to_str().ok());
    if let Some(name) = cookie.and_then(|cookie| cookie.strip_prefix("user=")) {
        let actor = map! { name: name };
        request.set_actor(actor);
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let realtime = Realtime::new(Api::of([Support::domain()])?);
    let app = Router::new()
        .nest("/live", realtime.router())
        .layer(middleware::from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

The resource needs the extension `Expose` and a primary read action among its `actions`. The router has `/socket` and
`/events/{resource}`, here below `/live`. The middleware has to be in front of them.

## WebSocket

A connection has any number of subscriptions. Every message is a text with one JSON object, and has a `type`. The client
makes up the `id` of a subscription or call, and gets it back in everything that belongs to it. Use another one for
each, also between subscriptions and calls. The id of a subscription is free again after `closed`.

| The client sends | Fields | The server answers |
| --- | --- | --- |
| `subscribe` | `id`, `resource`, and optionally `filter`, `fields`, `snapshot`, `known` | `subscribed` and then events, or `error` |
| `unsubscribe` | `id` of the subscription | `closed`, or `error` when there is none |
| `call` | `id`, `resource`, `action`, and optionally `key`, `input`, `fields`, `list` | `result` or `error` |
| `ping` | optionally `id` | `pong` |

| The server sends | Fields | |
| --- | --- | --- |
| `subscribed` | `id` | The subscription has begun. |
| `snapshot` | `id`, `records`, `more` | What there is already, and whether there is more than that. Always the first event when it was asked for. |
| `created` | `id`, `record` | |
| `updated` | `id`, `record` | The client may not have the record yet, when it only matches now. |
| `gone` | `id`, `key` | It was destroyed, does not match any more, or may not be seen any more. Has the primary key. |
| `missed` | `id` | There were too many changes to tell. Subscribe again with a snapshot. |
| `closed` | `id` | The subscription has ended. Nothing with its id comes after this. |
| `result` | `id`, `result`, `page` | The record, the records of a page, the key of a destroyed record, or the value. |
| `error` | `errors`, `status`, `id` | See below. |
| `pong` | `id` if there was one | |

* `filter` is like `{"status": "open", "author": {"name": {"contains": "A"}}, "or": [..]}`.
* `fields` is like `id,subject,author.name`. Without it, a record has all public attributes. Include the primary key, or
  the client can not tell which record is `gone`.
* `snapshot` is `true`, or an object with `sort` (`-inserted_at,subject`) and `limit`. A snapshot has 50 records if
  nothing is said, and 250 at most, see `ash_api::Limits`. `more` says whether there are others.
* `known` has the primary keys of records that the client has from elsewhere, or from before it has lost its connection.
  The first events say which of them are `gone`. Later, it only hears of that when it got the record from this
  subscription or has named it here. A key can be a text, or an object with its fields, as in
  `gone`.
* `key` of a call is the record to read, update or destroy. `list` is for reads without a key, and can have `filter`,
  `sort`, `limit`, `offset`, `after`, `before` and `count`. The `page` of the result has `more`, `after`, `before` and
  `count`.

An example, with `>` for the client and `<` for the server:

```text
> {"type": "subscribe", "id": "1", "resource": "tickets", "filter": {"status": "open"},
   "fields": "id,subject", "snapshot": {"sort": "subject", "limit": 100}}
< {"type": "subscribed", "id": "1"}
< {"type": "snapshot", "id": "1", "records": [{"id": "0d1c..", "subject": "Mouse"}], "more": false}
> {"type": "call", "id": "2", "resource": "tickets", "action": "open", "input": {"subject": "Printer"}, "fields": "id"}
< {"type": "result", "id": "2", "result": {"id": "7f3a.."}}
< {"type": "created", "id": "1", "record": {"id": "7f3a..", "subject": "Printer"}}
> {"type": "call", "id": "3", "resource": "tickets", "action": "close", "key": "7f3a..", "fields": "status"}
< {"type": "result", "id": "3", "result": {"status": "closed"}}
< {"type": "gone", "id": "1", "key": {"id": "7f3a.."}}
> {"type": "subscribe", "id": "4", "resource": "tickets", "filter": {"password": "x"}}
< {"type": "error", "id": "4", "status": 422,
   "errors": [{"code": "unknown_field", "message": "there is no such field", "field": "password"}]}
> {"type": "unsubscribe", "id": "1"}
< {"type": "closed", "id": "1"}
```

A result and the events about the same change come in any order. Calls run at the same time, so wait for a result before
a call that depends on it.

### Mistakes

A mistake in a message only leads to an `error`, and changes nothing else on the connection. `status` is what the HTTP
status would be, and the codes are those of `ash_api::ClientError`. These are added: `invalid_message` (no JSON object,
or a binary message; without an `id`), `id_in_use`, `too_many_subscriptions` and `too_many_calls`. Unknown fields of a
message are mistakes too, since a misspelled `filter` would subscribe to everything.

When a subscription fails later, for example because the actor is not allowed to read any more, there is an `error` and
then `closed`. An `error` instead of `subscribed` means that it has never begun.

The server ends the whole connection with these codes. Connect again after all of them but 1009, a little later each
time:

| Code | |
| --- | --- |
| 1001 | The server is shutting down. |
| 1002 | Something came that is not a WebSocket message. |
| 1008 | The client did not take a message for too long, see [slow clients](#slow-clients). |
| 1009 | The message was larger than `max_message_size`. |
| 4000 | The connection has reached its `max_age`. |

The server also sends a ping of the WebSocket protocol every `keep_alive`, which browsers answer by themselves, and
hangs up when nothing comes back. The message `ping` is for clients that want to know whether the server is still there,
which a browser can not find out in another way.

## Server-sent events

`GET /events/{resource}` is one subscription, with these parameters:

| Parameter | |
| --- | --- |
| `filter` | The filter as JSON. |
| `fields` | Like `id,subject`. |
| `snapshot` | `true` to begin with the records that there are. |
| `sort`, `limit` | For the snapshot. |
| `known` | A primary key, as in a URL: the values of a composite one are separated by commas. Can be there several times. |

The events are `snapshot` with `{"records": [..], "more": false}`, `created` and `updated` with a record, `gone` with a primary key,
`missed` with `{}`, and `failed` with `{"errors": [..]}`, after which the response ends. That one is not called `error`,
because this is the name for a lost connection in browsers. Comments keep the connection alive in between.

```js
const query = new URLSearchParams({ filter: '{"status": "open"}', fields: 'id,subject', snapshot: true })
const tickets = new Map()
const events = new EventSource(`/live/events/tickets?${query}`)
const on = (name, handle) => events.addEventListener(name, event => { handle(JSON.parse(event.data)); show(tickets) })
on('snapshot', ({ records }) => { tickets.clear(); records.forEach(ticket => tickets.set(ticket.id, ticket)) })
on('created', ticket => tickets.set(ticket.id, ticket))
on('updated', ticket => tickets.set(ticket.id, ticket))
on('gone', key => tickets.delete(key.id))
on('missed', () => reconnect())  // Close it and make a new one.
events.onerror = () => { if (events.readyState === EventSource.CLOSED) setTimeout(reconnect, 5000) }
```

A mistake in the request is a normal answer with a status and `{"errors": [..]}`, before any event: 422 for wrong input,
404 for an unknown resource, 401 when somebody has to sign in, 403 when that would not help. Unknown parameters are
ignored, since the application can have its own.

A browser connects again by itself when the connection is lost, or ends because of `max_age` or a shutdown. It gives up
for good after any status but 200, for example 502 from a proxy while the server restarts, or 401. That is what
`onerror` in the example is for. A page can not see the status or the errors, so look at them with `curl` or `fetch`.

With HTTP/1.1, browsers only open 6 connections to one host for all tabs together. Use HTTP/2, or a WebSocket.

## What is guaranteed

* **Events have the current state of a record, and are not a log.** Changes that come within 50 milliseconds are read
  together. A record that is created and updated at once is one `created` with the result, and one that is created and
  destroyed at once is nothing at all. Treat `created` and `updated` in the same way: put the record in, or replace it.
* **The events of one subscription are in order**, and none is missing without a `missed`, as long as the connection
  lasts. Between a snapshot and the first change there is no gap.
* **With a snapshot, a client is right again after every reconnect**, as far as the limit of the snapshot reaches. The
  snapshot replaces everything that it had from this subscription.
* **Without a snapshot, whatever happened while a client was not connected is lost**, and nobody tells it. The server
  keeps no old events. So SSE has no `id:`, browsers send no `Last-Event-ID`, and it would be ignored. `known` tells
  what is gone, but not what is new or was changed.
* **Only the record itself counts.** When a filter, a field or a policy depends on other records, on an aggregate or on
  the time, and only that changes, nothing is sent. The next change of the record gets it right.
* **Only Ash is heard.** Changes with SQL are not, and bulk actions only with `opts! { notify: true }`. Without a
  [relay](#several-servers), clients only hear of what happens in the process that they are connected to.
* A subscription remembers up to 10,000 records that the client knows. For those beyond that, `gone` is not sent.

## Signing in

The actor and tenant come from the `RequestScope` that a middleware of the application puts into the request which opens
the connection. They are never taken from a message.

**They stay the same until the connection ends.** Signing out, a session that expires, or a role that is stored in the
actor and taken away do not end it. Policies are checked for each read, so what they look up in the database is up to
date, but the actor itself is as old as the connection. `max_age` limits this: after it, the client has to connect
again, and goes through the middleware again. Set it as short as you need. `Realtime::close` ends the connections of
everybody, there is no way to end those of one user.

Browsers can not set headers for a WebSocket or an `EventSource`, so `Authorization` does not work there. Two ways do:

* **A cookie**, which the browser sends by itself. With `HttpOnly`, `Secure` and `SameSite=Lax` or `Strict`.
* **A ticket in the query**, for clients on other sites, or with tokens. The client gets it with a normal request that
  is signed in, and opens `wss://api.example.com/live/socket?ticket=..`. URLs end up in logs, so make it random, keep it
  for 30 seconds at most, and let it work only once:

```rust,ignore
async fn sign_in(State(tickets): State<Tickets>, mut request: Request, next: Next) -> Response {
    let query = request.uri().query().unwrap_or_default();
    let ticket = query.split('&').find_map(|parameter| parameter.strip_prefix("ticket="));
    // Removes it. Yields nothing when it is older than 30 seconds.
    if let Some(actor) = ticket.and_then(|ticket| tickets.take(ticket)) {
        request.set_actor(actor);
    }
    next.run(request).await
}
```

An `EventSource` uses the same URL again when it reconnects, with a ticket that does not work any more. Let the
middleware answer with 401 then, so that it gives up, get a new ticket, and make a new `EventSource`.

Without policies, a resource that is exposed is there for everybody. A policy like `authorize_if actor_present()` leads
to an error with the status 401, but one that only filters, like the one above, to a subscription without any events.
When only those who are signed in may connect at all, let the middleware answer with 401 itself.

### Pages of other sites

Browsers let every page open a WebSocket to any site, and send the cookies of the user along: CORS does not apply. A
foreign page could so act as the user (cross-site WebSocket hijacking). `ash-realtime` therefore compares the `Origin`
of the page with the `Host` of the request, and refuses with 403 when they differ. Requests without an `Origin` do not
come from a page, and are allowed.

* When the page is on another host, add it: `Options { origins: vec!["https://app.example.com".into()], .. }`. `"*"`
  allows all, which is only safe without cookies, with tickets for example.
* A reverse proxy has to pass on the `Host` that the browser has used, in nginx `proxy_set_header Host $http_host;`.
  `X-Forwarded-Host` is not looked at.

CORS does apply to `EventSource`. For pages on another host, put a CORS middleware in front of the router.

## Options

```rust,ignore
let realtime = Realtime::new(api).with_options(Options { max_age: Duration::from_secs(900), ..Options::default() });
```

| Option | Default | |
| --- | --- | --- |
| `max_subscriptions` | 50 | Subscriptions of one WebSocket. More are refused with `too_many_subscriptions`. |
| `max_calls` | 8 | Calls of one WebSocket at the same time. More are refused with `too_many_calls`. 0 turns calls off. |
| `max_message_size` | 64 KiB | Of a message from a client. A larger one ends the connection with 1009. Up to 4 times as much is read before. |
| `max_age` | 4 hours | Of a connection, also for SSE. See [signing in](#signing-in). |
| `keep_alive` | 30 seconds | How often to send a ping or a comment, and how long sending one message can take. |
| `origins` | none | Other origins that can open a WebSocket. See [above](#pages-of-other-sites). |

How many records and fields can be read, how deep filters can be, and how long an action can take is in
`ash_api::Limits`, with `Api::with_limits`. It applies here as well. The number of connections and the number of
requests for a time are not limited: this is for the proxy or a middleware. Note that a limit of concurrent requests in
a middleware only counts a WebSocket until it is open.

Each change is read once for every subscription to its resource, if the tenant is the same. With 1,000 subscriptions to
a resource, one change means up to 1,000 queries. Changes that come soon after each other share one.

## Slow clients

At most 32 messages wait for a client. Then its subscriptions wait too, and stop looking at what happens. That costs no
memory: the last 4,096 changes of the process are kept once for all. A subscription that falls further behind gets
`missed` instead of what it has missed, and goes on from there. So a client that is slow for a moment loses nothing, and
one that is slow for long knows it. The connection is only closed when a single message can not be sent for as long as
`keep_alive`. With SSE, the subscription waits in the same way, but the connection of a client that does not read at all
stays open until TCP gives up: the server does not ask for the next event, so `max_age` does not end it either. A proxy
with a timeout for sending does.

Calls count until their result is sent, and a client that sends more than it reads has to wait. A call that has started
runs to its end, also when the connection is closed.

## Shutting down

Without a graceful shutdown there is nothing to do. The graceful shutdown of axum waits for all responses, and one with
events only ends after `max_age`. `Realtime::close` ends all connections, and those that still come:

```rust,ignore
let stop = realtime.clone();
let signal = async move {
    let _ = tokio::signal::ctrl_c().await;
    stop.close().await;
};
axum::serve(listener, app).with_graceful_shutdown(signal).await?;
```

It waits until the clients have confirmed that, for 6 seconds at most. An SSE client that does not read can still hold
up axum itself, so put a `timeout` around the server if it must stop.

## Several servers

Without anything else, a client only hears of changes in the process that it is connected to. A relay carries them to
the others: `ash_api::set_relay` gets a message for each change, and each process gives the messages that arrive to
`ash_api::receive`. They only have the name of the resource and action, the primary key and the tenant. Those of the
process itself are recognized and left out.

This one uses `LISTEN` and `NOTIFY` of PostgreSQL, with the crate `tokio-postgres`. It is an example and not a part of
Ash:

```rust,ignore
use futures_util::stream::{StreamExt, poll_fn};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_postgres::{AsyncMessage, NoTls};

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Notify(mpsc::Sender<String>);
impl ash_api::Relay for Notify {
    /// Runs in the thread of the action, so it must not wait.
    fn send(&self, message: String) {
        if self.0.try_send(message).is_err() {
            eprintln!("other servers do not hear of a change, there are too many");
        }
    }
}

/// Call this once at the start.
fn start_relay(url: String) -> ash::Result<()> {
    let (sender, mut receiver) = mpsc::channel(10_000);
    ash_api::set_relay(Notify(sender))?;
    tokio::spawn(async move {
        loop {
            if let Err(error) = relay(&url, &mut receiver).await {
                eprintln!("the relay has lost its connection: {error}");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    Ok(())
}
async fn relay(url: &str, changes: &mut mpsc::Receiver<String>) -> Result<(), Error> {
    // A connection of its own. One of the pool would lose its LISTEN.
    let (client, mut connection) = tokio_postgres::connect(url, NoTls).await?;
    let (sender, mut arrived) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut messages = poll_fn(move |context| connection.poll_message(context));
        while let Some(Ok(message)) = messages.next().await {
            if let AsyncMessage::Notification(notification) = message {
                let _ = sender.send(notification.payload().to_owned());
            }
        }
    });
    client.batch_execute("LISTEN ash_changes").await?;
    // What the others did while there was no connection is lost, so clients have to know.
    ash_api::missed();
    loop {
        tokio::select! {
            Some(message) = changes.recv() => {
                client.execute("SELECT pg_notify('ash_changes', $1)", &[&message]).await?;
            }
            message = arrived.recv() => {
                let message = message.ok_or("the server has closed it")?;
                if let Err(error) = ash_api::receive(&message) {
                    eprintln!("not a change of this application: {error}");
                }
            }
        }
    }
}
```

* **A message of `NOTIFY` has to be shorter than 8000 bytes.** `pg_notify` fails with a longer one, and the other
  servers do not hear of the change. The messages here have about 200 bytes. Only a very long text as a primary key or
  tenant comes near that.
* `NOTIFY` keeps nothing. What is sent while a server is not connected is lost for its clients. `ash_api::missed` tells
  them so, with the event `missed`.
* `LISTEN` does not work through PgBouncer in transaction mode. Connect to PostgreSQL directly.
* All servers need the same resources. While a new version is rolled out, `receive` refuses what it does not know.
* A change arrives after its transaction is committed. When the servers read from a replica, it may not be there yet,
  and a client can get the old state.

## What is not supported

* Events from before the connection, and `Last-Event-ID`.
* Messages of the application that are not about records, such as chat rooms or who is online.
* Ending the connections of one user, and a limit for the number of connections.
* A token as the subprotocol of a WebSocket (`Sec-WebSocket-Protocol`).
* Aliases, arguments of calculations, and filters inside of `fields`.
* Arguments of the read action. A subscription uses the primary one, without input.
* Events when only a related record has changed.
