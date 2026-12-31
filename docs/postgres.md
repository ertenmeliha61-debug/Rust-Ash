# PostgreSQL

`crates/ash-postgres` is a data layer for PostgreSQL, the counterpart of AshPostgres. It reads and writes the records of
a resource with SQL, also with conditions on related records, aggregates over them, and limits for each source record.
[Migrations](migrations.md) are generated from the resources.

It needs PostgreSQL 14 or later, and does nothing else for one version than for another. Identities with
`nils_distinct? false` need 15, and the collation `pg_c_utf8` needs 17.

```rust
use ash::prelude::*;
use ash_postgres::{Postgres, Repo};

resource! {
    pub Post, domain: Blog, data_layer: Postgres;
    postgres { table "posts" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
    }
    identities { identity :unique_title, [:title] }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

Repo::connect("postgres://localhost/blog")?.start();        // once, before the first action
```

## Connections

`Repo::connect` has no encryption and the default settings of the pool, for local databases. Everything else goes
through a pool of the crate `r2d2` with a `Manager`, which takes a `postgres::Config` and any TLS implementation for
the crate `postgres`:

```rust
let tls = postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new()?);
let config = std::env::var("DATABASE_URL")?.parse()?;
let pool = r2d2::Pool::builder().max_size(20).build(Manager::new(config, tls))?;
Repo::new(pool).start();                                    // or .start_as(:analytics)
```

* The calls block the thread, like all of Ash. Directly in async code they panic with "Ash was called from async code",
  before anything is done. Use `tokio::task::spawn_blocking(|| ...).await` there, also for `Repo::connect`, see
  [Async programs](async.md).
* The timezone of every connection is set to UTC. Do not change it, and do not use a proxy that forgets the settings of
  a session, such as PgBouncer with transaction pooling, unless the timezone of the database is UTC.
* Statements are sent together with their parameters, and are not prepared.
* `Repo::connect` reports a wrong user, password or database at once. A server that can not be reached is tried for 30
  seconds, and the error says why it did not work. A pool of your own waits as long as its `connection_timeout`.
* A connection that comes out of the pool has two seconds to answer, or it is replaced. One that was used within the last
  10 milliseconds does not have to answer (`Manager::check_after`). When it broke in this short time, the next statement
  fails. It is not repeated, since it may have run.
* Do not set `min_idle(Some(0))` for a pool: when a connection breaks, `r2d2` does not tell the threads that wait for one
  that there is room for another, so that they wait for the whole `connection_timeout`.
* When the network breaks in the middle of a statement, the answer never comes. `Manager` therefore asks the server
  after a minute of silence whether it is still there (`keepalives_idle=60`, `keepalives_interval=10`,
  `keepalives_retries=3`), and gives up on what it could not send within a minute (`tcp_user_timeout=60000`, only on
  Linux). Values in the configuration take precedence, except for `keepalives_idle=7200`, which looks like none.
* The client can not interrupt a statement while the machine of the server still acknowledges packets, but PostgreSQL
  does not run, as with a virtual machine that is paused. Such a statement waits, also with a `timeout`.

## Options

| Option of `postgres` | |
| --- | --- |
| `table` | The name of the table. Required |
| `schema` | The schema of the table. By default the `search_path` decides |
| `repo` | The name of the database, for `Repo::start_as`. Default `:default` |
| `identity_index_names` | The names of the unique indexes, `[unique_title: "posts_title_key"]`. Default `{table}_{identity}_index`, as in AshPostgres |
| `constraints` | What to report for violations of constraints, by their names: `[score_is_positive: [fields: [:score], message: "must be positive"]]`. Both are optional |
| `migrate?` | Whether [migrations](migrations.md) are generated for the table. Default `true` |
| `references` | What foreign keys do, `[author: [on_delete: :delete]]`, see [migrations](migrations.md) |

The names of columns are those of the attributes, or their `source`.

## Violations of constraints

A violation is an error of the class invalid, so that no `pre_check_with` is needed. What it says depends on the name
of the constraint:

| Constraint | Known names | Error |
| --- | --- | --- |
| Any | the ones in the option `constraints` | its `fields` and `message` |
| Primary key | `{table}_pkey` | `has already been taken`, for the primary key |
| Unique index | that of an identity, `{table}_{columns}_key`, `{table}_{columns}_idx` | the `message` and `field_names` of the identity |
| Foreign key | `{table}_{column}_fkey` | `does not exist`, for the source attribute of the `belongs_to` |
| Foreign key of a table that refers to this one | all | `would leave records behind`, for the primary key |
| Check | `{table}_{column}_check` | `is invalid`, for the attribute |
| Not null | all | `attribute .. is required` |

* A constraint with another name, or an exclusion constraint, is reported as ``violates the constraint `name` ``,
  without a field. `constraints` gives it one, and a message.
* Names over 63 bytes are recognized as well, whether PostgreSQL has cut them off or shortened their parts. In a
  partitioned table, the names can also be made from that of the partition.
* Deferred constraints are checked by the `COMMIT`. Their error is about the resource whose table the constraint belongs
  to, or about the only one that was destroyed.
* A violation by a statement of a trigger, for example one that writes to an audit table, is an unknown error: it is not
  the fault of the input. What a trigger reports itself, as in `RAISE check_violation USING CONSTRAINT = '..'`, counts
  like a violation of the table.
* Other values that a column does not take are unknown errors, too: a text that is too long for a `varchar(n)`, or a row
  that no partition is for. So is a destroy when an `ON DELETE SET NULL` meets a column that is `NOT NULL`.
* The original error of the crate `postgres` is the source of the error (`error.find_source::<postgres::Error>()`).
  About wrong data (SQLSTATE class 22), such as a text that is not a number, only the source has the original message,
  because PostgreSQL quotes the value, which can be sensitive. The messages of `RAISE EXCEPTION` in your own triggers
  are passed on as they are.

## Types

| Type | Column |
| --- | --- |
| `:string`, `:atom`, enums | `text` |
| `:ci_string` | `citext` |
| `:integer` | `bigint` |
| `:float`, `:decimal`, `:boolean`, `:date` | `double precision`, `numeric`, `boolean`, `date` |
| `:uuid`, `:uuid_v7` | `uuid` |
| `:binary`, `:encrypted`, `:hmac` | `bytea` |
| `:utc_datetime`, `:naive_datetime`, `:time` | `timestamp(0)`, `timestamp(0)`, `time(0)` |
| `:utc_datetime_usec`, `:time_usec` | `timestamp`, `time` |
| `:duration` | `interval` |
| `:map`, embedded resources, unions, structs, tuples, keywords | `jsonb` |
| `{:array, type}` | an array of the type |

Other columns that PostgreSQL can convert work as well, for example `timestamptz`, `varchar`, `integer` or `json`. An
identity with a `:ci_string` needs `citext`, though, since a unique index on a `text` knows the case. Vectors, ranges,
`:term` and lists of lists can not be stored: `Resource::verify` reports them.

## What is supported

* Reading with filters, sorts, limits, offsets, selected attributes and row locks (`:for_update`, or a text such as
  `"FOR SHARE"`, `"FOR UPDATE NOWAIT"` or `"FOR UPDATE SKIP LOCKED"`). Pages by offset and keyset, and streams.
* All operators, and these functions in filters and sorts: `at`, `contains`, `count_nils`, `date_add`, `datetime_add`,
  `get_path`, `has`, `if`, `intersects`, `is_distinct_from`, `is_nil`, `is_not_distinct_from`, `length`, `rem`,
  `round`, `start_of_day`, `string_downcase`, `string_ends_with`, `string_join`, `string_length`,
  `string_starts_with`, `string_trim`, `type`, and `-`. What does not depend on the record, such as `now()`, `today()`
  or `ago(7, :day)`, is evaluated before the statement runs. Calculations with an expression are translated in place.
* `count`, `sum`, `avg`, `min`, `max`, `first`, `list` and `exists` of a query. `list`, and those over
  calculations, are computed from the records in memory.
* Creates, updates and destroys, one by one and in bulk, atomic updates, and upserts by primary key or identity.
* Transactions, with a `timeout`, see below.
* Tenants by attribute.
* Conditions on related records, see below, and loading them.
* Loading related records with a limit, offset, sort, page or `distinct` for each source record. All source records share
  one statement with a lateral join, which only reads the records that are needed.
* Aggregates over relationships, and over unrelated resources: loaded, in filters and sorts, and in policies. Loaded ones
  are only computed for the records of the page, and those over the same records together.
* `distinct` and `distinct_sort`.

An expression that has no translation is an error in a filter or sort. It is never left out, also not in the filters
of policies. Calculations, and the values of atomic updates, can be anything: they are evaluated in memory when there
is no translation. An atomic update locks and reads the records for that, and writes them in the same transaction, so
it is as safe, but slower. The same happens when an attribute has constraints that are checked with the value, and for
filters that raise an error, as with `authorize_with: :error`: all records that match the rest of the filter are read
then, also when there is a limit.

An aggregate that has no translation is computed in memory when it is loaded, from all records that it is about, and is an
error in a filter or sort. These are aggregates over a relationship that is manual or temporal, or over one in another
database, custom ones, those over a loaded calculation that is not an integer, `min` and `max` of a `:ci_string`, a
duration, a map or a list, `count` with `uniq?` of a duration or a map, and `list` of lists. In the same way, limits of a
relationship to another database apply in memory, after all of its records were read.

About writes:

* A write whose result can not be read, for example because something else has stored a value that the type does not
  know, is rolled back. That is why a single create, update or upsert outside of a transaction is sent between `BEGIN`
  and `COMMIT`, which takes two more round trips. An update or upsert is sent on its own when all attributes of the
  resource have types that can read every value: `:string`, `:ci_string`, `:integer`, `:float`, `:boolean`, `:uuid`,
  `:uuid_v7` and `:binary`. That matters for a counter that many want to change at the same time: the others wait for
  the `COMMIT`. So keep it in a resource without timestamps and the like. Destroys, and bulk updates that return no
  records, are always sent on their own.
* A bulk create is an error, and creates nothing, when a trigger skips some of its records.
* `Query::lock` also counts for bulk updates and destroys: `"FOR UPDATE SKIP LOCKED"` leaves out what others have
  locked, and `"FOR UPDATE NOWAIT"` is an error then. The records are locked at least as strictly as the write needs
  it. This is what a queue needs:

  ```rust
  let next = Query::new(Job).filter(expr!(state == "new")).sort("id").limit(1).lock("FOR UPDATE SKIP LOCKED");
  ash::bulk_update(next, "take", (), opts! { return_records: true, strategy: &[BulkStrategy::Atomic] });
  ```

  **Only the strategy `Atomic` does this in one statement.** With `AtomicBatches` and `Stream`, Ash reads the records
  first, as in upstream, and the lock ends with this read, so that two workers can get the same job. `transaction: :all`
  does not help, because it begins after the read. Put `ash::transact` around the bulk action when the action can not be
  atomic.
* Bulk writes with a limit, and what is evaluated in memory, lock the records before they write them. For an update, this
  is `FOR NO KEY UPDATE`, like in an `UPDATE`: others can still create records that refer to the locked ones. It is
  `FOR UPDATE` for destroys, and for updates of the primary key or an identity.
* An upsert with `upsert_fields: :replace_all` keeps a primary key that the database has generated.
* Upserts work with partitioned tables. The setting `ash.updated` tells whether a record was updated. It only exists
  until the end of the transaction.

## Related records

Expressions can use related records that are in the same database: `author.company.name == "Ada"`,
`is_nil(author.name)`, `exists(comments, likes > parent(likes))` and `exists(Comment, post_id == parent(id))`. They
become subqueries of the same statement, in the filters of reads, aggregates and bulk actions, in policies, in the
conditions of atomic updates, destroys and upserts, and in sorts and the values of atomic updates.

* All kinds of relationships work: `belongs_to`, `has_one`, `has_many`, `many_to_many`, and those `through` others,
  also of a resource to itself. Related are the records that loading the relationship returns: with its filter, the
  filter of its read action, the base filter, and the tenant.
* A missing record is `nil`: `is_nil(author.name)` finds the posts without an author, and `not (author.name == "Ada")`
  does not. Use `not exists(author, name == "Ada")` for "not by Ada, or by nobody".
* A filter with a path to many records matches when it does for one of them, and all conditions on the same path are
  about the same record: `comments.likes > 5 and comments.hidden == false`. `not (comments.likes > 5)` finds the posts
  with a comment that has at most 5 likes. For "no comment has more", use `not exists(comments, likes > 5)`. The same
  goes for a `has_one` when the table has several records for it, which nothing but a unique index prevents.
* A value can only come from a relationship to one record. That is about sorts, calculations, the values of atomic
  updates, and what is in the `parent(..)` of `author.exists(books, ..)`. Calculations and atomic updates are evaluated
  in memory otherwise, but in a filter or sort it is an error.
* An `EXISTS` is fast when the columns that relate the records have an index. PostgreSQL does not make one for a
  foreign key.

These relationships can not be used in filters and sorts, but they can be loaded. It is an error, and never a filter
that finds more:

* Manual ones, those with `no_attributes?`, and those that only lead to some of the records: with a `limit` or
  `offset`, or a `has_one` with `from_many?` or a `sort`.
* When the read action of the relationship has hooks such as `before_action`, a `modify_query`, a limit, or is manual.
* When the records have tenants by schema (`strategy :context`), or are temporal.
* Those whose keys have types that loading a relationship tells apart, but SQL does not, such as an integer and a float,
  an atom and a string, or a `:string` and a `:ci_string`. Strings and UUIDs can be keys of each other, and so can
  `:atom` and enums. Maps with `fields`, embedded resources and unions can not be keys, and with a `filter` or `sort` of
  the relationship, durations and other maps can not be either.

Records in another data layer or another `repo` can not be joined. Ash reads them first, and then filters by their keys.
This gets slow when there are many of them. A condition that compares them with a field of this database, such as
`exists(comments, likes > parent(likes))`, can not be read first, and is an error.

## Fragments of SQL

`fragment` puts SQL into an expression, for what Ash has no function for. It works wherever expressions do: in filters, policies
and field policies, calculations, the values of atomic updates, and in `validate expr(..)`:

```rust
policies {
    policy action_type(:read) {
        authorize_if expr(fragment("lower(?) = lower(?)", owner_mail, ^actor(:mail)))
    }
}
calculations {
    calculate :rank, :float, expr(fragment("ts_rank(to_tsvector('simple', ?), plainto_tsquery('simple', ?))", title, ^arg(:text))) {
        argument :text, :string
    }
}
```

* Every `?` is one of the other arguments: a field, or a value, which is always sent as a parameter and never becomes a part of
  the SQL. The text is a literal, so it can not contain input either. `\?` is a question mark.
* A field is its column. For a function that only takes one type, cast it: `?::uuid`, or `?::integer` for a whole number, which is a
  `bigint` otherwise. Datetimes are in UTC, as a `timestamp` without a timezone.
* Only PostgreSQL knows the type of the result. As a condition it is a `boolean`, and next to an operator it has the type of the
  other side. A calculation has the type that it declares, and an attribute its own. Anywhere else, say it with
  `type(fragment("now()"), :date)`. When it is not clear, the query is an error, because a wrong guess could change who a policy
  lets in.
* A fragment can end in an error, so it is only evaluated for records that match the other conditions. PostgreSQL does not
  use an index for it then. It can when the fragment is the only condition.
* When a part of an expression has to be evaluated in memory, such as the error of a validation, PostgreSQL computes the
  fragments in it with one more statement for each record.
* Parentheses and quotes have to match, and `;`, comments and `$1` are refused.

`fragment(f, ..)` with a function of Rust only works in memory, and not in filters.

## Statements of your own

`Postgres::query` and `Postgres::execute` run a whole statement, for what is more than a part of an expression. They take the
same arguments as the functions of a client of the crate `postgres`, after the resource, and return its rows, or how many
there were. The resource only names the database (`repo`). This action closes a month:

```rust
resource! {
    pub Month, domain: Books, data_layer: Postgres;
    postgres { table "months" }
    attributes {
        attribute :name, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :total, :integer, public?: true
    }
    actions {
        defaults [:read, create: :*]
        action :close, :integer {
            argument :name, :string, allow_nil?: false
            transaction? true
            run |input, _| {
                let name = input.get_argument("name").to_string();
                let close = "UPDATE entries SET closed = true WHERE month = $1 AND NOT closed";
                let closed = Postgres::execute(Month, close, &[&name])? as i64;
                let sum = "SELECT coalesce(sum(amount), 0)::bigint FROM entries WHERE month = $1";
                let total: i64 = Postgres::query(Month, sum, &[&name])?[0].get(0);
                ash::create_input(Month, map! { name: name, total: total }, ())?;
                Ok(closed)
            }
        }
    }
}
```

When the month has been closed before, the last step fails, and no entry stays closed.

* In a transaction, the statement is a part of it, also in a savepoint and in the threads of `process::spawn`. It sees what the
  action has written, and is committed or rolled back with it. The `timeout` counts for it, too. Hooks of
  creates, updates and destroys such as `before_action` and `after_action` run in one. A read or an `action` has one with
  `transaction? true`, and so does everything inside of `ash::transact`.
* An error rolls back the transaction like the error of a write, whatever becomes of the error. That is also so for an error
  that was to be expected, like a division by zero.
* Without a transaction, the statement runs alone on a connection of the pool, and has an effect as a whole or not at all.
* **Nothing of Ash looks at the statement.** Policies and tenants do not apply to it: say `WHERE org_id = $1` yourself. It has no
  validations and hooks, and sends no notifications.
* Send values as parameters (`$1`), and never as a part of the text. PostgreSQL decides which type a parameter has: a `bigint`
  takes an `i64`, and not an `i32`. A cast says something else, as in `$1::text::uuid`. The features of the crate `postgres`
  add types, such as `with-uuid-1`.
* The violation of a constraint is an error of the resource as [described above](#violations-of-constraints) when the constraint
  belongs to the table of the resource. All other errors have the message of PostgreSQL, also when records of other tables
  would be left behind.
* No error contains a parameter. With a logger at the level `debug`, the crate `tokio_postgres` does write them into the log.
* It blocks the thread, like all of Ash, and panics in [async code](async.md).

[`cargo ash test`](studio.md#compared-with-what-really-happens) finds out which tables your statements really write, and whether a review with
Ash Studio shows them.

Ash has to know about the transaction, and others use the connection later. So these are errors, and are not sent:

| Refused | Instead |
| --- | --- |
| `BEGIN`, `START TRANSACTION`, `COMMIT`, `END`, `ROLLBACK`, `ABORT`, `PREPARE TRANSACTION`, `SET TRANSACTION` | `ash::transact`, or `transaction? true` in an action |
| `SAVEPOINT`, `RELEASE` | `DataLayer::transaction`, see [Transactions](#transactions) |
| `SET` without `LOCAL`, `RESET` | `SET LOCAL` in a transaction. `SET CONSTRAINTS` is fine |
| `LISTEN`, `UNLISTEN`, `DISCARD`, `DEALLOCATE ALL` | a client of your own. `NOTIFY` is fine |

* Only the beginning of a statement is looked at, without comments. What stays on a connection in another way is not
  recognized: use `pg_advisory_xact_lock` and not `pg_advisory_lock`, `set_config(.., true)` and not `false`, and
  `ON COMMIT DROP` for temporary tables. The same goes for `PREPARE`.
* PostgreSQL only takes one statement at a time, so that `SELECT 1; COMMIT` is an error.
* A `DO` block or a procedure with a `COMMIT` in it is an error of PostgreSQL in a transaction, which is rolled back then. Outside
  of one it works, for example to delete a lot in steps. What it has committed stays when a later step fails.
* `SET LOCAL` does nothing outside of a transaction. A `statement_timeout` that it sets can only make the `timeout` of the
  transaction stricter.
* `COPY .. FROM STDIN` and `COPY .. TO STDOUT` are errors, because there is nothing to send or receive the data with.

## What is not supported

Combination queries, tenants by schema, temporal resources, and extensions with functions or operators.
`distinct` by a duration, together with a row lock, or with a filter that raises errors. Using them is an error. Of a
resource with `strategy :context`, reading in a tenant and every write are errors, also with `global? true`.

A statement can have 65,535 values, and conditions can nest about 1000 levels deep. A list on the right side of `in`
is one value.

## Differences to the data layers in memory

**Look at these before you write policies.** A policy is a filter, so a difference decides who can see a record.
Inside of `not`, and in `forbid_if` and `forbid_unless`, a condition that matches less often lets more records
through. Of the differences below, that is so for a comparison of the text `""` with `nil`, for a `nil` in both lists
of `intersects`, for a `has_one` with several records, for paths into something that is neither a map nor a list, and
for the last digits of quotients: `not (price / 3 == other)` can match here, and not in memory.

* `<`, `<=`, `>` and `>=` on texts depend on the collation of the column. With the collation `en_US.UTF-8`, "a" is
  less than "B", and in Ash it is not. Do not compare texts like that in policies, unless the column has the collation
  that you expect.
* Texts are ordered by the collation of the column, and not by their code points. This is about sorts, `<`, `min`,
  `max` and pages by keyset, which agree with each other. A column with `COLLATE "pg_c_utf8"` (PostgreSQL 17)
  has the order of Ash. The collation `C` has it as well, but there, `string_downcase` only knows ASCII.
* `:ci_string` and `string_downcase` use the lowercase of the database, which can differ for a few characters, such as
  `İ`.
* Without a sort, records come in any order. Records that a sort does not tell apart, too.
* Integers of attributes must fit into 64 bits. A larger one is an error of its field. In filters, and in between of
  an expression, integers can have any size. An integer and a float that are the results of the same `if` or `||` are
  both floats, which do not know all integers from 2^53 on.
* Results of `+`, `-` and `*` with decimals have all digits, where Ash rounds to 34. Quotients in filters have 40
  digits after the point.
* PostgreSQL evaluates the parts of a condition in any order. Conditions that can fail, like a division, are only
  evaluated for records that match the others, so that there may be no error where memory has one.
* The first operand of `or` that is true is its result, so that `text or flag` can be a text. As a condition that
  makes no difference. As a value, as in `(text or flag) == true`, it is an error when an operand other than the last
  is not a boolean.
* The atom `false` is not true, but the text `"false"` is. A value that can be either of them, such as
  `kind || title`, can not be a condition.
* A value that can be a `:ci_string` or a text with case, such as `ci || title` or `if(flag, ci, "Ada")`, can only be
  compared with another `:ci_string`. Other comparisons, sorting by it, and functions of texts are errors.
  `type(.., :ci_string)` says what is meant. A text without letters, as in `ci || ""`, is fine.
* Embedded resources, maps with `fields` and unions that contain a `:ci_string` can not be compared as a whole.
* When there are several records for a `has_one`, any of them can match, also inside of `not`. In memory, only the first
  one counts. So `forbid_if expr(ban.active)` can show a record with an active and an old ban, which ETS hides. Use a
  `has_many` with `exists(bans, active)` in policies, or a unique index.
* A path into something that is neither a map nor a list, such as `meta[:a][0]` when `a` is a number, has no known
  value, so that the record does not match, whatever else the filter says. That is also so inside of
  `exists(Resource, ..)`, which only finds nothing in memory. Among many related records, ETS stops at the first one
  with such a value, so that their order decides. Here, the others can still match, and a `forbid_if` can show a record
  that ETS hides.
* An empty text is not equal to `nil`. In memory, `"" in ["a", nil]` is true, and `is_distinct_from("", nil)` false.
* A `nil` in a list is equal to nothing in `intersects`. In memory, it is equal to another `nil`.
* Records with a `nil` in the keys of an identity never conflict, unless the identity has `nils_distinct? false`. The
  upserts of the data layers in memory do the opposite. An upsert by an identity with a `where` creates a record that
  does not fulfill this condition itself, where ETS updates the one with the same keys.
* Atoms in maps without `fields` are texts when they are read again, also as keys, and dates and decimals in them as
  well. Numbers keep their digits, except that `-0.0` becomes `0.0`. `true` and the text `"true"` are equal at a path
  into a map, but not inside of two maps that are compared as a whole.
* `null` in a column with JSON is `nil`, like `NULL`. Ash only writes `NULL`.
* An `:hmac` can only be compared with values that are hashed first, and with others that have the same key.
* Durations are read as months, days and seconds: an hour becomes 3600 seconds.
* A text can not contain the character `\0`. Dates that are written start in the year -4713. PostgreSQL has later ones than
  the year 9999, but reading them is an error.
* A float that gets too large or too small in an expression is an error, and so is an interval or a date. In memory,
  small floats become zero, and dates can have years before that.
* A custom type is compared and sorted by what it stores.
* A wide `or` of conditions about related records can be slow, because PostgreSQL compiles such a statement first (JIT).
  With `jit=off`, for example by `ALTER ROLE .. SET jit = off`, 60 `exists` took 27 ms instead of 3.5 s.

## Transactions

* A transaction keeps one connection until it ends. `ash::transact`, and an action that runs inside of a transaction,
  join the one that is open. `DataLayer::transaction` starts a savepoint in it. A panic rolls back.
* The `timeout` of a transaction starts before it has a connection, and includes the wait for one, every statement and
  the `COMMIT`. The last statement can end up to 10 milliseconds later. A stricter `statement_timeout` of the role or
  database stays, and its error is not a timeout of Ash. The timeout of a transaction inside of another one is ignored,
  as in all data layers.
* After an error of a write, everything around it up to the next savepoint is rolled back, whatever happens to the
  error, because PostgreSQL does nothing any more after it. This is about the functions of `data_layer`: an action that
  fails because of an error of the database gives up the whole transaction, also in a savepoint. An error of a read
  leaves the transaction as it was when it was to be expected, like a division by zero or a number that is too large.
* Threads that are started with `process::spawn` or `process::run_all` belong to the transaction or savepoint that they
  are started in. They share its connection, so that their statements run one after the other. While a thread is in a
  savepoint, the others wait for its end, since a rollback would undo their writes as well.
* The end of a transaction or savepoint waits for the savepoints of its helper threads, and refuses everything that
  they begin after that: "the transaction has already ended". Wait for them (`Task::join`) before the body returns,
  because such an error can give up on the transaction.
* Do not wait in a savepoint for a thread that was started before it: they would wait for each other. That is an error
  once nothing has happened in the savepoint for five minutes. `Repo::nested_transaction_timeout` sets another time.
* Savepoints are made for data layers. Ash itself, like upstream, only knows the whole transaction: the notifications of
  an action in a savepoint that was rolled back are sent when the transaction around it is committed.
* An error of the `COMMIT` itself, because of a deferred constraint for example, rolls back. When the connection breaks
  during the `COMMIT`, nobody knows whether it has worked, and the error can only say that the connection broke.

### With other data layers

`ash::transact(&[Session::resource(), Post::resource()], ..)` over resources in PostgreSQL and in ETS or Mnesia opens
one transaction for each. The first one is the outermost, and is committed last. There is no protocol that makes one
step of these commits. So **name the resource in PostgreSQL last**: its `COMMIT` comes first then, and when it fails,
because of a deferred constraint or a broken connection, the others are rolled back. In the other order, they have
committed already. ETS only has transactions with a `transaction_group`; without one, what was written to it stays in
any case. With two databases in PostgreSQL (`repo`), either order can commit half.

## Tables for tests and development

`CreateTable::new(Post).run()?` creates the table of a resource with its primary key and the unique indexes of its
identities, and `Postgres::drop_table(Post)?` removes it. `CreateTable::statements` returns the SQL. This is **not a
migration system**: it does not change a table that exists, and does not know foreign keys, defaults or other indexes.
Use [migrations](migrations.md) for everything that has data.

## Running the tests

The tests need a database in which they may create schemas and the extension `citext`. Without `ASH_POSTGRES_URL` they
say that they are skipped, and pass.

```sh
ASH_POSTGRES_URL=postgres://user:password@localhost/ash_test cargo test -p ash-postgres
```

Most of the semantics are covered by the tests in `tests/suite/parity`, which run the same generated queries and
writes on ETS and on PostgreSQL, also about related records. `ASH_POSTGRES_SEED=1` generates others.
