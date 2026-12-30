# Comparing the port with the original

`crates/ash/tests/differential.rs` replays requests whose results were recorded from Ash for Elixir. The
files that it reads are in `crates/ash/tests/differential/<area>/`, and `tools/differential/<area>/` has
the Elixir scripts that made them. Running the tests needs no Elixir.

To make the files again, or to compare other requests, you need

* Erlang and Elixir, 1.20 or later
* a checkout of Ash 3.43.1, compiled with `MIX_ENV=test mix compile`. The test environment has the
  configuration that `configure` in `differential.rs` repeats. Run the scripts in that directory.

What both sides write is normalized only where it can not be equal, such as random ids and the names of
modules. What is different on purpose is listed in `docs/porting.md`, and the generators leave it out or the
tests skip it, with a comment that says so.

## Reading

`reading/generate.exs` makes random requests (queries, loads, pages, aggregates, streams...) as JSON, with
a list of hand picked ones in front. `reading/run.exs` runs them against the resources in
`reading/resources.ex`, on ETS and Mnesia. `reading/resources.rs` next to the test has the same resources.

```sh
TOOLS=.../tools/differential/reading
DATA=.../crates/ash/tests/differential/reading/data
elixir $TOOLS/generate.exs 6 480 $DATA/seeds.json $DATA/requests.jsonl
MIX_ENV=test mix run --no-compile $TOOLS/run.exs $DATA/seeds.json $DATA/requests.jsonl $DATA/results.jsonl
```

The first argument is the seed of the random requests, the second one their number. A last one can choose a
single kind of requests, such as `tenants` or `combinations`. With `DEFAULT_PAGES=1`, both sides use offset
pages by default, and make keysets for all actions. To compare many more of them than the repository has,
write them to another directory as `r1.jsonl` with results in `e1.jsonl`, and so on, and let the ignored
test print the differences:

```sh
READING=/tmp/reading:1,2 cargo test -p ash --test differential -- --ignored reading::compare_files --nocapture
```

`reading/aggregates.exs <seed> <count> <requests>` makes requests with all options of aggregates, and with
aggregates and `exists` over unrelated resources inside of each other. The recorded ones, in
`aggregates.jsonl`, have the seed 32. `reading/again.exs <seed> <requests> <new requests>` turns requests into
others that read twice: the query that ran is read again, and records are reloaded. The recorded ones, in
`again.jsonl`, are the short results of the seed 32.

`queries/modify_query.exs <file>` records which reads, aggregates, bulk actions and so on call the `modify_query` of an
action, with which queries, and what happens when it changes or refuses them.

## Keysets

`keysets/keysets.exs <seed> <count> <file>` reads pages whose keysets were damaged, forged, or made with another secret,
sort or size limit. Secrets belong to the configuration of the process, so `crates/ash/tests/signed_keysets.rs` runs
the same requests, with the ones of the seed 32 in `keysets.jsonl`.

```sh
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/keysets/keysets.exs 7 4000 /tmp/keysets.jsonl
KEYSETS=/tmp/keysets.jsonl cargo test -p ash --test signed_keysets -- --ignored compare_keysets --nocapture
```

## Writing

`writes/domain.dsl` describes the resources, once on ETS, once on ETS with transactions and once on Mnesia.
`writes/build.py` translates it to Elixir and Rust. The changes, validations, hooks, manual actions and the
notifier are in `writes/support.exs`, and in `support.rs` next to the test. They write to a log when they are
called, and do what the scenario tells them, such as failing for a record.

`writes/flow.dsl` has another resource, whose actions are random pipelines of the changes and validations that
come with Ash. `writes/flows.py SEED [COUNT]` writes another one, to compare more of them. The records of the
resources in `writes/tenants.dsl` belong to tenants.

`writes/generate.py KIND COUNT SEED` makes random scenarios: records to begin with and operations with
their options. `writes/run.exs` runs them, and records results, errors, the log with all notifications, and
what changed in the tables. `writes/compare.py` compares them with those of the port.

```sh
TOOLS=.../tools/differential/writes
python3 $TOOLS/build.py $TOOLS/*.dsl --elixir /tmp/domain.exs --rust .../tests/differential/writes/domain.rs
python3 $TOOLS/generate.py bulk_updates 3000 1 > /tmp/scenarios.jsonl
MIX_ENV=test mix run --no-compile $TOOLS/run.exs /tmp/domain.exs /tmp/scenarios.jsonl /tmp/original.jsonl
SCENARIOS=/tmp/scenarios.jsonl RESULTS=/tmp/port.jsonl \
  cargo test -p ash --test differential -- --ignored writes::run_scenarios
python3 $TOOLS/compare.py /tmp/scenarios.jsonl /tmp/original.jsonl /tmp/port.jsonl
```

`compare.py` knows the differences that `docs/porting.md` explains, and counts them. With `--write FILE` it
chooses scenarios for the tests.

## Transactions, locks, timeouts and hooks

In `concurrency/`, a scenario is a list of workers, processes there and threads here, with the operations that
they run on the resources in `resources.exs`. The hooks of an action run operations as well, transactions
contain others, and each one can fail, raise, kill its worker or give up the transaction. `worker.exs` runs
them. Before each step, a worker waits for its turn. `schedules.exs` gives the workers their turns in the order of
the scenario, and records what happens in each step, and who is blocked by a lock after it.

`generate.py <kind> <count> <seed>` makes random scenarios of these kinds:

* `ets`, `mnesia` and `mixed`: two to four workers with the resources of one or both data layers
* `hooks`: one worker, whose actions have several hooks of each type
* `timeouts`: one worker, whose operations take longer than they may. They really wait, so that a hundred of
  them take a while.

Its comments say what it avoids, since upstream does something else there. Mnesia lets waiting transactions go on
in random order. Such scenarios run several times, and all outcomes are accepted.

```sh
TOOLS=.../tools/differential/concurrency
python3 $TOOLS/generate.py ets 1000 7 > /tmp/ets.jsonl
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/schedules.exs /tmp/ets.jsonl /tmp/ets.out
SCENARIOS=/tmp/ets.jsonl RESULTS=/tmp/ets.out \
  cargo test -p ash --test differential -- --ignored concurrency::schedules::compare_schedules --nocapture
```

`select.py` chooses scenarios for the tests. The recorded ones have the seed 32. `no_worker_waits_for_ever` runs a file
of scenarios without turns, as fast as the workers can, `STRESS` times.

`free.exs <workers> <times>` lets many workers do the same at the same time: increments, optimistic locks, upserts,
bulk updates that overlap, and transfers with hooks that crash. It prints what is left of it, which is the same as in
`free.rs`: resources with transactions lose nothing. `STRESS=8 cargo test ... -- --ignored nothing_is_lost_under_load`
does this for some minutes.

`loading.exs <seed> <count> <file>` loads relationships and calculations at the same time, with limits, tracers, contexts,
transactions around them, errors and crashes. It records the values, who asked for them, and the spans.

```sh
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/loading.exs 7 400 /tmp/loading.jsonl
REQUESTS=/tmp/loading.jsonl \
  cargo test -p ash --test differential -- --ignored concurrency::loading::compare_loading --nocapture
```

## Stories: temporal resources, tenants, and loading on values

A story of `stories/generate.py KIND COUNT SEED` has records to begin with, and random operations of every kind: writes,
reads, `can`, loading on records... A result is what an operation returns, and what it changes in the tables, where
temporal resources are read at many instants to see all versions. The kinds are

* `temporal`: histories of temporal resources, related to each other and to resources that are not temporal
* `tenants`: resources with each multitenancy strategy, related to each other, on ETS and Mnesia
* `layers`: resources on ETS and Mnesia that are related to each other, so that queries need both
* `loads`: loading on embedded resources, records, unions, lists and own types, and `all_loads` on maps and tuples, too

`stories/build.py` translates the resources in `stories/*.dsl` to Elixir and Rust, `support.exs` has what they are made
of, and `run.exs` runs the stories, with the requests of `reading/codec.exs`. In `mod.rs` next to the test are the rules
for what is different on purpose.

```sh
STORIES=.../tools/differential/stories
python3 $STORIES/build.py $STORIES/*.dsl --elixir /tmp/worlds.exs --rust .../tests/differential/stories/worlds.rs
python3 $STORIES/generate.py tenants 1000 7 > /tmp/stories.jsonl
MIX_ENV=test mix run --no-compile --no-deps-check $STORIES/run.exs /tmp/worlds.exs /tmp/stories.jsonl /tmp/results.jsonl
STORIES=/tmp/stories.jsonl RESULTS=/tmp/results.jsonl \
  cargo test -p ash --test differential -- --ignored stories::compare_files --nocapture
```

With `SELECTED=/tmp/selected.jsonl SIZE=400000`, the test also writes the stories that show something new, which is how the
recorded files are made. In some of its data layers, the original does not do what it documents, for example read
what the filter of a temporal read refers to at the time of the read. `stories/documented.patch` changes that, so that
other differences become visible in the stories that are about it. The recorded files are made without it.

## Reactors, signals, notifications, code interfaces and tracing

The scripts in `reactor/` make random cases with everything that happens when they run: `<script>.exs <seed>
<count> <file> [<bytes>]`. With a number of bytes, only cases are kept that show something new, which is how the
recorded files are made. The comments in the scripts say what the generators avoid, because upstream does not
do there what it documents.

* `engine.exs` (`100 1500 engine.json 450000`): reactors with everything that can happen to their steps. The log
  of all callbacks and events, results, errors and diagrams. Rarely, two composed reactors start in another
  order, because upstream orders them by references that were made on different schedulers.
* `steps.exs` (`100 2000 steps.json 250000`): reactors with steps for the actions of resources. Tables,
  notifications, results and errors.
* `transactions.exs` (`100 3000 transactions.json 400000`): reactors with steps for transactions inside of each other,
  or of a transaction around the reactor, on ETS and Mnesia. The actions have hooks around and inside of their
  transactions that fail, panic, roll back, change results and run other actions. What the hooks see, what is
  undone, notifications, errors and tables.
* `async.exs` (`100 1500 async.json 250000`): reactors whose steps run at the same time, also in maps and next to
  transactions. The spans of a tracer with the ones around them, what steps know of the actor, tenant and
  context, notifications, results and tables.
* `signals.exs` (`100 1500 signals.json 300000`): actions of every type that emit signals, listeners of every type,
  custom deliveries, dumping and loading. What is emitted, delivered and written, by whom, and the graph.
* `pub_sub.exs` (`100 1200 pub_sub.json 250000`): resources with random `pub_sub` sections, and everything that is
  broadcast when their actions run.
* `interfaces.exs` (`100 1500 interfaces.json 300000`): resources with random code interfaces, and calls of their
  functions: results, errors, what `changeset_to_*` and the like build, and whether `can_*` allows it. Afterwards,
  `interfaces.py interfaces.json interfaces_macros.rs` writes the same definitions with the macros of this crate, and
  calls of the functions that they generate. More than 400 cases at once take long to compile.
* `tracing.exs` (`100 1500 tracing.json 300000`): actions of every type, with the spans that tracers get, their
  metadata and errors, and the telemetry events.

```sh
MIX_ENV=test mix run --no-compile --no-deps-check .../reactor/engine.exs 7 5000 /tmp/reactor/engine.json
ASH_DIFFERENTIAL_REACTOR=/tmp/reactor cargo test -p ash --test differential reactor::engine
```

## Expressions

`exprs/generate.exs` makes random expressions, filter statements, sorts, templates, calls of single operators
and functions, and formulas for the solver, about the resources in `exprs/resources.exs`. `exprs/run.exs` adds
what Ash makes of them to each line. The test compares, and `normalize.rs` next to it has the rules for what
is different on purpose. The recorded file has seed 11 and 3000 inputs.

```sh
cd .../ash # the compiled checkout
elixir $TOOLS/exprs/generate.exs 7 40000 /tmp/inputs.jsonl [parse,inspect,..]
MIX_ENV=test mix run --no-compile --no-deps-check -r $TOOLS/exprs/resources.exs -r $TOOLS/exprs/codec.exs \
  $TOOLS/exprs/run.exs /tmp/inputs.jsonl /tmp/cases.jsonl
DIFFERENTIAL_EXPRS=/tmp/cases.jsonl DIFFERENTIAL_SHOW=50 \
  cargo test -p ash --test differential exprs::other_cases -- --exact --ignored
```

`exprs/special.py COUNT SEED` makes expressions with what applications add: composite types, types that overload
operators, custom expressions, `fragment`, `lazy` and `error`, and paths into any value. They are defined in
`exprs/special.exs`, which has to be required after `resources.exs`. `special.jsonl` has the first cases of seed 21,
without the ones that upstream raises for, and those in which it does not let a type evaluate its operators.

## Definitions and errors

`definitions/run.exs <count> <seed>` records what introspection and manifests say about resources and domains,
what verifiers complain about, their diagrams and policy charts, how records, queries and changesets are
inspected, the texts of random errors, and what seeds and generators make. `cases/invalid.ex` has definitions with
mistakes, `random.ex` makes others from the options that Spark knows. `to_rust.ex` translates both into the
macros of this crate, so `invalid.rs` and `random.rs` next to the test are generated, too. The recorded files
are made with `run.exs 40 1`. Differences on purpose are in `intended.jsonl`, with a reason and the expected
result, or follow the rules in `reports.rs`.

```sh
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/definitions/run.exs 200 7
DIFFERENCES=/tmp/differences.txt cargo test -p ash --test differential definitions
```

`definitions/upstream.exs [pattern..]` compares the resources and domains that the tests of the original define, and
writes `upstream.{rs,jsonl}`. Without a pattern it takes all of them, more than 950. The script prints those that can
not be translated: types with code that decides about definitions, reactors, and a few that refer to modules that
do not exist. The recorded files have the tests with custom types, data layers, authorizers and fragments:

```sh
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/definitions/upstream.exs sort/sort_test page_test ...
```

`definitions/broken.exs <count> <seed>` makes up to four mistakes in each of its definitions: options and entities with
other names, missing or repeated entities, and wrong types and fields. It writes `broken.{rs,jsonl}`, and compares what
is reported, and what first. The compiler refuses some of these definitions before they are checked, such as options
that do not exist. A file with their names as the third argument leaves them out.

## Types

`types/generate.exs <seed> <groups> <values per group>` makes random types with constraints, some of them
invalid, and values that nearly fit them, pairs of them, and expressions. It also makes values to compare
with each other, and decimals to calculate with. `types/run.exs` records what every function of `Ash.Type`
returns. `types/actions.exs` uses the same types for an attribute, for arguments and for a generic action,
and records what the actions return and store. Both use the types in `types/support.exs`, which
`definitions.rs` next to the test repeats. The comments in `compare.rs` say what is different on purpose or by
accident. The recorded files are made with `generate.exs 1 130 4` and `generate.exs 1 20 3`.

```sh
elixir $TOOLS/types/generate.exs 7 3000 12 > /tmp/inputs.jsonl
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/types/run.exs /tmp/inputs.jsonl /tmp/results.jsonl
ASH_DIFFERENTIAL_INPUTS=/tmp/inputs.jsonl ASH_DIFFERENTIAL_RESULTS=/tmp/results.jsonl \
  cargo test -p ash --test differential types::other_values -- --ignored --nocapture
```

With `actions.exs`, the test is `types::other_actions`, and less than 1000 groups are enough: each one is
compiled to a resource.

`types/crypto.exs write <file>` records encrypted values and hashes, for the test to read. The other way
round, it reads what the test has encrypted:

```sh
ASH_DIFFERENTIAL_ENCRYPTED=/tmp/encrypted.jsonl cargo test -p ash --test differential encrypted_values
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/types/crypto.exs read /tmp/encrypted.jsonl
```

`types/generated.exs write <inputs> <file> <count>` writes what the generators of upstream make for the types of
`generate.exs`, without what is not even valid there. The test checks that it is valid. The other way round, the
script prints which of the generated values of the port are not valid. The recorded file has seed 5 and 60 groups.

```sh
ASH_DIFFERENTIAL_INPUTS=/tmp/generated.jsonl ASH_DIFFERENTIAL_GENERATED=/tmp/port.jsonl \
  cargo test -p ash --test differential generated_values
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/types/generated.exs read /tmp/port.jsonl
```

`types/special.exs <file>` records what `:module`, `:function`, `:file` and `:term` do with every kind of value.

## Scopes and helpers

`helpers/run.exs <seed> <count> <cases.json>` calls every function that takes options with random scopes and options,
and records what changes, preparations, calculations and actions see. It also makes queries with mistakes in what they
load, and calls the helpers for tests, for signals in tests, and for HTTP requests, which need the feature `http` here.

```sh
MIX_ENV=test mix run --no-compile --no-deps-check $TOOLS/helpers/run.exs 1 12000 /tmp/cases.json
ASH_DIFFERENTIAL_HELPERS=/tmp/cases.json cargo test -p ash --features http --test differential helpers
```

## Authorization

A case of `policies/generate.exs` is a whole application as JSON: five resources with random policies, field
policies, tenancy and data, a domain, and requests to it: reads, loads, writes, bulk actions, `can`, charts...
`policies/support.exs` builds the resources of a case with `Module.create` and runs its requests, and
`policies/{build,run}.rs` next to the test do the same with `ResourceDsl`. The recorded file has a few cases that
are written by hand, and cases of seed 21 that have something new each, without the requests that are different on
purpose. `policies::select::compare` compares, prints the first differences, and makes such a selection.
`record.exs` also accepts the recorded file, to run its requests again.

```sh
MIX_ENV=test mix run --no-compile $TOOLS/policies/generate.exs 5 400 /tmp/cases.jsonl
MIX_ENV=test mix run --no-compile $TOOLS/policies/record.exs /tmp/cases.jsonl /tmp/results.jsonl
ASH_DIFF_CASES=/tmp/cases.jsonl ASH_DIFF_RESULTS=/tmp/results.jsonl ASH_DIFF_SHOW=20 \
  cargo test -p ash --test differential -- --ignored policies::select::compare --nocapture
```

With `ASH_DIFF_SELECTED=/tmp/selected.jsonl ASH_DIFF_SIZE=900000`, the test also writes a selection, with
`ASH_DIFF_DIFFERENCES` all differences, with `ASH_DIFF_ALL` both results of every request, and with `ASH_DIFF_TRACE=1`
the names of the cases that run, and panics. The settings of the comparison are the ones of upstream, such as
`trust_unsigned_keysets`. `ASH_DIFF_MANUAL=1` uses the defaults of the port instead.

The last argument of `generate.exs` is a feature of `policies/features.exs`, whose cases can be mixed: `scopes`, `logs`
(breakdowns with every setting), `domains`, `manual_actions`, `results` (records that generic actions return),
`embedded`, `managed`, `upserts`, `keysets`, `temporal`, `mnesia`, `authorizers` (up to three on a resource, whose
callbacks return what the case says) and `interfaces`. `features.jsonl` has cases of the seeds 1, 2 and 5 of each.

With `manual`, policies have many checks that look at records. `manual.py` replaces these checks by filters that mean
the same, so that the results of the original for the filters say what the policies allow. `manual.jsonl` has such
cases of seed 11: the checks, with the results of the original for the filters.

```sh
MIX_ENV=test mix run --no-compile $TOOLS/policies/generate.exs 11 300 /tmp/checks.jsonl manual
python3 $TOOLS/policies/manual.py /tmp/checks.jsonl /tmp/filters.jsonl
MIX_ENV=test mix run --no-compile $TOOLS/policies/record.exs /tmp/filters.jsonl /tmp/results.jsonl
ASH_DIFF_MANUAL=1 ASH_DIFF_CASES=/tmp/checks.jsonl ASH_DIFF_RESULTS=/tmp/results.jsonl ASH_DIFF_SHOW=20 \
  cargo test -p ash --test differential -- --ignored policies::select::compare --nocapture
```

`policies/formulas.exs` makes random formulas, which Crux simplifies and prints.

```sh
MIX_ENV=test mix run --no-compile $TOOLS/policies/formulas.exs 1 20000 /tmp/formulas.jsonl
ASH_DIFF_FORMULAS=/tmp/formulas.jsonl cargo test -p ash --test differential policies::formulas
```

`definitions/api_map.exs` writes `docs/api-map.md` from `definitions/api_map.txt`. It fails when a public function
of the original has no entry, or when an item in the map is not in the documentation of the crates, so run it
after `cargo doc --no-deps --workspace --all-features`.
