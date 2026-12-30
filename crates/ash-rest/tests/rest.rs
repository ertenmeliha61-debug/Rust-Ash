//! Requests of clients to a small application, without a network.

use ash::data_layer::ets::Ets;
use ash::http::RequestExt;
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_rest::Rest;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::middleware::{Next, from_fn};
use serde_json::{Value as Json, json};
use tower::ServiceExt;

enum_type! { pub TicketStatus { open: "Waiting", closed: "Done" } }
resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api {
        actions [:read, :search, :newest, :open, :close, :rename, :destroy, :greet, :ping]
        name "tickets"
    }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false, constraints: [min_length: 3]
        attribute :status, TicketStatus, public?: true, allow_nil?: false, default: :open
        attribute :priority, :integer, public?: true, allow_nil?: false, default: 1
        attribute :owner, :string, public?: true, allow_nil?: false
        attribute :password, :string, default: "hunter2"
    }
    relationships {
        has_many :comments, Comment { public? true }
        has_many :audits, Audit { public? true }
    }
    calculations { calculate :leak, :string, expr(password) }
    actions {
        read :read { primary? true  pagination keyset?: true, offset?: true, countable: true, required?: false }
        read :search {
            description "Finds tickets.\n\nWith at least a priority."
            argument :limit, :integer, allow_nil?: false
            argument :subjects, {:array, :string}
            argument :urgent, :boolean, default: false, description: "Only those of priority 9"
            filter expr(priority >= ^arg(:limit))
            filter expr(is_nil(^arg(:subjects)) or subject in ^arg(:subjects))
            filter expr(not ^arg(:urgent) or priority == 9)
        }
        read :newest { get? true  argument :subject, :string, allow_nil?: false  filter expr(subject == ^arg(:subject)) }
        read :hidden
        create :open { primary? true  accept [:subject, :priority]  change set_attribute(:owner, actor(:name)) }
        update :rename { primary? true  accept [:subject] }
        update :close { accept []  change set_attribute(:status, :closed) }
        destroy :destroy { primary? true  argument :reason, :string, allow_nil?: false }
        action :greet, :string {
            argument :name, :string, allow_nil?: false
            run |input, _| Ok(format!("Hello {}", input.get_argument("name")))
        }
        action :ping { run |_, _| Ok(()) }
    }
    policies {
        policy action_type([:read, :update, :destroy]) { authorize_if expr(owner == ^actor(:name)) }
        policy action_type([:create, :action]) { authorize_if actor_present() }
    }
}
resource! {
    pub Comment, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :create]  name "ticket comments" }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true
        attribute :draft, :string, default: "not yet"
    }
    relationships { belongs_to :ticket, Ticket { public? true  attribute_public? true } }
    actions { defaults [:read, create: :*] }
}
// The primary key is `row` and `number`.
resource! {
    pub Seat, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :create, :destroy]  name "seats" }
    attributes {
        attribute :row, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :number, :integer, primary_key?: true, allow_nil?: false, public?: true
    }
    actions { defaults [:read, :destroy, create: :*] }
}
// Clients can not see the primary key.
resource! {
    pub Note, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:create]  name "notes" }
    attributes {
        uuid_primary_key :internal_number, public?: false
        attribute :text, :string, public?: true
    }
    actions { defaults [create: [:text]] }
}
// Related and public, but nobody has exposed it.
resource! {
    pub Audit, domain: Support, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :what, :string, public?: true }
    relationships { belongs_to :ticket, Ticket }
    actions { defaults [:read, create: :*] }
}
domain! {
    pub Support;
    resources { resource Ticket  resource Comment  resource Seat  resource Note  resource Audit }
}

fn rest() -> Rest {
    let token = json!({"type": "http", "scheme": "bearer"});
    Rest::new(Api::of([Support::domain()]).unwrap())
        .title("Support")
        .version("2.1.0")
        .description("Help for everybody")
        .servers(["/api"])
        .security("token", token)
}
/// The application: the API under a path, behind a middleware that knows who asks.
fn app() -> Router {
    let sign_in = async |mut request: Request, next: Next| {
        let user = request.headers().get("x-user").map(|user| user.to_str().unwrap().to_owned());
        if let Some(user) = user {
            request.set_actor(map! { name: user });
        }
        next.run(request).await
    };
    Router::new().nest("/api", rest().router()).layer(from_fn(sign_in))
}
async fn raw(
    user: &str,
    method: &str,
    path: &str,
    type_: &str,
    body: String,
) -> (u16, HeaderMap, Json) {
    let mut request = Request::builder().method(method).uri(format!("/api{path}"));
    if !user.is_empty() {
        request = request.header("x-user", user);
    }
    if !type_.is_empty() {
        request = request.header("content-type", type_);
    }
    let response = app().oneshot(request.body(Body::from(body)).unwrap()).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.unwrap();
    let json = match bytes.is_empty() {
        true => Json::Null,
        false => serde_json::from_slice(&bytes).expect("every body is JSON"),
    };
    (parts.status.as_u16(), parts.headers, json)
}
async fn send(user: &str, method: &str, path: &str, body: Json) -> (u16, Json) {
    let (status, _, json) = raw(user, method, path, "application/json", body.to_string()).await;
    (status, json)
}
async fn get(user: &str, path: &str) -> (u16, Json) {
    let (status, _, json) = raw(user, "GET", path, "", String::new()).await;
    (status, json)
}
async fn open(user: &str, subject: &str, priority: i64) -> Json {
    let body = json!({"subject": subject, "priority": priority});
    let (status, ticket) = send(user, "POST", "/tickets", body).await;
    assert_eq!(status, 201, "{ticket}");
    ticket
}
fn id(record: &Json) -> &str {
    record["id"].as_str().unwrap()
}
/// The status, and the code and field of the first problem.
fn problem((status, json): (u16, Json)) -> (u16, String, String) {
    let text = |name: &str| json["errors"][0][name].as_str().unwrap_or_default().to_owned();
    assert!(!text("message").is_empty(), "{json}");
    (status, text("code"), text("field"))
}
fn wrong(status: u16, code: &str, field: &str) -> (u16, String, String) {
    (status, code.to_owned(), field.to_owned())
}
fn subjects((status, json): (u16, Json)) -> Vec<String> {
    assert_eq!(status, 200, "{json}");
    let records = json["data"].as_array().unwrap().iter();
    records.map(|record| record["subject"].as_str().unwrap().to_owned()).collect()
}
/// A value for a query.
fn encoded(text: &str) -> String {
    text.bytes().map(|byte| format!("%{byte:02X}")).collect()
}

#[tokio::test]
async fn every_kind_of_route() {
    let body = json!({"subject": "Printer"}).to_string();
    let (status, headers, ticket) = raw("ada1", "POST", "/tickets", "application/json", body).await;
    let expected = json!({"id": ticket["id"], "subject": "Printer", "status": "open", "priority": 1,
        "owner": "ada1"});
    assert_eq!((status, &ticket), (201, &expected));
    // Relative to `/api/tickets`.
    assert_eq!(headers["location"], format!("tickets/{}", id(&ticket)));
    let one = format!("/tickets/{}", id(&ticket));
    assert_eq!(get("ada1", &one).await, (200, ticket.clone()));

    let renamed = send("ada1", "PATCH", &one, json!({"subject": "Scanner"})).await;
    assert_eq!((renamed.0, &renamed.1["subject"]), (200, &json!("Scanner")));
    // An action without inputs needs no body.
    let (status, _, closed) =
        raw("ada1", "POST", &format!("{one}/actions/close"), "", String::new()).await;
    assert_eq!((status, &closed["status"]), (200, &json!("closed")));
    let page =
        json!({"data": [closed], "more": false, "after": null, "before": null, "count": null});
    assert_eq!(get("ada1", "/tickets/actions/search?input.limit=1").await, (200, page));
    let newest = get("ada1", "/tickets/actions/newest?subject=Scanner").await;
    assert_eq!(newest, (200, closed));
    let none = get("ada1", "/tickets/actions/newest?subject=Nothing").await;
    assert_eq!(problem(none), wrong(404, "not_found", ""));

    let greeting = send("ada1", "POST", "/tickets/actions/greet", json!({"name": "Ada"})).await;
    assert_eq!(greeting, (200, json!("Hello Ada")));
    assert_eq!(send("ada1", "POST", "/tickets/actions/ping", json!({})).await, (204, Json::Null));

    // A primary action by its name.
    let body = json!({"subject": "Mouse"}).to_string();
    let path = "/tickets/actions/open?fields=subject";
    let (status, headers, second) = raw("ada1", "POST", path, "application/json", body).await;
    assert_eq!((status, &second), (201, &json!({"subject": "Mouse", "id": second["id"]})));
    assert_eq!(headers["location"], format!("../{}", id(&second)));
    let named = format!("/tickets/{}/actions/destroy", id(&second));
    let reason = json!({"reason": "a mistake"});
    assert_eq!(send("ada1", "POST", &named, reason).await, (204, Json::Null));

    // A `DELETE` has its inputs in the query.
    assert_eq!(
        problem(send("ada1", "DELETE", &one, json!({})).await),
        wrong(422, "required", "reason")
    );
    let done = send("ada1", "DELETE", &format!("{one}?reason=done"), Json::Null).await;
    assert_eq!(done, (204, Json::Null));
    assert_eq!(problem(get("ada1", &one).await), wrong(404, "not_found", ""));
}

#[tokio::test]
async fn keys_with_several_values() {
    let body = json!({"row": "A/ü", "number": 7}).to_string();
    let (status, headers, seat) = raw("", "POST", "/seats", "application/json", body).await;
    assert_eq!((status, &seat), (201, &json!({"row": "A/ü", "number": 7})));
    assert_eq!(headers["location"], "seats/A%2F%C3%BC,7");
    assert_eq!(get("", "/seats/A%2F%C3%BC%2C7").await, (200, seat));
    for key in ["A", "A,7,7", "A,x", "%FF,7"] {
        assert_eq!(get("", &format!("/seats/{key}")).await.0, 404, "{key}");
    }
    assert_eq!(raw("", "DELETE", "/seats/A%2F%C3%BC,7", "", String::new()).await.0, 204);
    // Nobody can get this one again, and its key is a secret.
    let body = json!({"text": "Hm"}).to_string();
    let (status, headers, note) = raw("", "POST", "/notes", "application/json", body).await;
    assert_eq!((status, note), (201, json!({"text": "Hm"})));
    assert!(!headers.contains_key("location"));
}

#[tokio::test]
async fn lists() {
    for (subject, priority) in [("Cable", 1), ("Lamp", 5), ("Chair", 9)] {
        open("ada2", subject, priority).await;
    }
    let first = get("ada2", "/tickets?sort=subject&limit=2&count=true").await;
    let page = first.1.clone();
    assert_eq!((&page["more"], &page["count"]), (&json!(true), &json!(3)));
    assert_eq!(subjects(first), ["Cable", "Chair"]);
    let after = page["after"].as_str().unwrap();
    let next = get("ada2", &format!("/tickets?sort=subject&after={}", encoded(after))).await;
    let before = next.1["before"].as_str().unwrap().to_owned();
    assert_eq!(subjects(next), ["Lamp"]);
    let back = format!("/tickets?sort=subject&limit=1&before={}", encoded(&before));
    assert_eq!(subjects(get("ada2", &back).await), ["Chair"]);
    assert_eq!(subjects(get("ada2", "/tickets?sort=-priority&offset=1").await), ["Lamp", "Cable"]);
    let filter = json!({"or": [{"subject": {"contains": "air"}}, {"priority": 1}]}).to_string();
    let filtered = get("ada2", &format!("/tickets?sort=subject&filter={}", encoded(&filter))).await;
    assert_eq!(subjects(filtered), ["Cable", "Chair"]);

    // The arguments of an action: a number that is called like a parameter, a list and a boolean.
    let search = "/tickets/actions/search?sort=subject&input.limit";
    assert_eq!(subjects(get("ada2", &format!("{search}=5")).await), ["Chair", "Lamp"]);
    assert_eq!(subjects(get("ada2", &format!("{search}=5&limit=1")).await), ["Chair"]);
    assert_eq!(subjects(get("ada2", &format!("{search}=1&urgent=true")).await), ["Chair"]);
    let list = encoded(r#"["Lamp", "Cable"]"#);
    let some = get("ada2", &format!("{search}=1&subjects={list}")).await;
    assert_eq!(subjects(some), ["Cable", "Lamp"]);

    let private = encoded(r#"{"password": "hunter2"}"#);
    for (query, code, field) in [
        ("?filter=nonsense", "invalid_filter", "filter"),
        (&format!("?filter={private}"), "unknown_field", "password"),
        ("?sort=password", "unknown_field", "password"),
        ("?limit=many", "invalid_page", "limit"),
        ("?limit=0", "invalid_page", ""),
        ("?count=yes", "invalid_page", "count"),
        ("?nothing=1", "unknown_input", "nothing"),
        ("?limit=1&limit=2", "invalid", "limit"),
        ("/actions/search", "required", "limit"),
        ("/actions/search?input.limit=x", "invalid", "limit"),
        ("/actions/search?input.limit=1&subjects=Lamp", "invalid", "subjects"),
        ("/actions/newest?subject=Lamp&limit=1", "unknown_input", "limit"),
    ] {
        let answer = get("ada2", &format!("/tickets{query}")).await;
        assert_eq!(problem(answer), wrong(422, code, field), "{query}");
    }
}

#[tokio::test]
async fn fields() {
    let ticket = open("ada3", "Desk", 1).await;
    let comment = json!({"text": "Hm", "ticket_id": ticket["id"]});
    let (status, comment) =
        send("", "POST", "/ticket%20comments?fields=text,ticket_id", comment).await;
    assert_eq!((status, &comment["text"]), (201, &json!("Hm")));
    // The keys are always there.
    let comments = json!([{"id": comment["id"], "text": "Hm"}]);
    let expected = json!({"id": ticket["id"], "subject": "Desk", "comments": comments});
    let one = format!("/tickets/{}", id(&ticket));
    let fields = "fields=subject,comments.text";
    assert_eq!(get("ada3", &format!("{one}?{fields}")).await, (200, expected.clone()));
    let page = get("ada3", &format!("/tickets?{fields}")).await.1;
    assert_eq!(page["data"], json!([expected]));
    let one_field = format!("{one}?fields=subject");
    let renamed = send("ada3", "PATCH", &one_field, json!({"subject": "Bed"})).await;
    assert_eq!(renamed, (200, json!({"id": ticket["id"], "subject": "Bed"})));

    for field in ["password", "leak", "audits.what", "comments.draft", "nothing"] {
        let (status, code, _) = problem(get("ada3", &format!("{one}?fields={field}")).await);
        assert_eq!((status, code.as_str()), (422, "unknown_field"), "{field}");
    }
    // This would need more stack than there is.
    for many in ["a.".repeat(30_000), "a,".repeat(30_000)] {
        let answer = get("ada3", &format!("/tickets?fields={many}")).await;
        assert_eq!(problem(answer), wrong(422, "too_large", "fields"));
    }
}

#[tokio::test]
async fn refused_requests() {
    let ticket = open("ada4", "Mouse", 1).await;
    let one = format!("/tickets/{}", id(&ticket));
    // The record of somebody else looks like none.
    let not_found = wrong(404, "not_found", "");
    assert_eq!(subjects(get("bob4", "/tickets").await), Vec::<String>::new());
    assert_eq!(problem(get("bob4", &one).await), not_found);
    let theirs = send("bob4", "PATCH", &one, json!({"subject": "Mine"})).await;
    assert_eq!(problem(theirs), not_found);
    assert_eq!(problem(send("bob4", "DELETE", &one, json!({})).await), not_found);
    let close = format!("{one}/actions/close");
    assert_eq!(problem(send("bob4", "POST", &close, json!({})).await), not_found);

    let nobody = send("", "POST", "/tickets", json!({"subject": "Mouse"})).await;
    assert_eq!(problem(nobody), wrong(401, "unauthenticated", ""));

    // Nor is there anything where nothing is exposed.
    for path in
        ["/nothing", "/audits", "/tickets/actions/hidden", "/tickets/x/y/z", "/tickets/nonsense"]
    {
        assert_eq!(problem(get("ada4", path).await), not_found, "{path}");
    }
    let (status, headers, json) = raw("ada4", "PUT", &one, "", String::new()).await;
    assert_eq!(problem((status, json)), wrong(405, "method_not_allowed", ""));
    let allowed = headers["allow"].to_str().unwrap();
    assert!(["GET", "PATCH", "DELETE"].iter().all(|method| allowed.contains(method)), "{allowed}");

    for (body, code, field) in [
        (json!({"subject": "x"}), "invalid", "subject"),
        (json!({}), "required", "subject"),
        (json!({"subject": "Fine", "password": "mine"}), "unknown_input", "password"),
        (json!(["Fine"]), "invalid_json", ""),
    ] {
        let answer = send("ada4", "POST", "/tickets", body.clone()).await;
        assert_eq!(problem(answer), wrong(422, code, field), "{body}");
    }
    let subject = json!({"subject": "Fine"}).to_string();
    for (type_, body, expected) in [
        ("application/json", "{".to_owned(), wrong(422, "invalid_json", "")),
        ("text/plain", subject, wrong(415, "unsupported_media_type", "")),
        ("application/json", " ".repeat(3 << 20), wrong(413, "too_large", "")),
    ] {
        let (status, _, json) = raw("ada4", "POST", "/tickets", type_, body).await;
        assert_eq!(problem((status, json)), expected);
    }
}

/// All values with this name, wherever they are.
fn all<'a>(json: &'a Json, name: &str, found: &mut Vec<&'a Json>) {
    match json {
        Json::Object(fields) => {
            found.extend(fields.get(name));
            fields.values().for_each(|value| all(value, name, found));
        }
        Json::Array(items) => items.iter().for_each(|value| all(value, name, found)),
        _ => {}
    }
}

#[tokio::test]
async fn the_document() {
    let document = rest().openapi();
    // To give it to another program: `OPENAPI=/tmp/openapi.json cargo test -p ash-rest the_document`
    if let Some(path) = std::env::var_os("OPENAPI") {
        std::fs::write(path, document.to_string()).unwrap();
    }
    assert_eq!(get("", "/openapi.json").await, (200, document.clone()));
    let hidden = Router::new().nest("/api", rest().document_path(None).router());
    let request = Request::get("/api/openapi.json").body(Body::empty()).unwrap();
    assert_eq!(hidden.oneshot(request).await.unwrap().status(), 404);

    let mut routes = vec![];
    for (path, methods) in document["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            let id = operation["operationId"].as_str().unwrap();
            routes.push(format!("{} {path} {id}", method.to_uppercase()));
        }
    }
    routes.sort();
    let expected = [
        "DELETE /seats/{key} seats_delete",
        "DELETE /tickets/{key} tickets_delete",
        "GET /seats seats_list",
        "GET /seats/actions/read seats_read",
        "GET /seats/{key} seats_get",
        "GET /ticket%20comments ticket_comments_list",
        "GET /ticket%20comments/actions/read ticket_comments_read",
        "GET /ticket%20comments/{key} ticket_comments_get",
        "GET /tickets tickets_list",
        "GET /tickets/actions/newest tickets_newest",
        "GET /tickets/actions/read tickets_read",
        "GET /tickets/actions/search tickets_search",
        "GET /tickets/{key} tickets_get",
        "PATCH /tickets/{key} tickets_update",
        "POST /notes notes_create",
        "POST /notes/actions/create notes_create_action",
        "POST /seats seats_create",
        "POST /seats/actions/create seats_create_action",
        "POST /seats/{key}/actions/destroy seats_destroy",
        "POST /ticket%20comments ticket_comments_create",
        "POST /ticket%20comments/actions/create ticket_comments_create_action",
        "POST /tickets tickets_create",
        "POST /tickets/actions/greet tickets_greet",
        "POST /tickets/actions/open tickets_open",
        "POST /tickets/actions/ping tickets_ping",
        "POST /tickets/{key}/actions/close tickets_close",
        "POST /tickets/{key}/actions/destroy tickets_destroy",
        "POST /tickets/{key}/actions/rename tickets_rename",
    ];
    assert_eq!(routes, expected);
    // Each of them works: with a list as the body, it is only refused after the route was found.
    for route in expected {
        let mut parts = route.split(' ');
        let (method, path) = (parts.next().unwrap(), parts.next().unwrap());
        let unknown = format!(
            "{}?nothing=1",
            path.replace("{key}", "1,1").replace("tickets/1,1", "tickets/1")
        );
        let answer = send("ada5", method, &unknown, json!([])).await;
        assert_eq!(problem(answer), wrong(422, "unknown_input", "nothing"), "{route}");
    }

    let mut references = vec![];
    all(&document, "$ref", &mut references);
    assert!(!references.is_empty());
    for reference in references {
        let path = reference.as_str().unwrap().strip_prefix('#').unwrap();
        assert!(document.pointer(path).is_some(), "{reference}");
    }
    let text = document.to_string();
    for private in
        ["password", "hunter2", "leak", "Audit", "audits", "draft", "internal_number", "hidden"]
    {
        assert!(!text.contains(private), "{private}");
    }

    let tickets = &document["paths"]["/tickets"];
    assert!(document["paths"]["/tickets/{key}/actions/close"]["post"].get("requestBody").is_none());
    assert_eq!(tickets["post"]["requestBody"]["required"], true);
    assert_eq!(tickets["get"]["summary"], "List records (Ticket)");
    let search = &document["paths"]["/tickets/actions/search"]["get"];
    assert_eq!(search["summary"], "Finds tickets");
    let parameters = search["parameters"].as_array().unwrap().iter();
    let names: Vec<_> = parameters.map(|parameter| parameter["name"].as_str().unwrap()).collect();
    let expected =
        ["fields", "limit", "offset", "sort", "filter", "input.limit", "subjects", "urgent"];
    assert_eq!(names, expected);
    assert_eq!(document["info"]["title"], "Support");
    assert_eq!(document["security"], json!([{"token": []}]));
}
