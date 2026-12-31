# Caching

`ash-cache` keeps the results of reads, so that the database is not asked again for what has not changed. It knows who
may see what, and which writes make a result old: both follow from the definitions of the resources.

* [A complete example](#a-complete-example)
* [Options](#options)
* [What is guaranteed](#what-is-guaranteed)
* [What is not cached](#what-is-not-cached)
* [Results of functions](#results-of-functions)
* [Several servers](#several-servers)

## A complete example

```rust
use ash::prelude::*;
use ash_cache::Cached;

resource! {
    pub Product, domain: Shop, data_layer: Ets, extensions: [Cached];

    cache {
        action :search, ttl: 300
        action :read, ttl: 60
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships { belongs_to :category, Category, public?: true }
    actions {
        defaults [:read, create: :*, update: :*]
        read :search {
            argument :category, :string
            filter expr(category.name == ^arg(:category))
        }
    }
}
resource! {
    pub Category, domain: Shop, data_layer: Ets, extensions: [Cached];
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read, create: :*, update: :*] }
}
domain! { pub Shop; resources { resource Product  resource Category } }
```

Nothing else changes: `ash::read` and all APIs use the cache by themselves. `Category` has the extension without a section.
Its reads are not kept, but the searches for products are read again when a category changes.

Ash Studio shows the cache in the stages of `search`, and on every action that ends what was kept.

## Options

Each `action` of the section `cache` is one read action:

| Option | |
| --- | --- |
| `ttl` | After how many seconds it is read again at the latest, from 1 to 86400. Required. |
| `max_size` | Results that need more bytes are not kept. 1 000 000 by default. |
| `sensitive?` | Whether results with `sensitive?` fields can be kept outside of the process, such as in Redis. `false` by default. |

**Choose the `ttl` for the changes that Ash does not see.** SQL of your own, other programs, triggers, and rows that the
database removes because of `on_delete: :delete` do not end anything. So the `ttl` is how old a result can be after such
a change. A minute is a good start, and five are enough for nearly everything: what is asked for often is kept anyway,
and what is asked for seldom does not need a cache. After your own SQL, call this:

```rust,ignore
ash_cache::forget_resource(Product);
```

In a transaction it waits for the commit.

## What is guaranteed

* **Nobody gets the records of somebody else.** A result is found by everything that decides it: the filter with the
  policies in it, order, page, fields, calculations, aggregates, tenant and `as_of`. Two actors only share a result when
  the policies lead to the same query for both. When a query uses other resources, it is also kept for each actor
  alone, because the actions of those can depend on the actor.
* **What was read before a write is not found after it.** This is true for all writes with Ash, also for bulk actions
  without notifications, and for all resources that the query uses in relationships, `exists` and aggregates. A write in
  a transaction counts when it is committed, and one that is rolled back does not. A write to a resource ends all
  results that use it, not only those with the changed record.
  There is one exception: a manual action that runs in bulk without `notify: true`. Call `forget_resource` after it.
* **Records come back as they were**, with the same types, metadata and fields that are not loaded.
* **One asks, the others wait.** When many threads of a process want the same at once, only one of them asks the
  database. The others wait for it, for 10 seconds at most.
* **Without the store, everything goes on.** Then the database is asked, there is an error in the log once a minute, and
  the store is tried again every 5 seconds. Writes that could not be told to the store are told later, and this
  process does not use what they have made old until then.

The after action hooks, checks of policies that look at the records, and calculations in memory run each time, also when
the records come from the cache. The total `count` of a page is always asked for. Relationships that are loaded are
reads of the other resource, and only use the cache if that one has an `action` for it.

## What is not cached

Whatever could be different the next time is read from the database. The log says once why:

```text
Shop.Product.on_sale is not always cached: it uses `now(..)`, whose result can change
```

* Filters, sorts and calculations with `now()`, `today()`, `ago(..)`, `from_now(..)`, `lazy(..)`, `fragment(..)` or functions of your
  own, and calculations that are not an `expr(..)`.
* Queries that use a manual relationship, or another resource whose read action has preparations. Only those that
  sort by attributes, like `prepare build(sort: [name: :asc])`, are known to be harmless.
* Reads in a transaction, with a lock, or of a temporal resource without `as_of`, and queries with combinations.
* Reads that Ash makes for itself, for example before an update.
* Results with values that can not be written to bytes, such as encrypted ones and files.

`Resource::verify` finds an `action` that can never be cached: a manual one, or one with `modify_query` or `transaction?:
true`, and tables with `private?: true`. Without a test that calls it, the log says so when the resource is first used.

The context of a query is a part of its key, except for `shared`, where the APIs put the address of the client and the
like. So a preparation that puts something new into the context each time makes the cache useless.

## Results of functions

`fetch` keeps anything that `serde` can write:

```rust,ignore
let rate: f64 = ash_cache::fetch("rate:USD", 600, || exchange.rate("USD"))?;
ash_cache::forget("rate:USD");
```

The first number is the time in seconds. The key has to say everything that the result depends on. **When it is not the same for everybody, put the user into the
key.** Errors are not kept, and only one thread of a process runs the function. In a transaction it always runs, since
nobody else may see yet what was written there. `forget` does not wait for the end of a transaction, so call it
afterwards. `fetch_value` is for an `ash::Value`, which does not lose its type then.

## Several servers

The results are in the [store](../crates/ash-store/src/lib.rs) of the process, which is its memory by default, with up
to 100 000 values. For large results, set one with fewer: `ash_store::set(ash_store::Memory::new(5_000))`. Each
server has its own then, and does not hear of the writes of the others until the `ttl` is over. With
[Redis](redis.md), they share the results, and a write on any server counts for all of them:

```rust,ignore
ash_store::set(ash_redis::Redis::connect(&url)?.prefix("shop:"));
```

* **All resources that a cached read uses need `extensions: [Cached]` then**, also those without a section. A program that
  only writes, such as a worker, tells the others because of it. A read that uses a resource without it is not
  cached, and the log says which one it is.
* **All programs that write need the same store**, with the same prefix.
* When several servers want the same new result at once, each asks the database once.
* When reads go to a replica of the database, a result can be as old as the replica was, for as long as the `ttl`.
* When a server dies between its commit and the message to the store, the others find out after the `ttl`.
* Two versions of a program do not use the results of each other when a resource has changed.
