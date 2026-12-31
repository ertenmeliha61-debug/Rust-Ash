# Redis

One server can keep its caches, limits, locks and sessions in its memory. Several servers have to share them.
`ash-redis` keeps them in Redis, and also carries the changes of records from server to server, for
[clients that listen](realtime.md).

```rust,no_run
use ash_redis::Redis;
use ash_store::Store;

fn main() -> ash::Result<()> {
    let url = std::env::var("REDIS_URL").expect("REDIS_URL is set");
    let redis = Redis::connect(&url)?.prefix("shop:");
    redis.check()?; // Only if the application can not start without it.
    redis.relay_changes()?; // Only with `ash-realtime`.
    ash_store::set(redis);
    // Start the server here.
    Ok(())
}
```

Do this before anything else runs. `ash-cache`, `ash-limits` and everything else that uses `ash_store::get()` need no
other change.

## Options

* **The URL** is `redis://user:password@host:6379/0`, where the last number is the database. With `rediss://` the
  connection uses TLS, with the certificate authorities that browsers trust. Errors and `Debug` name the server, but never
  the user or password.
* **`prefix`** is what all keys begin with. Give each application its own when they share a server, and the
  same one to all servers of an application.
* **`connect_with(url, 50)`** sets how many connections there can be, which is 16 otherwise. They are opened when they
  are needed. A call that gets none within 3 seconds is an error, and so is an answer that takes longer.

`connect` does not wait for the server. A wrong URL is an error at once, a server that can not be reached is one with the first
call. The connections come back by themselves.

All calls block. In async code, use them in `spawn_blocking`, like [all of Ash](async.md).

## What is guaranteed

* Each call is atomic, for all servers: `put_new` only succeeds for one of them, and `add` never loses a number.
* `remove_all` only removes the keys with the prefix that it was given. It never empties the database.
* What is done twice without harm is tried again when a connection turns out to be closed. All else is an error then,
  because nobody knows whether it has happened.

**Redis can forget.** It loses its latest writes in a crash, and all of them if it does not save to disk. Results of a cache
are only read again. A lock or a session is gone, so keep in the database what must not be lost. Set
`maxmemory-policy` to `volatile-ttl`, `volatile-lru` or `noeviction`: with an `allkeys` policy, locks and limits can
disappear when the memory is full.

## Changes of other servers

`relay_changes` sends a message for each change of a resource with the extension `Expose`, and gives those of other
servers to `ash-realtime`. The messages have the name of the resource and action, the primary key and the tenant, but
nothing else of the record. Two threads do this, so no action waits for Redis.

Redis keeps no messages. When a connection was lost, or too many changes were waiting, clients get the event `missed`, and
know that they have to look again. All servers need the same prefix, and the same resources: a message about one that a
server does not know is ignored, with a warning.

It can be called once in a process, and not together with another relay.

## What is not supported

Redis Cluster and Sentinel, certificates of clients, and certificate authorities of your own. Redis has to be version 6
or later, and the tests run with version 8. Valkey speaks the same protocol, but was not tested.
