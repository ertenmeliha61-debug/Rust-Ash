# Studio

Ash Studio is a page that shows how the actions of a backend work: how each one is called, what is checked and changed, who
may do it, what is written, who hears of it, and at which point a call can end with which error. It is made from the
definitions of the resources, so there is nothing to draw or to keep up to date.

`cargo run -p ash-studio --example shop` starts a small shop. The studio is the section "Developer" of its [admin pages](admin.md#the-section-for-developers),
which <http://localhost:4000/sign-in?as=sam> opens. With `SHOP_STUDIO=alone`, it is a page of its own at `/studio`. It needs no other
service, and has something of everything:

| Look at | for |
| --- | --- |
| `Order.place` | a [limit](limits.md) for each user, and a reactor that undoes its steps |
| `Order.ship` | a transition between [states](data.md#states). The data model has all of them |
| `Product.search` | a [cache](cache.md), with the actions that clear it. `Order.revenue` uses one in its function |
| `Order.open` | a receipt that is [sent later](jobs.md#after-another-action) as a [mail](messages.md), by `Order.send_receipt` |
| `Order.remind_staff` | an action for all records that need it, here orders that wait for more than two days |
| `Report.close_last_month` | a [schedule](jobs.md#at-certain-times), and `Report.close_month` with a [lock](limits.md#locks), and with [SQL](postgres.md#statements-of-your-own) and an action in one transaction |
| `Payment.hear_provider` | a [webhook](messages.md#webhooks-that-come-in) of the payment provider |
| `Shipment.prepare` | a call of [another system](remote.md), which a fake answers |
| `Product.reprice` | the [history](data.md#history) of a product, which every change of it is written to |
| `Product.change_photo` | a [file](files.md), which is sent with a form |
| `Review.delete` | an [archive](data.md#archive), from which `Review.restore` takes it back |

The page **Runs** shows when the schedules run next. The program says where it puts the mails. With `REDIS_URL`, its caches, limits and
locks are in [Redis](redis.md). With `SHOP_WAREHOUSE_URL`, a PostgreSQL database with the tables of
[`schema.sql`](../crates/ash-studio/examples/shop/backend/sql/schema.sql), `Report.close_month` and `Report.top_customers` work as well.

At <http://localhost:4000/admin/> are the [pages for staff](admin.md) of the same shop. The button there signs you in as `sam`,
without a password, which is only good enough for an example. A real application uses [`ash-auth`](auth.md).

```rust,ignore
let api = Api::of([Shop::domain()])?;
let rest = Rest::new(api.clone());
let graphql = GraphQl::new(api.clone())?;
let mut app = Router::new().nest("/api", rest.router()).nest("/graphql", graphql.router());
if cfg!(debug_assertions) {
    let studio = Studio::new(api)
        .title("Shop")
        // Each interface with the path where it is nested, also `Mcp`, `Realtime` and `FileApi`
        .interface("/api", &rest)
        .interface("/graphql", &graphql);
    app = app.nest_service("/studio", studio.router());
}
```

```toml
[dependencies]
ash-studio = { path = "../ash/crates/ash-studio" }
```

**Only mount it in development.** It shows policies, internal actions and source code to everybody who can open it, and
does not ask who that is. The code is only in builds with debug assertions, all the rest is always there.

## What it shows

* **Map**: the domains, their resources, and the actions of these. Dashed lines are signals, from the action that emits one
  to those that hear it. Other lines lead from an action to those that its reactor calls. Actions with a hollow mark can only
  be called by the backend itself. A clock means that an action starts by itself, at certain times or for certain records, and
  an arrow that another system starts it with a webhook.
* **An action**, from top to bottom in the order in which things happen. To the right is how a call can end early, with the
  status and message that the client gets. To the left is what else takes part: resources, signals, and other actions. What
  is in the same transaction has a frame around it. A reactor is drawn with all of its steps, and which of them are undone,
  tried again, or handle their own failure. At the end are the fields that come back. What [extensions](#extensions) add, such
  as a cache or a limit, is there at the time when it happens. The actions that hear a signal are below it.
* **The fields of an action**: what a client has to send and what it gets, see [below](#fields).
* **Data model**: the resources with their relationships and fields. Each field has its [name](dsl.md#names-for-people) in the
  language of the page, its type and limits, and its description. When an extension knows the states of a record, they are below
  the fields, with the actions that lead from one to another.
* **Runs**: what starts by itself or later, see [below](#runs). It is only there when the backend has something like that.

A click on anything shows the rest of it, such as the options, the code and where it was written, or how to call an action
with `curl` or GraphQL. `/` searches for the name of an action, a path, or a field of GraphQL.

Keep the page open while you work. When the backend was compiled and started again, for example by `cargo watch -x run`, the
page shows what is new or different, and marks it until you have opened it. Mistakes in the definitions, which Ash
otherwise only writes to the log when somebody calls an action, are at the top of the page.

## Functions and SQL

Much of the logic of an action can be in a function, or in an SQL statement that Ash knows nothing about. The studio reads
the source code of these, and shows below the step what they do, without anything to write for it:

* **Decisions** with all of their cases, loops, and what is worked out or given back
* **What is read and written**, with a link to the action that is called
* **How the call can be refused**: `AshError::invalid_argument("month", "is closed already")` has its own way out to the right. So have
  `ensure!`, `assert!`, `.ok_or(Problem::Missing)?` and `.map_err(|_| Problem::Wrong)?`. An error that is only passed on has none
* **Functions of your application** that are called, also in other files. The first sentence of their documentation is the
  title: `/// How many were sold in the last two weeks.` says more than `sold_lately(&product)`.
* **SQL statements of PostgreSQL**, clause by clause: which tables are read or changed, how they are joined, all conditions,
  what is added up, and what happens when a row is there already. The statement can be in a string, in a constant, in a file
  with `include_str!`, or made with `format!`.

It works for closures and functions in actions (also `error_handler` and `modify_query`), changes, validations, preparations,
calculations, checks and the steps of reactors, and for your own types that implement the traits of Ash. In the example shop, look at the actions of `Report`. The
examples in [`tests/logic`](../crates/ash-studio/tests/logic/main.rs) have the code first, and then what the studio says
about it. Those in [`tests/followed`](../crates/ash-studio/tests/followed/main.rs) are harder to follow, and
[`tests/backend`](../crates/ash-studio/tests/backend/store.rs) is a backend of a usual size.

Names mean what they mean for the compiler: `use billing::charge as pay`, `super::till::take()`, or two modules that end with the
same name. Methods are found by the type of the value, as far as the code says it: parameters, fields, statics, results of
functions, `Arc<Mutex<Till>>`, and what a pattern takes out of these. Behind `dyn Purse` or `impl Purse` is each type that
implements it, with a case for each when there are several. The other crates of the workspace that belong to the application are read as
well, also those that implement what a library only declares. Of variants with `#[cfg(..)]`, it is the one for this system. When a feature
of the package decides, the page says that there are several.

A closure or function that is given to another one is shown inside of that call, as "given to `retry`, which decides whether it runs".

### What it can not follow

What it shows is made by reading the code, and not by running it, so not everything can be followed. **It says so then**: at the
place where something is missing there is a line of its own, with the code and the reason. An action with such a place is marked as
"partly shown", also on the map and in the list, and so is the field of a calculation in the data model. So what is not shown and not marked is not in the functions of your application.

| Reason | What helps |
| --- | --- |
| It can be any of several functions | write down the type of the value, or use an [index](#with-rust-analyzer) |
| Which function it is, is only known when it runs: `(self.on_close)()` | a trait, whose types are known |
| No function or implementation was found, for example because a macro makes it | write the function without the macro |
| A macro of the application makes the code | a function instead of the macro |
| SQL that is only put together when it runs, or that can not be read | a whole statement in one text, with parameters |
| More than 12 calls away from the action, or more than 400 lines | `Studio::new(api).limits(20, 1000)` |
| The file was changed after the program was compiled, or is not on this machine | compile again |

Only functions and methods of your application get a mark, and only when they could do more than to work something out.

Code that runs without a call of its own is shown as well, when it does more than that: operators such as `+` and `==`, `From` behind a
`?`, `Display` in `format!("{till}")`, `Drop` at the place where the value is made ("when `Guard` is no longer needed"), and
`Future`, `Iterator`, `Serialize` or other traits that a value has which is given to another crate ("given to `pool.run`, which decides
whether it runs").

There is no mark for these, so keep them in mind:

* What **other crates** do themselves is only shown as a call.
* When only Rust knows the type of a value that is given to another crate, the studio does not know which traits it has. Write the type down.
* What is inside of the database, such as triggers and functions. [Your tests](#compared-with-what-really-happens) find what these write.
* Release builds do not know their source code, and show no logic at all.

A card on the canvas has room for about 60 lines, and says how many are missing. The panel of the step has all of them. The code itself is
always next to what is shown.

### With rust-analyzer

Rust finds out many types itself, and the studio does not. rust-analyzer does, and can write down what every name in the code means:

```sh
rust-analyzer scip . --output target/index.scip
```

When this file is there, or `index.scip` in the folder of the workspace, the studio uses it, and goes on without it for files that
were changed since. It takes about a minute for a workspace with 1000 files, so do it before a review or in CI, and not after every
change. rust-analyzer installs the component `rust-src` with rustup when it is missing. It knows nothing about code inside of `macro_rules!`.

### In CI

`cargo ash doctor` lists all places that can not be followed, as warnings of the check `logic`. With `--strict`, it fails, so that no
code gets in that nobody can review here. `cargo ash install --server` adds the check to `src/bin/ash.rs`. In a project that exists
already, add it there after the call that configures Ash:

```rust,ignore
ash_studio::add_check(|| {
    let domains = configured_domains();
    Ok(Studio::new(Api::of(domains.clone())?).domains(domains))
});
```

Other programs find the same in the document: `problems` of the kind `unseen` in `blueprint.json`, and the number of places in `unseen` of each
action.

### Compared with what really happens

Everything above comes from reading the code. The tests of your application run it, so they know more:

```sh
cargo ash test --strict -- --workspace
```

This runs `cargo test` with the arguments after `--`, and records which tables every action really writes. Then it compares them with
what the studio shows. What was written and is not shown is one more place that could not be followed, however it came about. With the
check `logic` in `src/bin/ash.rs` as [above](#in-ci), there is nothing to add to your tests:

```text
warning: Wallet.buy: It has written more than Ash Studio shows:
  It has written into wallet_log, which is not shown. The statement does not name this table: a trigger, a function or a
  reference of the database has written it.
```

* With `data_layer: Postgres`, PostgreSQL itself says what was written. So it does not matter how a statement was put together, and
  triggers, functions and `ON DELETE` are found as well. With other data layers, it is what Ash has written.
* An action that runs another one is only asked whether it shows that. What the other one writes is a matter of that action.
* Only actions that ran can be compared, and only in the ways in which they ran. A hint lists those that did not run at all. The
  other way around says nothing: an action writes less than is shown whenever a condition does not hold.
* `on_delete` in `references` is shown for the action that destroys the record. A trigger is not in the code, so tell the studio about
  its table, or nothing gets through with `--strict`: `Studio::new(api).database_writes(["wallet_log"])`.

What it does not find:

* Statements on connections that your application has opened itself, and not with `ash_postgres::Repo`.
* What happens in a thread that was started with `std::thread::spawn` or by another crate, because nobody knows which action it works for.
  Use `ash::process::spawn`, or `ash::process::capture`.
* What is only read, and what goes to other systems.

To see it on the page, let the tests and the program with the studio use the same folder:

```sh
export ASH_RECORD_WRITES="$PWD/target/ash-writes"
rm -rf "$ASH_RECORD_WRITES" && cargo test && cargo run
```

Such an action has a last card, "Seen when it ran". What you do in the program meanwhile is recorded as well, and is there after the next
start. In a single test, `ash::writes::Recorder` records, and `Studio::recorded` compares. The
[test of the example shop](../crates/ash-studio/tests/shop.rs) does that.

A recording asks PostgreSQL after every statement, so tests that count statements can fail with it. It needs debug assertions, and costs
nothing without the variable.

### Crates next to Ash

The studio knows what the functions of these crates do: `ash_cache::fetch(key, time, || ..)` with what happens when nothing is
there yet, `ash_cache::forget`, `ash_limits::check` and `with_lock`, `ash_messages::send`, `Later::new(Order, "remind")..add()` with a
link to the action, and calls such as `PAYMENTS.post("/charges")`, when `PAYMENTS` is a static with a `Remote`, or `payments()` a
function that returns one.

## Extensions

A cache, a limit or a schedule changes how an action works, but it is in no change or validation. So each extension says itself
what it does, with `describe_action` and `describe_resource`, and the studio shows it without knowing the extension:

```rust,ignore
impl Extension for Slow {
    fn name(&self) -> Atom {
        atom!("MyApp.Slow")
    }
    fn describe_action(&self, _: Resource, _: &Action) -> ActionDescription {
        let title = Said::new(
            "{seconds}초 기다림", "{seconds} 秒待つ", "Wait for {seconds} seconds", "等待 {seconds} 秒", "等待 {seconds} 秒",
        );
        let busy = Said::new("바쁠 때", "混んでいるとき", "when it is busy", "忙碌時", "繁忙时");
        let longer = Said::new("두 배로", "2 倍", "twice as long", "加倍", "加倍");
        let wait = Feature::new(Place::First, FeatureKind::Other, title.with("seconds", "5"))
            .case(busy, longer)
            .refuses(503, "unavailable", "this does not work right now, try again later");
        ActionDescription::default().feature(wait)
    }
}
```

* The `Place` of a **feature** says in which card it is: `First` is before the input is checked, `Allowed` after the policies, `Logic` with the changes and
  validations, `Before`, `Run` and `After` around the write, and `Committed` after the transaction. The kind chooses the icon.
* `code`, `note` and `case` are below the title. `refuses` is a way out to the right, and `link` something at the left.
* A **trigger** is how an action starts when nobody calls it. It is in the first card, next to REST and GraphQL. The studio says that
  policies are not asked then, so an extension has to start the action with `authorize: false`.
* `describe_resource` has the **states** of a field, and notes about the whole resource.
* A change, validation or preparation can have the same `Feature`s itself, with its method `features`. Then it is described wherever
  somebody uses it, also when the resource does not have the extension.
* What is filled into a sentence with `with` looks like code, apart from numbers and times. Fill in another `Said` for words.

**Nothing is shown twice.** Most extensions do their work with changes, validations, preparations and notifiers that a transformer
adds. When an extension has a feature for an action, the studio leaves these out. It goes by the name of the crate:

* The name of the extension begins with it: `Ash.Limits.Limited` and `AshLimits.Limited` are from `ash_limits`, `MyApp.Slow` is from `my_app`.
* So does the `name()` of the change. By default, that is the path of the type, such as `ash_limits::Guard`.
* `change run_later(:remind)` in a resource is left out as well when `run_later` is from the crate of such an extension. When there
  is one feature for each of them, the features have the conditions (`where`) and the source of these lines, in the same order.
* In your own crate, only what a transformer adds is left out. What is written in the resource stays.
* An extension of another crate that describes some actions of a resource, but not this one, has nothing to say about it. What its
  transformer adds here is left out as well. In your own crate it is shown, so that you see what you have not described.

So an extension with features has to describe all that it adds to this action, and has to use types with names for it, since
closures are shown as "Call a function".

## Runs

The page has a row for each schedule, for each condition, and for each action that others run later: when it runs, or after
which action, the next time in your time zone, whether the last time has worked and what was wrong, and how many wait, run
or have failed. It is read again every few seconds while you see it. A click on a row leads to the action.

The numbers are from `/studio/runs.json`, which asks whoever has called `ash::describe::report_runs_with`. That is the job queue. When
it can not say anything, the page only says so, and not why. The error of a run is shown as the queue has it, which is one more reason
to leave the studio out in production.

## Names

Next to the name of each domain, resource and action in the code is what people call it, in the language of the page: on the
map, in the list, and in the data model. The search finds actions by these names as well, in any language. They are the
[`labels`](dsl.md#names-for-people) in the backend. What has none, or is called the
same, is only shown with its name in the code.

## Fields

At the end of the logic, a click on the fields that come back opens a page with all fields of the action. The panel about how
to call it has a link to it as well. It has a table of the fields to send, with their types, limits and which of them are required, and
one of the fields that come back, with the status of the answer and which fields are only there when a client asks for
them. The action and each field have their names in Korean, Japanese, English, Traditional and Simplified Chinese. What has
no name in one of these languages is listed at the end, with what is left to write.

Below the tables are the same fields as TypeScript, with the names as comments, so that a person or an AI model that writes a
client does not have to guess or translate them:

```ts
export interface LineInput {
  /** ko: 주문 수량 · ja: 注文数 · en: Quantity · zh-TW: 訂購數量 · zh-CN: 订购数量. at least 1, at most 10 */
  quantity: number
}
```

`/studio/types.ts` has the types of all actions that clients can call, and `Studio::typescript` returns them without a server.
Give an AI model this address, or write the file into the repository of the client:

```sh
curl -o src/api.ts http://localhost:4000/studio/types.ts
```

The types are those of the REST API. Fields that are only there on request are optional in them. An action with a file is sent as a
form to [`FileApi`](files.md#over-http) instead, and its file is a `File`. JSON has no files, so the studio leaves out REST, GraphQL and MCP
for an action that can not do without one.

## Languages

The page is in Korean, Japanese, English, Traditional Chinese (as in Taiwan) or Simplified Chinese. It begins with the first
of them that the browser asks for, and the list at the bottom of the sidebar changes it. That is also true for the steps of
each action, such as `status 값이 :paid인지 확인`.

What you have written yourself is shown as it is: descriptions, and the messages of validations, which are also what clients
get. Write them in the language of your team. Only the names of fields can be in several languages, with `labels`.

## Titles

Changes, validations, preparations and checks of Ash are described by their options: `Set status to :shipped`. For your own
types, the name of the type is the title: `NormalizeSku` becomes "Normalize sku". Closures have no name, so give them a
`description` when the code does not say enough:

```rust,ignore
change after_action(|_, order, _| put_back_items(order)) { description "Puts everything on the shelf again" }
```

A hook that your own type adds in its code, such as with `changeset.before_action(..)`, is shown in the
[logic](#functions-and-sql) of the step that adds it, and not once more at the time when it runs.

## The document

`Studio::blueprint` returns what the page shows as JSON, also without a server. `/studio/blueprint.json` serves it, with an
`ETag`. Its format is described in [`blueprint.ts`](../crates/ash-studio/web/src/blueprint.ts). A sentence of the studio
has its text in English, and which phrase it is with what was filled in, so that it can be said in other languages. One of an
extension brings the texts of all its languages with it.

Other interfaces than those of Ash can be shown as well: implement `ash_api::Interface`, which lists the ways to call each
action.

## Inside of another page

The [pages for staff](admin.md) show the studio as one of their sections, with their own list, search, language and theme. Any React
application can do that. `StudioView` is the canvas or the fields of an action, with the inspector, and nothing around it:

```tsx
import { StudioView, namesOf, useBlueprint, type Route } from '../../ash-studio/web/src/embed.tsx'

<StudioView
  base="/admin/studio/"                       // Where `Studio::data_router` is, with a `/` at the end
  route={route}                               // { view: 'map' }, { view: 'data' }, or { view: 'action', id, tab: 'fields' }
  onNavigate={(route) => navigate(pathOf(route))}
  hrefOf={pathOf}                             // For links that somebody opens in a new tab
  language="zh-TW"
  theme="dark"
  besideResource={(resource) => <a href={recordsOf(resource)}>Records</a>}
/>
```

```rust,ignore
let app = Router::new().nest("/admin/studio", studio.data_router()).layer(only_developers);
```

* It fills its parent, which needs a height. It changes nothing of the document: no title, address, storage or key other than Escape,
  which closes the inspector.
* `useBlueprint(base)` is the same document, for a list or a title, and `namesOf(blueprint, language)` has all actions with what
  people call them, for a search. However many ask for it, it is only read once at a time.
* The page about [runs](#runs) is not part of it.
* Its colours are variables on `.ash-studio[data-theme]`. A stronger rule replaces them:
  `.developer .ash-studio[data-theme] { --ground: ..; --surface: ..; --ink: .. }`. Nothing outside of it gets any style.
* The sources are compiled by the other application, which needs `@xyflow/react` and `@dagrejs/dagre`. With Vite, put these and `react`
  and `react-dom` into `resolve.dedupe`, so that there is only one of each. TypeScript needs `allowImportingTsExtensions` and `ES2024`.

## Working on the page

It is a React application in `crates/ash-studio/web`. What `npm run build` makes of it is in `crates/ash-studio/assets`, and
gets into the binary, so nobody needs Node to use the studio. Commit both together.

```sh
npm ci
npm run dev       # with the shop at localhost:4000 (SHOP_STUDIO=alone), or the backend in ASH_STUDIO. With ?fixture it needs none
npm test
npm run build
npm run e2e       # needs Chrome, and starts the example shop
```

All texts are in `web/src/i18n`, with a file for each language. The compiler reports what is missing in one of them. Those
of the document come from `src/phrases.rs`. After a change there, `UPDATE_PHRASES=1 cargo test -p ash-studio --lib` writes
them to `phrases.json`. For another language, add a file and name it in `index.tsx`, with its fonts in `tokens.css`.
