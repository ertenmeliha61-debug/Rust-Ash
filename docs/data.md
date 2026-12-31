# States, archive, history, search, tables and switches

`ash-data` has the things that most backends need around their records. Each part works without the others:

| Part | What it does |
| --- | --- |
| [`States`](#states) | A state that only certain actions change |
| [`Archive`](#archive) | Deleted records can come back |
| [`History`](#history) | Who changed what, and when |
| [`Search`](#search) | Search in texts, also in Korean, Japanese and Chinese |
| [`table`](#tables) | Records as CSV and Excel files, and back |
| [`switch`](#switches) | Features that are only there for some |

The first four are extensions, and all of them say in Ash Studio what they do. A resource can have several, in any order.
With the feature `postgres`, the search uses the functions of PostgreSQL, and versions and switches are in tables.

```rust,no_run
use ash::prelude::*;
use ash_data::{Archive, History, Search, States, history};
use ash_jobs::Jobs;
use ash_postgres::Postgres;

enum_type! { pub Status { :placed, :paid, :shipped, :cancelled } }
resource! {
    pub Order, domain: Shop, data_layer: Postgres, extensions: [States, Archive, History, Search, Jobs];
    postgres { table "orders" }

    states {
        field :status
        initial :placed
        transition :pay, from: :placed, to: :paid
        transition :ship, from: :paid, to: :shipped
        transition :cancel, from: [:placed, :paid], to: :cancelled
        state :placed, labels: [ko: "주문 접수", en: "Placed", zh_TW: "已下單"]
    }
    archive { keep_days 90 }
    history { ignore [:updated_at] }
    search { fields [:customer, :note] }
    jobs { schedule :purge_expired, cron: "0 4 * * *", timezone: "Asia/Seoul" }

    attributes {
        uuid_primary_key :id
        attribute :status, Status, public?: true
        attribute :customer, :string, public?: true
        attribute :note, :string, public?: true
        update_timestamp :updated_at
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :pay { accept [] }
        update :ship { accept [] }
        update :cancel { accept [] }
    }
}
domain! {
    pub Shop;
    resources {
        resource Order { define :search_orders, action: :search_text, type: :read, args: [:query] }
    }
}

# fn main() -> ash::Result<()> {
let actor = opts! { actor: map! { id: 7 } };
let order = ash::create_input(Order, map! { customer: "김하나", note: "Ring twice" }, actor.clone())?;
let order = ash::update_input(&order, (), actor.clone().action("pay"))?;
assert_eq!(Shop::search_orders("하나", (), ())?.len(), 1);
ash::destroy(&order, actor)?;                   // It is in the archive for 90 days.
assert_eq!(history::of(&order)?.len(), 3);
# Ok(())
# }
```

## States

| `states` | |
| --- | --- |
| `field :status` | The attribute: an enum, an atom or a text. An atom is added when there is none. Default `:status` |
| `initial :placed` | The state of new records. Of a list, the first one is the default |
| `transition :pay, from: .., to: ..` | An update, or a soft destroy, that changes the state. `from` and `to` can be lists, and `from: :*` is any state |
| `state :paid, labels: [..]` | What a state is called for people |

The action itself is written as usual. When it runs in another state, it is refused with status 422, for the field:
`can not go from shipped to cancelled`.

* **Of several calls at the same time, only one wins.** The data layer checks the state in the same statement that changes
  it, also when the record in memory is old.
* With several states in `to`, the action says which one: `change transition_to(:refused), where: [..]`. A create chooses one
  of the `initial` states like that. It is `ash_data::transition_to`, and in a change of your own,
  `transition_to("refused").apply(changeset)`.
* The attribute is not writable. `Resource::verify` reports actions that accept it or set it with `set_attribute`, unknown
  states, and transitions from a state that nothing leads to. It does not see what your own functions do with
  `force_change_attribute`.
* An upsert that finds a record leaves its state alone.
* `ash_data::states::next(&order)` has the actions that are possible now, for buttons. Ask `ash::can` who may use them.
  `states::machine(Order)` has all states and transitions.

## Archive

| `archive` | |
| --- | --- |
| `attribute :archived_at` | The time at which it was destroyed. It is added when there is none |
| `restore? false` | Leaves out the action `:restore` |
| `purge? true` | Adds `:purge`, which deletes an archived record for good |
| `keep_days 90` | Adds the function `:purge_expired`, which purges what is older, and returns how many it were. It includes `:purge` |
| `cascade [:lines]` | Relationships whose records are destroyed as well |
| `keep_unique [:unique_mail]` | Identities that archived records still count for |
| `except [:audit]` | Reads that also find archived records, updates that also change them, and destroys that really delete |

* All destroy actions become soft, and all read actions leave archived records out, also when they are loaded as related
  records or counted. `:read_archived` only finds what is in the archive.
* **Identities** only count records that are not archived, so that the same address can sign up again. In PostgreSQL, their
  index gets `WHERE archived_at IS NULL`: generate a migration after you have added the extension. Restoring fails with
  `has already been taken` when somebody else has the value by then.
* **Upserts** never change an archived record or bring it back. By an identity, they create a new one. By the primary key of
  an archived record, they fail with `StaleRecord`.
* `cascade` calls the primary destroy action of the related records. When they use `Archive` as well, `:restore` brings back
  those that went with it, and not the ones that were destroyed before. This is for `has_many` and `has_one`. Records without
  `Archive` are gone, and `verify` warns about that.
* `:purge` does not cascade. Let the foreign keys do that, with `references [order: [on_delete: :delete]]` in the section
  `postgres` of the related resource.
* An archived record can not be updated, also when it was read before. That fails with `StaleRecord`.
* Clients can call `:restore` and `:purge` like other actions, when they are exposed: the interfaces find the record with
  `:read_archived`.

`:purge_expired` runs as whoever calls it. A schedule of [`ash-jobs`](jobs.md) has no actor, and is not stopped by policies.

## History

Each create, update and destroy adds a version, if something has changed. It has these fields:

| | |
| --- | --- |
| `resource`, `key` | The name of the resource, and the primary key as a text |
| `action`, `action_type`, `at` | `cancel`, `update`, and the time |
| `actor_resource`, `actor_key` | The resource and primary key of the actor. For a map, the `id` |
| `tenant`, `request_id` | The request ID is `context[:shared][:request_id]`, which `ash-server` sets |
| `changes` | `{"note": {"from": "Ring", "to": "Ring twice"}}`, with values as in JSON. Of a `sensitive?` attribute, only `{"changed": true}` |
| `input` | With `store_input? true`: what the caller has sent, with `(hidden)` for what is sensitive |

`history::of(&order)?` has the versions of a record, the latest first, and `history::of_key(Order, map! { id: id })?` those of
one that is gone. They are records of `history::version_resource(Order)`, for queries of your own.

* A version is written **in the transaction of the action**: there is none when the action fails, and no change without one. The old
  values are read again and locked first, so that they are right when several calls come at the same time.
* That takes two more statements for each write. Updates and destroys do not run as one statement, so bulk ones need
  `strategy: &[BulkStrategy::Stream]`. Without it, they are refused, and change nothing.
* In PostgreSQL, the versions are in the table `ash_versions`. Add the domain `ash_data::history::Versions` to the domains in
  `src/config.rs`, and `cargo ash codegen` makes it. `history::TABLE` is the SQL. It is in the repo `:default`, and so must be the
  resource.
* All other data layers have their versions in memory, as `history::MemoryVersion`. They are gone when the process ends.
* Changes past Ash, such as SQL of your own, are not seen. Neither are those of an `ON DELETE CASCADE`.
* Versions stay until you delete them. Nobody can read them over an API, unless you add the resource to one. Write policies
  then, because they contain values of all fields that are not sensitive.

Going back to an old version is not supported. Update the record with the values in `from`.

## Search

`search { fields [:name, :description] }` adds the read action `:search_text` with the argument `query`. It finds the records that
contain **all** words, in any of the fields. The best matches come first, and those in the first field count more. Without
a word, it finds everything. A query that is sorted already keeps its order.

| `search` | |
| --- | --- |
| `fields [..]` | One to four texts. Not sensitive ones, because a search tells what is in them |
| `languages [:english]` | Configurations of PostgreSQL. `:simple`, the default, takes words as they are. `:english` finds `runs` for `running`. With several, a match in one is enough |
| `partial? true` | Finds parts of words in all languages: `milk` in `milkshake` |
| `action :find` | Another name for the action |

A read action of your own uses it with `prepare search_by(:text)`, which is `ash_data::search_by` and takes the argument `text`. For a query in Rust, there is `search::matching(query, "green tea")`.

* PostgreSQL splits texts into words with `to_tsvector`, which does not work for Korean, Japanese and Chinese. When a word of the
  query has such characters, all words are searched as parts of the text with `ILIKE`. So `찌개` finds `김치찌개`.
* What people type is never syntax. Quotes, `-`, `or` and `%` only stand for themselves.
* In other data layers, and in memory, all words are searched as parts of the text, without case.
* Everybody who may call the action can search in all of the `fields`, also when a field policy hides one from them.

Small tables need no index. For more, put the output of `ash_data::search::index_sql(Product)?` into
[a migration of your own](migrations.md#sql-of-your-own). For one language, this is:

```sql
CREATE INDEX "products_search_simple_index" ON "products" USING gin ((
  setweight(to_tsvector('simple'::regconfig, coalesce("name"::text, '')), 'A') ||
  setweight(to_tsvector('simple'::regconfig, coalesce("description"::text, '')), 'B')));
CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE INDEX "products_search_text_index" ON "products" USING gin (
  (coalesce("name"::text, '') || ' ' || coalesce("description"::text, '')) gin_trgm_ops);
```

The second index is for `ILIKE`. It needs words of at least three characters. Shorter ones, which are common in Chinese and
Korean, read the whole table. PostgreSQL only uses these indexes when the search is the only condition: with a tenant, a
policy that filters, or `Archive`, it looks at the records that match those first, see
[fragments](postgres.md#fragments-of-sql). An index on these other conditions helps then.

## Tables

```rust
use ash::prelude::*;
use ash_data::table::{Export, Format, Import};

resource! {
    pub Product, domain: Shop, data_layer: Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, labels: [ko: "상품명", en: "Name"]
        attribute :price, :decimal, public?: true, labels: [ko: "가격", en: "Price"]
        attribute :sold_at, :utc_datetime, public?: true, labels: [ko: "판매 일시", en: "Sold at"]
    }
    actions { defaults [:read, create: :*] }
}
domain! { pub Shop; resources { resource Product } }

# fn main() -> ash::Result<()> {
let file = "상품명,가격,판매 일시\nTea,4.50,2027-01-31 09:00\n";
let report = Import::new(Product, "create")
    .timezone("Asia/Seoul")
    .opts(opts! { actor: map! { id: 7 } })
    .read(Format::Csv, file.as_bytes())?;
for problem in &report.problems {
    println!("row {}, {:?}: {}", problem.row, problem.column, problem.message);
}
assert_eq!(report.created, 1);

let mut file = vec![];
Export::new(Query::new(Product).sort("name"))
    .fields(["name", "price", "sold_at"])
    .language("ko")
    .timezone("Asia/Seoul")
    .opts(opts! { actor: map! { id: 7 } })
    .write(Format::Xlsx, &mut file)?;
# Ok(())
# }
```

`table::export(query, format, writer)` and `table::import(resource, action, reader, format, opts)` are the same without options. Both
block, so call them in `spawn_blocking` from async code.

**Export.** The columns are the public attributes that are not sensitive, or what `fields` says: public attributes, calculations and
aggregates. Policies apply, and columns that the actor never sees are left out. `language` takes the headers from the `labels`.

* Nothing in the data becomes a formula. In CSV, a text that begins with `=`, `+`, `-` or `@` gets a `'` in front, which the import
  removes again. In Excel, it is a text.
* Dates, times, numbers and booleans are real ones in Excel. A number with more than 15 digits is a text there, because Excel would
  round it. Lists and maps are JSON.
* CSV is written while the records are read. An Excel file is built in memory first.
* More than 100 000 records are an error. `limit` sets another number. A CSV file can have a part of the records by then.
* CSV begins with a mark that tells Excel that it is UTF-8. `without_bom` leaves it out.

**Import.** The headers are the names or labels, in any language, of what the action accepts. The case does not matter, and neither
does the order. Every row is one call of the create action, with its policies, changes and validations.

* **Either all rows are created, or none.** All rows are checked first, so the report has the problems of the whole file. The
  changes and validations of the action run twice for that. What only
  the database notices, such as a name that is taken, is reported for the first row that has it. Without
  transactions, as in ETS, the rows before that one stay, and `created` says how many.
* `keep_valid` creates the rows that are right. `dry_run` only runs the changes and validations.
* An empty cell is not given, so that the default applies. In CSV, dates are written as `2027-01-31`, and times as
  `2027-01-31 09:00`, in the `timezone` when there is no offset. JSON is accepted for lists and maps.
* Unknown headers are problems, or `ignore_unknown`. Files with more than 10 000 rows (`limit`), 20 MB (`max_bytes`) or 500
  columns are refused.
* CSV has to be UTF-8 with commas. In Excel, that is "CSV UTF-8". Of an Excel file, the first sheet is read, and the last results of
  formulas. The limit for bytes is about the file as it is sent, and an Excel file is compressed: only take them from people who
  have signed in.

## Switches

```rust,no_run
use ash::prelude::*;
use ash_data::switch::{self, Rule};
use ash_data::switch_on;

resource! {
    pub Order, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        create :buy_at_once { validate switch_on(:new_checkout) }
    }
}
domain! { pub Shop; resources { resource Order } }

# fn main() -> ash::Result<()> {
switch::set("new_checkout", Rule::percent(10).and_for(["7"]))?;     // or everybody(), nobody()
let actor = map! { id: 7 }.into();
if switch::is_on("new_checkout", &actor)? {
    // ..
}
switch::remove("new_checkout")?;
# Ok(())
# }
```

* A switch that nobody has set is off. `validate switch_on(..)` refuses the action then, with status 422.
* An actor is known by their primary key, or the `id` of a map. Who is among the first 10 percent is also among the first 20. Another
  switch has others. Without an actor, a switch is only on when it is for everybody.
* With the feature `postgres`, switches are in the table `ash_switches`: add the domain `ash_data::switch::Switches`, or use
  `switch::TABLE`. Without it, they are in memory, and have to be set when the program starts.
* The answer is kept for ten seconds in the [store](redis.md). So a change can take that long to reach all servers, when they do not
  share one.
