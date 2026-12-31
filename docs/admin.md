# Pages for the people who look after an application

`ash-admin` serves pages for support, sales or whoever else works with an application in production: they find and change
its records, and see what the jobs in the background do. There is nothing to write for it. Lists, forms and buttons come
from the resources, in Korean, Japanese, English, and Traditional and Simplified Chinese.

[Ash Studio](studio.md), which shows developers how each action works, can be a [section](#the-section-for-developers) of these
pages, for those who are given it.

* [A complete program](#a-complete-program)
* [Who can do what](#who-can-do-what)
* [Sections and owners](#sections-and-owners), and [the section for developers](#the-section-for-developers)
* [What the pages show](#what-the-pages-show)
* [Jobs](#jobs)
* [Options](#options)
* [What is not supported](#what-is-not-supported)
* [The page itself](#the-page-itself), with a [licence of its own](#licence)

## A complete program

```rust,no_run
use ash::http::RequestExt;
use ash::prelude::*;
use ash_admin::Admin;
use axum::{Router, extract::Request, middleware, response::Response};

resource! {
    pub Order, domain: Shop, data_layer: Ets;
    resource { labels [ko: "주문", ja: "注文", en: "Order", zh_TW: "訂單", zh_CN: "订单"] }
    attributes {
        uuid_primary_key :id
        attribute :number, :string, public?: true, allow_nil?: false,
            labels: [ko: "주문 번호", ja: "注文番号", en: "Number", zh_TW: "訂單編號", zh_CN: "订单编号"]
        attribute :paid, :boolean, public?: true, allow_nil?: false, default: false,
            labels: [ko: "결제 완료", ja: "支払い済み", en: "Paid", zh_TW: "已付款", zh_CN: "已付款"]
    }
    actions {
        defaults [:read, :destroy, create: [:number]]
        update :pay {
            labels [ko: "결제 완료로 표시", ja: "支払い済みにする", en: "Mark as paid", zh_TW: "標記為已付款", zh_CN: "标记为已付款"]
            change set_attribute(:paid, true)
        }
    }
}
domain! { pub Shop; resources { resource Order } }

/// Finds out who it is. A real application looks up the session of a cookie.
async fn sign_in(mut request: Request, next: middleware::Next) -> Response {
    let cookie = request.headers().get("cookie").and_then(|cookie| cookie.to_str().ok());
    if cookie == Some("session=ada") {
        request.set_actor(map! { name: "Ada", role: "staff" });
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let admin = Admin::new([Shop::domain()])?
        .title("Shop")
        .sign_in("/login")
        .allow(|actor| actor["role"] == "staff".into());
    let app = Router::new()
        .nest_service("/admin", admin.router())
        .layer(middleware::from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

A larger one, with jobs, owners and the section for developers, is in the repository:
`cargo run -p ash-admin --example admin --features studio`.

## Who can do what

1. **`allow` decides who gets in.** Without it, nobody does. It gets the actor of the request, and is asked for each one,
   in a thread that may block. Whoever is not signed in gets 401, and whoever is not allowed 403. The page itself has no
   data in it, and says what is missing.
2. **The policies of the resources decide the rest.** Everything runs as the actor, through [`ash-api`](web.md). Nobody
   sees or changes more here than in any other interface.

Only what is public is there: fields, arguments and actions with `public?: false` are not even named. Sensitive fields
are left out as well, also in filters and sorts, by which their values could be guessed. As an input, they are an empty
field for a password.

Every call needs the header `x-ash-admin: 1`, which other sites can not send, so a cookie is enough to sign in. The page
can not be put into a frame.

## Sections and owners

The pages have three sections: the records, the background jobs, and [how everything works](#the-section-for-developers).
Everybody who gets in has the first two, unless you say something else. Owners can give each person other ones, on the page
"Permissions":

```rust
use ash::prelude::*;
use ash_admin::{Admin, Section};

resource! {
    pub Employee, domain: Office, data_layer: Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :role, :atom
        attribute :owner, :boolean, default: false
    }
    actions { defaults [:read] }
}
domain! { pub Office; resources { resource Employee } }

# fn main() -> ash::Result<()> {
let admin = Admin::new([Office::domain()])?
    .allow(|actor| actor["role"] == atom!("staff").into())
    // Has every section, and gives them to others.
    .owner(|actor| actor["owner"] == true.into())
    // To whom they can be given.
    .people(Employee::query().filter(expr!(role == :staff)))
    // What everybody has who was given nothing yet. These two are the default.
    .sections([Section::Records, Section::Jobs]);
# Ok(())
# }
```

* **The code decides who is an owner**, so nobody can lock themselves out, and no owner can take anything from another one. What
  it goes by, such as the attribute `owner`, must not be in the reach of an action that others may call.
  An owner has to be in `allow` as well.
* **The server checks each request.** Whoever loses a section gets 403 from the next request on, and the names of the
  resources are only sent to those who have the records. Sections come on top of the policies, and never instead of them.
* `people` are read without authorization, since only owners get there. Only their names are sent: the first attribute of `name`,
  `display_name`, `full_name`, `username` and `email` that is not sensitive. The actor has to be a record of the same
  resource, or a map with its primary key.
* Without `owner`, there is no page for permissions, and everybody has the default.

**With the feature `postgres`**, what was given is in the table `ash_admin_permissions`: who has it, who has given it, and when.
Add the domain `ash_admin::Permissions` to the domains in `src/config.rs`, and `cargo ash codegen` writes the migration. Without the
generator, `ash_admin::PERMISSIONS_TABLE` has the SQL. When the table can not be read, nobody but owners gets in, instead of
everybody with the default. **Without the feature**, or with `.permissions_in_memory()`, it is gone when the program ends, which the
log says at the start. That is meant for development.

## The section for developers

With the feature `studio`, [Ash Studio](studio.md) is a part of these pages: the map of all actions, the data model, and how each
action works, step by step. Lists, records, forms and jobs lead to it, and it leads back to the records.

```rust,ignore
let studio = Studio::new(api).title("Shop").interface("/api", &rest);
let admin = admin.studio(studio);
```

**It shows private logic**: policies, internal actions, and in debug builds source code. So nobody has it by default but owners, and
those whom they give it to. Without owners, nobody sees it, also when it is in `sections`. If you decide it in the code, say who:

```rust,ignore
let admin = admin.studio(studio).developers(|actor| actor["role"] == atom!("engineer").into());
```

What the code gives in this way, owners can not take away on the page.

## What the pages show

**A list** has the name of each record first, its state, whom it belongs to, amounts such as `total` or `item_count`, and the
date it was made. Other choices, texts and numbers only come when there is room. `name`, `title`, `number`, `email` and the
like count as a name. A record without one is called `Order 3f2a9c1e`, and no list has the key of another record. Lists can be searched by these names, filtered by any field that can be filtered, and sorted. All
of that is in the address, so a list can be sent to somebody. Other read actions without required input are tabs
next to `All`: `read :unpaid { filter expr(..) }`.

**A record** shows its fields, the records that it belongs to, and the first ones of each `has_many`. Its actions are the
buttons at the top: updates, destroys, and generic actions with an argument `id` or, for an order, `order_id`. Creates and
all other generic actions are at the list. A resource without a read, such as one for reports, only has its actions. What deletes something, or has a name like `cancel` or `refund`, asks first.

**Forms** come from the accepted attributes and arguments. An enum is a selection, and maps are JSON. The key of a
`belongs_to` is a search for the record by its name, and so is an argument like `customer_id` of any other action, when only one
resource is called that. Errors of validations are shown at the input that they are about.

**Files**: an argument `:file`, or a list of them, takes files from the computer. An action gets them like from any other form: as an
`ash::types::File` with a name and a type, which is on the disk until the action is over. Files with more than 20 MB are refused
(`max_upload`), and what `store_file` of `ash-files` refuses is said at the input. A stored `Attachment` is shown
with its name and size, and as a picture or link when the resource has the calculation `photo_url` for `photo`.

**States**: when an extension describes the states of a resource ([`StateMachine`](extensions.md)), they are shown with their
names, and only the actions are offered that fit the state of the record.

**Names** are the `labels` of domains, resources, fields, arguments, relationships, actions and the values of enums. Without one in the language of
the page, it is the English one, and then the name in the code.

## Jobs

With [`ash-jobs`](jobs.md), there is a page with the jobs of these domains: those that wait, run, have failed or are done. A
failed one shows its error and can be tried again, and a waiting one can be cancelled. Below are the schedules, with their
time in words, the next time, and a button to run them now.

* Whoever has this section can do this with all of the jobs. A schedule that is started by hand runs like at its own
  time, without an actor.
* All jobs are listed when they are in PostgreSQL. A queue in memory only lists those that have failed, and counts the
  others.
* The input of a job is shown, unless a part of it is sensitive.

## Options

| | |
| --- | --- |
| `Admin::new(domains)` | All of their resources with a public action. Two resources with the same name need another `name` in the section `api`, see [`Expose`](web.md) |
| `.allow(\|actor\| ..)` | Who gets in. `actor["role"]` is `nil` when there is none |
| `.owner(\|actor\| ..)` | Who has all [sections](#sections-and-owners), and gives them to others |
| `.people(query)` | To whom owners can give them |
| `.sections([..])` | What everybody has who was given nothing. `Records` and `Jobs` by default |
| `.studio(studio)`, `.developers(\|actor\| ..)` | [How everything works](#the-section-for-developers), and who sees it in any case. Feature `studio` |
| `.permissions_in_memory()` | Does not keep what owners give, also with the feature `postgres` |
| `.title("Shop")` | What the application is called |
| `.max_upload(5_000_000)` | How many bytes a file can have. 20 MB by default |
| `.sign_in("/login")` | Where to sign in |
| `.sign_out("/logout")` | A page that signs out. Without it, there is no button for it |

`nest_service("/admin", ..)` serves the page at `/admin` and at `/admin/`. It works at any path, and needs nothing from other
servers. Light or dark is what the browser asks for, until somebody chooses.

## What is not supported

* Choosing a tenant. The one of the request is used, see `RequestExt::set_tenant`.
* Changing several records at once.
* Sections of your own, and permissions for single resources. The policies decide about these.
* Unions in a form that also has files.
* Layouts of your own. Leave out a field with `public?: false`, or write a page of your own on top of `ash-rest`.
* A list of more than one page for reads that only have pages by keyset goes forwards. The browser goes back.

## The page itself

Run `npm ci` and `npm run build` in `crates/ash-admin/web` to rebuild the files in `../assets`.
The Rust crate embeds these files, so applications can use the admin pages without Node.js.
The controls and page layout come from Aster UI in `web/vendor/aster`. Ash Admin's style overrides are
in `web/src/tokens.css`. Press Ctrl+K or ⌘K to find a page or an action.
The developer section uses `crates/ash-studio/web/src/embed.tsx` and is included only with the `studio` feature.

### Licence

The [Ash Admin licence notice](../crates/ash-admin/LICENSE) covers the Rust code and the page's
own source in `web/src` under the [MIT licence](../LICENSE). The Aster components in `web/vendor/aster`
and the parts of the bundled pages built from them retain the [original Aster licence](../crates/ash-admin/web/vendor/aster/LICENSE).
They are included here with written permission. The build generates
[third-party notices](../crates/ash-admin/assets/licenses.md) for the bundled dependencies.
