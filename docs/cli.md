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

`extend` adds to the header of resources and domains:

```sh
cargo ash extend support::Ticket,support::Representative ets,policies
```

Short names are `ets`, `mnesia`, `simple`, `embedded`, `policies` and `pub_sub`. Everything else is the
path of something in your package or in a dependency. Whether it is a data layer, an authorizer, a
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
* `cargo_ash` is also a library. It has everything to write an installer for your extension:
  `Project` finds and changes definitions, and `resource` and `domain` have functions such as
  `add_new_attribute`, `add_policy` and `add_new_code_interface`.
