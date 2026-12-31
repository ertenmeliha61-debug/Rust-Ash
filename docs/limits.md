# Limits and locks

`ash-limits` says how often an action may run, and which actions run only once at a time. Both hold for all servers of
an application, and however the action is called: over REST, GraphQL, MCP or a WebSocket, from a job, or from other code.

* [A complete example](#a-complete-example)
* [Limits](#limits)
* [Locks](#locks)
* [In other code](#in-other-code)
* [What is guaranteed](#what-is-guaranteed)
* [Policies and updates](#policies-and-updates)
* [What is not supported](#what-is-not-supported)

## A complete example

```rust,no_run
use ash::prelude::*;
use ash_limits::Limited;

resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [Limited];

    limits {
        limit :place, to: 10, per: 60, by: :actor
        limit :search, to: 100, per: 60, by: :client_ip
        lock :close_month, for: 600
        lock :import, by: :supplier, wait: 5
    }
    attributes {
        uuid_primary_key :id
        attribute :item, :string, public?: true
    }
    actions {
        create :place { accept [:item] }
        read :search { argument :term, :string }
        action :close_month { run |_input, _context| Ok(()) }
        action :import { argument :supplier, :string  run |_input, _context| Ok(()) }
    }
}
domain! { pub Shop; resources { resource Order } }

fn main() -> ash::Result<()> {
    // With several servers, they need a store that they share, see the crate ash-redis.
    Shop::domain().verify()?;
    Ok(())
}
```

A call that is refused fails with `AshError::too_many_requests`. All interfaces answer with the status 429, the code
`too_many_requests`, and the header `Retry-After` or its counterpart. Ash Studio shows limits and locks in front of
everything else that an action does.

## Limits

| Option | Meaning |
| --- | --- |
| `to` | How many calls. Required. |
| `per` | In how many seconds. Required. |
| `by` | Who is counted on their own. Everybody together by default. |

`by` is one of these, or a list, which counts each combination:

* `:actor`: the user. Without one, it is `:client_ip`. An actor is known by its primary key, or its `id` when it is a map.
* `:client_ip`: `context[:shared][:client_ip]`, which [`ash-server`](server.md) fills in. IPv6 addresses count as one when
  their first 64 bits are the same, since a customer has all of these. When the address is unknown, all such calls are
  counted together.
* `:tenant`
* the name of an argument or attribute. `limit :sign_in, to: 5, per: 300, by: :email` stops people who guess passwords.
* `:everybody`, the same as no `by`

An action can have several limits. The first one that is reached refuses the call.

## Locks

| Option | Meaning |
| --- | --- |
| `by` | Arguments or attributes, `:tenant`, `:actor` or `:client_ip`. Calls with different values run at the same time. |
| `wait` | How many seconds to wait for the lock before the call is refused. 0 by default. This blocks a thread. |
| `for` | How many seconds the lock stays when the server that has it dies. 60 by default. |

The lock is taken before the transaction begins and released after it was committed, so whoever comes next sees all
changes. It is renewed while the action runs, however long that is, and released after an error or a panic as well.

## In other code

```rust,no_run
use std::time::Duration;

fn send_newsletter() -> ash::Result<()> {
    ash_limits::check("newsletter", 3, Duration::from_secs(3600))?;
    ash_limits::with_lock("newsletter", Duration::from_secs(60), || {
        // Only one at a time.
        Ok(())
    })
}
```

`Lock::take(name, time, wait)` waits for the lock, and releases it when it is dropped.

## What is guaranteed

* What counts is a call whose input is valid and that policies allow. It is counted before the transaction begins, and
  before every hook of the action. Calls that are refused do not count.
* `to: 1` is exact. Otherwise the calls of the last period count in proportion to how much of it is still in the last
  `per` seconds, as if they were spread evenly. In the worst case that is a few calls more or less.
* When the store does not work, a limit lets calls through and logs an error. A lock refuses with
  `AshError::unavailable`, status 503.
* A lock is lost when the store loses its data, or when a server stands still for longer than `for` and then goes on. It
  is no replacement for a constraint of the database.
* Names are in the store as they are, and the values of `by` only as a hash.

## Policies and updates

Limits and locks are hooks around the transaction. This has some consequences:

* An update or destroy with a limit or lock does not become a single atomic statement, `require_atomic?` is off. When it
  depends on what the record has now, lock it with `change get_and_lock_for_update()`, or with `lock :update, by: :id` for
  every action that changes it.
* Bulk actions run it one by one, and each record counts. A bulk update needs the strategy `:stream`; one that can only be
  atomic is refused.
* A policy of a create that is a filter, like `authorize_if expr(owner_id == ^actor(:id))`, needs the option
  `allow_post_action_authorization? true` in the action.
* A policy of an update with `access_type :runtime` can not be used together with them.
* When the action is called in a transaction of another action, the lock ends before that transaction does. Ash logs a
  warning about that. Put the lock on the outer action.

## What is not supported

* `ash::count` and other aggregates do not run the read action, so they do not count. A stream counts for each batch that
  it reads. Loading a relationship is a call of the read action that it uses, so use an action of its own for a limit
  in place of the primary one.
* An action that calls itself can not take its own lock twice.
* Limits that differ between users, such as for paying customers. Use `ash_limits::check` in a `before_action` hook.
