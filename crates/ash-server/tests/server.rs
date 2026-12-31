//! What the server promises, with the store in memory.

use ash::http::RequestExt;
use ash::prelude::*;
use ash_server::{Server, Settings, SettingsFrom};
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value as Json_, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tower::ServiceExt;

resource! {
    pub Order, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :item, :string, public?: true, allow_nil?: false }
    actions { create :place { accept [:item] } }
}
domain! { pub Shop; resources { resource Order } }

fn server(settings: &str) -> Server {
    Server::new(&Settings::from_toml(&format!("[server]\n{settings}")).unwrap())
}
/// Tells what actions get to know, runs an action, and does what goes wrong.
fn app() -> Router {
    let who = |request: Request| async move {
        let shared = |name| request.shared(name).map(Value::to_string);
        Json(json!({"ip": shared("client_ip"), "id": shared("request_id")}))
    };
    let place = |body: Json<Json_>| async move {
        let item = body["item"].as_str().map(str::to_owned);
        match ash::create_input(Order, map! { item: item }, opts! { action: "place" }) {
            Ok(order) => (StatusCode::CREATED, Json(json!({"id": order["id"].to_string()}))),
            Err(_) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({}))),
        }
    };
    let slow = || tokio::time::sleep(Duration::from_secs(60));
    Router::new()
        .route("/who", get(who))
        .route("/orders", post(place))
        .route(
            "/panic",
            get(|| async {
                if true {
                    panic!("oh no")
                }
            }),
        )
        .route("/slow", get(slow))
}
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}
impl Answer {
    async fn of(response: Response) -> Answer {
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        Answer { status: parts.status, headers: parts.headers, text }
    }
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map(|value| value.to_str().unwrap()).unwrap_or_default()
    }
    fn json(&self) -> Json_ {
        serde_json::from_str(&self.text).unwrap()
    }
    fn code(&self) -> String {
        self.json()["errors"][0]["code"].as_str().unwrap().to_owned()
    }
}
/// `POST /orders`, headers as `name: value`, and a body.
async fn send(router: &Router, line: &str, headers: &[&str], body: &str) -> Answer {
    let (method, path) = line.split_once(' ').unwrap();
    let mut request = Request::builder().method(method).uri(path);
    request = request.header("host", "shop.test").header("content-type", "application/json");
    for header in headers {
        let (name, value) = header.split_once(": ").unwrap();
        request = request.header(name, value);
    }
    let mut request = request.body(Body::from(body.to_owned())).unwrap();
    let peer: SocketAddr = "10.0.0.2:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    Answer::of(router.clone().oneshot(request).await.unwrap()).await
}

#[tokio::test]
async fn proxies_are_only_believed_when_they_are_trusted() {
    let headers = ["x-request-id: abc-1", "x-forwarded-for: 6.6.6.6, 203.0.113.7, 10.0.0.9"];
    let router = server("").router(app()).into_router().unwrap();
    let answer = send(&router, "GET /who", &headers, "").await;
    assert_eq!(answer.json()["ip"], "10.0.0.2");
    let id = answer.header("x-request-id");
    assert!(id != "abc-1" && answer.json()["id"] == id, "{id}");
    assert_eq!(answer.header("x-content-type-options"), "nosniff");

    let trusting = server("trusted_proxies = ['10.0.0.0/8']").router(app()).into_router().unwrap();
    let answer = send(&trusting, "GET /who", &headers, "").await;
    assert_eq!(answer.json(), json!({"ip": "203.0.113.7", "id": "abc-1"}));
}

#[tokio::test]
async fn pages_of_other_sites() {
    let settings = "origins = ['https://app.test']\ncredentials = true\nother_sites = ['/hooks']";
    let router = app().route("/hooks/pay", post(|| async { "ok" }));
    let router = server(settings).router(router).into_router().unwrap();
    let order = r#"{"item": "Tea"}"#;

    let asks = ["origin: https://app.test", "access-control-request-method: POST"];
    let answer = send(&router, "OPTIONS /orders", &asks, "").await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(answer.header("access-control-allow-origin"), "https://app.test");
    assert_eq!(answer.header("access-control-allow-credentials"), "true");
    let answer = send(&router, "GET /who", &["origin: https://evil.test"], "").await;
    assert_eq!(answer.header("access-control-allow-origin"), "");
    assert_eq!(answer.header("vary"), "origin");

    let status =
        async |headers: &[&str]| send(&router, "POST /orders", headers, order).await.status;
    // Programs, the own pages, and the sites that may.
    assert_eq!(status(&[]).await, StatusCode::CREATED);
    assert_eq!(status(&["sec-fetch-site: same-origin"]).await, StatusCode::CREATED);
    assert_eq!(status(&["origin: https://shop.test"]).await, StatusCode::CREATED);
    let allowed = ["origin: https://app.test", "sec-fetch-site: cross-site"];
    assert_eq!(status(&allowed).await, StatusCode::CREATED);
    // Everybody else.
    let forbidden = ["origin: https://evil.test", "sec-fetch-site: cross-site"];
    assert_eq!(status(&forbidden).await, StatusCode::FORBIDDEN);
    assert_eq!(status(&["origin: https://evil.test"]).await, StatusCode::FORBIDDEN);
    assert_eq!(status(&["sec-fetch-site: same-site"]).await, StatusCode::FORBIDDEN);
    assert_eq!(send(&router, "POST /hooks/pay", &forbidden, "").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_request_with_a_key_runs_once() {
    let router = server("").router(app()).into_router().unwrap();
    let order = r#"{"item": "Tea"}"#;
    let key = ["idempotency-key: k1", "authorization: Bearer ada"];
    let first = send(&router, "POST /orders", &key, order).await;
    let again = send(&router, "POST /orders", &key, order).await;
    assert_eq!((first.status, again.status), (StatusCode::CREATED, StatusCode::CREATED));
    assert_eq!(first.text, again.text);
    assert_eq!(again.header("idempotency-replayed"), "true");
    assert_eq!(again.header("content-type"), "application/json");
    assert_ne!(first.header("x-request-id"), again.header("x-request-id"));

    let other = send(&router, "POST /orders", &key, r#"{"item": "Milk"}"#).await;
    assert_eq!(other.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(other.code(), "idempotency_key_reused");
    let long = format!(r#"{{"item": "{}"}}"#, "x".repeat(3 << 20));
    assert_eq!(send(&router, "POST /orders", &key, &long).await.code(), "too_large");
    // Somebody else with the same key gets an answer of their own.
    let bob = ["idempotency-key: k1", "authorization: Bearer bob"];
    let answer = send(&router, "POST /orders", &bob, order).await;
    assert!(answer.status == StatusCode::CREATED && answer.text != first.text);
}

#[tokio::test]
async fn a_request_with_a_key_goes_on_without_its_client() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = runs.clone();
    let slow = post(async move || {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let run = counter.fetch_add(1, Ordering::SeqCst);
        // The first time something is broken.
        if run == 0 { Err(StatusCode::BAD_GATEWAY) } else { Ok(run.to_string()) }
    });
    let router = server("timeout = 1").router(Router::new().route("/pay", slow));
    let router = router.into_router().unwrap();
    let pay = async || send(&router, "POST /pay", &["idempotency-key: k2"], "").await;

    assert_eq!(pay().await.status, StatusCode::GATEWAY_TIMEOUT);
    let answer = pay().await;
    assert_eq!((answer.status, answer.code()), (StatusCode::CONFLICT, "still_running".into()));
    tokio::time::sleep(Duration::from_millis(700)).await;
    // The failure was not kept, so it runs again, and this time to its end.
    assert_eq!(pay().await.status, StatusCode::GATEWAY_TIMEOUT);
    tokio::time::sleep(Duration::from_millis(700)).await;
    let answer = pay().await;
    assert_eq!((answer.status, answer.text.as_str()), (StatusCode::OK, "1"));
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn limits_of_requests() {
    let settings = "max_body = 20\nrate_limit = 3\ntimeout = 1\nidempotency = false";
    let router = server(settings).router(app()).into_router().unwrap();
    let long = r#"{"item": "A very long name"}"#;
    let answer = send(&router, "POST /orders", &[], long).await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
    let answer = send(&router, "GET /panic", &[], "").await;
    assert_eq!(
        (answer.status, answer.code()),
        (StatusCode::INTERNAL_SERVER_ERROR, "internal".into())
    );
    assert!(!answer.text.contains("oh no") && !answer.header("x-request-id").is_empty());
    assert_eq!(send(&router, "GET /slow", &[], "").await.status, StatusCode::GATEWAY_TIMEOUT);
    let answer = send(&router, "GET /who", &[], "").await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    let after: u64 = answer.header("retry-after").parse().unwrap();
    assert!((1..=120).contains(&after));
}

#[tokio::test]
async fn health_and_metrics() {
    let works = Arc::new(AtomicBool::new(true));
    let database = works.clone();
    let check = move || match database.load(Ordering::SeqCst) {
        true => Ok(()),
        false => Err(AshError::unavailable("no route to 10.1.2.3")),
    };
    let server = server("health_cache = 0\nmetrics_token = 'm3trics'").check("database", check);
    let router = server.router(app()).into_router().unwrap();
    assert_eq!(send(&router, "GET /health/live", &[], "").await.status, StatusCode::OK);
    let ready = send(&router, "GET /health/ready", &[], "").await;
    let checks = json!({"status": "ok", "checks": {"store": "ok", "database": "ok"}});
    assert_eq!((ready.status, ready.json()), (StatusCode::OK, checks));
    works.store(false, Ordering::SeqCst);
    let ready = send(&router, "GET /health/ready", &[], "").await;
    assert_eq!(ready.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(ready.json()["checks"], json!({"store": "ok", "database": "failed"}));

    send(&router, "POST /orders", &[], r#"{"item": "Tea"}"#).await;
    send(&router, "POST /orders", &[], "{}").await;
    send(&router, "GET /nowhere", &[], "").await;
    assert_eq!(send(&router, "GET /metrics", &[], "").await.status, StatusCode::UNAUTHORIZED);
    let metrics = send(&router, "GET /metrics", &["authorization: Bearer m3trics"], "").await.text;
    for line in [
        r#"http_requests_total{method="POST",route="/orders",status="201"} 1"#,
        r#"http_requests_total{method="GET",route="unknown",status="404"} 1"#,
        r#"http_request_duration_seconds_count{method="POST",route="/orders"} 2"#,
        r#"http_request_duration_seconds_bucket{method="POST",route="/orders",le="+Inf"} 2"#,
    ] {
        assert!(metrics.contains(line), "{line}\n{metrics}");
    }
    // Other tests place orders as well.
    let name = Order::resource().name();
    for ok in ["true", "false"] {
        let labels = format!("{{resource=\"{name}\",action=\"place\",ok=\"{ok}\"}}");
        let line = format!("ash_action_duration_seconds_count{labels}");
        assert!(metrics.contains(&line), "{line}\n{metrics}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_stops_when_it_is_told_to() {
    let collector = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", collector.local_addr().unwrap());
    let traces = std::thread::spawn(move || {
        let (stream, _) = collector.accept().unwrap();
        let mut lines = BufReader::new(stream);
        let mut size = 0;
        loop {
            let mut line = String::new();
            lines.read_line(&mut line).unwrap();
            match line.trim().split_once(": ") {
                Some(("Content-Length", length)) => size = length.parse().unwrap(),
                None if line.trim().is_empty() => break,
                _ => {}
            }
        }
        let mut body = vec![0; size];
        lines.read_exact(&mut body).unwrap();
        lines.get_mut().write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
        serde_json::from_slice::<Json_>(&body).unwrap()
    });

    let ended = Arc::new(AtomicBool::new(false));
    let end = ended.clone();
    let settings = format!("address = '127.0.0.1:0'\ntraces_url = '{url}'\nservice_name = 'shop'");
    let server = server(&settings).router(app());
    let server = server.on_shutdown(move || end.store(true, Ordering::SeqCst));
    let stop = async {
        ash::create_input(Order, map! { item: "Tea" }, opts! { action: "place" }).unwrap();
    };
    server.run_until(stop).await.unwrap();
    assert!(ended.load(Ordering::SeqCst));

    let traces = &traces.join().unwrap()["resourceSpans"][0];
    assert_eq!(traces["resource"]["attributes"][0]["value"]["stringValue"], "shop");
    let spans = traces["scopeSpans"][0]["spans"].as_array().unwrap().clone();
    let attribute = json!({"key": "ash.action", "value": {"stringValue": "place"}});
    let is_place = |span: &&Json_| span["attributes"].as_array().unwrap().contains(&attribute);
    let place = spans.iter().find(is_place).unwrap();
    assert_eq!(place["traceId"].as_str().map(str::len), Some(32), "{place}");
}

#[test]
fn settings_come_from_files_and_the_environment() {
    let directory = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("config");
    std::fs::create_dir_all(&directory).unwrap();
    let write = |name: &str, text: &str| std::fs::write(directory.join(name), text).unwrap();
    write(
        "default.toml",
        "env_prefix = 'SHOP'\n[mail]\nfrom = 'shop@example.com'\nport = 25\nlanguages = ['ko']\n\
         [database]\nurl = 'postgres://ada:${PASSWORD}@db/shop'",
    );
    write("production.toml", "[mail]\nport = 465\n");
    let from = |variables: &[(&str, &str)]| {
        let variables = variables.iter().copied();
        SettingsFrom::directory(&directory).variables(variables).load()
    };
    let settings = from(&[
        ("APP_ENV", "production"),
        ("PASSWORD", "s3cret"),
        ("SHOP__MAIL__LANGUAGES", "ko, zh-TW"),
        ("SHOP__WORKERS", "4"),
        ("OTHER__MAIL__PORT", "1"),
    ])
    .unwrap();
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Mail {
        from: String,
        port: u16,
        languages: Vec<String>,
        reply_to: Option<String>,
    }
    let mail: Mail = settings.section("mail").unwrap();
    assert_eq!((mail.from.as_str(), mail.port, mail.reply_to), ("shop@example.com", 465, None));
    assert_eq!(mail.languages, ["ko", "zh-TW"]);
    assert_eq!(settings.get::<usize>("workers").unwrap(), 4);
    assert_eq!(settings.get::<String>("database.url").unwrap(), "postgres://ada:s3cret@db/shop");
    assert_eq!(settings.environment(), "production");
    let shown = format!("{settings:?}");
    assert!(!shown.contains("s3cret") && shown.contains("shop@example.com"), "{shown}");

    // Errors say where, and never what.
    let production = [("APP_ENV", "production"), ("PASSWORD", "x"), ("SHOP__MAIL__PORT", "s3cret")];
    let error = from(&production).unwrap().section::<Mail>("mail").unwrap_err().to_string();
    assert_eq!(error, "`mail.port` in the variable SHOP__MAIL__PORT has to be u16");
    let error = settings.get::<u16>("mail.from").unwrap_err().to_string();
    assert!(error.contains("`mail.from` in ") && error.contains("default.toml has to be u16"));
    let error = settings.get::<String>("mail.host").unwrap_err().to_string();
    assert!(error.contains("`mail.host` is missing") && error.contains("SHOP__MAIL__HOST"));
    let error = from(&[]).unwrap_err().to_string();
    assert!(error.contains("`database.url`") && error.contains("needs the variable PASSWORD"));
    let error = from(&[("APP_ENV", "prodution"), ("PASSWORD", "x")]).unwrap_err().to_string();
    assert!(error.contains("prodution.toml"), "{error}");
    let error = Settings::from_toml("a = 1\npassword = s3cret").unwrap_err().to_string();
    assert!(error.contains("line 2") && !error.contains("s3cret"), "{error}");
    let error = Server::new(&Settings::from_toml("[server]\nadress = 'x'").unwrap()).into_router();
    assert!(error.unwrap_err().to_string().contains("`server.adress` in the text is no setting"));
}
