# Porting guide

This is a port of Ash 3.43.2 (Elixir, commit `d8dc1bc9`) to Rust. The original source is the specification: behaviour,
defaults, order of operations and error messages follow it unless this guide says otherwise.

## Mapping

| Elixir | Rust |
| --- | --- |
| module | marker type + `&'static` definition: `Resource`, `Domain`, `TypeRef` |
| `{Module, opts}` of a behaviour | an instance of a struct implementing the trait; opts are its fields |
| any term | `Value`; `{:atomic, ..}`-like tuples and unions of shapes become enums |
| struct with optional keys | struct with `Option`s; a single `Action`, `Relationship` struct for all kinds |
| `Keyword` options of actions | `Opts`, everything optional |
| constraints, builtin options | `Keyword`; names keep their Elixir spelling with `?` |
| `%Ash.NotLoaded{}` etc. | `Value::NotLoaded` etc. |
| exceptions | `AshError` with an `ErrorKind`; actions return class errors |
| `foo?` / `foo!` | `foo` / `foo` returning `Result` (no `!` variants) |
| functions with side effects on a struct | by value: `fn f(self, ..) -> Self` |
| process dictionary | thread locals in `process.rs` |
| `private` in the context of a subject | `private.extra`, which `source_context` does not contain |
| `Task.async` | scoped threads through `process::run_all` |
| compile time transformers | run when the definition is built, once, lazily |
| compile time verifiers | `Resource::verify` / `Domain::verify`; also run on first use, logging a warning |
| `raise` for wrong usage | an `AshError` of class framework when there is a `Result` to return it, else a panic |
| ets table per resource | in memory table per resource |
| `use Spark.Dsl.Extension`, `Spark.Dsl.Section`, `.Entity` | `Extension`, `SectionSpec`, `EntitySpec`, see [extensions](extensions.md) |
| `Ash.Info`, `Ash.Resource.Info`, `Ash.Domain.Info` | `ash::info`, methods of `Resource` and `Domain` |
| `Ash.PlugHelpers` | `ash::http`, with the feature `http` |
| bulk actions with `return_stream?: true` | `bulk_create_stream`, `bulk_update_stream`, `bulk_destroy_stream` |

* The API is synchronous, like Elixir's looks. Use `spawn_blocking` in [async programs](async.md).
* UUIDs are strings, atoms are `Atom`, integers are `i128`, decimals `BigDecimal`.
* Atoms keep the names of the original (`allow_nil?`, `min_length`), also in errors and JSON.
* Manifests have the same JSON as upstream. Built in types, operators and functions keep their Elixir
  names there, everything else has its Rust name, unless a `name:` is given.

## Scalar types

* Strings are `Value::Str`, which is always valid UTF-8, and `:binary` always yields `Value::Binary`. A
  string and a binary with the same bytes are equal for `Value::loose_eq`, as they are in Elixir, but not
  for `==`.
* `==` on values is Elixir's `===`. Use `types::equal` for typed values, and `comparable::compare` for
  `Comp.compare/2`. `try_compare` also reports values that can not be compared, such as encrypted ones.
* Constraints that take an `{Module, :function, args}` tuple take a named function: `encryption_keys` and
  `hmac_key` in `types::builtin`. Types whose functions have the same name are the same type.
* Functions and modules are stored by name, so the ones that are stored must be registered on startup with
  `register_function` and `register_module`. Types, resources and domains are always known. A stored name of a
  function that is not registered with this arity is invalid. Elixir loads any known name, and fails when it is called.
* The anchor of a range in a timezone is a `{datetime, "Europe/Berlin"}` tuple, since datetimes are UTC.
* Invalid constraints are an `InvalidDsl` error, with the text of `Spark.Options`.
* Dates and times are those of the crate `jiff`, and datetimes in UTC are an `ash::UtcDateTime`, which can also hold
  `9999-12-31T23:59:59Z`. Years go from -9999 to 9999. In Elixir, calculated ones can go beyond that. Here, that is an
  error, and a range that includes the last day has no end. Times do not know their precision: only the types with
  microseconds write them when they are zero.
* The rules of timezones are those of the system, or the ones that were compiled in when it has none. They can only
  tell what clocks show until two hours before the end of 9999-12-30 in UTC. `start_of_day` of a day that a timezone has
  skipped is the start of the next one.
* Decimals follow Elixir's library: text can have 34 significant digits and an exponent from -6144 to 6144,
  and results are rounded to 34 digits, half up. There is no infinity, NaN or negative zero. The ones
  with the same value, such as `1.5` and `1.50`, are equal everywhere, also in maps and structs.
* Integers with more than 64 bits are strings in JSON.
* Patterns have the syntax of the crate `regex`. It has no look-around and no back references, its classes
  always know Unicode, and an invalid pattern is an error of the definition.
* `:encrypted` reads and writes the format of `Ecto.Encrypted`, and `:hmac` has the hashes of `Ecto.HMAC`,
  so that both languages can use the same data. The ciphers are AES-GCM, AES-CCM and ChaCha20-Poly1305.
  Only the hashes of maps can differ, since Elixir does not define the order of their keys.
* `:term` is stored as it is, not in the format of Erlang's terms.
* The length of strings is counted in codepoints, unless `Config::default_string_length_count` says
  otherwise. Upstream has no default, and recommends codepoints: a grapheme can have any number of them,
  so counting graphemes does not limit the size of values.
* The last value of `:integer` and `:date` has no successor, so a range that includes it has no end.
* Types that check constraints in `cast_input`, like new types do, should implement
  `Type::cast_and_check`. Otherwise types that contain themselves take exponential time to cast.

## Differences

What behaves differently from upstream on purpose. Everything else that differs is a bug.

General:

* Wrong usage that upstream raises for (unknown actions, a missing domain) is an error on the changeset,
  query or input where there is one.
* Reports of errors show every breadcrumb on its own line, once, and start with the most severe class.
* The `errors` of a changeset or action input are in the order in which they were found. Upstream has the
  last one first there, as in those of queries. Values in a map, which have no order in Elixir, are checked in
  the order of their names.
* Texts of errors do not end with a new line.
* Definitions are also searched for [names that do not exist](dsl.md#names-that-do-not-exist), in expressions, policies,
  validations and changes. Upstream looks for a few of them, and otherwise fails when they are used, or never applies the rule.
* The result of a generic action is checked against its type and constraints. Upstream returns it as it is.
* Actions, fields, resources and domains can have [`labels`](dsl.md#names-for-people). They are in the JSON of manifests when a definition has them, and
  among the valid options in errors about the `fields` of a map.
* `assert_has_error` and `refute_has_error` find no error in a valid changeset, query or input. Upstream makes an
  unknown error of it.
* `%{field}` in the message of an error is replaced by the variable, as the guide about validations shows
  it. Upstream removes this variable.
* A panic inside of a transaction rolls it back and releases its locks.
* `Ash.transact` over several resources gives up on all of their transactions when it fails, also on those
  that were already open. Upstream forgets about the ones that were open when the error ends a transaction of
  another resource, so that a part of what was written stays.
* A deadlock is always an error of class unknown. Upstream reports it as invalid input when it ends the
  transaction of a create, update or destroy.
* Rolling back a transaction of ETS from inside of one of Mnesia ends both. In upstream, Mnesia catches the
  rollback, and returns an error that contains it. Errors of `Ash.transact` are returned also when the first of
  its resources has no transactions, where upstream crashes.
* `Ash.transact` opens the transaction of the first resource around the others, and an action the one of its own
  resource around those of `touches_resources`. The outermost one is committed last. When that fails, the others
  are committed already. So the resource whose commit can fail, that of a database, should not come first when
  others are in memory: `transact(&[Cache::resource(), Post::resource()], ..)` with `Post` in PostgreSQL. This is
  the same in upstream.
* A `timeout` is ignored inside of the transaction of any resource, since the work would have to leave it.
  Upstream only looks at the resource of the action, which can then wait for its own transaction. For the same
  reason, relationships and calculations are loaded one after the other there.
* Nothing is written once an action has failed with a timeout, when the transactions of the data layer have a
  deadline (`Feature::Timeout`), as in PostgreSQL. An action with a `timeout` then always runs in a transaction: also
  a single write, which would not need one, and an atomic update or a batch of a bulk action, for which upstream
  ignores the timeout when they have no transaction. Every statement of a read has a transaction of its own, so that
  the database ends it, and it does not hold a connection any longer. With `transaction? false`, this is also how
  an action writes, so that what its hooks wrote before the timeout stays, and a hook that is slow after the last
  statement does not fail the action. What the hooks of a read without a transaction write can also stay, when the
  timeout comes while it is committed.
* Upstream kills the process of an action after its timeout. A thread can not be ended like that, so with data
  layers whose transactions have no deadline, it goes on. It can not begin to read or write any more, but a write
  that has already begun, or that a slow hook follows, stays. This is about Mnesia and `Ets`, with or without a
  `transaction_group`, when the action runs without a transaction.
* In a transaction of `Ets`, the timeout is checked whenever a table is read or written, and by the commit, so that
  nothing is written after it. Mnesia ignores the timeout of an action that runs in a transaction, as every write
  with hooks does: the action succeeds, however long it takes.
* A `timeout` is only about the action itself. Loading relationships, with a read or a write or with `ash::load`,
  goes on for as long as it takes, and so do `ash::count` and `ash::exists`. This is the same in upstream.
* Input can nest 128 levels, like JSON with the default settings of `serde_json`. Filters from input, values of
  attributes and arguments, and load statements that nest deeper are invalid, and so are sorts over more
  relationships. `Config::max_input_depth` changes that. Upstream has no limit, since the stack of a process grows as
  long as there is memory. Here a stack that is too small ends the whole program.
* Bulk creates in Mnesia report the error of a record that can not be written. Upstream crashes.
* An option that is `nil` is one that is not given: `ash::reload` uses the tenant that the record was read with, even
  with `tenant: nil`.
* What is under `private` in a context is in the field `private` of the query, changeset or input, and not in the
  `source_context` that callbacks get.
* Settings are global (`ash::config`), and listeners of signals are only found in resources that were
  already used or belong to a domain in `Config::domains`.

Definitions:

* Verifiers report every problem, instead of the first one of each kind.
* Errors in nested entities have the whole path, such as `actions -> create -> publish -> argument -> title`
  instead of `actions -> argument -> title`. Problems with the interfaces of a domain name the domain.
* Code in hints is in the syntax of the macros.
* Names in definitions can also be texts, as everywhere in the Rust API: `create "publish"` is
  `create :publish`. Upstream only takes atoms.
* The options of built in changes, validations, preparations and checks are checked when the resource is
  built. Upstream ignores unknown ones. The constraints of arrays are checked, too, and get defaults.
* `:auto` types of calculations are resolved on first use, since they can depend on other resources.
  `verify` reports the ones that can not be resolved.
* Records can be sorted by `first` aggregates over unrelated resources. Upstream looks for the field on the
  wrong resource.
* A function given to `prepare`, or to a hook like `before_action`, in a pipeline is about queries, so generic
  actions refuse the pipeline. They accept `build(..)`, which upstream only does outside of pipelines.
* Restrictions that come from Ecto do not exist, such as reserved names of constraints.
* Primary keys with decimals count as `primary_key_simple_equality`, since decimals compare by value.
* Two identities with the same name are both checked. In upstream the second one replaces the first.

Filters and expressions:

* `==` casts a text, list or map to the type of the field on the other side, like `!=`, `<` and `in` do:
  `born == "2024-01-31"` matches, in filter input from JSON as well. Upstream compares the date with the
  text, so that nothing matches. A value that can not be cast is compared as it is.
* `exists` on a loaded empty relationship is `false`, not unknown.
* `exists` looks at all related records, also when another condition of the filter is about one of them.
  In memory, upstream only looks at that one then.
* The `join_filters` of an aggregate also apply to the last relationship of its path, as documented. The
  data layers of upstream in memory ignore it there.
* `exists` over a relationship that the data layer can not join respects the filter of the relationship.
* Filters over relationships to another data layer, which Ash reads first, mean the same as within one. Upstream
  replaces a condition by the keys of the records that match it, or by `false`, and a `not` around it finds everything
  else: `forbid_if expr(team.secret == true)` lets a document pass when nobody knows whether its team is secret, and
  `not (team.name == "red")` finds documents without a team. Here neither of them is known to be true. On the other
  hand, `is_nil(team.name)` and `not exists(team, ..)` find documents without a team, which upstream misses. Several
  conditions about a relationship to many records are about the same one of them, and a relationship to the latest
  record, or with a limit, is only about these. A relationship with a `manual` implementation, with `parent(..)` in its
  filter, or a many to many one with a limit is an error. So is what needs both data layers at once, such as
  `team.level > level`.
* In the body of an `exists`, a path to many records matches when any of them does, as in every other filter. In
  memory, upstream looks at the first one there.
* An `exists` that contains nothing but another one stays as it is. Upstream makes a single one out of
  both, in which `parent(..)` is about the wrong record. In an `exists` over an unrelated resource,
  `parent(..)` can also refer to calculations, aggregates and related records.
* Statements about a relationship can use `and`, `or`, `not` and functions:
  `[author: [or: [[name: "a"], [contains: {name, "b"}]]]]`. For relationships to one record, upstream
  reports an error or matches everything, and functions are about the wrong record.
* A boolean field in a list of statements is added to the ones before it, instead of replacing them.
* A value such as a date is not a statement. Upstream takes every struct for a record without a primary
  key, which matches everything.
* `x in [a, b]` with fields in the list refers to them. In upstream they are not evaluated, and match nothing.
* `eval` of a calculation of a related record, such as `author.full_name`, uses the fields of the related
  record. Upstream uses the ones of the record that is given.
* Predicates are only merged when that does not change the result. Upstream drops the first part of
  `x != 24 hours and x in [1 day]`, and of `x != nil and x in [1]`, which matches nothing. It finds nothing
  for `name in ["A"] and name in ["a"]` when the names are case insensitive.
* The body of an `exists` can be `nil`, such as `^context(:flag) == true` without a flag, and matches nothing
  then. Upstream refuses it.
* `strict_subset_of`, `subset_of`, `superset_of` and `equivalent_to` know more about how predicates relate,
  and consider `nil`. Upstream takes fields for different values: `a == b` is a subset of `a != c` there.
* `to_simple_filter` refuses `not (a and b)`, which upstream turns into `not a` and `not b`.
* `fetch_simple_equality_predicate` only finds predicates that every match fulfills, and that are about the
  resource itself. Upstream also looks into `not`, `||` and `if`, and ignores the path of relationships.
* The input of a sort is always a map, or a tuple of a map and a direction. Upstream ignores everything
  else for fields without arguments.
* Paths can go into lists: `metadata[:key][0]`. Dates, times, durations, decimals, case insensitive strings,
  ranges and unions have the fields that their structs have in Elixir, as in `born[:year]`.
* Expressions in tuples, such as `composite_type({currency, amount}, Money)`, are evaluated. In upstream,
  evaluating them never ends.
* An overloaded operator is evaluated, and replaced by another expression, by the type that declares the
  overload, also when both operands are values, and an error of that type is one of the expression. Upstream
  asks the type of the result instead, so that a comparison that returns a `:boolean` is never overloaded, uses
  the operator's own definition for two values, and ignores errors.
* `author.always`, with a calculation that needs no fields, is `nil` without an author. In upstream that depends
  on the expression around it.
* Inline aggregates in filter input, such as `count(comments)`, can only use public fields, like the rest of
  the input.
* The type of an expression is also found for functions on lists and for inline averages, and items do not
  get the constraints of their list.
* Structs with fields in them, as in `expr(%Address{street: title})`, are not expressions. Upstream finds their
  type, but does not evaluate the fields, and can not load embedded ones. Records can be inserted: `expr(^address)`.
* Expressions are shown in the syntax of `expr!`, with parentheses only where they are needed.

Reading:

* `Query::timeout` is not an error for data layers without support for timeouts. As documented, the
  timeout applies when the data layer can be used from several threads, or its transactions have a deadline, and is
  ignored otherwise.
* A failed read rolls back the transaction that it opened itself, as documented. Upstream commits what the
  hooks of the read wrote, unless they raise.
* An `after_transaction` hook of a read can replace an error with records, like hooks of other actions.
  Upstream crashes.
* Mnesia only locks the records that a read asks for by primary key. Upstream always locks the table.
* The limit and offset of a query, and the limit of a relationship, say which records its pages and
  streams go through. Upstream applies them to every page: pages go on after the limit, although it
  restricts their count, a page can have one record more than the limit allows, and every keyset page
  skips the offset again.
* The last page is the first one when all records fit on a page. Upstream asks for a negative offset then,
  which is an error.
* Related records of relationships with a `through` path or `no_attributes?` can be paginated. Upstream
  ignores the page, and returns a list of all of them.
* Relationships with a `through` path, or `parent(..)` in their filter, can be loaded without lateral
  joins, as in Mnesia. Upstream finds every record there, or none. Limits of a many to many relationship
  apply to each source record there, and a relationship that is loaded with a page always has one, even when
  nothing is related, as with manual read actions. Upstream fails there when a relationship to one record is
  loaded with a page.
* `parent(..)` in the filter or sort of a relationship can refer to attributes that were not selected, and to related
  records, as in `parent(author.name)`. Without lateral joins, what is missing on the source records is read first.
  Upstream refuses such filters there.
* Relationships to a resource of another data layer can have a limit, and `from_many?`. They are loaded without
  lateral joins, unless both data layers support them. Upstream only asks the one of the source, and
  crashes when the other one is Mnesia.
* An aggregate over a relationship with a `read_action` always uses that action. Upstream uses the primary
  one when the aggregate is in a filter statement, a sort or another aggregate, so that a filter does not
  fit the value that is loaded. `Query::aggregate` can use a read action that needs the actor, who is the one
  of the read.
* In the built in data layers, `parent(..)` works in the filter of an aggregate over a relationship, as
  documented, also as `parent(author.name)`, aggregates over an unrelated resource respect `uniq?` and
  `include_nil?`, and Mnesia knows the tenant when it filters and sorts, and can aggregate aggregates and
  calculations.
* An aggregate with a `read_action` that has a limit is always an error. Upstream ignores the limit when the
  aggregate has a `query`, and only reports it otherwise. The data layers in memory can compute custom aggregates, when
  the implementation defines `aggregate`, which upstream's do not support.
* `Ash.first` and `Ash.list` know the values of calculations with `field?: false`. In upstream they are `nil`.
* A `first` aggregate that takes the aggregate it is sorted by always has a value. Upstream loses it when
  `show_keysets_for_all_actions?` is set.
* `Ash.count`, `Ash.sum` and so on of a combination query are about the combined records. Upstream ignores
  the combinations.
* A calculation sees what it loads on the value of another one. Upstream only does that when the data layer
  computes the other one.
* Calculations in `distinct` and `distinct_sort` know the actor and the context, like those in sorts. In
  upstream, `^actor(..)` and `^context(..)` are `nil` there.
* Loading on relationships that are loaded already keeps the order of their records. Upstream mixes it up
  when several records share a related one.
* `Ash.calculate` with an expression over a relationship that is not loaded is `nil` when there is no
  record to load it on. Upstream compares with the placeholder for what is not loaded.
* Relationship queries for the wrong resource are an `InvalidLoadQuery`, instead of errors about the filter
  of the relationship.
* Sorts can use the aggregates and calculations that were added to a query by name, as documented.
* Values that are equal, such as the decimals `1.5` and `1.50` or the case insensitive strings `a` and
  `A`, are equal when the built in data layers sort, so that the next field decides about their order, and
  when they look for distinct records.
* Sensitive attributes of a changeset are `**redacted**` in its `Debug` output, like sensitive arguments. Upstream shows them,
  so that a password or its hash gets into the log.
* `EnumValue` has `labels`, the names in several languages.
* Records with the same primary key are kept apart when they are sorted in memory. Upstream returns the first of
  them several times, and loses the others.
* What the built in data layers load to sort by it stays on all records or on none. Upstream leaves it on
  those whose order depended on it.
* Streams by keyset continue after the values of the last record, instead of its keyset. Without a secret, a
  keyset with private fields refers to the record, which upstream does not find any more once a bulk destroy has
  removed it. They also go on when a hook or a runtime check leaves nothing of a batch, where upstream crashes.
* `max_concurrency` limits the threads of everything that a read loads, and 0 loads one thing after the other.
  Upstream uses the default limit for what is loaded on related records when the read itself only loads one thing,
  and has no limit with 0.
* The filter of a many to many relationship can refer to the actor. Upstream has no actor when it applies the
  filter to the loaded records again, so that it usually finds nothing.
* Calculations without fields, such as `now()`, have their value in keysets, and are `nil` for a related record that
  does not exist. In upstream, keysets have `nil` there, so that the next page starts with the same record, and
  the ones of missing records have a value.
* Keysets are the same as upstream's, but encrypted ones can not be exchanged with Elixir. The
  sort of a many to many relationship is only once in the keysets of the records that are loaded through it.

Temporal resources in the ETS data layer:

* Everything that filters, sorts, calculations and aggregates of a read refer to is from the time of the read, as
  documented. Upstream finds the related records that are valid now.
* `Query::as_of` also applies to the sorts and aggregates that were added before it. In upstream, they are about
  the current time.
* Writes for a range of time can have identities that are checked before the write. They are checked at the start of
  the range, like those of a write from an instant on. Upstream refuses such writes.
* An update for a range that is not atomic fails with a stale record when the range does not touch the version that
  it is given. Upstream stores a version that ends before it starts, and shortens the other one.
* `now` as the default of an attribute is the time that the write is made for in bulk creates and upserts as well,
  as documented. So is `now` in `set_attribute` when a write is for a range: the start of it. Upstream takes the
  current time there.
* A change that is not temporal safe is an error once there is a record to change. Upstream also raises for bulk
  updates that find nothing.

Writing:

* `set_attribute` with an expression that only the data layer can evaluate, such as `expr(now())`, is
  an atomic update, or an `atomic_set` in creates, as the usage rules show it.
* The changes `after_action(..)` and `after_transaction(..)` do not prevent atomic updates of actions
  that have to be atomic, as documented. With `require_atomic? false` they are not atomic.
* `batch_callbacks` also decides whether bulk creates use `batch_change` or `change`, as documented.
* Bulk steps of a reactor always return a whole result, not a stream.
* Without a transaction, an error of the data layer only fails the record that it is about in bulk
  updates. Upstream reports it for all records of the batch, also for those that it has already written.
* A statement of the data layers in memory that fails leaves nothing behind. In upstream, records that a
  bulk upsert wrote before the error stay when there is no transaction.
* `error_count` is 1 after a rollback of `transaction: :all`. Upstream returns the error, and counts none.
* The options `select` and `sorted?` also work with atomic batches, `notification_metadata` with those of
  destroys, `stream_batch_size` for updates, and `touch_update_defaults?` with `return_skipped_upsert?`.
  Upstream ignores them there.
* `only_when_valid?` of validations, and of changes without a condition, also applies in bulk updates and
  destroys.
* Bulk upserts tell the data layer which identity they are about, also with `return_skipped_upsert?` and in
  Mnesia. Upstream does not, and inserts another record when a key is `nil`. Mnesia only returns skipped
  records when they are asked for, like ETS.
* Records that a bulk destroy returns are `deleted` with every strategy. Atomic validations of a bulk
  destroy are only about records that match its filter and limit.
* The results of bulk updates are in the order of the records. Upstream sorts them by the statement that
  they need, for example when optimistic locks make them different.
* Changes and validations see arguments after casting, with their defaults, when a bulk update goes
  through a stream. Upstream fills `^arg(..)` in their options with the raw input.
* Hooks around the action and after the transaction also run when the data layer gives up on a transaction
  that another action has opened, and see the error. Upstream throws it past them. The hooks can replace the
  error, but not make up for it with a record, and bulk actions report it whatever their options say.
  `process::is_rolled_back` tells hooks whether it still makes sense to do something.
* A panic in an `after_transaction` hook of a bulk action is an error of that record, and does not end the
  action. What other actions did in its hooks before it stops at an error is announced when it was committed.
  Upstream forgets those notifications, like the ones of actions in `after_transaction` hooks of generic actions
  with a transaction.
* Generic actions with `transaction? true` can return errors when the data layer has no transactions. Upstream
  crashes.
* The stream strategy checks the tenant of records that are given directly, or found by a query for another tenant,
  and validations that only have an atomic form.
* The `tenant` of a destroy also counts for records that were read without one. Upstream forgets it, and then
  asks for a tenant, or destroys nothing.
* `on_match: :missing` does what `on_missing` says, as documented.
* Records of a managed `belongs_to` are not created once a hook has made the changeset invalid. Upstream still
  creates them.
* Errors of managed relationships also know which input they are about when they end a transaction of the
  data layers in memory, as they do in AshPostgres.
* Atomic updates can refer to aggregates and related records of a resource with tenants, and their filters to
  `exists(Resource, ..)`, which are the ones of the tenant. Upstream reads them without one, which is an error.
  With Mnesia, it forgets such updates in bulk.
* `eager_validate?` of a managed relationship finds records by keys that still have to be cast, such as `"2"`
  for a number, and by the attribute in `value_is_key`.
* `bulk?` of a managed many to many relationship also relates records that are given as they are. Upstream
  returns them as related, but does not create the join records.
* Notifications that `after_action` hooks return also get the `action`, and the context of manual creates has
  the attributes that the changeset selects, like the one of manual updates.
* Notifications about records that a bulk create has rolled back are not sent, like those of updates.
* A bulk action with `transaction: :all` in another transaction leaves its notifications to that one, or
  returns them when it is asked to. Upstream always does both. `notify?` is also about the notifications
  that hooks return, for atomic updates in a transaction as well.
* Bulk actions with `return_stream?` always return a stream, of the items that are documented: records only
  with `return_records?`, and notifications only with `return_notifications?`. Upstream returns a whole
  result for what it writes in one statement, single records without a tag for atomic batches, all records
  of actions with hooks around them, and the notifications of updates instead of sending them.
* A destroy that fails in an `after_transaction` hook sends no notification, like creates and updates.
  Upstream sends some of them as part of bulk destroys.
* Generic actions without a result can return notifications.
* The preparations of a generic action know the actor of a scope, and whether the action is authorized, like its
  validations. Upstream only shows them the options that are given to the input.
* `argument_in` says "must be in". `any`, `all` and `negate` combine atomic validations correctly, and can
  describe `string_length`, `byte_size` and the presence of attributes.
* `absent` and `attributes_absent` with `at_most` or `exactly` work as documented. In upstream they never hold.
* Templates in the options of validations are filled in before arguments are compared with them in atomic
  updates, and messages show their values. Upstream compares with the template itself.
* Changing a primary key in the ETS data layer moves the record. Mnesia applies atomics, and only writes
  the attributes that change, where upstream writes a stale record back as a whole.
* Atomic validations also run when nothing changes, no records are returned, and
  `atomic_validation_default_target_attribute` is not the primary key.
* `cascade_destroy` and `cascade_update` use the domain of the request when the related resource has
  none of its own.
* The custom input of an interface can be in `args` when its transform keeps the name of the input.
* `value_is_key` with the only field of an identity also recognizes the records that are related already.
  Upstream needs `use_identities` for that, without which `type: :remove` finds nothing.
* Changes that only have an atomic form also work in single creates, like they do in bulk creates. The
  `after_batch` callbacks of an atomic update run in the order of the changes, where upstream reverses them.
* An `update_default` that is a plain value also counts in atomic updates and soft destroys. Upstream only
  applies functions there.
* Names in `skip_unknown_inputs` are about input with strings and with atoms as keys.
* An upsert does not fail because the eager check of its own identity finds the record to update.
* `atomic_ref` in an upsert is the stored value of a field that the upsert does not set, or only by its
  default. Upstream takes the incoming value, so that counting up does not work.
* Updates outside of a transaction group never lose concurrent changes.
* The error handler of an action gets every error of a create, update or destroy once.
* Filters of pub sub publications see what the publication loads, as documented.
* With `previous_values?`, nothing is published for a previous primary key that is not known, after an atomic
  bulk action for example. Upstream publishes to a topic with an empty key.
* Brokers also get the event of a publication when the `name` option is set.
* The ETS data layer only returns the attributes that are selected. After an atomic destroy, a publication can
  therefore not use an attribute that is not selected by default, like with every other data layer.
* A generic action does not run when a `before_transaction` hook adds an error to its input, as documented.

Types:

* `empty_values` of arrays works as documented. `less_than` and `greater_than` accept `nil` in atomics.
* Errors in embedded resources, in lists of them and in nested lists have the whole path.
* Lists report wrong items as well as a wrong length, and a union that is given with several errors in its
  value reports all of them. Upstream drops some, or shows a dump of them.
* `nil_items?` also works for lists of new types, and the constraints of items also apply to lists of
  expressions in atomic updates. Atomic updates of `:encrypted` attributes check the constraints of the
  value. Upstream only casts it, and may store something that can not be read any more.
* Constraints like `max` or `match` that are `nil` do not limit anything. Upstream raises, or compares with
  `nil`. Keyword attributes can be set to `nil`, too, and have records in them when they are read.
* Vectors, durations, ranges and tuples can be part of untyped maps that are embedded or encrypted, where
  upstream can not write them as JSON. Embedded values of `:url_encoded_binary` are Base64 for the same
  reason. The numbers of vectors have to be finite.
* `sort`, `read_action` and `include_source?` of embedded resources can be used. Upstream refuses them as
  unknown. `matches_type` recognizes their records.
* Invalid vectors and durations are reported with "is invalid". Upstream has no message for them.
* A tuple with encrypted fields is as unstable in storage as they are.
* What the `load` constraint of an embedded resource asks for is loaded for the actor of a read. Upstream
  loads it for nobody, so that field policies hide fields from everybody.
* Values of `:struct` with `fields`, but without `instance_of`, are maps. Upstream refuses all of them.

* Values can be loaded on in more places: on the fields of maps, keyword lists and tuples, as in
  `info: [part: [:label]]`, and several times on the same value, which adds up. Upstream reports an error for the first,
  forgets what was loaded before, and can not load anything on records that have a keyword list with resources.
* `is_loaded` looks into the records of `:struct`, and into lists of them. For upstream nothing is loaded there.

Authorization:

* An error in a check of a field policy fails the request. Upstream hides the field.
* A condition of a policy that is `nil`, such as `^context(:flag) == true` without a flag, matches nothing
  inside of `exists` as well. Upstream takes `exists(comments, nil)` for `exists(comments, true)`.
* An update or destroy is authorized for the record as it is when it is written. Upstream reads the record with the
  filter of the policies, and then writes it by its primary key alone, also when somebody else has given it to
  another owner in between. Only atomic updates are safe there. Here the filter is a part of the write, which fails
  with a stale record. That does not work for policies with checks at runtime, and when hooks run before the write,
  which may change the record themselves. Then the record is locked by the transaction of the action, and the policies
  are evaluated before anything else happens in it. This needs a data layer that can lock records
  (`Feature::Lock`), as PostgreSQL does. An update that leaves the keys alone uses `FOR NO KEY UPDATE` when the data
  layer has it, so that others can still refer to the record. Whoever else wants to write the record has to wait until
  the action is done, so a hook must not wait for another connection that does. With `transaction? false`, the policies
  are evaluated once more right before the write, and see what the hooks have changed. Bulk actions that go through the
  records leave out the ones that do not match any more, like atomic ones, or report them as forbidden.
* `id != ^actor(:id)` without an actor authorizes nothing. Upstream drops it when it reads or writes
  several records by their primary key, so that bulk actions with `:atomic_batches` ignore the policy, and
  creates and relationships do with the ids they look for.
* The scope is only given with the `scope` option, not in place of the actor. In `can` and similar functions, and
  in the `can_*` functions of code interfaces, a `nil` actor then stands for the actor of the scope.
* Values that records are only sorted by are hidden like selected ones. Upstream leaves the values of
  hidden calculations and unselected attributes on the records and, without a secret, in keysets.
* Aggregates in sorts and in filters from input only use records that the actor may read, like loaded ones.
  Upstream uses all records there, and leaves the value of such a sort on the result.
* Field policies also apply to the fields, filters and sorts of inline aggregates in input, such as
  `max(comments, field: :score) > 3`. With upstream, input can find out hidden values with them.
* Input needs access to every record on the way to a value also inside of `exists(Comment, ..)`, where
  `post.owner.name` needs the post. Upstream only looks at the last one of a path, the owner.
* `selecting` only passes for fields that will be returned. With upstream it also does for attributes that
  are not selected by default, and in changesets for every attribute.
* A bulk create without a transaction refuses records that can only be authorized once they are
  inserted. Upstream returns the same error, but keeps the inserted records.
* A policy with `access_type :runtime` needs no transaction when a filter can decide, and bulk actions run
  other checks in the transaction of each batch. Upstream fails for both.
* A manual check that can not decide without data also counts in policies with `access_type :filter`, the default:
  it is run on the records that the filters allow, and on the ones that are written. Upstream ignores it as soon
  as anything else becomes a filter, so that `forbid_if ManualCheck` does not forbid, and an
  `authorize_if ManualCheck` that has to pass counts as passed. As in upstream, reads do not find records with
  such a check alone. Where nobody sees the records, such as in aggregates, atomic updates and filters on
  relationships, they are read and checked before. Next to such a check, a filter check that is `nil` neither passes
  nor fails, as in a filter. `Config::ignore_undecided_manual_checks` does what upstream
  does. In field policies, which only support filter and simple checks, such a check is an error when it matters.
* Without `keyset_signing_secret`, a client can write keysets. When the application sorts by a field that is hidden
  on some records, the values in a keyset only count as far as other records show them: the page begins at the last
  record up to these values that the actor can read, and that shows its own ones. This is the record that the
  keyset is of, unless it has changed. In upstream, `["m", 0]` tells which of the hidden values come after `"m"`.
  Keysets with values of private fields are invalid, and the ones of sorts by expressions with fields that can be
  hidden refer to their record. `Config::trust_unsigned_keysets` does what upstream does.
* With `keyset_signing_secret`, a keyset is only valid for the resource, the read action, the sort and the tenant that it
  was made for, for any actor and filter. For another query, it is invalid like a forged one. Upstream accepts every keyset whose values fit
  the sort. There, when the application sorts by a private field, a client can use such a keyset in a sort by a field
  that it can write, and find the hidden value with a few pages. Encrypted keysets start with `AKE2` instead of `AKE1`.
* Attributes that a query does not select, but that its calculations and relationships need, are hidden like selected
  ones. Upstream leaves them on the records. `Config::show_hidden_dependencies` does so, too.
* Relationships can be loaded on records whose source attribute is hidden, also after an update. Upstream fails.
* `authorize_with: :error` and similar options also apply to records that a runtime check refuses. Upstream leaves
  them out without an error.
* `can` runs the runtime checks on the records that it is given for a read. Upstream says that it depends.
* A runtime check does not take a record for one that does not match a filter only because it is outside of the tenant
  or the `base_filter`. When it can not find out whether it matches, the record is not allowed. With upstream,
  `forbid_if expr(..)` lets such records pass.
* `now()` in a policy is the instant that is read, `as_of`, also when a policy that is false without looking at
  data forbids the request, which is the default. Upstream asks the clock then.
* `actor_absent()` is known without data, also in breakdowns and when choosing the policy whose
  `error_message` is used. Upstream shows it as `?`, and may use the message of a policy that does not apply.
* `filtering_on` describes its field, and the context of an `error_message` function has the tenant.
* With `authorize :always` or `require_actor? true` in a domain, everything that Ash reads on its own still
  works: aggregates, also those that are defined with `authorize? false`, loads, embedded values, records of bulk
  actions and `can`. Upstream raises for many of them.
* Policies can use a relationship whose `read_action` needs the actor when there is none, without an error.
* Records outside of a `base_filter` are no reason for the error of `authorize_query_with: :error`, and
  unrelated records none for that of a relationship with `authorize_read_with :error` and a limit.
* `allow_forbidden_field?` also hides a relationship whose query sorts by something forbidden.
* Policy charts follow what the policies do also for bypasses with several checks, `authorize_unless`,
  policies that end undecided, and conditions that contain `always()` or `never()`.
* The `name` of a check replaces its description in breakdowns, as documented.
* Breakdowns mark a policy as forbidden (`⛔`) when none of its checks decided, as in upstream's guide.
* The logged breakdown of an allowed request also says `Generated Filter: false`, and field policies log nothing
  about private fields that `private_fields :hide` hides. Upstream logs that no policy applies to them.
* `can_read` also explains that it needs policies without runtime checks when the resource has other authorizers.
  Upstream fails with their error for a strict check.
* Field policies that depend on the record also apply to the records of manual reads. Upstream skips them, unless
  the implementation runs the query of the data layer.
* After an update, fields whose policy needs related records are visible like after a read. Upstream may hide
  them. The ones of records that a bulk action destroyed can be hidden in both. Calculations that are loaded after
  a write see the hidden values that they need, like in a read. In upstream, they see that these are forbidden.
* Sorts by calculations and aggregates with field policies always work, and so do managed relationships that are
  hidden. A load that is forbidden after an update is a normal error, and `:atomic_batches` reports the errors of
  `authorize_changeset_with: :error`. Upstream crashes, or loses the error.

Reactors:

* When a step inside of a transaction gives up a transaction around it, the error goes through every reactor in
  between: hooks after a transaction hear of it, and plain steps and generic actions are undone. Writes are
  not undone on their own then, since the transaction takes them back. Upstream leaves all of it at once, so
  that nothing is undone in a reactor that runs inside of a transaction.
* Steps are undone in the reverse order of their completion, as documented. Upstream starts with the
  first one.
* What the steps inside of `group`, `around` and `recurse` did is undone, too, when a later step fails.
  So are steps that a guard only delayed.
* A step that halts inside of `compose`, `group` or `recurse` halts the whole reactor, which goes on there
  when it is resumed. Upstream goes on without a result, or fails.
* `transform` also applies to arguments that are a `value(..)`, an `element(..)` or an input that is
  changed itself, and nested steps see the changed inputs. Upstream ignores it there.
* Nested steps can refer to every step around them, and all kinds of steps work inside of `group` and
  `around`. Several steps can be added by a step while the reactor runs.
* `recurse` only needs one of `exit_condition` and `max_iterations`, and may run steps asynchronously, both
  as documented.
* The results of a `map` are always in the order of the source. `strict_ordering? false` fails upstream.
* A step that halts does not hide the error of one that fails at the same time. A panic in `undo` is an
  error of that step.
* References to unknown inputs and duplicate names of arguments are errors of the definition.
* Errors do not contain a dump of the step.
* `ash_step` also calls `compensate` and `undo` of types that implement a step.
* Undo actions of updates and destroys send no notifications either, since the ones of the step that
  is undone are dropped.
* The undo action of a `create` step does not need a `changeset` argument, as documented.
* Texts in `template` have `{name}` as placeholders, instead of being EEx. The message of `flunk` can
  have them as well.
* `return_stream?` of bulk steps does not exist, since bulk actions always return a `BulkResult`.
* Setting `rollback_on_error?` without a `transaction` is only an error when both are set explicitly.
* An action given to a bulk step is optional, and defaults to the primary one like everywhere else.
* Guards also apply to `bulk_update` and `bulk_destroy` steps. Upstream ignores them.
* The records that bulk steps return have all attributes, unless there is a `select`. Upstream only fills in
  the primary key then.

Tracing:

* The threads of the steps of a reactor also continue the spans of a tracer that is given in the options.
  Upstream only does that for configured tracers.
* Spans and events have the `domain` and the other general metadata everywhere, also where upstream leaves some
  of it out: in the spans of queries and changesets, and in the events of bulk updates and destroys. The
  `tenant` of hooks is the tenant. Upstream puts the actor there.
* Each batch of a bulk action has a `bulk_batch` span, as documented. Upstream starts an action, or another bulk
  destroy, for atomic batches, and sends the telemetry events of those as well.
* When there is nothing to load on written records, no authorization, and nothing that the primary read action
  prepares or validates, no query is built, so it has no span.
* The tracers of a scope are added to the given ones, as documented. Upstream ignores them, and `update_many` also
  forgets the ones that are given.
* The span types of notifiers and calculations are `Notifier` and `Calculate`, like upstream's type of span
  types says. Upstream emits `:notification` and `:calculation`.

Code interfaces:

* Wrong values of custom inputs are errors like the ones of other inputs. Upstream raises when a value violates
  a constraint, when a list of inputs is given, and for functions of destroys.
* The `changeset` option of functions for creates works, and so does `return_records?` in the `bulk_options` of
  functions for destroys. Streaming does not need the function with a `!`.
* `args` and `refs` in the options of a function for a calculation add to the arguments of the function. Upstream
  drops the arguments then.
* `can_*` without a record is `maybe` when it depends on the records. Upstream looks whether there is exactly one
  record in the whole table that the policies allow.
* The function of a domain for a read action with `get? true` returns a list, unless the `define` has `get?` as well.
* A query that finds several records where one is expected is always an error. Upstream raises when only some of
  them could be changed.

Signals:

* A bulk action always emits the signals of a batch together, as documented. Upstream emits them one at a
  time when a bulk create has `values` with `arg(..)`, or any bulk action some with `context(..)`.
* Emitting a signal in the wrong phase, without declaring it, or with an unknown name is an error that is
  returned, not one that is raised.

Project tasks (see `docs/cli.md`):

* `setup`, `codegen` and so on call the extensions that the configured domains use, and not every
  extension that is installed.
* The settings are a function in the project, `config::init`, and not a file per environment.
* The files of `gettext` are in `gettext/`, not in `priv/gettext/`.
* `verify` is new. Upstream verifies while it compiles.
* `install` creates one secret for keysets, for development and tests. It does not derive one from Phoenix's
  `secret_key_base`, since a project in Rust does not use Phoenix.

## Known weaknesses shared with upstream

What is unsafe in both, because closing it would change what correct requests return.

* Nobody notices a deadlock between a transaction that waits for a lock of ETS and one that waits for a lock of
  Mnesia. Give transactions over both a `timeout`, which ends the wait in ETS.
* `Ets` and Mnesia can not lock a record that is only read. When an update or destroy has hooks that run before the
  write, or checks at runtime, a record that somebody else changes while they run is written, although the actor may
  not be allowed to do that any more. Actions without hooks notice it.
* `before_transaction` and `around_transaction` hooks are a part of the action, so what they change does not count
  against the actor: the policies are evaluated for the last time right before the first of them. What somebody
  else changes from then on is not noticed, on any data layer.
* Without `keyset_signing_secret`, a client can write a keyset that refers to any record by its primary key. The
  page after it tells where this record belongs in the order, even when the actor can not read the record.
* A keyset stays valid for other actors, so that a new role does not end the pages of a client. When a sort takes its
  values from the actor or the context, as in `if(^actor(:role) == :admin, salary, guess)`, who gets the keyset of an
  administrator can compare the salary in it with the own `guess`. Do not sort like this by something secret.

## Not ported, on purpose

* Compatibility shims and deprecated functions, `use` macros, Spark's documentation and formatter
  support, and everything about hot code loading and compilation order.
* Consolidation of signal listeners by the compiler: they are found once, at runtime.
* `Extension.install`: `cargo ash extend` only adds an extension to the header. Extensions can use the
  `cargo_ash` library for installers of their own.
* Extensions of typed structs. Only resources and domains can have extensions.
* The operators `has` and `overlaps`. Upstream has modules for them, but neither its parser nor `expr` finds
  them. The functions `has` and `intersects` do the same.
* The type `:number` in the signatures of functions, which only `Ash.Query.Type` knows, and which nothing uses.
  A function can have a signature for each type of number.
* The setting `infer_generic_action_reactors?`. The type of what `run` gets says whether it is a reactor.
* The mode of Igniter in which `ash.install` writes a placeholder instead of a secret, for documentation.
* `Ash.Info.defined_extensions/1`, because a program can not list its types.
* The Ecto schemas of resources, and with them `attribute_ecto_type` of data layers. A data layer gets the values
  of a changeset, and stores them in the way of their type (`types::dump_to_native`) or in its own.
* Distribution over several nodes in the Mnesia data layer. Its Rust counterpart is a transactional,
  optionally disk backed, local store.
