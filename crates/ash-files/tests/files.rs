//! What is promised about files. The storage belongs to the process, so all tests share one in memory.

use ash::describe::{FeatureKind, Place};
use ash::http::RequestExt;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::Extension;
use ash::types::file::{File, Upload};
use ash_api::{Api, Expose};
use ash_files::{About, Attachment, Disk, FileApi, Files, Memory, Part, S3, Storage, store_file};
use ash_postgres::{CreateTable, Postgres, Repo};
use ash_remote::{Answer, Remote};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value as Json, json};
use std::io::Read;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};
use tower::ServiceExt;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0123456789";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a photo";

resource! {
    pub Product, domain: Shop, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose, Files];
    ets { transaction_group :shop }
    api { actions [:read, :add, :rename, :change_photo, :attach, :destroy, :count]  name "products" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :owner, :string
        attribute :photo, Attachment, public?: true, labels: [ko: "사진", en: "photo", zh_TW: "照片"]
        attribute :manual, Attachment, public?: true
    }
    actions {
        defaults [:read, :destroy]
        create :add {
            primary? true
            accept [:name]
            argument :photo, :file
            argument :tags, {:array, :string}
            change store_file(:photo, max_size: 100, types: ["image/png", "image/jpeg"])
            change set_attribute(:owner, actor(:name))
            change after_action(|_changeset, record, _context| match record["name"].as_str() {
                Some("broken") => Err(AshError::invalid_attribute("name", "is broken")),
                _ => Ok(record),
            })
        }
        update :rename { primary? true  accept [:name, :photo] }
        update :change_photo {
            accept []
            argument :photo, :file, allow_nil?: false
            change store_file(:photo, max_size: 100, types: "image/png")
        }
        update :attach {
            accept []
            argument :ticket, :string, allow_nil?: false
            change store_file(:manual, from: :ticket, max_size: 1_000_000, types: ["application/pdf"])
        }
        action :count, :integer {
            argument :sheet, :file, allow_nil?: false
            run |input, _context| {
                let Value::File(sheet) = input.get_argument("sheet") else { return Ok(0) };
                Ok(sheet.read().map_err(AshError::from_std)?.len() as i64)
            }
        }
    }
    policies {
        policy action([:add, :count]) { authorize_if actor_present() }
        policy action_type([:read, :update, :destroy]) { authorize_if expr(owner == ^actor(:name)) }
    }
}
domain! {
    pub Shop;
    resources {
        resource Product {
            define :add, action: :add, type: :create
            define :change_photo, action: :change_photo, type: :update
            define :rename, action: :rename, type: :update
            define :remove, action: :destroy, type: :destroy
        }
    }
}

static MEMORY: LazyLock<Memory> = LazyLock::new(|| {
    let memory = Memory::new();
    ash_files::set_storage(memory.clone());
    memory
});
fn is_there(key: &str) -> bool {
    MEMORY.info(key).unwrap().is_some()
}
fn ada() -> Opts {
    opts! { actor: map! { id: 1, name: "ada" } }
}
fn key_of(record: &Record) -> String {
    Attachment::of(&record["photo"]).unwrap().key
}
fn error_of<T>(result: Result<T>) -> String {
    result.map(|_| ()).unwrap_err().to_string()
}

#[test]
fn storages_do_the_same() {
    let folder = std::env::temp_dir().join(format!("ash-files-test-{}", std::process::id()));
    let storages: [(&str, Box<dyn Storage>); 2] =
        [("disk", Box::new(Disk::new(&folder))), ("memory", Box::new(Memory::new()))];
    for (name, storage) in &storages {
        let read = |key: &str, part| {
            let mut content = String::new();
            storage.open(key, part).unwrap()?.read_to_string(&mut content).unwrap();
            Some(content)
        };
        let about = About { size: 5, content_type: "text/plain".into(), sha256: String::new() };
        storage.check().unwrap();
        storage.put("a/b/c.txt", &File::from_bytes(*b"hello"), &about).unwrap();
        assert_eq!(read("a/b/c.txt", None).as_deref(), Some("hello"), "{name}");
        assert_eq!(read("a/b/c.txt", Some(Part { first: 1, last: 3 })).as_deref(), Some("ell"));
        assert_eq!(storage.info("a/b/c.txt").unwrap().unwrap().size, 5);
        storage.copy("a/b/c.txt", "d.txt", "text/plain").unwrap();
        storage.remove("a/b/c.txt").unwrap();
        storage.remove("a/b/c.txt").unwrap();
        assert_eq!((read("a/b/c.txt", None), read("d.txt", None)), (None, Some("hello".into())));
        for key in
            ["", "/etc/passwd", "../a", "a/../../b", "a//b", "a/.hidden", "a\\b", "a b", "a/"]
        {
            assert!(storage.open(key, None).is_err(), "{name} reads {key:?}");
            let file = File::from_bytes(*b"hello");
            assert!(storage.put(key, &file, &about).is_err(), "{name} writes {key:?}");
        }
    }
    let disk = Disk::new(&folder);
    let about = About { size: 1, content_type: "text/plain".into(), sha256: String::new() };
    for key in ["waiting/old", "waiting/new"] {
        disk.put(key, &File::from_bytes(*b"x"), &about).unwrap();
    }
    let old = std::fs::File::options().write(true).open(folder.join("waiting/old")).unwrap();
    old.set_modified(SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60)).unwrap();
    assert_eq!(disk.remove_waiting().unwrap(), 1);
    assert!(disk.info("waiting/old").unwrap().is_none());
    assert!(disk.info("waiting/new").unwrap().is_some());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc", folder.join("out")).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", folder.join("hosts")).unwrap();
        assert!(disk.open("out/hosts", None).is_err() && disk.open("hosts", None).is_err());
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn files_are_checked_and_stored() {
    let upload = |content: &[u8], name: &str| {
        let path = std::env::temp_dir().join(format!("ash-files-test-{}", ash::uuid::generate()));
        std::fs::write(&path, content).unwrap();
        // What the client says is not true.
        let content_type = Some("image/png".to_owned());
        let file = File::new(Upload { path: path.clone(), filename: name.into(), content_type });
        (file, path)
    };
    let _ = &*MEMORY;
    let (file, path) = upload(JPEG, "../../me & you.jpg");
    let product = Shop::add(map! { name: "Tea", photo: file }, ada()).unwrap();
    std::fs::remove_file(path).unwrap();
    let photo = Attachment::of(&product["photo"]).unwrap();
    assert_eq!(
        (photo.filename.as_str(), photo.content_type.as_str()),
        ("me & you.jpg", "image/jpeg")
    );
    assert_eq!((photo.size, photo.sha256.as_ref().map(String::len)), (JPEG.len() as u64, Some(64)));
    assert!(photo.key.starts_with("product/photo/") && photo.key.ends_with(".jpg"));
    assert!(is_there(&photo.key));
    // It is the same after it was stored.
    let again = ash::get(Product, product["id"].clone(), ada()).unwrap();
    assert_eq!(Attachment::of(&again["photo"]), Some(photo.clone()));

    let add = |name: &str, content: &[u8]| {
        Shop::add(map! { name: name, photo: File::from_bytes(content.to_vec()) }, ada())
    };
    assert!(error_of(add("wrong", b"<svg>")).contains("has to be png or jpeg"));
    let large = [PNG, &[0; 100]].concat();
    assert!(error_of(add("large", &large)).contains("is larger than 100 bytes"));
    // A client can not take the file of somebody else.
    let forged = map! { key: photo.key.clone(), filename: "a", content_type: "a/b", size: 1 };
    let error = error_of(Shop::rename(&product, map! { photo: forged }, ada()));
    assert!(error.contains("can only be set with a file"), "{error}");
}

#[test]
fn nothing_is_left_behind() {
    // The other tests have files there as well, so these have marks of their own.
    let count = |mark: &str| {
        let content = |key: &String| {
            MEMORY.open(key, None).unwrap().map(|mut content| {
                let mut bytes = vec![];
                content.read_to_end(&mut bytes).unwrap();
                bytes
            })
        };
        MEMORY
            .keys()
            .iter()
            .filter_map(content)
            .filter(|bytes| bytes.ends_with(mark.as_bytes()))
            .count()
    };
    let photo = |mark: &str| File::from_bytes([PNG, mark.as_bytes()].concat());

    // The action fails after the file was stored.
    let result = Shop::add(map! { name: "broken", photo: photo("fails") }, ada());
    assert!(error_of(result).contains("is broken"));
    assert_eq!(count("fails"), 0);

    let product = Shop::add(map! { name: "Tea", photo: photo("first") }, ada()).unwrap();
    let first = key_of(&product);
    // A rollback of a transaction around the action keeps the old file.
    let result: Result<()> = ash::transact(&[Product::resource()], || {
        Shop::change_photo(&product, map! { photo: photo("undone") }, ada())?;
        assert!(is_there(&first), "it was removed before the commit");
        Err(AshError::unknown("no"))
    });
    assert!(result.is_err() && is_there(&first));

    let product = Shop::change_photo(&product, map! { photo: photo("second") }, ada()).unwrap();
    let second = key_of(&product);
    assert!(!is_there(&first) && is_there(&second));
    // Other changes leave it alone, and `null` removes it.
    let product = Shop::rename(&product, map! { name: "Coffee" }, ada()).unwrap();
    assert!(is_there(&second));
    let product = Shop::rename(&product, map! { photo: Value::Nil }, ada()).unwrap();
    assert!(!is_there(&second) && product["photo"].is_nil());

    let product = Shop::change_photo(&product, map! { photo: photo("third") }, ada()).unwrap();
    let third = key_of(&product);
    let result: Result<()> = ash::transact(&[Product::resource()], || {
        Shop::remove(&product, (), ada())?;
        Err(AshError::unknown("no"))
    });
    assert!(result.is_err() && is_there(&third));
    // Also when the file was not read before.
    let query = Query::new(Product).select(&["id", "owner"]).filter(expr(product["id"].clone()));
    let partly = ash::read_one(query, ada()).unwrap().unwrap();
    Shop::remove(&partly, (), ada()).unwrap();
    assert!(!is_there(&third));

    // Many at once.
    for strategy in [BulkStrategy::Atomic, BulkStrategy::Stream] {
        let product = Shop::add(map! { name: "Bulk", photo: photo("bulk") }, ada()).unwrap();
        let destroy = || {
            let query = Query::new(Product).filter(expr(product["id"].clone()));
            let opts = opts! { strategy: &[strategy] }.or(ada());
            let result = ash::bulk_destroy(query, "destroy", (), opts);
            assert_eq!(result.status, ash::BulkStatus::Success, "{:?}", result.errors);
        };
        let result: Result<()> = ash::transact(&[Product::resource()], || {
            destroy();
            Err(AshError::unknown("no"))
        });
        assert!(result.is_err() && is_there(&key_of(&product)));
        destroy();
        assert!(!is_there(&key_of(&product)), "{strategy:?}");
    }
}
fn expr(id: Value) -> Filter {
    Filter::parse(Product::resource(), map! { id: id }).unwrap()
}

// ------------------------------------------------------------------------------------------ HTTP

static APP: LazyLock<Router> = LazyLock::new(|| {
    let _ = &*MEMORY;
    let api = Api::of([Shop::domain()]).unwrap();
    Router::new().nest("/files", FileApi::new(api).max_size(10_000).router())
});
struct Got {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}
impl Got {
    fn json(&self) -> Json {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map(|value| value.to_str().unwrap()).unwrap_or_default()
    }
}
async fn ask(
    who: Option<&str>,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: impl Into<Body>,
) -> Got {
    let mut request = Request::builder().method(method).uri(path).header("host", "shop.example");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut request = request.body(body.into()).unwrap();
    if let Some(name) = who {
        request.set_actor(map! { name: name });
    }
    let answer = APP.clone().oneshot(request).await.unwrap();
    let (parts, body) = answer.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap().to_vec();
    Got { status: parts.status, headers: parts.headers, body }
}
const FORM: (&str, &str) = ("content-type", "multipart/form-data; boundary=XX");
/// A form with a name, and a file for an argument.
fn form(name: &str, argument: &str, content: &[u8]) -> Vec<u8> {
    let text = format!(
        "--XX\r\ncontent-disposition: form-data; name=\"name\"\r\n\r\n{name}\r\n\
         --XX\r\ncontent-disposition: form-data; name=\"{argument}\"; filename=\"사진.png\"\r\n\
         content-type: image/png\r\n\r\n"
    );
    let start = if name.is_empty() { text.split_once("--XX\r\n").unwrap().1 } else { &text };
    let start = if name.is_empty() { &start[start.find("--XX").unwrap()..] } else { start };
    [start.as_bytes(), content, b"\r\n--XX--\r\n"].concat()
}

#[tokio::test]
async fn upload_and_download() {
    let add = "/files/products/actions/add";
    let added = ask(Some("ada"), "POST", add, &[FORM], form("Tea", "photo", PNG)).await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.json());
    let product = added.json();
    assert_eq!(product["name"], "Tea");
    assert_eq!(product["photo"]["filename"], "사진.png");
    assert_eq!(product["photo"]["size"], PNG.len());

    let place = format!("/files/products/{}", product["id"].as_str().unwrap());
    let path = format!("{place}/photo");
    let photo = ask(Some("ada"), "GET", &path, &[], "").await;
    assert_eq!((photo.status, photo.body.as_slice()), (StatusCode::OK, PNG));
    assert_eq!(photo.header("content-type"), "image/png");
    assert_eq!(photo.header("x-content-type-options"), "nosniff");
    assert_eq!(photo.header("cache-control"), "private, no-cache");
    assert_eq!(
        photo.header("content-disposition"),
        "inline; filename=\"__.png\"; filename*=UTF-8''%EC%82%AC%EC%A7%84.png"
    );
    let known = [("if-none-match", photo.header("etag"))];
    let same = ask(Some("ada"), "GET", &path, &known, "").await;
    assert_eq!((same.status, same.body.len()), (StatusCode::NOT_MODIFIED, 0));
    let part = ask(Some("ada"), "GET", &path, &[("range", "bytes=8-10")], "").await;
    assert_eq!((part.status, part.body.as_slice()), (StatusCode::PARTIAL_CONTENT, &b"012"[..]));
    assert_eq!(part.header("content-range"), "bytes 8-10/18");

    // The policies of the read action decide.
    assert_eq!(ask(Some("bob"), "GET", &path, &[], "").await.status, StatusCode::NOT_FOUND);
    let owner = ask(Some("ada"), "GET", &format!("{place}/owner"), &[], "").await;
    assert_eq!(owner.status, StatusCode::NOT_FOUND);
    let nobody = ask(None, "POST", add, &[FORM], form("Tea", "photo", PNG)).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    let change = format!("{place}/actions/change_photo");
    let other = ask(Some("bob"), "POST", &change, &[FORM], form("", "photo", PNG)).await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);

    let wrong = ask(Some("ada"), "POST", &change, &[FORM], form("", "photo", JPEG)).await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let expected = json!({"code": "invalid", "field": "photo", "message": "has to be png"});
    assert_eq!(wrong.json()["errors"][0], expected);
    let large = ask(Some("ada"), "POST", &change, &[FORM], form("", "photo", &[0; 200])).await;
    assert_eq!(large.json()["errors"][0]["message"], "is larger than 100 bytes");
    let huge = ask(Some("ada"), "POST", add, &[FORM], form("Tea", "tags", &[0; 20_000])).await;
    assert_eq!(huge.status, StatusCode::PAYLOAD_TOO_LARGE);
    // A page of another site sends the cookies of the user as well.
    let site = [FORM, ("origin", "https://evil.example")];
    let evil = ask(Some("ada"), "POST", add, &site, form("Tea", "photo", PNG)).await;
    assert_eq!(evil.status, StatusCode::FORBIDDEN);

    // The link in the answer works without a user, and can not be changed.
    let with_link = format!("{change}?fields=photo_url");
    let changed = ask(Some("ada"), "POST", &with_link, &[FORM], form("", "photo", PNG)).await;
    let link = changed.json()["photo_url"].as_str().unwrap().to_owned();
    assert!(link.starts_with("/files/signed/"), "{link}");
    assert_eq!(ask(None, "GET", &link, &[], "").await.body, PNG);
    let unknown = format!("{change}?fields=owner");
    let unknown = ask(Some("ada"), "POST", &unknown, &[FORM], form("", "photo", PNG)).await;
    assert_eq!(unknown.json()["errors"][0]["code"], "unknown_field");
    let forged = link.replace("/signed/", "/signed/A");
    assert_eq!(ask(None, "GET", &forged, &[], "").await.status, StatusCode::FORBIDDEN);

    let sheet = form("", "sheet", b"1,2,3");
    let counted = ask(Some("ada"), "POST", "/files/products/actions/count", &[FORM], sheet).await;
    assert_eq!((counted.status, counted.json()), (StatusCode::OK, json!(5)));
}

#[tokio::test]
async fn large_files_go_to_the_storage_first() {
    let add = "/files/products/actions/add";
    let added = ask(Some("ada"), "POST", add, &[FORM], form("Tea", "photo", PNG)).await.json();
    let place = format!("/files/products/{}/actions/attach", added["id"].as_str().unwrap());
    let content = [&b"%PDF-1.7 "[..], &[b'x'; 50_000]].concat();
    let json_type = [("content-type", "application/json")];
    let offer = async |who, size: usize, type_: &str| {
        let about = json!({"filename": "manual.pdf", "content_type": type_, "size": size});
        ask(Some(who), "POST", &format!("{place}/uploads/ticket"), &json_type, about.to_string())
            .await
    };
    let pdf = "application/pdf";
    assert_eq!(offer("bob", 5, pdf).await.status, StatusCode::NOT_FOUND);
    assert_eq!(offer("ada", 2_000_000, pdf).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(offer("ada", 5, "text/html").await.status, StatusCode::UNPROCESSABLE_ENTITY);

    let attach = async |who, ticket: &Json| {
        let part = "--XX\r\ncontent-disposition: form-data; name=\"ticket\"\r\n\r\n";
        let body = format!("{part}{}\r\n--XX--\r\n", ticket.as_str().unwrap());
        ask(Some(who), "POST", &place, &[FORM], body).await
    };
    let offered = offer("ada", content.len(), pdf).await.json();
    let url = offered["upload"]["url"].as_str().unwrap();
    let early = attach("ada", &offered["ticket"]).await;
    assert_eq!(early.json()["errors"][0]["message"], "was not sent, or was already used");
    let short = ask(None, "PUT", url, &[], "%PDF-").await;
    assert_eq!(short.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(ask(None, "PUT", url, &[], content.clone()).await.status, StatusCode::NO_CONTENT);
    let attached = attach("ada", &offered["ticket"]).await;
    assert_eq!(attached.status, StatusCode::OK, "{}", attached.json());
    assert_eq!(attached.json()["manual"]["size"], content.len());
    let again = attach("ada", &offered["ticket"]).await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The content is not what was said, and nothing of it stays.
    let offered = offer("ada", 5, pdf).await.json();
    ask(None, "PUT", offered["upload"]["url"].as_str().unwrap(), &[], "<svg>").await;
    let wrong = attach("ada", &offered["ticket"]).await;
    assert_eq!(wrong.json()["errors"][0]["message"], "has another type than was said");
    // Only for who has asked.
    let add = ask(Some("bob"), "POST", add, &[FORM], form("Milk", "photo", PNG)).await.json();
    let other = format!("/files/products/{}/actions/attach", add["id"].as_str().unwrap());
    let part = "--XX\r\ncontent-disposition: form-data; name=\"ticket\"\r\n\r\n";
    let body = format!("{part}{}\r\n--XX--\r\n", offered["ticket"].as_str().unwrap());
    let stolen = ask(Some("bob"), "POST", &other, &[FORM], body).await;
    let message = &stolen.json()["errors"][0]["message"];
    assert_eq!(message, "is no longer valid. Send the file again");
}

resource! {
    pub Invoice, domain: Office, data_layer: Postgres, extensions: [Files];
    postgres { table "files_invoices" }
    attributes {
        uuid_primary_key :id
        attribute :document, Attachment, public?: true, allow_nil?: false
    }
    actions {
        defaults [:read, :destroy]
        create :add { argument :document, :file  change store_file(:document) }
        update :replace { argument :document, :file  change store_file(:document) }
    }
}
domain! {
    pub Office;
    resources {
        resource Invoice {
            define :add, action: :add, type: :create
            define :replace, action: :replace, type: :update
        }
    }
}

#[test]
fn in_a_database() {
    let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
        return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
    };
    let _ = &*MEMORY;
    Repo::connect(&url).unwrap().start();
    Postgres::drop_table(Invoice).unwrap();
    let table = CreateTable::new(Invoice);
    assert!(table.statements().unwrap().concat().contains("\"document\" jsonb NOT NULL"));
    table.run().unwrap();

    let file = |text: &str| map! { document: File::from_bytes(text.as_bytes().to_vec()) };
    let missing = Office::add((), ()).unwrap_err();
    assert_eq!(missing.errors()[0].kind(), ErrorKind::Required);
    let invoice = Office::add(file("one"), ()).unwrap();
    let first = Attachment::of(&invoice["document"]).unwrap();
    let again = ash::get(Invoice, invoice["id"].clone(), ()).unwrap();
    assert_eq!(Attachment::of(&again["document"]), Some(first.clone()));
    assert_eq!(first.content_type, "application/octet-stream");

    let result: Result<()> = ash::transact(&[Invoice::resource()], || {
        Office::replace(&invoice, file("two"), ())?;
        Err(AshError::unknown("no"))
    });
    assert!(result.is_err() && is_there(&first.key));
    let invoice = Office::replace(&invoice, file("two"), ()).unwrap();
    let second = Attachment::of(&invoice["document"]).unwrap();
    assert!(!is_there(&first.key) && is_there(&second.key));
    // One statement for all.
    let opts = opts! { strategy: &[BulkStrategy::Atomic] };
    let result = ash::bulk_destroy(Query::new(Invoice), "destroy", (), opts);
    assert_eq!(result.status, ash::BulkStatus::Success, "{:?}", result.errors);
    assert!(!is_there(&second.key));
}

#[test]
fn s3() {
    let fake = Remote::fake("s3", |asked| match (asked.method.as_str(), asked.path()) {
        ("HEAD", "/files/a/b.png") => Answer::new(200).with_header("content-length", "18"),
        ("GET", "/files/a/b.png") => Answer::new(206).with_bytes(&PNG[..4]),
        ("PUT" | "DELETE", "/files/a/b.png") | ("HEAD", "/files/") => Answer::new(200),
        ("PUT", _) => Answer::new(403).with_bytes("<Error><Code>AccessDenied</Code></Error>"),
        _ => Answer::new(404),
    });
    let s3 = S3::new("files", "eu-west-1", "AKID", "secret").endpoint("http://127.0.0.1:9000");
    let about = About { size: 18, content_type: "image/png".into(), sha256: "ab12".into() };
    s3.check().unwrap();
    s3.put("a/b.png", &File::from_bytes(PNG.to_vec()), &about).unwrap();
    assert_eq!(s3.info("a/b.png").unwrap().unwrap().size, 18);
    assert!(s3.info("a/c.png").unwrap().is_none() && s3.open("a/c.png", None).unwrap().is_none());
    let mut part = vec![];
    let content = s3.open("a/b.png", Some(Part { first: 0, last: 3 })).unwrap().unwrap();
    { content }.read_to_end(&mut part).unwrap();
    assert_eq!(part, &PNG[..4]);
    s3.copy("waiting/1", "a/b.png", "image/png").unwrap();
    s3.remove("a/b.png").unwrap();
    let error = s3.put("a/d.png", &File::from_bytes(PNG.to_vec()), &about).unwrap_err();
    assert!(error.to_string().contains("AccessDenied") && !error.to_string().contains("secret"));
    assert!(s3.put("../x", &File::from_bytes(PNG.to_vec()), &about).is_err());

    let asked = fake.asked();
    let sent = &asked[1];
    assert_eq!((sent.body.as_slice(), sent.header("content-type")), (PNG, Some("image/png")));
    assert_eq!(sent.header("x-amz-content-sha256"), Some("ab12"));
    let signed = sent.header("authorization").unwrap();
    assert!(signed.starts_with("AWS4-HMAC-SHA256 Credential=AKID/"), "{signed}");
    assert!(signed.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date,Signature="));
    let copy = asked.iter().find(|asked| asked.header("x-amz-copy-source").is_some()).unwrap();
    assert_eq!(copy.header("x-amz-copy-source"), Some("/files/waiting/1"));

    let time = Duration::from_secs(60);
    let upload = s3.upload_link("waiting/2", time, 18, "image/png").unwrap().unwrap();
    assert!(upload.url.starts_with("http://127.0.0.1:9000/files/waiting/2?X-Amz-Algorithm="));
    assert!(upload.url.contains("X-Amz-SignedHeaders=content-length%3Bcontent-type%3Bhost"));
}

#[test]
fn features_and_definition() {
    let product = Product::resource();
    product.verify().unwrap();
    let described = |name: &str| Files.describe_action(product, product.action(name).unwrap());
    let add = described("add").features;
    assert_eq!((add.len(), add[0].kind, add[0].place), (1, FeatureKind::File, Place::Allowed));
    assert_eq!(add[0].title.text("en"), "Stores photo (png or jpeg, at most 100 bytes)");
    assert_eq!(add[0].title.text("ko"), "사진 저장 (png 또는 jpeg, 최대 100 bytes)");
    let refusal = add[0].refusal.as_ref().unwrap();
    assert_eq!((refusal.status, refusal.message.as_str()), (422, "has to be png or jpeg"));
    let destroy = &described("destroy").features[0];
    assert_eq!(destroy.place, Place::Committed);
    assert_eq!(destroy.title.text("zh-TW"), "刪除照片與 manual 的檔案");
    assert_eq!(described("change_photo").features.len(), 2);

    let link = product.calculation("photo_url").unwrap();
    assert!(link.public && link.labels.get("ko") == Some("사진 링크"));
}
