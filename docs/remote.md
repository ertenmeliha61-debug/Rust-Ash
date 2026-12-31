# Calling other systems

`ash-remote` calls other systems over HTTP: payment providers, chat, storage, the API of a partner. It waits for a limited
time, tries again when that is safe, and leaves a system alone for a while when it does not work.

```rust,no_run
use ash::prelude::*;
use ash_remote::{Answer, Remote};
use serde_json::json;
use std::sync::LazyLock;
use std::time::Duration;

static PAYMENTS: LazyLock<Remote> = LazyLock::new(|| {
    Remote::new("payments", "https://api.example.com/v1").timeout(Duration::from_secs(5)).retries(2)
});

fn charge(order: &str, amount: i64) -> ash::Result<String> {
    let key = std::env::var("PAYMENTS_KEY").unwrap_or_default();
    let call = PAYMENTS.post("/charges").bearer(&key).idempotency_key(order);
    match call.json(&json!({"amount": amount}))?.send() {
        Ok(answer) => Ok(answer.json()?["id"].as_str().unwrap_or_default().to_owned()),
        Err(error) if Answer::of(&error).is_some_and(|answer| answer.status() == 402) => {
            Err(AshError::invalid_argument("card", "was declined"))
        }
        Err(error) => Err(error),
    }
}
```

Make one `Remote` for each system and keep it: it holds the connections, and counts the failures.

All calls block. An action can call them directly. In async code, use `tokio::task::spawn_blocking`, see
[Ash and async](async.md).

## A call

`get`, `post`, `put`, `patch`, `delete` and `head` take a path, which is added to the address of the remote. Use
`ash_remote::encode` for the parts of a path that come from others: `format!("/users/{}", encode(name))`.

| | |
| --- | --- |
| `header`, `bearer`, `basic` | Headers |
| `query(name, value)` | A parameter of the query, which is encoded |
| `json(&value)?`, `form(pairs)`, `bytes(type, bytes)` | What is sent |
| `stream(type, length, \|\| File::open(..))` | Sends something large. It is opened again for each try |
| `idempotency_key(key)`, `repeatable()` | The call can be tried again |
| `timeout(time)` | Another time than the one of the remote |
| `any_status()` | Every answer is `Ok`, whatever its status is |
| `send()?` | An `Answer`: `status()`, `header(name)`, `json()`, `json_as::<T>()`, `text()`, `bytes()` |
| `open()?` | A `Download`, which implements `Read`, for large answers |

## Options of a remote

| | Default | |
| --- | --- | --- |
| `timeout` | 10 seconds | For the whole call, with all retries |
| `connect_timeout` | 5 seconds | Until there is a connection |
| `retries` | 0 | After connection errors, 429, 502, 503 and 504. The pauses grow, and `Retry-After` is respected as long as the `timeout` allows |
| `max_size` | 10 MB | Of an answer, after it was unpacked |
| `pause_after(failures, pause)` | 5, 30 seconds | After so many failed calls in a row, all calls fail at once until the pause is over. Then one is made, and decides |
| `redirects` | 0 | How many are followed |
| `public_only` | no | Refuses this computer and the networks around it |

Only GET, HEAD, PUT and DELETE are tried again, and other calls that have an `Idempotency-Key` or are marked as
`repeatable()`. Nobody knows whether another POST that got no answer has done something.

## Errors

Only a status from 200 to 299 is `Ok`.

* No connection, no answer in time, 429 and all from 500 are `AshError::unavailable`. APIs answer with 503.
* Any other status is an error of class unknown. `Answer::of(&error)` gives the answer, with its status and content.
* Errors, and what `Debug` shows, never contain addresses, headers or contents, since all of them can be secrets.

## Addresses from users

A user who can choose an address could choose one inside of your network. For webhooks, imports and the like, use

```rust
# use ash_remote::Remote;
let hooks = Remote::anywhere("webhooks");
let error = hooks.post("http://169.254.169.254/latest").send().unwrap_err();
assert!(error.to_string().contains("has to be public"));
```

Every call then has a whole address. The address that the name leads to is checked when the connection is made, so a name
that leads somewhere else the next time does not help an attacker. Redirects are checked in the same way. There is no pause
for all when one of these systems fails. `Remote::new(..).public_only()` does the same check for one system.

## Tests

`Remote::fake` answers all calls of the remotes with a name, without a network, until it is dropped:

```rust
# use ash_remote::{Answer, Remote};
# use serde_json::json;
# fn main() -> ash::Result<()> {
let bank = Remote::fake("payments", |asked| match asked.path() {
    "/v1/charges" => Answer::new(201).with_json(&json!({"id": "ch_1"})),
    _ => Answer::new(404),
});
let payments = Remote::new("payments", "https://api.example.com/v1");
payments.post("/charges").json(&json!({"amount": 5}))?.send()?;
assert_eq!(bank.asked()[0].json()["amount"], 5);
# Ok(())
# }
```

Tests that run at the same time in one process need different names.

## What is not supported

* HTTP/2, WebSocket, cookies and forms with files.
* Certificates of your own: only the usual certificate authorities are trusted.
* A count of failures that several servers share. Each process has its own.
