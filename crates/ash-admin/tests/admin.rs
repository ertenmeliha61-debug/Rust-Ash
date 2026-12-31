//! Who can use the pages, what they get to see, and what they can do with jobs.

use ash::http::RequestExt;
use ash::later::Later;
use ash::prelude::*;
use ash_admin::Admin;
use ash_jobs::{Jobs, Worker};
use ash_postgres::Repo;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use serde_json::{Value as Json, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tower::ServiceExt;

resource! {
    pub Contact, embedded: true;
    attributes {
        attribute :city, :string, public?: true
        attribute :phone, :string, public?: true, sensitive?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}
resource! {
    pub Author, domain: Blog, data_layer: Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :token, :string, public?: true, sensitive?: true
        attribute :contact, Contact, public?: true
    }
    relationships { has_many :posts, Post { public? true } }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Jobs];
    jobs { schedule :tidy, cron: "0 3 * * *" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false,
            labels: [ko: "제목", ja: "タイトル", en: "Title", zh_TW: "標題", zh_CN: "标题"]
        attribute :team, :string, public?: true, allow_nil?: false
        attribute :stars, :integer, public?: true, default: 1
        attribute :cost, :string, default: "only for us"
    }
    relationships { belongs_to :author, Author { public? true  attribute_public? true } }
    actions {
        defaults [:read, :destroy]
        create :write { accept [:title, :team, :stars, :author_id] }
        update :rename { accept [:title] }
        update :illustrate {
            accept [:title]
            require_atomic? false
            argument :picture, :file, allow_nil?: false
            change |changeset, _| illustrate(changeset)
        }
        action :tidy { run |_, _| tidy() }
        action :secret { public? false  run |_, _| Ok(()) }
        action :login { argument :password, :string, sensitive?: true  run |_, _| Ok(()) }
    }
    policies {
        policy action_type(:action) { authorize_if always() }
        policy action_type(:create) { authorize_if always() }
        policy action_type([:read, :update, :destroy]) { authorize_if expr(team == ^actor(:team)) }
    }
}
domain! { pub Blog; resources { resource Author  resource Post } }

/// Counts the bytes, and keeps what the file is called.
fn illustrate(changeset: Changeset) -> Changeset {
    let Value::File(file) = changeset.get_argument("picture") else { return changeset };
    let size = file.read().unwrap().len();
    assert!(file.path().unwrap().exists());
    let title = format!("{} {}", file.filename().unwrap(), file.content_type().unwrap());
    changeset.change_attribute("stars", size).change_attribute("title", title)
}
static WORKS: AtomicBool = AtomicBool::new(false);
fn tidy() -> ash::Result<()> {
    match WORKS.load(Ordering::SeqCst) {
        true => Ok(()),
        false => Err(AshError::framework("the disk is full")),
    }
}

fn pages() -> Router {
    let admin = Admin::new([Blog::domain()]).unwrap().title("Blog").sign_in("/login");
    admin.allow(|actor| actor["role"] == "staff".into()).router()
}
fn staff(team: &str) -> Value {
    map! { name: "Ada", role: "staff", team: team }.into()
}
async fn send(actor: Option<Value>, path: &str, body: Option<Json>) -> (StatusCode, Json) {
    let mut request = Request::builder().uri(path);
    if body.is_some() {
        request = request.method("POST").header("x-ash-admin", "1");
    }
    let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
    let mut request = request.body(body).unwrap();
    if let Some(actor) = actor {
        request.set_actor(actor);
    }
    let response = pages().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Json::Null))
}
async fn ask(actor: Value, path: &str, body: Json) -> Json {
    let (status, answer) = send(Some(actor), path, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {answer}");
    answer
}
const POST: &str = "admin::Post";
const AUTHOR: &str = "admin::Author";

#[tokio::test]
async fn only_staff_gets_in() {
    let list = || Some(json!({"resource": AUTHOR}));
    for (path, body) in [("/data/schema.json", None), ("/data/list", list())] {
        let (status, answer) = send(None, path, body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(answer["sign_in"], "/login");
        // An actor without a role is no staff, and no reason to panic.
        let (status, answer) = send(Some(map! { name: "Eve" }.into()), path, body.clone()).await;
        assert_eq!(
            (status, &answer["errors"][0]["code"]),
            (StatusCode::FORBIDDEN, &json!("not_staff"))
        );
        assert_eq!(send(Some(staff("red")), path, body).await.0, StatusCode::OK);
    }
    // Without `allow`, nobody gets in.
    let mut request = Request::get("/data/schema.json").body(Body::empty()).unwrap();
    request.set_actor(staff("red"));
    let closed = Admin::new([Blog::domain()]).unwrap().router();
    assert_eq!(closed.oneshot(request).await.unwrap().status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn other_sites_can_not_call() {
    let body = json!({"resource": POST, "action": "write", "input": {}}).to_string();
    let mut request = Request::post("/data/call").body(Body::from(body)).unwrap();
    request.set_actor(staff("red"));
    let response = pages().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn policies_apply() {
    let write = |team: &str| json!({"resource": POST, "action": "write", "input": {"title": format!("of {team}"), "team": team}});
    let own = ask(staff("green"), "/data/call", write("green")).await;
    assert_eq!(own["record"]["title"], "of green");
    // Nobody can read what belongs to another team, or change it.
    let other = json!({"resource": POST, "key": {"id": own["record"]["id"]}});
    let (status, _) = send(Some(staff("blue")), "/data/record", Some(other)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let list = json!({"resource": POST, "filter": {"title": {"eq": "of green"}}});
    assert_eq!(ask(staff("blue"), "/data/list", list.clone()).await["records"], json!([]));
    assert_eq!(ask(staff("green"), "/data/list", list).await["count"], 1);
    let rename = json!({
        "resource": POST, "action": "rename", "key": {"id": own["record"]["id"]}, "input": {"title": "mine"},
    });
    let (status, _) = send(Some(staff("blue")), "/data/call", Some(rename.clone())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(ask(staff("green"), "/data/call", rename).await["record"]["title"], "mine");
    // What is wrong with an input says which one it is.
    let wrong = json!({"resource": POST, "action": "write", "input": {"team": "green"}});
    let (status, answer) = send(Some(staff("green")), "/data/call", Some(wrong)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(answer["errors"][0]["field"], "title");
}

#[tokio::test]
async fn private_and_sensitive_fields_are_missing() {
    let (_, schema) = send(Some(staff("red")), "/data/schema.json", None).await;
    assert_eq!(schema["me"]["name"], "Ada");
    let text = schema.to_string();
    assert!(!text.contains("cost") && !text.contains("\"secret\""), "{text}");
    let resources = schema["resources"].as_array().unwrap();
    let author = resources.iter().find(|one| one["id"] == AUTHOR).unwrap();
    let names: Vec<_> = author["fields"].as_array().unwrap().iter().map(|f| &f["name"]).collect();
    assert_eq!(names, ["id", "name", "contact"]);
    assert_eq!(author["title"], json!(["name"]));
    let post = resources.iter().find(|one| one["id"] == POST).unwrap();
    let write = post["actions"].as_array().unwrap().iter().find(|a| a["name"] == "write").unwrap();
    let input = |name: &str| {
        write["inputs"].as_array().unwrap().iter().find(|i| i["name"] == name).unwrap()
    };
    assert_eq!(input("author_id")["to"], AUTHOR);
    assert_eq!(
        (&input("stars")["default"], &input("title")["required"]),
        (&json!(1), &json!(true))
    );

    let contact = json!({"city": "Taipei", "phone": "0912"});
    let input = json!({"name": "Grace", "token": "t0k3n", "contact": contact});
    let create = json!({"resource": AUTHOR, "action": "create", "input": input});
    let author = ask(staff("red"), "/data/call", create).await["record"].clone();
    assert!(author.get("token").is_none(), "{author}");
    assert_eq!(author["contact"], json!({"city": "Taipei"}));
    // Nor can it be found out by a filter or an order.
    for body in [
        json!({"resource": AUTHOR, "filter": {"or": [{"token": {"eq": "t0k3n"}}]}}),
        json!({"resource": POST, "filter": {"author": {"token": {"eq": "t0k3n"}}}}),
        json!({"resource": POST, "sort": "-author.token"}),
    ] {
        let (status, _) = send(Some(staff("red")), "/data/list", Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // The record that another one belongs to is there with its name, and can be found by it.
    let input = json!({"title": "Compilers", "team": "red", "author_id": author["id"]});
    let write = json!({"resource": POST, "action": "write", "input": input});
    let post = ask(staff("red"), "/data/call", write).await["record"].clone();
    assert_eq!(post["author"], json!({"id": author["id"], "name": "Grace"}));
    let search = json!({"resource": POST, "search": "comp", "sort": "author.name"});
    assert_eq!(ask(staff("red"), "/data/list", search).await["records"][0]["id"], post["id"]);
}

#[tokio::test]
async fn files_can_be_uploaded() {
    let input = json!({"title": "Plain", "team": "red"});
    let write = json!({"resource": POST, "action": "write", "input": input});
    let post = ask(staff("red"), "/data/call", write).await["record"].clone();
    let send = async |team: &str, input: &str, size: usize, header: &str| {
        let call = json!({
            "resource": POST, "action": "illustrate", "key": {"id": post["id"]}, "input": {},
        });
        let part = |head: &str, body: &str| {
            format!("--line\r\nContent-Disposition: form-data; {head}\r\n\r\n{body}\r\n")
        };
        let file = format!("name=\"{input}\"; filename=\"a.png\"\r\nContent-Type: image/png");
        let form = part("name=\"call\"", &call.to_string()) + &part(&file, &"x".repeat(size));
        let request = Request::post("/data/upload").header("x-ash-admin", header);
        let request = request.header("content-type", "multipart/form-data; boundary=line");
        let mut request = request.body(Body::from(form + "--line--\r\n")).unwrap();
        request.set_actor(staff(team));
        let admin = Admin::new([Blog::domain()]).unwrap().max_upload(1000);
        let app = admin.allow(|actor| actor["role"] == "staff".into()).router();
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice::<Json>(&bytes).unwrap())
    };
    let (status, answer) = send("red", "picture", 12, "1").await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let record = &answer["record"];
    assert_eq!((&record["stars"], &record["title"]), (&json!(12), &json!("a.png image/png")));
    // The same rules as for all calls, and a limit.
    assert_eq!(send("red", "picture", 12, "").await.0, StatusCode::FORBIDDEN);
    assert_eq!(send("blue", "picture", 12, "1").await.0, StatusCode::NOT_FOUND);
    for (input, size, code) in [("picture", 1001, "too_large"), ("title", 12, "unknown_input")] {
        let (status, answer) = send("red", input, size, "1").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            (&answer["errors"][0]["code"], &answer["errors"][0]["field"]),
            (&json!(code), &json!(input))
        );
    }
}

#[tokio::test]
async fn jobs_can_be_run_and_tried_again() {
    let worker = Worker::new([Blog::domain()]).in_memory();
    worker.run_waiting().unwrap();
    let run = json!({"resource": POST, "action": "tidy", "name": "tidy"});
    ask(staff("red"), "/data/schedule/run", run.clone()).await;
    ask(staff("red"), "/data/schedule/run", run).await;
    assert_eq!(worker.run_waiting().unwrap(), 1, "a second click adds nothing");
    let jobs = ask(staff("red"), "/data/jobs", json!({"state": "waiting"})).await;
    assert_eq!(jobs["schedules"][0]["title"]["zh-TW"], "每天 03:00");
    assert!(jobs["schedules"][0]["next"].as_str().unwrap().contains("T03:00:00"));

    Later::new(Post, "tidy").max_attempts(1).add().unwrap();
    let login = Later::new(Post, "login").input(map! { password: "hunter2" });
    login.add().unwrap();
    worker.run_waiting().unwrap();
    let failed = ask(staff("red"), "/data/jobs", json!({"state": "dead"})).await;
    let job = &failed["jobs"][0];
    assert!(job["error"].as_str().unwrap().contains("the disk is full"), "{failed}");
    assert!(!failed.to_string().contains("hunter2"));
    let id = json!({"id": job["id"]});
    assert_eq!(ask(staff("red"), "/data/job", id.clone()).await["job"]["attempts"], 1);

    WORKS.store(true, Ordering::SeqCst);
    ask(staff("red"), "/data/job/retry", id.clone()).await;
    worker.run_waiting().unwrap();
    let failed = ask(staff("red"), "/data/jobs", json!({"state": "dead"})).await;
    assert_eq!(failed["jobs"], json!([]));
    let (status, _) = send(Some(staff("red")), "/data/job/retry", Some(id)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // In a database, all jobs can be listed, also by a process without a worker.
    let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
        return eprintln!("skipped the rest, because ASH_POSTGRES_URL is not set");
    };
    let blocking = async |work: fn()| tokio::task::spawn_blocking(work).await.unwrap();
    let start = move || {
        Repo::connect(&url).unwrap().start();
        ash_jobs::postgres::drop_table().unwrap();
        ash_jobs::postgres::create_table().unwrap();
        ash_jobs::use_database();
        WORKS.store(false, Ordering::SeqCst);
        let post = map! { title: "Later", team: "red" };
        let post = ash::create_input(Post, post, opts! { action: "write" }).unwrap();
        let rename = Later::new(Post, "rename").record(&post).input(map! { title: "Now" });
        rename.after(Duration::from_secs(600)).add().unwrap();
        let login = Later::new(Post, "login").input(map! { password: "hunter2" });
        login.after(Duration::from_secs(900)).add().unwrap();
        Later::new(Post, "tidy").max_attempts(1).add().unwrap();
        post.value("id").to_json()
    };
    let post = tokio::task::spawn_blocking(start).await.unwrap();
    let work = || {
        Worker::new([Blog::domain()]).make_up_for(Duration::ZERO).run_waiting().unwrap();
    };
    blocking(work).await;
    let list = async |state: &str| ask(staff("red"), "/data/jobs", json!({"state": state})).await;
    let waiting = list("waiting").await;
    assert_eq!(waiting["complete"], true);
    assert_eq!(waiting["counts"], json!({"waiting": 2, "running": 0, "dead": 1}));
    // The next one is the first one, and its record can be opened.
    let rename = &waiting["jobs"][0];
    assert_eq!((&rename["action"], &rename["key"]["id"]), (&json!("rename"), &post));
    let details = async |job: &Json| ask(staff("red"), "/data/job", json!({"id": job["id"]})).await;
    assert_eq!(details(rename).await["job"]["input"], json!({"title": "Now"}));
    let login = details(&waiting["jobs"][1]).await;
    assert_eq!(
        (&login["job"]["input"], &login["job"]["hidden_input"]),
        (&Json::Null, &json!(true))
    );
    assert!(!login.to_string().contains("hunter2"));
    ask(staff("red"), "/data/job/cancel", json!({"id": rename["id"]})).await;
    assert_eq!(list("cancelled").await["jobs"][0]["id"], rename["id"]);
    WORKS.store(true, Ordering::SeqCst);
    let dead = list("dead").await;
    ask(staff("red"), "/data/job/retry", json!({"id": dead["jobs"][0]["id"]})).await;
    blocking(work).await;
    assert_eq!(list("done").await["jobs"][0]["action"], "tidy");
}

#[tokio::test]
async fn the_page_and_its_files_are_there() {
    let get = async |path: &str| {
        pages().oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap()
    };
    let page = get("/").await;
    assert_eq!(
        page.headers()[header::CONTENT_SECURITY_POLICY],
        "frame-ancestors 'none'; object-src 'none'"
    );
    let page = to_bytes(page.into_body(), usize::MAX).await.unwrap();
    let page = String::from_utf8(page.to_vec()).unwrap();
    let script = page.split("src=\"./files/").nth(1).unwrap().split('"').next().unwrap();
    let file = get(&format!("/files/{script}")).await;
    assert_eq!(file.headers()[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
    assert!(file.headers()[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    assert_eq!(get("/files/other.js").await.status(), StatusCode::NOT_FOUND);
    // The files are found with and without a slash at the end.
    for (path, base) in [("/admin", true), ("/admin/", false)] {
        let app = Router::new().nest_service("/admin", pages());
        let page = app.oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
        let page = to_bytes(page.into_body(), usize::MAX).await.unwrap();
        let page = String::from_utf8(page.to_vec()).unwrap();
        assert_eq!(page.contains("<base href=\"admin/\">"), base, "{path}");
    }
}
