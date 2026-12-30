# Async programs

The API of Ash is synchronous: a call blocks its thread until it is done. In a program with tokio, make the calls in a
thread for blocking code, with `tokio::task::spawn_blocking(|| ...).await`. This includes `Repo::connect` and the
migrations. [Without it](#what-happens-without-it), calls that need PostgreSQL panic, and all others hold up the
program.

## A complete program

```rust,no_run
use ash::prelude::*;
use ash_postgres::{Postgres, Repo, migrations::Migrator};
use tokio::task::spawn_blocking;

resource! {
    pub Post, domain: Blog, data_layer: Postgres;
    postgres { table "posts" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
    }
    actions { defaults [:read, create: :*] }
}
domain! { pub Blog; resources { resource Post } }

type Error = Box<dyn std::error::Error + Send + Sync>;

async fn publish(title: String) -> Result<Record, Error> {
    let post = spawn_blocking(move || ash::create_input(Post, map! { title: title }, ())).await??;
    Ok(post)
}
async fn titles() -> Result<Vec<String>, Error> {
    let posts = spawn_blocking(|| ash::read(Query::new(Post).sort("title"), ())).await??;
    Ok(posts.into_records().iter().map(|post| post["title"].to_string()).collect())
}

fn main() -> Result<(), Error> {
    // Before the runtime starts, everything can block.
    Repo::connect("postgres://localhost/blog")?.start();
    Migrator::new("migrations").run()?;

    tokio::runtime::Runtime::new()?.block_on(async {
        let post = publish("Hello".to_owned()).await?;
        println!("{} is one of {:?}", post["title"], titles().await?);
        Ok(())
    })
}
```

* The first `?` is for the `JoinError` of tokio: the closure has panicked, or the runtime is shutting down. The second
  one is for the `AshError` of the call.
* The closure can outlive the function, so it has to own what it uses: `move`, and `clone()` where that is not enough.
* Records and values are plain data. Use them in async code as you like.

The body of `#[tokio::main]` is async code as well. There, connecting needs `spawn_blocking` too:

```rust,no_run
use ash_postgres::{Repo, migrations::Migrator};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tokio::task::spawn_blocking(|| {
        Repo::connect("postgres://localhost/blog")?.start();
        Migrator::new("migrations").run()
    })
    .await??;
    // The rest of the program.
    Ok(())
}
```

## What happens without it

| Data layer | A call directly in async code |
| --- | --- |
| `Postgres` | It panics before the database is used. This ends the task, whose `JoinHandle` returns the panic as a `JoinError`, or the program when it is in `main`. No connection is lost |
| `Ets`, `Mnesia`, `Simple` | It works, but the thread does nothing else until the call and its hooks are done. All tasks that tokio runs on this thread wait. With the runtime `current_thread`, these are all tasks |

The panic says:

```text
Ash was called from async code. Its calls block the thread, which async code can not do. Run them in a thread that can
wait: `tokio::task::spawn_blocking(|| ...).await`. See `docs/async.md`, or "Async programs" in the documentation of the
crate `ash_postgres`
```

Before that, tokio prints a message of its own: "Cannot start a runtime from within a runtime. This happens because a
function (like `block_on`) attempted to block the current thread while the thread is being used to drive asynchronous
tasks." With `panic = "abort"`, this is the only one.

Do not rely on the panic to find such calls. It does not come when Ash happens to wait for a thread of its own, as for a
read with a `timeout`, nor when a pool is built for `Repo::new`, nor in other runtimes than the one of tokio. These
calls block the thread, like the ones in memory.

## One closure for what belongs together

Put all calls that follow each other into one closure, not each into its own. A transaction has to be in one closure:
the body of `ash::transact` is a normal function, so there can be no `.await` in it.

```rust,no_run
use ash::prelude::*;
use ash_postgres::Postgres;

resource! {
    pub Account, domain: Bank, data_layer: Postgres;
    postgres { table "accounts" }
    attributes {
        uuid_primary_key :id
        attribute :balance, :integer, public?: true, allow_nil?: false, default: 0
    }
    actions {
        defaults [:read, create: :*]
        update :deposit {
            accept []
            argument :amount, :integer, allow_nil?: false
            change atomic_update(:balance, expr(balance + ^arg(:amount)))
        }
    }
}
domain! { pub Bank; resources { resource Account } }

type Error = Box<dyn std::error::Error + Send + Sync>;

pub async fn transfer(from: String, to: String, amount: i64, user: Record) -> Result<(), Error> {
    let transfer = move || {
        ash::transact(&[Account::resource()], || {
            for (id, amount) in [(&from, -amount), (&to, amount)] {
                let account = ash::get(Account, id.as_str(), opts! { actor: &user })?;
                let options = opts! { action: "deposit", actor: &user };
                ash::update_input(&account, map! { amount: amount }, options)?;
            }
            Ok(())
        })
    };
    tokio::task::spawn_blocking(transfer).await??;
    Ok(())
}
```

* The actor and the tenant are options of each call, so hand them to the closure.
* Building a `Changeset` or `Query` for an action already runs its changes, validations or preparations. `ash::stream`
  and `bulk_create_stream` do their work while somebody iterates over them. Do both in the closure as well.

Ash keeps its state per thread. Helper threads of Ash inherit it, but a closure in `spawn_blocking` does not:

* A transaction that is open. A `spawn_blocking` inside of `ash::transact` or a hook does not belong to it: it does not
  see what was written, uses another connection, and what it writes stays after a rollback. Use `ash::process::spawn` or
  `run_all` for threads that belong to the transaction.
* The `timeout` of the action around it, and the current span of a tracer.
* The values of `ash::process::put`. What a closure puts there stays in the thread, and tokio uses the thread again for
  something else. So put such values at the start of the closure, and `ash::process::delete` them at its end, or use the
  option `context` of the call. For the same reason, do not install `ash::process::capture` in a thread of tokio.
* The records of a table with `ets { private? true }`. Each thread of tokio has its own, so a test that uses one has to
  do everything in one closure.

## Async code inside of Ash

Hooks, changes, validations and manual actions are normal functions. When one of them needs an async library, let it
wait with `block_on` of a `Handle` to the runtime. Store this when the program starts:

```rust
use ash::prelude::*;
use std::sync::OnceLock;
use tokio::runtime::Handle;

static RUNTIME: OnceLock<Handle> = OnceLock::new();

async fn send_welcome(email: String) {
    // Here is what needs an async library.
    println!("Welcome, {email}");
}

resource! {
    pub User, domain: Accounts, data_layer: Ets;
    attributes {
        uuid_primary_key :id
        attribute :email, :string, public?: true, allow_nil?: false
    }
    actions {
        defaults [:read]
        create :register {
            accept [:email]
            change after_transaction(|_, result, _| {
                if let Ok(user) = &result {
                    let runtime = RUNTIME.get().expect("`main` stores the runtime");
                    runtime.block_on(send_welcome(user["email"].to_string()));
                }
                result
            })
        }
    }
}
domain! { pub Accounts; resources { resource User } }

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    RUNTIME.set(Handle::current()).expect("the runtime is stored once");
    let register = || {
        let options = opts! { action: "register" };
        ash::create_input(User, map! { email: "ada@example.com" }, options)
    };
    let user = tokio::task::spawn_blocking(register).await??;
    assert_eq!(user["email"], "ada@example.com".into());
    Ok(())
}
```

* Do not use `Handle::current()` or `tokio::spawn` in the hook itself. They work in the thread of `spawn_blocking`, but
  Ash runs some things in threads of its own, where they panic: reads with a `timeout`, several relationships or
  calculations that are loaded at the same time, and bulk actions with `max_concurrency`. The stored `Handle` works
  everywhere.
* `block_on` panics when the action itself was called directly in async code, also with data in memory.
* `runtime.spawn(..)` starts something without waiting for it.
* Hooks such as `before_action` and `after_action` run inside of the transaction of a write, which keeps its connection
  and its locks while they wait. Use `before_transaction` and `after_transaction` for what takes long.
* The future that `block_on` runs is async code again. A call of Ash in there panics, and one in `spawn_blocking` does
  not belong to the transaction. It can even wait for a lock that the transaction holds, which then never ends without a
  `timeout`. Get the result out of `block_on` first, and call Ash after it.

## Limits

* **A call that has started runs to its end.** When the future is dropped, because a client has disconnected or by
  `tokio::time::timeout`, only the waiting ends. What the call writes stays. So give it a `timeout` in milliseconds:
  `opts! { timeout: 5_000 }`, or `execution { timeout 5_000 }` for all actions of a domain. PostgreSQL then ends the
  statement, and the transaction is rolled back. The timeout is about the action itself, not about the relationships
  that it loads, nor `ash::count` and `ash::exists`. Inside of `ash::transact` it is ignored: use `ash::transact_with`,
  which has the option as well.
* **The connections are the limit, not the tasks.** `Repo::connect` opens up to 10. All other calls wait, for 30 seconds
  at most, and then fail with "could not get a connection to PostgreSQL: timed out waiting for connection". Set
  `max_size` and `connection_timeout` for a [pool of your own](postgres.md#connections). A `timeout` includes this wait.
  One call can use several connections, when it loads several relationships at the same time: `max_concurrency` limits
  that.
* **Threads.** Tokio starts up to 512 threads for blocking code (`max_blocking_threads`), and more closures wait for one
  of them. When the runtime is dropped, it waits for the closures that still run. `Runtime::shutdown_timeout` limits
  that.

`tokio::task::block_in_place(|| ...)` is an alternative that runs the closure in the current thread, so that it can
borrow, and moves the other tasks to another thread. It only works in the multi-threaded runtime, and panics with
`current_thread`, which `#[tokio::test]` uses by default. Whatever else the same task does, as in `join!` or `select!`,
has to wait. Use `spawn_blocking` unless borrowing matters.

## Why it is synchronous

Actions call hooks, changes, policies and data layers, and these call actions, all as normal functions like in Elixir.
An async API would have to make each of them async, also in programs that do not need it. There is no async API.
