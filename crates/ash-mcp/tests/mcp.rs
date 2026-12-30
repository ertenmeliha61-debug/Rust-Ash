//! Talks to the server like an AI tool does.

use ash::data_layer::ets::Ets;
use ash::http::{RequestExt, RequestScope};
use ash::prelude::*;
use ash::resource::ActionType;
use ash_api::{Api, Expose};
use ash_mcp::Mcp;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{Next, from_fn};
use serde_json::{Value as Json, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

const NEWEST: &str = "2026-07-28";

enum_type! { pub TicketStatus { open: "Waiting", closed: "Done" } }
resource! {
    pub Address, embedded: true;
    attributes {
        attribute :city, :string, public?: true, allow_nil?: false
        attribute :geo_hash, :string, default: "secret place"
    }
    actions { defaults [:read, create: :*, update: :*] }
}
resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :by_subject, :open, :close, :destroy, :greet, :stats]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false, constraints: [min_length: 3]
        attribute :status, TicketStatus, public?: true, allow_nil?: false, default: :open
        attribute :owner, :string, public?: true
        attribute :address, Address, public?: true
        attribute :password, :string, default: "hunter2"
    }
    relationships {
        has_many :comments, Comment { public? true }
        has_many :audits, Audit { public? true }
    }
    calculations {
        calculate :shout, :string, expr(subject <> ^arg(:mark)) {
            public? true
            argument :mark, :string, default: "!"
        }
    }
    aggregates { count :comment_count, :comments { public? true } }
    actions {
        defaults [:destroy]
        read :read { primary? true  pagination keyset?: true, countable: true, required?: false }
        read :by_subject { get_by [:subject] }
        create :open {
            description "Opens a ticket for the user."
            accept [:subject, :address]
            change set_attribute(:owner, actor(:name))
        }
        update :close { accept []  change set_attribute(:status, :closed) }
        action :greet, :string {
            argument :filter, :string, allow_nil?: false
            run |input, _| Ok(format!("Hello {}", input.get_argument("filter")))
        }
        action :stats, :map {
            constraints [fields: [open: [type: :integer, allow_nil?: false]]]
            run |_, _| Ok(map! { open: 3 })
        }
    }
    policies {
        policy action_type([:read, :update, :destroy]) { authorize_if expr(owner == ^actor(:name)) }
        policy action_type([:create, :action]) { authorize_if actor_present() }
    }
}
resource! {
    pub Comment, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :create] }
    resource { plural_name :comments }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true
        attribute :draft, :string, default: "not yet"
    }
    relationships { belongs_to :ticket, Ticket { public? true  attribute_public? true } }
    actions { defaults [:read, create: :*] }
}
// Related, public, but nobody has exposed it.
resource! {
    pub Audit, domain: Support, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :what, :string, public?: true }
    relationships { belongs_to :ticket, Ticket }
    actions { defaults [:read, create: :*] }
}
// Not everybody can see all of its fields.
resource! {
    pub Invoice, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:create]  name "invoices" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :amount, :integer, public?: true, allow_nil?: false, default: 5
    }
    actions { create :create { accept [:title] } }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :amount { authorize_if actor_attribute_equals(:name, "boss") }
        field_policy :* { authorize_if always() }
    }
}
domain! { pub Support; resources { resource Ticket  resource Comment  resource Audit  resource Invoice } }

fn mcp() -> Mcp {
    Mcp::new(Api::of([Support::domain()]).unwrap())
        .unwrap()
        .name("support")
        .instructions("Be nice.")
}
/// The application believes everybody.
async fn sign_in(mut request: Request, next: Next) -> axum::response::Response {
    let user = request.headers().get("x-user").map(|user| user.to_str().unwrap().to_owned());
    if let Some(user) = user {
        request.set_actor(map! { name: user });
    }
    next.run(request).await
}
fn request(user: &str, body: &Json) -> axum::http::request::Builder {
    let mut request = Request::post("/mcp")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    if !user.is_empty() {
        request = request.header("x-user", user);
    }
    if body["params"]["_meta"].is_object() {
        request = request
            .header("mcp-protocol-version", NEWEST)
            .header("mcp-method", body["method"].as_str().unwrap());
        if let Some(name) = body["params"]["name"].as_str() {
            request = request.header("mcp-name", name);
        }
    }
    request
}
async fn send(mcp: &Mcp, request: Request) -> (StatusCode, Json) {
    let app = axum::Router::new().nest("/mcp", mcp.router()).layer(from_fn(sign_in));
    let response = app.oneshot(request).await.unwrap();
    assert!(response.headers().get("mcp-session-id").is_none());
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Json::Null))
}
/// A request of the newest version, which says everything about the client each time.
fn message(method: &str, mut params: Json) -> Json {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": NEWEST,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
    });
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}
async fn ask(user: &str, method: &str, params: Json) -> Json {
    let body = message(method, params);
    let request = request(user, &body).body(Body::from(body.to_string())).unwrap();
    let (status, answer) = send(&mcp(), request).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer
}
/// What a tool returns.
async fn call(user: &str, tool: &str, arguments: Json) -> Json {
    let answer = ask(user, "tools/call", json!({"name": tool, "arguments": arguments})).await;
    let result = &answer["result"];
    assert_eq!(result["isError"], false, "{answer}");
    let text = result["content"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Json>(text).unwrap(), result["structuredContent"]);
    result["structuredContent"].clone()
}
/// What a tool says about a wrong call.
async fn refused(user: &str, tool: &str, arguments: Json) -> String {
    let answer = ask(user, "tools/call", json!({"name": tool, "arguments": arguments})).await;
    let result = &answer["result"];
    assert_eq!(result["isError"], true, "{answer}");
    assert!(result.get("structuredContent").is_none());
    result["content"][0]["text"].as_str().unwrap().to_owned()
}
async fn open(user: &str, subject: &str) -> Json {
    call(user, "tickets_open", json!({"input": {"subject": subject}})).await
}

#[tokio::test]
async fn old_and_new_clients() {
    // Before 2026-07-28 there is a handshake, but no session that the calls would have to belong to.
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "old", "version": "1"}
    }});
    let body = Body::from(hello.to_string());
    let (status, answer) = send(&mcp(), request("", &hello).body(body).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    let result = &answer["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(
        (&result["serverInfo"]["name"], &result["instructions"]),
        (&json!("support"), &json!("Be nice."))
    );
    let greet = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params":
        {"name": "tickets_greet", "arguments": {"input": {"filter": "Ada"}}}});
    let old = request("ada0", &greet).header("mcp-protocol-version", "2025-06-18");
    let (_, answer) = send(&mcp(), old.body(Body::from(greet.to_string())).unwrap()).await;
    assert_eq!(answer["result"]["content"][0]["text"], "\"Hello Ada\"", "{answer}");

    let answer = ask("", "server/discover", json!({})).await;
    assert!(answer["result"]["capabilities"]["tools"].is_object(), "{answer}");
    let get =
        Request::get("/mcp").header("host", "localhost").header("accept", "text/event-stream");
    assert_eq!(
        send(&mcp(), get.body(Body::empty()).unwrap()).await.0,
        StatusCode::METHOD_NOT_ALLOWED
    );
}

fn references<'a>(schema: &'a Json, found: &mut Vec<&'a str>) {
    match schema {
        Json::Object(fields) => {
            found.extend(fields.get("$ref").and_then(Json::as_str));
            fields.values().for_each(|schema| references(schema, found));
        }
        Json::Array(items) => items.iter().for_each(|schema| references(schema, found)),
        _ => {}
    }
}
#[tokio::test]
async fn tools_describe_themselves() {
    let answer = ask("", "tools/list", json!({})).await;
    let tools = answer["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    names.sort();
    let expected = [
        "comments_create",
        "comments_read",
        "invoices_create",
        "tickets_by_subject",
        "tickets_close",
        "tickets_destroy",
        "tickets_greet",
        "tickets_open",
        "tickets_read",
        "tickets_stats",
    ];
    assert_eq!(names, expected);

    for tool in tools {
        for schema in [&tool["inputSchema"], &tool["outputSchema"]] {
            let mut found = vec![];
            references(schema, &mut found);
            for reference in &found {
                let name = reference.strip_prefix("#/$defs/").unwrap();
                assert!(schema["$defs"][name].is_object(), "{name} in {}", tool["name"]);
            }
            for name in schema["$defs"].as_object().into_iter().flat_map(|defs| defs.keys()) {
                assert!(found.contains(&format!("#/$defs/{name}").as_str()), "{name}");
            }
        }
    }
    let text = answer.to_string();
    for private in ["password", "geo_hash", "draft", "audits", "Audit"] {
        assert!(!text.contains(private), "{private}");
    }

    let tool = |name: &str| tools.iter().find(|tool| tool["name"] == name).unwrap();
    let open = tool("tickets_open");
    assert_eq!(open["title"], "Tickets: open");
    let about = "Opens a ticket for the user.\n\nAbout tickets: Somebody asks for help.";
    assert_eq!(open["description"], about);
    assert_eq!(open["inputSchema"]["required"], json!(["input"]));
    let input = &open["inputSchema"]["properties"]["input"];
    assert_eq!(input["required"], json!(["subject"]));
    assert_eq!(input["properties"]["subject"], json!({"type": "string", "minLength": 3}));
    assert_eq!(open["inputSchema"]["$defs"].as_object().unwrap().len(), 1);
    assert_eq!(open["outputSchema"]["type"], "object");

    let read = &tool("tickets_read")["inputSchema"]["properties"];
    let arguments: Vec<&String> = read.as_object().unwrap().keys().collect();
    assert_eq!(arguments, ["after", "count", "fields", "filter", "limit", "sort"]);
    let filter = read["filter"]["description"].as_str().unwrap();
    for part in
        ["status (open | closed)", "not_eq", "contains", "\n- comments (id, text, ticket_id)"]
    {
        assert!(filter.contains(part), "{part} in {filter}");
    }
    assert_eq!(tool("tickets_close")["inputSchema"]["required"], json!(["key"]));
    // Only what is always an object.
    assert!(tool("tickets_greet").get("outputSchema").is_none());
    assert_eq!(tool("tickets_stats")["outputSchema"]["required"], json!(["open"]));

    let amount = &tool("invoices_create")["outputSchema"]["properties"]["amount"];
    assert_eq!(*amount, json!({"type": ["integer", "null"]}));

    let hints = |name: &str| {
        let hints = &tool(name)["annotations"];
        ["readOnlyHint", "destructiveHint", "idempotentHint"].map(|hint| hints[hint].as_bool())
    };
    assert_eq!(hints("tickets_read")[0], Some(true));
    assert_eq!(hints("tickets_open"), [Some(false), Some(false), Some(false)]);
    assert_eq!(hints("tickets_close"), [Some(false), Some(true), Some(false)]);
    assert_eq!(hints("tickets_destroy"), [Some(false), Some(true), Some(true)]);
    assert_eq!(hints("tickets_greet"), [Some(false), Some(true), Some(false)]);
}

#[tokio::test]
async fn reading() {
    for subject in ["Cable", "Lamp", "Chair"] {
        open("ada1", subject).await;
    }
    let lamp = call("ada1", "tickets_by_subject", json!({"input": {"subject": "Lamp"}})).await;
    assert_eq!((&lamp["subject"], &lamp["owner"]), (&json!("Lamp"), &json!("ada1")));
    let comment = json!({"input": {"text": "Hm", "ticket_id": lamp["id"]}, "fields": ["text"]});
    let comment = call("ada1", "comments_create", comment).await;
    assert_eq!(comment, json!({"id": comment["id"], "text": "Hm"}));

    // The keys are always there.
    let list = json!({"filter": {"subject": {"contains": "am"}, "status": "open"},
        "fields": ["shout", "comment_count", "comments.text"]});
    let found = call("ada1", "tickets_read", list).await;
    let expected =
        json!({"id": lamp["id"], "shout": "Lamp!", "comment_count": 1, "comments": [comment]});
    assert_eq!(found, json!({"records": [expected], "more": false}));

    let list = json!({"sort": "-subject", "limit": 2, "count": true, "fields": ["subject"]});
    let page = call("ada1", "tickets_read", list.clone()).await;
    let subjects = |page: &Json| -> Vec<Json> {
        page["records"].as_array().unwrap().iter().map(|r| r["subject"].clone()).collect()
    };
    assert_eq!(
        (subjects(&page), &page["more"], &page["count"]),
        (vec![json!("Lamp"), json!("Chair")], &json!(true), &json!(3))
    );
    let mut next = list;
    next["after"] = page["after"].clone();
    let page = call("ada1", "tickets_read", next).await;
    assert_eq!((subjects(&page), page.get("after")), (vec![json!("Cable")], None));
    let sorted = json!({"sort": "-ticket.subject", "filter": {"ticket": {"owner": "ada1"}}, "fields": ["text"]});
    let sorted = call("ada1", "comments_read", sorted).await;
    assert_eq!(sorted["records"], json!([comment]));
    // Others see none of this.
    assert_eq!(
        call("bob1", "tickets_read", json!({})).await,
        json!({"records": [], "more": false})
    );
}

#[tokio::test]
async fn changing() {
    let input = json!({"subject": "Printer", "address": {"city": "Taipei"}});
    let ticket = call("ada2", "tickets_open", json!({"input": input})).await;
    let expected = json!({"id": ticket["id"], "subject": "Printer", "owner": "ada2", "status": "open",
        "address": {"city": "Taipei"}});
    assert_eq!(ticket, expected);
    let key = json!({"id": ticket["id"]});
    let closed = call("ada2", "tickets_close", json!({"key": key, "fields": ["status"]})).await;
    assert_eq!(closed, json!({"id": ticket["id"], "status": "closed"}));
    let gone = call("ada2", "tickets_destroy", json!({"key": key})).await;
    assert_eq!(gone, json!({"destroyed": key}));
    // The schema of the result allows for fields that are hidden.
    let invoice = json!({"input": {"title": "Repair"}});
    assert_eq!(call("ada2", "invoices_create", invoice.clone()).await["amount"], Json::Null);
    assert_eq!(call("boss", "invoices_create", invoice).await["amount"], 5);
    // An input can have the name of an argument of other tools.
    let hello = call("ada2", "tickets_greet", json!({"input": {"filter": "Ada"}})).await;
    assert_eq!(hello, "Hello Ada");
    assert_eq!(call("ada2", "tickets_stats", json!({})).await, json!({"open": 3}));
}

#[tokio::test]
async fn errors_help_the_model() {
    let short = refused("ada3", "tickets_open", json!({"input": {"subject": "x"}})).await;
    let expected = "`subject`: length must be greater than or equal to 3 (invalid)\n\
                    Correct the arguments and call the tool again.";
    assert_eq!(short, expected);
    let flat = refused("ada3", "tickets_open", json!({"subject": "Desk"})).await;
    assert!(flat.ends_with("It has: `input`, `fields`. Put `subject` into `input`."), "{flat}");
    let unknown =
        refused("ada3", "tickets_open", json!({"input": {"subject": "Desk", "color": 1}})).await;
    assert!(
        unknown.contains("`color`") && unknown.ends_with("`input` can have: `subject`, `address`."),
        "{unknown}"
    );
    let wrong = refused("ada3", "tickets_read", json!({"limit": "ten"})).await;
    assert_eq!(wrong, "`limit` has to be a positive integer.");
    let private = refused("ada3", "tickets_read", json!({"filter": {"password": "hunter2"}})).await;
    assert!(
        private.starts_with("`password`: there is no such field") && private.contains("`subject`"),
        "{private}"
    );
    for deep in [vec!["comments.ticket"; 5000].join("."), vec!["id"; 5000].join(",")] {
        let refused = refused("ada3", "tickets_read", json!({"fields": [deep]})).await;
        assert_eq!(refused, "`fields` has too many fields, or goes too deep.");
    }

    let ticket = open("ada3", "Mine").await;
    let theirs = refused("bob3", "tickets_close", json!({"key": {"id": ticket["id"]}})).await;
    assert!(theirs.starts_with("not found"), "{theirs}");
    let nobody = refused("", "tickets_open", json!({"input": {"subject": "Desk"}})).await;
    assert!(nobody.starts_with("sign in first (unauthenticated)"), "{nobody}");
    let none = refused("", "tickets_close", json!({"key": {"id": ticket["id"]}})).await;
    assert!(none.starts_with("not found"), "{none}");

    let unknown = ask("ada3", "tools/call", json!({"name": "tickets_nothing"})).await;
    assert_eq!((&unknown["error"]["code"], unknown.get("result")), (&json!(-32602), None));
}

#[tokio::test]
async fn hosts_and_origins() {
    let list = message("tools/list", json!({}));
    let status = async |mcp: &Mcp, host: &str, origin: Option<&str>| {
        let mut request = request("", &list);
        request.headers_mut().unwrap().insert("host", host.parse().unwrap());
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        send(mcp, request.body(Body::from(list.to_string())).unwrap()).await.0
    };
    let (ok, forbidden) = (StatusCode::OK, StatusCode::FORBIDDEN);
    let closed = mcp();
    assert_eq!(status(&closed, "127.0.0.1:3000", None).await, ok);
    assert_eq!(status(&closed, "evil.example", None).await, forbidden);
    assert_eq!(status(&closed, "localhost", Some("http://localhost")).await, forbidden);
    let open = mcp().allow_host("app.example.com").allow_origin("https://chat.example.com");
    assert_eq!(status(&open, "app.example.com", Some("https://chat.example.com")).await, ok);
    assert_eq!(
        status(&open, "app.example.com", Some("https://chat.example.com:8443")).await,
        forbidden
    );
    assert_eq!(status(&open, "evil.example", None).await, forbidden);
    let any = mcp().allow_any_host().allow_any_origin();
    assert_eq!(status(&any, "evil.example", Some("https://evil.example")).await, ok);
}

#[tokio::test]
async fn options() {
    let mcp = mcp()
        .prefix("help-")
        .unwrap()
        .only(|exposed, action| exposed.name == "tickets" && action.type_ != ActionType::Destroy)
        .read_only(|_, action| action.name == "greet")
        .output_schemas(false)
        .page_size(7);
    let names = mcp.tool_names();
    assert!(names.contains(&"help-tickets_open") && names.len() == 6, "{names:?}");
    let api = Api::new([(Ticket::resource(), "read"), (Comment::resource(), "read")]).unwrap();
    assert_eq!(Mcp::new(api).unwrap().tool_names(), ["comments_read", "tickets_read"]);
    let body = message("tools/list", json!({}));
    let request = request("", &body).body(Body::from(body.to_string())).unwrap();
    let tools = send(&mcp, request).await.1["result"]["tools"].take();
    let tool =
        |name: &str| tools.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap();
    assert_eq!(tool("help-tickets_greet")["annotations"]["readOnlyHint"], true);
    let read = tool("help-tickets_read");
    assert!(read.get("outputSchema").is_none());
    let limit = &read["inputSchema"]["properties"]["limit"]["description"];
    assert_eq!(limit, "The most records to return. 7 by default.");
    assert!(mcp.clone().prefix("a b").is_err());
    assert!(mcp.prefix(&"x".repeat(128)).is_err());
}

#[tokio::test]
async fn over_stdio() {
    let (client, server) = tokio::io::duplex(1 << 16);
    let scope = RequestScope { actor: Some(map! { name: "ada4" }.into()), ..Default::default() };
    let (input, output) = tokio::io::split(server);
    let running = tokio::spawn(async move { mcp().serve(input, output, scope).await });
    let (answers, mut requests) = tokio::io::split(client);
    let mut answers = BufReader::new(answers).lines();
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "old", "version": "1"}
    }});
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let open = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params":
        {"name": "tickets_open", "arguments": {"input": {"subject": "Local"}}}});
    for message in [hello, ready, open] {
        requests.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }
    let mut next = async || -> Json {
        serde_json::from_str(&answers.next_line().await.unwrap().unwrap()).unwrap()
    };
    assert_eq!(next().await["result"]["protocolVersion"], "2025-11-25");
    let ticket = next().await["result"]["structuredContent"].take();
    assert_eq!((&ticket["subject"], &ticket["owner"]), (&json!("Local"), &json!("ada4")));
    drop((answers, requests));
    running.await.unwrap().unwrap();
}
