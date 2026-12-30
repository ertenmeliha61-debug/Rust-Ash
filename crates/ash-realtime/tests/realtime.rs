//! What clients hear of over a WebSocket and over server-sent events. Every test has users of its own, who
//! only see their own tickets, so they do not get in each other's way.

use ash::http::{RequestExt, RequestScope};
use ash::prelude::*;
use ash_api::{Api, Call, Expose};
use ash_realtime::{Options, Realtime};
use axum::body::{Body, BodyDataStream};
use axum::extract::Request;
use axum::response::Response;
use axum::{Router, middleware};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use tower::ServiceExt;

resource! {
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :open, :close, :destroy]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false, constraints: [min_length: 3]
        attribute :status, :atom, public?: true, default: :open, constraints: [one_of: [:open, :closed]]
        attribute :owner, :string, public?: true
        attribute :note, :string, default: "only for us"
    }
    actions {
        defaults [:read, :destroy]
        create :open { accept [:subject]  change set_attribute(:owner, actor(:name)) }
        update :close { accept []  change set_attribute(:status, :closed) }
    }
    policies {
        policy always() { authorize_if actor_present() }
        policy action_type([:read, :update, :destroy]) { authorize_if expr(owner == ^actor(:name)) }
    }
}
domain! { pub Support; resources { resource Ticket } }

fn api() -> Api {
    Api::of([Support::domain()]).unwrap()
}
/// Calls an action, not over the connection that is tested.
async fn run(user: &str, action: &str, key: Option<&Json>, input: Json) -> Json {
    let mut call = Call::new(Ticket, action);
    call.scope = RequestScope { actor: Some(map! { name: user }.into()), ..Default::default() };
    call.key = key.map(|key| key.as_object().unwrap().clone());
    call.input = input.as_object().unwrap().clone();
    api().call(call).await.unwrap().into_json()
}
async fn open(user: &str, subject: &str) -> Json {
    run(user, "open", None, json!({"subject": subject})).await
}
fn shown(ticket: &Json) -> Json {
    json!({"id": ticket["id"], "subject": ticket["subject"]})
}

async fn sign_in(mut request: Request, next: middleware::Next) -> Response {
    let user = request.headers().get("x-user").and_then(|user| user.to_str().ok());
    if let Some(user) = user.map(str::to_owned) {
        request.set_actor(map! { name: user });
    }
    next.run(request).await
}
fn app(realtime: &Realtime) -> Router {
    Router::new().nest("/live", realtime.router()).layer(middleware::from_fn(sign_in))
}
async fn serve(options: Options) -> (SocketAddr, Realtime) {
    let realtime = Realtime::new(api()).with_options(options);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = app(&realtime);
    tokio::spawn(async move { axum::serve(listener, app).await });
    (address, realtime)
}
async fn soon<T>(future: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(20), future).await.expect("something should have happened")
}

struct Client(WebSocketStream<MaybeTlsStream<TcpStream>>);
impl Client {
    async fn connect(
        address: SocketAddr,
        headers: &[(&'static str, &str)],
    ) -> Result<Client, tungstenite::Error> {
        let mut request = format!("ws://{address}/live/socket").into_client_request()?;
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        soon(connect_async(request)).await.map(|(socket, _)| Client(socket))
    }
    async fn of(address: SocketAddr, user: &str) -> Client {
        Client::connect(address, &[("x-user", user)]).await.unwrap()
    }
    async fn say(&mut self, message: Json) {
        self.0.send(Message::text(message.to_string())).await.unwrap();
    }
    async fn message(&mut self) -> Message {
        soon(self.0.next()).await.expect("a message").unwrap()
    }
    async fn hear(&mut self) -> Json {
        serde_json::from_str(self.message().await.to_text().unwrap()).unwrap()
    }
    async fn ask(&mut self, message: Json) -> Json {
        self.say(message).await;
        self.hear().await
    }
    /// The code that the server ends the connection with.
    async fn end(&mut self) -> u16 {
        let code = match self.message().await {
            Message::Close(Some(frame)) => frame.code.into(),
            other => panic!("{other:?}"),
        };
        // Sends the confirmation, which the server waits for.
        while let Some(Ok(_)) = soon(self.0.next()).await {}
        code
    }
    /// Nothing else has come in the meantime.
    async fn is_quiet(&mut self) {
        assert_eq!(self.ask(json!({"type": "ping", "id": "p"})).await, pong());
    }
}
fn pong() -> Json {
    json!({"type": "pong", "id": "p"})
}

#[tokio::test]
async fn a_subscription() {
    let (address, _) = serve(Options::default()).await;
    let first = open("ada1", "First").await;
    let mut ada = Client::of(address, "ada1").await;
    let subscribe = json!({"type": "subscribe", "id": "1", "resource": "tickets", "fields": "id,subject",
        "filter": {"status": "open"}, "snapshot": {"sort": "subject", "limit": 10}});
    assert_eq!(ada.ask(subscribe.clone()).await, json!({"type": "subscribed", "id": "1"}));
    let snapshot =
        json!({"type": "snapshot", "id": "1", "records": [shown(&first)], "more": false});
    assert_eq!(ada.hear().await, snapshot);

    let second = open("ada1", "Second").await;
    let created =
        |id: &str, ticket: &Json| json!({"type": "created", "id": id, "record": shown(ticket)});
    assert_eq!(ada.hear().await, created("1", &second));
    let gone = |ticket: &Json| json!({"type": "gone", "id": "1", "key": {"id": ticket["id"]}});
    run("ada1", "close", Some(&second), json!({})).await;
    assert_eq!(ada.hear().await, gone(&second));
    run("ada1", "destroy", Some(&first), json!({})).await;
    assert_eq!(ada.hear().await, gone(&first));

    let closed = json!({"type": "closed", "id": "1"});
    assert_eq!(ada.ask(json!({"type": "unsubscribe", "id": "1"})).await, closed);
    let other =
        json!({"type": "subscribe", "id": "2", "resource": "tickets", "fields": "id,subject"});
    assert_eq!(ada.ask(other).await, json!({"type": "subscribed", "id": "2"}));
    let third = open("ada1", "Third").await;
    assert_eq!(ada.hear().await, created("2", &third));
    ada.is_quiet().await;
    // The id is free again.
    assert_eq!(ada.ask(subscribe).await, json!({"type": "subscribed", "id": "1"}));
    let snapshot =
        json!({"type": "snapshot", "id": "1", "records": [shown(&third)], "more": false});
    assert_eq!(ada.hear().await, snapshot);
}

#[tokio::test]
async fn everybody_only_gets_their_own() {
    let (address, _) = serve(Options::default()).await;
    let (mut ada, mut bob) = (Client::of(address, "ada2").await, Client::of(address, "bob2").await);
    let hers = open("ada2", "Hers").await;
    // Bob says that he knows a ticket of Ada.
    for (client, known) in [(&mut ada, json!([])), (&mut bob, json!([hers["id"]]))] {
        let subscribe =
            json!({"type": "subscribe", "id": "1", "resource": "tickets", "known": known});
        assert_eq!(client.ask(subscribe).await["type"], "subscribed");
    }
    // For him it is the same as one that nobody has.
    let gone = json!({"type": "gone", "id": "1", "key": {"id": hers["id"]}});
    assert_eq!(bob.hear().await, gone);
    run("ada2", "destroy", Some(&hers), json!({})).await;
    for (user, client) in [("ada2", &mut ada), ("bob2", &mut bob)] {
        let ticket = open(user, "Mine").await;
        assert!(ticket.get("note").is_none());
        assert_eq!(client.hear().await, json!({"type": "created", "id": "1", "record": ticket}));
        client.is_quiet().await;
    }
    let mut nobody = Client::connect(address, &[]).await.unwrap();
    let subscribe = json!({"type": "subscribe", "id": "1", "resource": "tickets"});
    let error = nobody.ask(subscribe).await;
    assert_eq!((&error["type"], &error["status"]), (&json!("error"), &json!(401)));
    nobody.is_quiet().await;
}

#[tokio::test]
async fn calls() {
    let (address, _) = serve(Options::default()).await;
    let mut ada = Client::of(address, "ada3").await;
    let call = |id: &str, action: &str, more: Json| {
        let mut call = json!({"type": "call", "id": id, "resource": "tickets", "action": action});
        call.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call
    };
    let input = json!({"input": {"subject": "Printer"}, "fields": "id,subject,owner"});
    let opened = ada.ask(call("1", "open", input)).await;
    let ticket = json!({"id": opened["result"]["id"], "subject": "Printer", "owner": "ada3"});
    assert_eq!(opened, json!({"type": "result", "id": "1", "result": ticket}));
    let list = json!({"list": {"filter": {"subject": "Printer"}, "limit": 5}, "fields": "subject"});
    let page = ada.ask(call("2", "read", list)).await;
    assert_eq!(page["result"], json!([{"subject": "Printer"}]));
    assert_eq!((&page["page"]["more"], page["page"]["after"].is_string()), (&json!(false), true));
    let gone = ada.ask(call("3", "destroy", json!({"key": ticket["id"]}))).await;
    assert_eq!(gone["result"], json!({"id": ticket["id"]}));
    let again = ada.ask(call("4", "destroy", json!({"key": {"id": ticket["id"]}}))).await;
    let expected = json!({"type": "error", "id": "4", "status": 404,
        "errors": [{"code": "not_found", "message": "not found"}]});
    assert_eq!(again, expected);
}

#[tokio::test]
async fn mistakes_end_nothing() {
    let (address, _) =
        serve(Options { max_subscriptions: 1, max_calls: 0, ..Options::default() }).await;
    let mut ada = Client::of(address, "ada4").await;
    let subscribe = |id: &str, more: Json| {
        let mut message = json!({"type": "subscribe", "id": id, "resource": "tickets"});
        message.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        message
    };
    for (message, code) in [
        (json!("not an object"), "invalid_message"),
        (json!({"id": "1"}), "required"),
        (json!({"type": "dance", "id": "1"}), "invalid"),
        (json!({"type": "subscribe", "resource": "tickets"}), "required"),
        (json!({"type": "unsubscribe", "id": "1"}), "not_found"),
        (
            json!({"type": "call", "id": "1", "resource": "tickets", "action": "read"}),
            "too_many_calls",
        ),
        (subscribe("1", json!({"resource": "secrets"})), "not_found"),
        (subscribe("1", json!({"fliter": {}})), "unknown_input"),
        (subscribe("1", json!({"filter": {"note": "x"}})), "unknown_field"),
        (subscribe("1", json!({"filter": {"status": {"in": 5}}})), "invalid_filter"),
        (subscribe("1", json!({"fields": "note"})), "unknown_field"),
        (subscribe("1", json!({"fields": "x.".repeat(20_000)})), "too_large"),
        (subscribe("1", json!({"known": [{"nonsense": 1}]})), "not_found"),
        (subscribe("1", json!({"snapshot": {"sort": "note"}})), "unknown_field"),
    ] {
        let id = message.get("id").cloned();
        let error = ada.ask(message.clone()).await;
        assert_eq!((&error["type"], error.get("id")), (&json!("error"), id.as_ref()), "{message}");
        assert_eq!(error["errors"][0]["code"], code, "{message}");
    }
    ada.0.send(Message::text("{")).await.unwrap();
    assert_eq!(ada.hear().await["errors"][0]["code"], "invalid_message");

    assert_eq!(ada.ask(subscribe("1", json!({}))).await["type"], "subscribed");
    assert_eq!(ada.ask(subscribe("1", json!({}))).await["errors"][0]["code"], "id_in_use");
    let error = ada.ask(subscribe("2", json!({}))).await;
    assert_eq!(error["errors"][0]["code"], "too_many_subscriptions");
    let ticket = open("ada4", "Still here").await;
    assert_eq!(ada.hear().await["record"], ticket);
}

#[tokio::test]
async fn connections_end() {
    let (address, realtime) = serve(Options { max_message_size: 1000, ..Options::default() }).await;
    let mut ada = Client::of(address, "ada5").await;
    ada.say(json!({"type": "ping", "id": "x".repeat(1000)})).await;
    assert_eq!(ada.end().await, 1009);

    let mut ada = Client::of(address, "ada5").await;
    ada.is_quiet().await;
    let mut events = events(&realtime, "ada5", "tickets").await.unwrap();
    let ends = async { (ada.end().await, soon(events.0.next()).await.is_none()) };
    let ((), ends) = tokio::join!(soon(realtime.close()), ends);
    assert_eq!(ends, (1001, true));

    let (address, _) = serve(Options { max_age: Duration::ZERO, ..Options::default() }).await;
    assert_eq!(Client::of(address, "ada5").await.end().await, 4000);
}

#[tokio::test]
async fn pages_of_other_sites_can_not_connect() {
    let origins = vec!["https://app.example.com".to_owned()];
    let (address, _) = serve(Options { origins, ..Options::default() }).await;
    let own = format!("http://{address}");
    for origin in [own.as_str(), "https://app.example.com"] {
        let mut client = Client::connect(address, &[("origin", origin)]).await.unwrap();
        client.is_quiet().await;
    }
    for origin in ["https://evil.example", "https://app.example.com.evil.example", "null"] {
        let headers = [("origin", origin), ("x-user", "ada6")];
        match Client::connect(address, &headers).await.map(|_| ()) {
            Err(tungstenite::Error::Http(response)) => assert_eq!(response.status(), 403),
            other => panic!("{origin}: {other:?}"),
        }
    }
}

/// The body of a response with server-sent events.
struct Events(BodyDataStream);
impl Events {
    /// The name and data of the next event.
    async fn hear(&mut self) -> (String, Json) {
        let text = soon(self.0.next()).await.expect("an event").unwrap();
        let text = std::str::from_utf8(&text).unwrap();
        let (event, data) = text.trim_end().split_once('\n').unwrap();
        let data = serde_json::from_str(data.strip_prefix("data: ").unwrap()).unwrap();
        (event.strip_prefix("event: ").unwrap().to_owned(), data)
    }
}
/// The events, or the status and body when there are none.
async fn events(realtime: &Realtime, user: &str, path: &str) -> Result<Events, (u16, Json)> {
    let request = Request::get(format!("/live/events/{path}")).header("x-user", user);
    let response = app(realtime).oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    let status = response.status().as_u16();
    if status == 200 {
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        return Ok(Events(response.into_body().into_data_stream()));
    }
    let body = axum::body::to_bytes(response.into_body(), 10_000).await.unwrap();
    Err((status, serde_json::from_slice(&body).unwrap()))
}

#[tokio::test]
async fn server_sent_events() {
    let realtime = Realtime::new(api());
    let first = open("ada7", "First").await;
    let query =
        "snapshot=true&fields=id,subject&filter=%7B%22status%22%3A%22open%22%7D&ticket=mine";
    let mut ada = events(&realtime, "ada7", &format!("tickets?{query}")).await.unwrap();
    assert_eq!(
        ada.hear().await,
        ("snapshot".into(), json!({"records": [shown(&first)], "more": false}))
    );
    let path = format!("tickets?known={}", first["id"].as_str().unwrap());
    let mut known = events(&realtime, "ada7", &path).await.unwrap();
    let second = open("ada7", "Second").await;
    assert_eq!(ada.hear().await, ("created".into(), shown(&second)));
    assert_eq!(known.hear().await, ("created".into(), second));
    run("ada7", "destroy", Some(&first), json!({})).await;
    for events in [&mut ada, &mut known] {
        assert_eq!(events.hear().await, ("gone".into(), json!({"id": first["id"]})));
    }

    for (path, status, code) in [
        ("secrets", 404, "not_found"),
        ("tickets?filter=%7B%22note%22%3A%22x%22%7D", 422, "unknown_field"),
        ("tickets?filter=x", 422, "invalid"),
        ("tickets?fields=id&fields=subject", 422, "invalid"),
        ("tickets?limit=5", 422, "invalid"),
    ] {
        let (found, body) = events(&realtime, "ada7", path).await.err().expect(path);
        assert_eq!((found, &body["errors"][0]["code"]), (status, &json!(code)), "{path}");
    }
}
