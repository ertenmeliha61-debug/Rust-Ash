# Running a server

`ash-server` has what a backend needs in production and what is the same in all of them: settings from files and the
environment, health checks, metrics, a log of requests, protection, and a shutdown that does not break anything off. It
goes around any axum 0.8 router.

* [A complete program](#a-complete-program)
* [Settings](#settings)
* [The section `[server]`](#the-section-server)
* [Behind a proxy](#behind-a-proxy)
* [Pages of other sites](#pages-of-other-sites)
* [Idempotency](#idempotency)
* [Health](#health), [metrics](#metrics) and [traces](#traces)
* [Shutting down](#shutting-down)
* [What is not supported](#what-is-not-supported)

## A complete program

```rust,no_run
use ash_server::{Server, Settings};
use axum::{Router, routing::get};

#[derive(serde::Deserialize)]
struct Mail {
    from: String,
    port: u16,
}

#[tokio::main]
async fn main() -> Result<(), ash_server::Error> {
    let settings = Settings::load()?;
    let mail: Mail = settings.section("mail")?;
    let workers: usize = settings.get_or("jobs.workers", 4)?;
    println!("{} {} {workers}", mail.from, mail.port);

    let router = Router::new().route("/", get(|| async { "Hello" }));
    Server::new(&settings)
        .check("disk", || Ok(std::fs::metadata("/data").map(drop)?))
        .on_shutdown(|| println!("bye"))
        .router(router)
        .run()
        .await
}
```

```toml
# config/default.toml
env_prefix = "SHOP"

[mail]
from = "shop@example.com"
port = 465

[server]
address = "0.0.0.0:3000"
trusted_proxies = ["10.0.0.0/8"]
```

Put the middleware that finds out who is signed in on the router, not around the server: `Router::layer` before
`Server::router`.

## Settings

Later ones replace earlier ones. Tables are merged, everything else is replaced as a whole.

1. `config/default.toml`
2. `config/{environment}.toml`. The environment is the variable `APP_ENV`, or `development`. When `APP_ENV` is set, the file
   has to be there.
3. `config/local.toml`, for one computer. Do not commit it. It is not read when the environment is `test`.
4. Variables: `SHOP__DATABASE__URL` is `database.url`. What they begin with is `env_prefix`, or `APP`.

`${NAME}` in a text of a file is replaced by the variable `NAME`, which has to be set. Variables are text, so a text is
fine where a number or `true` is needed, and `a, b` where a list of texts is.

Errors name the key and the file or variable, such as `` `mail.port` in config/production.toml has to be u16 ``, but never
the value. `{settings:?}` hides values whose name or form looks like a secret. `SettingsFrom` reads another directory,
and `Settings::from_toml` a text, for tests.

## The section `[server]`

| Setting | Default | Meaning |
| --- | --- | --- |
| `address` | `127.0.0.1:3000` | Where it listens |
| `trusted_proxies` | none | Addresses and networks, see [below](#behind-a-proxy) |
| `forwarded_header` | `x-forwarded-for` | Or `forwarded` |
| `request_log` | `true` | One line for each request through the logger of Ash: method, path without the query, status, time, address, id. A part of a path whose name has `token`, `secret`, `password`, `code` or `signature` is left out. |
| `max_body` | 2 MiB | For handlers that read the whole body. 0 is no limit. A route can have its own `DefaultBodyLimit`. |
| `timeout` | 60 | Seconds until the answer begins, then it is 504. 0 is no limit. Streams of events and WebSockets go on. |
| `rate_limit` | 0 | Requests per minute for each address, then it is 429. 0 is no limit. Set `trusted_proxies` first, or everybody has the address of the proxy. |
| `origins`, `credentials` | none, `false` | [Other sites](#pages-of-other-sites) whose pages may use this one, and whether with cookies |
| `check_site`, `other_sites` | `true`, none | The protection against all other sites, and the paths without it |
| `security_headers` | `true` | `X-Content-Type-Options`, `X-Frame-Options: SAMEORIGIN` and `Referrer-Policy` |
| `content_security_policy`, `without_policy` | none | A policy, and the paths without it. Ash Studio needs to be one of these. |
| `https_only` | 0 | Seconds for `Strict-Transport-Security`. 0 leaves it out. |
| `idempotency`, `idempotency_max_size` | `true`, 1 MiB | See [below](#idempotency) |
| `session_cookie` | none | The cookie that says who it is |
| `health`, `health_cache` | `true`, 2 | See [Health](#health) |
| `metrics_address`, `metrics_token` | none | See [Metrics](#metrics) |
| `traces_url`, `service_name` | none, `ash` | See [Traces](#traces) |
| `shutdown_delay`, `shutdown_timeout` | 0, 30 | See [Shutting down](#shutting-down) |

A name that is not in this table is an error when the server starts.

Headers that a handler has set itself stay as they are. A panic is an answer with status 500, and its text is only in the
log. Every answer has an `x-request-id`. Actions find it as `context[:shared][:request_id]`, and the address of the client as
`context[:shared][:client_ip]`.

## Behind a proxy

Anybody can send `X-Forwarded-For` and `X-Request-Id`, so they only count when the connection comes from one of the
`trusted_proxies`. The address is then the last one in the header that is not one of them itself. The server only looks at
the header in `forwarded_header`, because a proxy passes on the other one as the client has sent it.

## Pages of other sites

A page of another site can make a browser send a request, with the cookies of the user. For all methods but `GET`, `HEAD`
and `OPTIONS` the server therefore refuses requests that say they come from elsewhere, in `Sec-Fetch-Site` or in `Origin`,
with status 403. Programs that are no browser send neither, and are not affected.

`origins` are the exceptions, such as `https://app.example.com`. They also get the CORS headers, so that their pages can
read answers, and with `credentials = true` send cookies. `*` lets every page read answers without cookies, and does not
turn the protection off. Some sign-in and payment services send the user back with a `POST` from their page: put these paths
into `other_sites`, and check there what was sent.

## Idempotency

A client that does not know whether its request has arrived sends it again. With the header `Idempotency-Key` and a value
that it makes up for each request, `POST`, `PUT`, `PATCH` and `DELETE` then run only once:

| The same key again | Answer |
| --- | --- |
| after the first one has ended | the same answer, with `Idempotency-Replayed: true` |
| while the first one runs | 409 `still_running` |
| with another path or body | 422 `idempotency_key_reused` |

* Answers are kept for 24 hours in the store, without `Set-Cookie`. Not kept are answers with status 429 or from 500, those
  with `Cache-Control: no-store`, streams, and those above `idempotency_max_size`: the same request then runs again.
* A key belongs to whoever sends it: the headers `Authorization` and `x-api-key` and the cookies, or the address without them. When other
  cookies change all the time, name the one of the session in `session_cookie`.
* A request with a key runs to its end when the client goes away or the time is over, and its answer is there for the
  next try.
* When the server dies in the middle of it, the same request can run again after 30 seconds. When the store does not
  work, requests with a key are refused with 503.

## Health

* `/health/live` is always 200. When it does not answer, restart the server.
* `/health/ready` is 200 when all checks work, and 503 otherwise or while the server stops. The checks are the store, and
  those added with `.check(name, function)`. They have 5 seconds together, and their results are kept for `health_cache`
  seconds. The answer has their names and `ok` or `failed`. The reasons are in the log.

These do not appear in the log of requests and in metrics.

## Metrics

`/metrics` has the text format of Prometheus. It only exists with `metrics_address`, where a server of its own listens, or
with `metrics_token`, which has to be sent as `Authorization: Bearer ..`. With both, the separate one needs the token.

| Name | Labels |
| --- | --- |
| `http_requests_total` | `method`, `route`, `status` |
| `http_request_duration_seconds` | `method`, `route`; a histogram until the answer began |
| `ash_action_duration_seconds` | `resource`, `action`, `ok`; a histogram, also for actions that other actions call |
| `ash_jobs` | `resource`, `action`, `trigger`, `state`, when there is a job queue |

`route` is the one of the router, like `/orders/{id}`, and `unknown` for paths that do not exist. Change settings with
`ash::config::update` and not with `ash::config::set` once there is a server, or the actions are not measured.

## Traces

With `traces_url = "http://127.0.0.1:4318"`, the spans of all actions of the process go to a collector of OpenTelemetry, as
OTLP over HTTP with JSON: actions, the actions that they call, their hooks, transactions and policies, with the name of an
error. Values, actors and tenants are not part of it. The collector has to be reachable without TLS, so it usually runs on
the same machine. Spans are sent every second, and are lost when the collector does not answer.

The request itself has no span, and actions do not know which trace a client has begun.

## Shutting down

On `SIGTERM` or ctrl-c, `/health/ready` becomes 503. After `shutdown_delay` seconds no new connections are accepted. Behind a
load balancer, this has to be longer than it takes to notice. Open requests then have `shutdown_timeout` seconds to end.
At last, the functions run that were added with `.on_shutdown(..)`, one after the other. Stop job queues there.

## What is not supported

* TLS, compression, and limits for clients that send their headers slowly. That is what the proxy in front is for.
* An action that has begun does not stop at the `timeout`. Give it a `timeout` of its own.
* A handler that reads the body as a stream has to limit it itself.
