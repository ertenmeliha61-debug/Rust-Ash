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
| `Report.close_last_month` | a [schedule](jobs.md#at-certain-times), and `Report.close_month` with a [lock](limits.md#locks) and SQL |
| `Payment.hear_provider` | a [webhook](messages.md#webhooks-that-come-in) of the payment provider |
| `Shipment.prepare` | a call of [another system](remote.md), which a fake answers |
| `Product.reprice` | the [history](data.md#history) of a product, which every change of it is written to |
| `Product.change_photo` | a [file](files.md), which is sent with a form |
| `Review.delete` | an [archive](data.md#archive), from which `Review.restore` takes it back |

The page **Runs** shows when the schedules run next. The program says where it puts the mails. With `REDIS_URL`, its caches, limits and
locks are in [Redis](redis.md).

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
* **How the call can be refused**: `AshError::invalid_argument("month", "is closed already")` has its own way out to the right
* **Functions of your application** that are called, also in other files. The first sentence of their documentation is the
  title: `/// How many were sold in the last two weeks.` says more than `sold_lately(&product)`.
* **SQL statements of PostgreSQL**, clause by clause: which tables are read or changed, how they are joined, all conditions,
  what is added up, and what happens when a row is there already. The statement can be in a string, in a constant, in a file
  with `include_str!`, or made with `format!`.

It works for closures and functions in actions, changes, validations, preparations, calculations, checks and the steps of
reactors, and for your own types that implement the traits of Ash. In the example shop, look at the actions of `Report`. The
examples in [`tests/logic`](../crates/ash-studio/tests/logic/main.rs) have the code first, and then what the studio says
about it.

What it shows is made by reading the code, and not by running it, so there are limits. The code itself is always next to it:

* It needs the source files, on the machine where the program runs, and a build with debug assertions. A file that was changed after
  the program was compiled is left out until it is compiled again.
* Functions of other crates are only shown as a call. The same is true for methods of values whose type is not clear from the code,
  for functions in macros of your own, and for what is inside of the database, such as triggers.
* Parts of an SQL statement that are only known when it runs are marked. A statement that can not be read is shown as it is.
* A card on the canvas has room for about 60 lines. The panel of the step has all of them.

The functions of the crates next to Ash are known as well: `ash_cache::fetch(key, time, || ..)` with what happens when nothing is
there yet, `ash_cache::forget`, `ash_limits::check` and `with_lock`, `ash_messages::send`, `Later::new(Order, "remind")..add()` with a
link to the action, and calls such as `PAYMENTS.post("/charges")`, when `PAYMENTS` is a static with a `Remote`, or `payments()` a
function that returns one. They are found by these names, so write `ash_cache::fetch` and not only `fetch`.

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
