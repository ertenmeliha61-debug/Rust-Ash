# Files

`ash-files` stores files that belong to records, such as the photo of a product or the scan of an invoice, on disk or in
S3. The record only has the name, size and type of its file. Actions take files, policies decide who gets them, and old
files are removed when nobody needs them any more.

* [A complete example](#a-complete-example)
* [Where files are](#where-files-are)
* [Files in actions](#files-in-actions)
* [Over HTTP](#over-http)
* [Large files](#large-files)
* [What is guaranteed](#what-is-guaranteed)
* [What is not supported](#what-is-not-supported)

## A complete example

```rust,no_run
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_files::{Attachment, Disk, FileApi, Files, store_file};
use axum::{Router, extract::Request, middleware, response::Response};

resource! {
    pub Product, domain: Shop, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose, Files];
    api { actions [:read, :add, :change_photo, :destroy]  name "products" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :photo, Attachment, public?: true,
            labels: [ko: "사진", ja: "写真", en: "photo", zh_TW: "照片", zh_CN: "照片"]
    }
    actions {
        defaults [:read, :destroy]
        create :add {
            accept [:name]
            argument :photo, :file
            change store_file(:photo, max_size: 5_000_000, types: ["image/png", "image/jpeg"])
        }
        update :change_photo {
            accept []
            argument :photo, :file, allow_nil?: false
            change store_file(:photo, max_size: 5_000_000, types: ["image/png", "image/jpeg"])
        }
    }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy action_type([:create, :update, :destroy]) { authorize_if actor_present() }
    }
}
domain! { pub Shop; resources { resource Product } }

/// Finds out who it is. A real application looks up a session.
async fn sign_in(mut request: Request, next: middleware::Next) -> Response {
    if request.headers().contains_key("authorization") {
        request.set_actor(map! { name: "ada" });
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ash_files::set_storage(Disk::new("uploads"));
    ash_files::set_secret(std::env::var("FILES_SECRET")?)?;

    let files = FileApi::new(Api::of([Shop::domain()])?);
    let app = Router::new().nest("/files", files.router()).layer(middleware::from_fn(sign_in));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    Ok(axum::serve(listener, app).await?)
}
```

With `Studio::interface("/files", &files)`, Ash Studio shows these routes at the actions that take a file.

```sh
curl -H "authorization: ada" -F name=Tea -F photo=@tea.png http://127.0.0.1:3000/files/products/actions/add
curl -OJ http://127.0.0.1:3000/files/products/<id>/photo
```

## Where files are

There is one storage for the process, which is set when the program starts:

| | |
| --- | --- |
| `Disk::new("uploads")` | A folder. All servers of the application need the same one |
| `S3::new(bucket, region, access_key, secret_key)` | A bucket of Amazon S3 |
| `S3::new(..).endpoint("http://127.0.0.1:9000")` | MinIO, R2 and others with the same protocol. `public_endpoint` is for clients that need another address |
| `Memory::new()` | For tests |

Anything else can implement `Storage`. `ash_files::storage()?.check()` says whether it works, for a
[health check](server.md). The bucket should not be public. The keys need the permissions to read, write and delete its
objects, and `s3:ListBucket`.

Two more settings belong to it:

* `ash_files::set_secret(..)` signs links and [tickets](#large-files). It has at least 32 random bytes, and all servers
  need the same. Without it, each process makes one of its own: what it has signed ends when it does, and is not valid
  on other servers.
* `ash_files::set_address("https://shop.example/files")` is where clients find the routes of `FileApi`. `/files` by
  default.

## Files in actions

An attribute of the type `Attachment` knows the file: its `key` in the storage, `filename`, `content_type`, `size` and
`sha256`. In PostgreSQL it is `jsonb`. The change `store_file(:photo)` takes the file of the argument `photo`, stores it,
and sets the attribute:

| Option | |
| --- | --- |
| `max_size` | In bytes. 10 MB by default |
| `types` | The types that are accepted. All by default |
| `from` | The argument, when it is not called like the attribute |

```rust,ignore
change store_file(:photo, from: :picture, max_size: 5_000_000, types: ["image/png", "image/jpeg"])
```

**The type is what the content says.** Files of the types png, jpeg, gif, webp, pdf and zip are recognized by their first
bytes, and nothing else can pass for one of them. For all others, such as `text/csv`, nobody can know, so it is what the
client says.

A file that is refused is an error like any other, so APIs answer with 422: `photo: has to be png or jpeg`,
`photo: is larger than 5 MB`. In Rust, an argument of the type `:file` is a `File`: `File::from_path(..)`,
`File::from_bytes(..)` or an `Upload` of a web framework.

`null` as the argument removes the file, and without the argument it stays. An action that has the attribute in `accept`
can only remove it. Clients can never set anything else, or they could take the file of somebody else.

The extension `Files` does the rest:

* The file of a record that is destroyed, and a file that was replaced, are removed.
* `photo` gets a public calculation `photo_url`: a link that works for ten minutes, for everybody who has it. Clients of
  all APIs can select it. With field policies, give it the same policy as `photo`. A [cache](cache.md) should not keep it
  for more than five minutes.
* Ash Studio shows on every action what is stored, what is refused, and what is removed.

In Rust, `Attachment::of(&product["photo"])` has the details, and its `link(time)` makes a link for any time.

## Over HTTP

`FileApi` has routes for everything that an `Api` exposes. Who asks comes from the same middleware as
[for all APIs](web.md#who-asks).

| Route | |
| --- | --- |
| `POST /products/actions/add` | A create or generic action, with a form of the type `multipart/form-data` |
| `POST /products/{key}/actions/change_photo` | An update or destroy |
| `GET /products/{key}/photo` | The file, when the policies let the actor read the record and the attribute |

The parts of a form are the arguments and attributes of the action. Parts with a file name are files, lists are repeated
parts, and maps are JSON. The answer is the record, with what `?fields=name,photo_url` selects.

A download from S3 is a redirect to a link that works for a minute. Everything else is sent by this program, with `ETag`,
`If-None-Match` and single ranges. The header `X-Content-Type-Options: nosniff` is always there. Browsers show png, jpeg,
gif, webp and pdf, and save all others: **SVG and HTML are never shown**, since they could run scripts on your site.

* `FileApi::new(api).max_size(200_000_000)` is for a whole form, and 50 MB by default. Too much is a 413. A file that
  `store_file` would refuse for its size is refused before the rest of it arrives.
* A form is written to the temporary folder of the system (`TMPDIR`) and read as a whole before the policies are asked,
  because these can depend on it. Limit how often somebody can ask, see [server](server.md).
* Browsers send the cookies of a user with forms of other sites. So forms with an `Origin` other than the host are refused,
  unless `.origins(["https://app.example.com"])` allows it.
* The `timeout` in the limits of the `Api` is not used, since a large file takes its time.

## Large files

A large file does not have to go through the application. The argument is then a `:string`, and gets a ticket:

```rust,ignore
update :attach_manual {
    argument :ticket, :string, allow_nil?: false
    change store_file(:manual, from: :ticket, max_size: 2_000_000_000, types: "application/pdf")
}
```

1. Ask for a place: `POST /files/products/{key}/actions/attach_manual/uploads/ticket` with the JSON
   `{"filename": "manual.pdf", "content_type": "application/pdf", "size": 734003200}`. Size and type are checked, and
   whether the actor may call the action. If policies look at the input of the action, send it as `input`.
2. The answer has `upload` with a `method`, `url` and `headers`, and a `ticket`. Send the file there within 15 minutes.
   The address only takes a file of this size and type.
3. Call the action with the ticket within a day.

The ticket is signed, and only valid for the same actor, tenant, action and argument. The content is checked again when
the action runs, on a copy that the client can no longer change. `sha256` is `null` for such a file.

With S3 the file goes directly to the bucket, which needs a CORS rule for `PUT` when a browser sends it. Otherwise it goes
to a route of `FileApi`. Files that nobody has attached stay below `waiting/`: let a rule of the bucket remove them after
two days, or call `Disk::remove_waiting` once a day.

## What is guaranteed

* A file is stored before the transaction of the action, so that this does not wait for it, and it is removed again when
  the action fails.
* An old file is only removed after the commit, also of a transaction around the action. After a rollback it is still
  there. This is true for bulk actions as well.
* Nobody sees half of a file. The disk writes it under another name first.
* A key never leads out of the folder of a `Disk`: no `..`, no absolute paths, no symbolic links.
* File names are harmless: no paths, no control characters, and an ending that fits to the type.
* Secrets of S3 are not in errors, logs or `Debug`.

When it is not sure whether a file is still needed, it stays. That can leave a file that no record has:

* The program ends between the storage and the commit.
* A new file whose action has succeeded, but whose transaction around it was rolled back.
* Two replacements of the same file at the same moment.
* An upsert that replaces the file of a record that exists.
* Writes that Ash does not see, such as `on_delete: :delete` of the database.

Only one case is the other way around. When the connection to the database is lost in the middle of a commit, nobody knows
whether that has happened. The action counts as failed, and its new file is removed.

## What is not supported

* Files in S3 with more than 5 GB, since they are sent in one request.
* Several files in one attribute. Use a resource of its own for them, with a relationship.
* Smaller versions of pictures, and a search for viruses. A [job](jobs.md) can do that after the action.
* Files as arguments in the JSON of `ash-rest`, GraphQL or MCP.
