# Ash for Rust

A port of the [Ash Framework](https://github.com/ash-project/ash) (version 3.43.2, Elixir) to Rust.

Describe your domain once, as *resources* with attributes, relationships and actions, and get the rest
from it: validated input, filtering, sorting, pagination, calculations, aggregates, authorization, bulk
actions, notifications, code interfaces and more.

```rust
use ash::prelude::*;

resource! {
    pub Ticket, domain: Support, data_layer: Ets;

    attributes {
        uuid_primary_key :id
        attribute :subject, :string { allow_nil? false  public? true }
        attribute :status, :atom { constraints [one_of: [:open, :closed]]  default :open  public? true }
    }
    actions {
        defaults [:read]
        create :open { accept [:subject] }
        update :close {
            accept []
            validate attribute_does_not_equal(:status, :closed) { message "is already closed" }
            change set_attribute(:status, :closed)
        }
    }
}

domain! {
    pub Support;
    resources {
        resource Ticket {
            define :open_ticket, action: :open, args: [:subject], type: :create
            define :close_ticket, action: :close, type: :update
        }
    }
}

fn main() -> ash::Result<()> {
    let ticket = Support::open_ticket("My mouse won't click!", (), ())?;
    Support::close_ticket(&ticket, (), ())?;

    let closed = Ticket::query().filter(expr!(status == :closed and contains(subject, "mouse")));
    assert_eq!(ash::count(closed, ())?, 1);
    Ok(())
}
```

`cargo run --example helpdesk` adds relationships, aggregates and policies; `cargo run --example checkout`
shows a reactor, a saga that undoes its steps when a later one fails.

## Start a project

The crates are not published (the name `ash` on crates.io belongs to the Vulkan bindings), so depend on
them by path or git. The command line tool does that for you:

```sh
cargo install --path crates/cargo-ash
cargo new helpdesk && cd helpdesk
cargo ash install
cargo ash gen resource support::Ticket --default-actions read,create \
    --uuid-primary-key id --attribute subject:string:required:public --timestamps --yes
```

## What is in it

| Crate | |
| --- | --- |
| `crates/ash` | the framework |
| `crates/ash-macros` | `resource!`, `domain!`, `expr!`, `reactor!` and the other macros, used through `ash` |
| `crates/reactor` | the saga orchestrator behind `reactor!`, usable on its own |
| `crates/ash-sat` | boolean expressions and a SAT solver, used by policies and filters |
| `crates/ash-postgres` | the data layer for PostgreSQL, with migrations |
| `crates/ash-rest`, `crates/ash-graphql`, `crates/ash-realtime`, `crates/ash-mcp` | web interfaces, on top of `crates/ash-api` |
| `crates/cargo-ash` | `cargo ash`: generators and project tasks |

* [The DSL](docs/dsl.md), and how it differs from the one in Elixir
* [Porting guide](docs/porting.md): how concepts map to Rust, every intended difference in behaviour, and
  what was left out on purpose
* [PostgreSQL](docs/postgres.md): how to connect, what is supported, and how it differs from the data layers in memory.
  Its [migrations](docs/migrations.md)
* [Async programs](docs/async.md): how to use Ash with tokio
* [Web interfaces](docs/web.md): [REST with OpenAPI](docs/rest.md), [GraphQL](docs/graphql.md),
  [WebSocket and server-sent events](docs/realtime.md), and [MCP](docs/mcp.md) for AI models
* [API map](docs/api-map.md): where every public module and function of Ash for Elixir is
* [Writing extensions](docs/extensions.md)
* [Command line](docs/cli.md)
* [Benchmarks](docs/benchmarks.md)
* `cargo doc --open` for the API. The [guides of Ash](https://hexdocs.pm/ash) apply as well.

Data is stored by data layers. Like Ash itself, `crates/ash` has the ones for memory (`Ets`), for memory with
transactions and optional files (`Mnesia`), and `Simple`. `crates/ash-postgres` has the one for PostgreSQL. It is the
counterpart of AshPostgres, but written from scratch, and does not have everything that AshPostgres has. Its migrations
are generated from the resources with `cargo ash codegen`, and run with `cargo ash migrate` or when the application
starts. For other databases, implement the trait `ash::data_layer::DataLayer`.

The API is synchronous. In async programs, call it through `tokio::task::spawn_blocking(|| ...).await`, also to connect
to PostgreSQL, which panics otherwise. The [guide about async programs](docs/async.md) has complete examples.

## Tests

```sh
cargo test --workspace --all-features
cargo test -p cargo-ash --test generated_code -- --ignored   # generates and compiles a project
ASH_POSTGRES_URL=postgres://user:password@localhost/ash_test cargo test -p ash-postgres
```

The last one needs a PostgreSQL database that the tests can fill. Without `ASH_POSTGRES_URL`, those tests are skipped,
and still count as passed.

The port was compared with the original by running both on the same random input: types, expressions,
queries, writes, policies, definitions, reactors and more. `cargo test --test differential` replays a part of
the recorded results of Ash for Elixir, and [tools/differential](tools/differential/README.md) explains how to
compare more. What is different on purpose is in the porting guide.

[tools/coverage](tools/coverage/check.py) lists all 6,438 tests of Ash 3.43.2 with the Rust tests that cover them,
or the reason why there is none. `python3 tools/coverage/check.py` checks that none is missing.

## License

MIT, like Ash. This is a derived work of the Ash Framework, copyright 2019 ash contributors
(<https://github.com/ash-project/ash/graphs/contributors>).
