# The command line: `cargo ash`

The counterpart of the mix tasks. Install it from a checkout, and see `cargo ash <task> --help` for
all options:

```sh
cargo install --path crates/cargo-ash
```

There are two kinds of tasks. The generators only read and change source files. Everything that needs
the definitions of your application runs in a small binary in your package, `src/bin/ash.rs`, which
`cargo ash` builds and calls.

## Start a project

```sh
cargo new helpdesk && cd helpdesk
cargo ash install --example
cargo ash verify
```

`install` works on new and existing packages. It

* adds the dependency. Ash is not on crates.io (the crate called `ash` there is something else), so it
  uses the checkout that `cargo ash` was built from, unless you give `--path <DIRECTORY>` or
  `--git <URL>`, or the workspace has `ash` in its dependencies.
* creates `src/config.rs` with a function `init`, and calls it in `main`. It contains the settings that
  are recommended for new projects, and the list of your domains. Call it in tests, too.
* creates `src/bin/ash.rs`, and sets `default-run`, so that `cargo run` still runs your program.
* creates `src/lib.rs` when there is only a `src/main.rs`. Your resources belong into the library, since
  the `ash` binary can not see the modules of another binary.

Release builds read the secret that signs keysets from `ASH_KEYSET_SIGNING_SECRET`, and do not start
without it. `--example` creates a small help desk, and `--setup` runs `cargo ash setup` at the end.

### With a server

```sh
cargo new helpdesk && cd helpdesk
cargo ash install --server --example
cargo run
```

`--server` also creates a program that serves the resources, with everything that it needs in the dependencies:

* `src/main.rs` has a [REST API](rest.md) at `/api`, and in debug builds the [studio](studio.md) at
  `/studio`. A program of your own stays as it is, and the server is in `src/bin/server.rs` instead.
* `config/default.toml` and `config/production.toml` are its [settings](server.md#settings).
* A worker runs [jobs](jobs.md) and schedules. They are in the memory of the process, which is meant for
  development: change that line before you rely on them.

Clients can only call the actions of resources with an `api` section, see `extend` below. Nobody is signed
in until you add a middleware that says who asks.

## Generate code

| Task | Creates |
| --- | --- |
| `gen domain Support` | a domain |
| `gen resource support::Ticket ..` | a resource, and its domain if necessary |
| `gen base-resource BaseResource` | a `resource_fragment!`, which all resources get |
| `gen enum support::ticket::Status open,closed -s ticket_status` | an enum that can be used as `:ticket_status` |
| `gen change changes::Slugify` | a custom change |
| `gen preparation preparations::Top5` | a custom preparation |
| `gen validation validations::IsPrime` | a custom validation |
| `gen custom-expression expressions::Distance --args string,string` | a custom expression |
| `gen schedule support::Ticket close_old --cron "0 3 * * *"` | a [schedule](jobs.md#at-certain-times), and the action if there is none |
| `gen cache support::Ticket read --ttl 60` | a [cache](cache.md) for a read action |
| `gen limit support::Ticket open --to 10 --per 60 --by actor` | a [limit](limits.md) for the number of calls |
| `gen lock support::Ticket import --by supplier --wait 5` | a [lock](limits.md#locks), so that an action only runs once at a time |
| `gen states support::Ticket --transition "close:open->closed"` | states, and the updates that lead from one to another |
| `gen gettext` | `gettext/ash.pot`, to translate the messages of Ash |

```sh
cargo ash gen resource support::Ticket \
  --uuid-primary-key id \
  --attribute subject:string:required:public,tags:string:array \
  --relationship belongs_to:representative:support::Representative:public \
  --default-actions read,create,update \
  --timestamps \
  --extend ets,policies
```

* Names are paths. `Support.Ticket`, `Helpdesk.Support.Ticket` and `crate::support::Ticket` are the
  same as `support::Ticket`. It gets a file of its own, `src/support/ticket.rs`, and `src/support.rs`
  exports it. The domain `Support` is defined in `src/support.rs`.
* Definitions that already exist are found wherever they are. `gen resource` adds what is missing to an
  existing resource; `--conflicts replace` replaces attributes, relationships and default actions, and
  `--ignore-if-exists` leaves it alone.
* Attributes are `name:type`, with the modifiers `primary_key`, `public`, `required`, `sensitive` and
  `array`. Relationships are `type:name:destination`, or `many_to_many:name:through:destination`, with
  the modifiers `public` and `sensitive`, and for `belongs_to` also `required` and `primary_key`.
* New domains, short names of types and custom expressions are added to `src/config.rs`.

* A new resource, and an action that `gen schedule` or `gen states` creates, gets an English
  [name for people](dsl.md#names-for-people) that is made from its own. Give all of them with
  `--labels "ko=문의,ja=問い合わせ,en=Ticket,zh_TW=客服單,zh_CN=工单"`. [`doctor`](#before-production) says which
  ones are missing.

The generators for `schedule`, `cache`, `limit`, `lock` and `states` add the extension and its crate, too. An
entry that is there already is not added again, and one that contradicts it is an error.

* `gen schedule` takes `--timezone Asia/Seoul`, and `--name` for another schedule of the same action.
* `--by` of `gen limit` and `gen lock` is a list of `actor`, `client_ip`, `tenant`, and names of arguments and attributes.
* `gen states` takes several transitions, separated by commas. `cancel:open|paid->cancelled` begins in one of two
  states, and `cancel:*->cancelled` in any. The attribute is `--field`, which is `status` by default. New
  records have the state in `--initial`, or else the first one of the first transition.

`extend` adds to the header of resources and domains:

```sh
cargo ash extend support::Ticket,support::Representative ets,policies
```

Short names are `ets`, `mnesia`, `simple`, `embedded`, `policies` and `pub_sub`. These have crates of their
own, which are added to the dependencies, from the same place as `ash`:

| Short name | Extension |
| --- | --- |
| `api` | `ash_api::Expose` |
| `jobs` | `ash_jobs::Jobs` |
| `cache` | `ash_cache::Cached` |
| `limits` | `ash_limits::Limited` |
| `history`, `archive`, `states`, `search` | `ash_data::History`, `Archive`, `States`, `Search` |
| `auth` | `ash_auth::Auth` |
| `mails`, `webhooks` | `ash_messages::Mails`, `Webhooks` |

Everything else is the path of something in your package or in a dependency. Whether it is a data layer, an authorizer, a
notifier or an extension depends on the traits it implements; for other crates, say it with `--as`.

`set domains` adds all domains that are missing in `src/config.rs`.

The generators only touch what they change, and keep everything else as it is, including comments.
Files that were formatted before are formatted with rustfmt, which does not change definitions. In a
terminal, you see the changes first, and are asked whether to write them. `--yes` writes them right
away, and `--dry-run` only shows them.

## Work with the application

| Task | What it does |
| --- | --- |
| `verify` | checks all definitions, and fails when there are errors. Good for CI |
| `doctor` | checks what has to be right [before production](#before-production). `--strict` also fails with warnings, `--check NAME` only runs one check, `--json` is for machines |
| `test` | runs the tests, and compares what actions really write with what [Ash Studio](studio.md#compared-with-what-really-happens) shows. `--strict` fails when something is not shown. The arguments of `cargo test` come after `--` |
| `codegen [name]` | runs the code generators of extensions. `--check` fails when something is missing, `--dry-run` only prints it, `--dev` needs no name |
| `setup`, `migrate`, `rollback`, `tear-down` | call the extensions. For PostgreSQL, they run and undo [migrations](migrations.md): `migrate --status`, `rollback --step 2` or `--to VERSION`, `tear-down --database NAME` |
| `reset` | `tear-down`, and then `setup` |
| `signals [modules]` | prints what emits signals and what listens to them. `--format mermaid` or `md` for a flowchart |
| `manifest dump` | prints the public interface as JSON |
| `generate-resource-diagrams` | writes a Mermaid class diagram for each domain, or with `--type er` an entity relationship diagram |
| `generate-policy-charts --all` | writes a Mermaid flowchart of the policies of each resource |
| `generate-livebook` | writes documentation of all domains as Markdown |

* They work on the domains in `Config::domains`. `--only` selects a domain or resource, by name or by
  file. `--domains` selects the domains whose extensions are called.
* Diagrams are written next to the source file, as text (`.mmd`) or with `--format md` as Markdown.
  `svg`, `pdf` and `png` need the [Mermaid CLI](https://github.com/mermaid-js/mermaid-cli) (`mmdc`),
  and use a `mermaidConfig.json` in the current directory.
* `codegen` writes [migrations](migrations.md) for PostgreSQL, with the options `--rename posts.title:headline`,
  `--rename-table posts:articles`, `--no-renames`, `--empty`, `--repo NAME` and `--migrations DIRECTORY`.
* `--release` and `--features`, directly after the name of the task, say how to build the binary.
* The exit code is 1 when a task fails, and 2 when the arguments make no sense.
* To run a task from your own code, use `ash::tasks::run(["codegen", "--check"])`.

## Before production

`cargo ash doctor` finds everything that `verify` finds, and what is valid but probably not meant. It says what
to do about each finding:

| Check | Finds |
| --- | --- |
| `definitions` | what `verify` finds |
| `access` | resources with an `api` section without authorizer or policies, and as a hint, actions that change something and that the policies allow everybody |
| `pages` | reads for clients without a `max_page_size` of their own |
| `secrets` | public attributes that are `sensitive?`, and attributes and arguments that are called like a secret, such as `password` or `api_key`, but are not `sensitive?` |
| `jobs` | schedules, triggers and `run_later`, when there is no queue |
| `store` | caches, limits and locks, which several servers have to share in [Redis](redis.md) |
| `labels` | public names that are missing in Korean, Japanese, English, Traditional or Simplified Chinese |
| `logic` | places in functions and SQL that [Ash Studio](studio.md#what-it-can-not-follow) can not follow, so that nobody can review them there, and with `cargo ash test`, what actions have written and it does not show. Only when it was [added](studio.md#in-ci) |
| `environment` | whether `APP_ENV`, `ASH_KEYSET_SIGNING_SECRET` and, with PostgreSQL, `DATABASE_URL` are set. Values are never printed |

* Errors end with the exit code 1, warnings only with `--strict`, and hints never.
* A variable that is missing is only a hint on your computer. When `APP_ENV` is something else than `development` or `test`,
  it is an error, and a warning for `DATABASE_URL`, since the address can also be in the settings. So run
  `APP_ENV=production cargo ash doctor` with the environment of production.
* It runs in the `ash` binary, which only calls the function that configures Ash. A queue that only `main` starts is not
  seen. Call `ash_jobs::use_database()` in that function, so that every process can add jobs.
* `cargo ash doctor --json` prints `{"ok": .., "findings": [{"check", "severity", "subject", "problem", "help"}, ..]}`.

Add checks of your own, such as whether the database can be reached, in the function that configures Ash:

```rust
use ash::tasks::{Finding, add_check};

add_check("mail", || match std::env::var_os("SMTP_URL") {
    Some(_) => vec![],
    None => vec![Finding::error("Mails can not be sent.", "Set SMTP_URL.")],
});
```

## Translate messages

Errors keep their message as a template, with the values of its variables next to it.
`cargo ash gen gettext` copies the templates of Ash into your project. With `--domain errors`, they are
merged into `gettext/errors.pot`, where they are replaced each time.
`cargo ash gettext extract` collects the messages of your own code: `message ".."` in resources, and
strings marked with `ash::gettext::error_message(..)`.

## For authors of extensions

* Implement the methods of `Extension` that belong to the tasks: `codegen`, `setup`, `migrate`,
  `rollback` and `tear_down`. They get the arguments of the command line. Return false from `has_task`
  for the ones you do not need. For `codegen --check`, return a `PendingCodegen` error.
* Data layers, notifiers and authorizers take part by returning such an extension from their
  `extension` method.
* `ash::tasks::add_check` adds a check to `cargo ash doctor`, such as whether a service is configured.
* `cargo_ash` is also a library. It has everything to write an installer for your extension:
  `Project` finds and changes definitions, and `resource` and `domain` have functions such as
  `add_new_attribute`, `add_policy` and `add_new_code_interface`.
