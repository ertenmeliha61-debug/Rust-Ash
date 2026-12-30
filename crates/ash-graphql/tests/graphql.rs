//! What clients can do over GraphQL, with a small application in Ets.

use ash::data_layer::ets::Ets;
use ash::http::{RequestExt, RequestScope};
use ash::prelude::*;
use ash_api::{Api, Expose};
use ash_graphql::{GraphQl, Options};
use async_graphql::{Request, Variables};
use axum::body::{Body, to_bytes};
use axum::{Router, middleware};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use std::time::Duration;
use tower::ServiceExt;

enum_type! { pub TicketStatus { open: "Waiting", in_progress: "Somebody is on it", closed: "Done" } }
resource! {
    pub Address, embedded: true;
    attributes {
        attribute :city, :string, public?: true, allow_nil?: false
        attribute :zip_code, :string, public?: true
        attribute :geo_hash, :string, default: "secret place"
    }
    actions { defaults [:read, create: :*, update: :*] }
}
resource! {
    /// Somebody asks for help.
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    api { actions [:read, :urgent, :newest, :open, :close, :rename, :destroy, :greet, :first, :forget]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false, constraints: [min_length: 3]
        attribute :status, TicketStatus, public?: true, allow_nil?: false, default: :open
        attribute :owner, :string, public?: true, allow_nil?: false
        attribute :priority, :integer, public?: true, default: 1, constraints: [min: 0, max: 9]
        attribute :view_count, :integer, public?: true, default: 5_000_000_000_i64
        attribute :tags, {:array, :string}, public?: true
        attribute :address, Address, public?: true
        attribute :size, :map, public?: true, constraints: [
            fields: [full_width: [type: :integer], unit: [type: :string, allow_nil?: false]]
        ]
        attribute :contact, :union, public?: true, constraints: [
            types: [phone: [type: :integer], mail: [type: :string], visit: [type: Address]]
        ]
        attribute :password, :string, default: "hunter2"
    }
    relationships {
        has_many :comments, Comment { public? true }
        has_many :audits, Audit { public? true }
    }
    calculations {
        calculate :shout, :string, expr(subject <> ^arg(:end_mark)) {
            public? true
            argument :end_mark, :string, default: "!"
        }
        calculate :leak, :string, expr(password)
    }
    aggregates { count :comment_count, :comments { public? true } }
    actions {
        defaults [:destroy]
        read :read { primary? true  pagination keyset?: true, offset?: true, countable: true, required?: false }
        read :urgent {
            argument :at_least, :integer, allow_nil?: false
            filter expr(priority >= ^arg(:at_least))
        }
        read :newest { get? true  argument :subject, :string, allow_nil?: false  filter expr(subject == ^arg(:subject)) }
        read :hidden
        create :open { accept [:subject, :owner, :priority, :tags, :address, :size, :contact] }
        update :close { accept []  change set_attribute(:status, :closed) }
        update :rename { accept [:subject, :priority]  require_atomic? false }
        action :greet, :string {
            argument :name, :string, allow_nil?: false
            run |input, _| Ok(format!("Hello {}", input.get_argument("name")))
        }
        action :first, :struct, constraints: [instance_of: Ticket] {
            run |_, context| ash::read_first(Query::new(Ticket).sort("subject"), opts! { actor: context.actor.clone() })
                .map(|ticket| ticket.map(Value::from).unwrap_or_default())
        }
        action :forget { run |_, _| Ok(()) }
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
domain! { pub Support; resources { resource Ticket  resource Comment  resource Audit } }

fn graphql() -> GraphQl {
    GraphQl::new(Api::of([Support::domain()]).unwrap()).unwrap()
}
fn scope(user: &str) -> RequestScope {
    let actor = (!user.is_empty()).then(|| map! { name: user }.into());
    RequestScope { actor, ..Default::default() }
}
/// The whole answer.
async fn send(user: &str, query: &str, variables: Json) -> Json {
    let request = Request::new(query).variables(Variables::from_json(variables));
    let answer = json!(graphql().execute(request, scope(user)).await);
    let text = answer.to_string();
    for secret in ["hunter2", "secret place", "not yet", "policy", "Support"] {
        assert!(!text.contains(secret), "{text}");
    }
    answer
}
/// The data of an answer without errors.
async fn run(user: &str, query: &str, variables: Json) -> Json {
    let mut answer = send(user, query, variables).await;
    assert!(answer.get("errors").is_none(), "{answer}");
    answer["data"].take()
}
/// The code and field of the first error.
async fn refused(user: &str, query: &str, variables: Json) -> (String, String) {
    let answer = send(user, query, variables).await;
    let extensions = &answer["errors"][0]["extensions"];
    let text = |name: &str| extensions[name].as_str().unwrap_or_default().to_owned();
    assert!(!text("code").is_empty(), "{answer}");
    (text("code"), text("field"))
}
async fn open(user: &str, subject: &str) -> Json {
    let query = "mutation($input: OpenTicketInput!) { openTicket(input: $input) { id } }";
    let input = json!({"input": {"subject": subject, "owner": user}});
    run(user, query, input).await["openTicket"]["id"].clone()
}
async fn comment(ticket: &Json, text: &str) {
    let query = "mutation($input: CreateCommentInput) { createComment(input: $input) { text } }";
    let input = json!({"input": {"text": text, "ticketId": ticket}});
    assert_eq!(run("", query, input).await, json!({"createComment": {"text": text}}));
}

#[test]
fn the_schema_only_has_what_is_public() {
    let sdl = graphql().sdl();
    for secret in ["password", "leak", "geo", "draft", "audit", "Audit", "hidden", "hunter2"] {
        assert!(!sdl.contains(secret), "{secret}: {sdl}");
    }
    for part in [
        "ticket(id: ID!): Ticket\n",
        "union TicketContact = TicketContactPhone | TicketContactMail | Address\n",
        "input TicketContactInput @oneOf {",
        "enum TicketStatus {",
        "\tIN_PROGRESS\n",
        "\tpriority: Int\n",
        "\tviewCount: BigInt\n",
        "\tcommentCount: Int!\n",
        "\tshout(endMark: String): String\n",
        "\tcloseTicket(id: ID!): Ticket\n",
        "\tdestroyTicket(id: ID!): TicketKey\n",
        "\tticketChanged(",
    ] {
        assert!(sdl.contains(part), "{part}: {sdl}");
    }
}

#[tokio::test]
async fn one_query_reads_everything() {
    let ticket = open("ada1", "Printer").await;
    comment(&ticket, "Hm").await;
    comment(&ticket, "Ah").await;
    let query = "
        query($mark: String, $limit: Int, $not: Boolean = false) {
            all: tickets(limit: $limit) { records { ...Parts loud: shout(endMark: $mark) } }
            ticket(id: \"ID\") {
                __typename
                subject @include(if: $not)
                plain: shout
                asked: shout(endMark: \"?\")
                latest: comments(sort: [{field: TEXT, order: DESC}], limit: 1) { words: text }
                again: comments(sort: [{field: TEXT, order: DESC}], limit: 1) { words: id ticket { owner } }
            }
        }
        fragment Parts on Ticket { name: subject commentCount comments(sort: {field: TEXT}) { ...Text } }
        fragment Text on Comment { text ticket { ... on Ticket { status } } }"
        .replace("ID", ticket.as_str().unwrap());
    let mut found = run("ada1", &query, json!({"mark": "."})).await;
    assert!(found["ticket"]["again"][0]["words"].take().is_string());
    let text = |text: &str| json!({"text": text, "ticket": {"status": "OPEN"}});
    let expected = json!({
        "all": {"records": [{
            "name": "Printer", "commentCount": 2, "comments": [text("Ah"), text("Hm")], "loud": "Printer.",
        }]},
        "ticket": {
            "__typename": "Ticket", "plain": "Printer!", "asked": "Printer?",
            "latest": [{"words": "Hm"}], "again": [{"words": null, "ticket": {"owner": "ada1"}}],
        },
    });
    assert_eq!(found, expected);

    let query =
        "{ tickets { records { a: comments(limit: 1) { id } b: comments(limit: 2) { id } } } }";
    let twice = send("ada1", query, json!({})).await;
    assert_eq!(twice["data"], json!({"tickets": null}));
    assert_eq!(twice["errors"][0]["path"], json!(["tickets"]));
    assert_eq!(twice["errors"][0]["extensions"], json!({"code": "invalid", "field": "comments"}));
}

#[tokio::test]
async fn filters_sorts_and_pages() {
    for subject in ["Cable", "Lamp", "Chair", "Desk"] {
        let ticket = open("ada2", subject).await;
        comment(&ticket, &format!("About {subject}")).await;
    }
    let query = "query($filter: TicketFilter, $sort: [TicketSort!], $limit: Int, $after: String) {
        tickets(filter: $filter, sort: $sort, limit: $limit, after: $after) {
            records { subject } more after count
        }
    }";
    let find = async |variables: Json| run("ada2", query, variables).await["tickets"].take();
    let subjects = |page: &Json| -> Vec<String> {
        let records = page["records"].as_array().unwrap().iter();
        records.map(|record| record["subject"].as_str().unwrap().to_owned()).collect()
    };
    let sort = json!([{"field": "SUBJECT", "order": "ASC"}]);
    for (filter, expected) in [
        (json!({"comments": {"text": {"contains": "Lam"}}}), vec!["Lamp"]),
        (
            json!({"or": [{"subject": {"eq": "Desk"}}, {"subject": {"in": ["Chair"]}}]}),
            vec!["Chair", "Desk"],
        ),
        (json!({"not": {"subject": {"contains": "a"}}, "status": {"eq": "OPEN"}}), vec!["Desk"]),
        (json!({"status": {"eq": "IN_PROGRESS"}}), vec![]),
        (json!({"contact": {"isNil": false}}), vec![]),
        (json!({"commentCount": {"greaterThan": 0}, "priority": {"lessThan": 1}}), vec![]),
        (json!({"subject": {"eq": "Lamp"}, "owner": {}, "not": null}), vec!["Lamp"]),
    ] {
        let page = find(json!({"filter": filter, "sort": sort})).await;
        assert_eq!(subjects(&page), expected, "{filter}");
    }
    let first = find(json!({"sort": sort, "limit": 3})).await;
    assert_eq!(subjects(&first), ["Cable", "Chair", "Desk"]);
    assert_eq!((&first["more"], &first["count"]), (&json!(true), &json!(4)));
    let next = find(json!({"sort": sort, "limit": 3, "after": first["after"]})).await;
    assert_eq!((subjects(&next), &next["more"]), (vec!["Lamp".to_owned()], &json!(false)));
    let count = "{ tickets(filter: {subject: {contains: \"a\"}}) { count } }";
    assert_eq!(run("ada2", count, json!({})).await, json!({"tickets": {"count": 3}}));
    assert_eq!(refused("ada2", query, json!({"limit": 0})).await.0, "invalid_page");
    assert_eq!(
        refused("ada2", query, json!({"limit": -1})).await,
        ("invalid_page".into(), "limit".into())
    );

    let other = "{ ticketsUrgent(atLeast: 1) { records { subject } } ticketNewest(subject: \"Lamp\") { subject } }";
    let found = run("ada2", other, json!({})).await;
    assert_eq!(subjects(&found["ticketsUrgent"]).len(), 4);
    assert_eq!(found["ticketNewest"], json!({"subject": "Lamp"}));
}

#[tokio::test]
async fn mutations() {
    let ticket = open("ada3", "Mouse").await;
    // `$priority` is not given, so it stays as it is.
    let rename = "mutation($id: ID!, $to: String, $priority: Int) {
        renameTicket(id: $id, input: {subject: $to, priority: $priority}) { subject priority }
    }";
    let renamed = run("ada3", rename, json!({"id": ticket, "to": "Keyboard"})).await;
    assert_eq!(renamed, json!({"renameTicket": {"subject": "Keyboard", "priority": 1}}));
    let several = "mutation($id: ID!) {
        closeTicket(id: $id) { status }
        greetTicket(input: {name: \"Ada\"})
        forgetTicket
        firstTicket { subject shout }
    }";
    let several = send("ada3", several, json!({"id": ticket})).await;
    let expected = json!({
        "closeTicket": {"status": "CLOSED"}, "greetTicket": "Hello Ada", "forgetTicket": true,
        "firstTicket": {"subject": "Keyboard", "shout": null},
    });
    assert_eq!(several["data"], expected);
    // A generic action returns what it returns.
    assert_eq!(several["errors"][0]["extensions"], json!({"code": "not_loaded"}));
    assert_eq!(several["errors"][0]["path"], json!(["firstTicket", "shout"]));

    let destroy = "mutation($id: ID!) { destroyTicket(id: $id) { id } }";
    // Somebody else can not do any of this.
    let get = "query($id: ID!) { ticket(id: $id) { subject } }";
    assert_eq!(refused("bob3", destroy, json!({"id": ticket})).await.0, "not_found");
    assert_eq!(refused("bob3", rename, json!({"id": ticket, "to": "Mine"})).await.0, "not_found");
    assert_eq!(run("bob3", get, json!({"id": ticket})).await, json!({"ticket": null}));
    let destroyed = run("ada3", destroy, json!({"id": ticket})).await;
    assert_eq!(destroyed, json!({"destroyTicket": {"id": ticket}}));
    assert_eq!(run("ada3", get, json!({"id": ticket})).await, json!({"ticket": null}));
}

#[tokio::test]
async fn errors_are_about_the_input() {
    let open = "mutation($input: OpenTicketInput!) { openTicket(input: $input) { id } }";
    let answer = send("ada4", open, json!({"input": {"subject": "x", "owner": "ada4"}})).await;
    assert_eq!(answer["data"], json!({"openTicket": null}));
    let expected = json!([{
        "message": "length must be greater than or equal to 3",
        "locations": [{"line": 1, "column": 38}],
        "path": ["openTicket"],
        "extensions": {"code": "invalid", "field": "subject"},
    }]);
    assert_eq!(answer["errors"], expected);
    let input = json!({"input": {"subject": "Desk", "owner": "x"}});
    assert_eq!(refused("", open, input).await.0, "unauthenticated");
    let many: String = (0..21).map(|index| format!("a{index}: tickets {{ count }} ")).collect();
    assert_eq!(refused("ada4", &format!("{{ {many} }}"), json!({})).await.0, "too_large");
    let twice = "mutation {
        greetTicket(input: {name: \"a\"})
        ... on Mutation { greetTicket(input: {name: \"a\"}) }
    }";
    assert_eq!(refused("ada4", twice, json!({})).await.0, "invalid");
}

#[tokio::test]
async fn unions_and_embedded_resources() {
    let open = "mutation($input: OpenTicketInput!) {
        openTicket(input: $input) {
            address { city zipCode }
            size { fullWidth unit }
            tags viewCount
            contact {
                ... on TicketContactPhone { number: value }
                ... on Address { city }
                ... on TicketContactMail { value }
            }
        }
    }";
    let input = |contact: Json| {
        json!({"input": {
            "subject": "Lamp", "owner": "ada5", "contact": contact, "tags": ["a", "b"],
            "address": {"city": "Taipei", "zipCode": "100"}, "size": {"fullWidth": 3, "unit": "cm"},
        }})
    };
    for (given, shown) in [
        (json!({"phone": 5}), json!({"number": 5})),
        (json!({"mail": "a@b.tw"}), json!({"value": "a@b.tw"})),
        (json!({"visit": {"city": "Seoul"}}), json!({"city": "Seoul"})),
    ] {
        let expected = json!({"openTicket": {
            "address": {"city": "Taipei", "zipCode": "100"}, "size": {"fullWidth": 3, "unit": "cm"},
            "tags": ["a", "b"], "viewCount": 5_000_000_000_i64, "contact": shown,
        }});
        assert_eq!(run("ada5", open, input(given)).await, expected);
    }
    let both = send("ada5", open, input(json!({"phone": 5, "mail": "x"}))).await;
    assert!(both["data"].is_null() && both["errors"][0]["message"].is_string(), "{both}");
}

#[tokio::test]
async fn subscriptions() {
    let first = open("ada6", "First").await;
    let listen = |user: &str, query: String| {
        graphql().schema().execute_stream(Request::new(query).data(scope(user)))
    };
    let known = format!("(known: [{first}])");
    let query = |args: &str| {
        format!(
            "subscription {{ ticketChanged{args} {{ kind key {{ id }} record {{ name: subject }} }} }}"
        )
    };
    let mut ada = listen("ada6", query(&known));
    let mut some = listen("ada6", query("(filter: {subject: {contains: \"Sec\"}})"));
    let mut bob = listen("bob6", query(&known));
    let short = Duration::from_millis(300);
    // A subscription begins when it is polled, and giving up on a poll loses nothing.
    assert!(tokio::time::timeout(short, ada.next()).await.is_err());
    assert!(tokio::time::timeout(short, some.next()).await.is_err());
    let event = |kind: &str, id: &Json, record: Json| json!({"data": {"ticketChanged": {"kind": kind, "key": {"id": id}, "record": record}}});
    // For him it is the same as one that nobody has.
    assert_eq!(json!(bob.next().await.unwrap()), event("GONE", &first, Json::Null));
    let second = open("ada6", "Second").await;
    let created = event("CREATED", &second, json!({"name": "Second"}));
    let wait = Duration::from_secs(10);
    let next = tokio::time::timeout(wait, ada.next()).await.unwrap();
    assert_eq!(json!(next.unwrap()), created);
    let next = tokio::time::timeout(wait, some.next()).await.unwrap();
    assert_eq!(json!(next.unwrap()), created);
    run("ada6", &format!("mutation {{ destroyTicket(id: {first}) {{ id }} }}"), json!({})).await;
    let next = tokio::time::timeout(wait, ada.next()).await.unwrap();
    assert_eq!(json!(next.unwrap()), event("GONE", &first, Json::Null));
    assert!(tokio::time::timeout(short, bob.next()).await.is_err());

    let wrong = "subscription { ticketChanged(filter: {subject: {eq: [\"x\"]}}) { kind } }";
    let answer = json!(listen("ada6", wrong.to_owned()).next().await.unwrap());
    assert!(answer["errors"][0]["message"].is_string(), "{answer}");
}

/// A server with a middleware that believes what the header `user` says.
fn app() -> Router {
    let sign_in = async |mut request: axum::extract::Request, next: middleware::Next| {
        if let Some(user) = request.headers().get("user").and_then(|user| user.to_str().ok()) {
            let user = map! { name: user };
            request.set_actor(user);
        }
        next.run(request).await
    };
    Router::new().nest("/graphql", graphql().router()).layer(middleware::from_fn(sign_in))
}
#[tokio::test]
async fn over_http() {
    let request = async |method: &str, path: &str, body: Json| {
        let request =
            axum::http::Request::builder().method(method).uri(path).header("user", "ada7");
        let request = request.header("content-type", "application/json");
        let response =
            app().oneshot(request.body(Body::from(body.to_string())).unwrap()).await.unwrap();
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), 100_000).await.unwrap();
        (status, serde_json::from_slice::<Json>(&body).unwrap())
    };
    let query = "mutation Open($input: OpenTicketInput!) { openTicket(input: $input) { subject } }";
    let variables = json!({"input": {"subject": "Phone", "owner": "ada7"}});
    let body = json!({"query": query, "variables": variables, "operationName": "Open"});
    let expected = json!({"data": {"openTicket": {"subject": "Phone"}}});
    assert_eq!(request("POST", "/graphql", body).await, (200, expected));
    let path = "/graphql?query=query%20A%7Btickets%7Bcount%7D%7D&operationName=A";
    let expected = json!({"data": {"tickets": {"count": 1}}});
    assert_eq!(request("GET", path, Json::Null).await, (200, expected));
    let path = "/graphql?query=mutation%7BforgetTicket%7D";
    assert_eq!(request("GET", path, Json::Null).await.0, 405);
    let (status, answer) = request("POST", "/graphql", json!([1])).await;
    assert_eq!((status, &answer["errors"][0]["extensions"]["code"]), (422, &json!("bad_request")));
}

#[tokio::test]
async fn over_a_web_socket() {
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app()).await.unwrap() });
    let request = |headers: &[(&'static str, &'static str)]| {
        let mut request = format!("ws://{address}/graphql/ws").into_client_request().unwrap();
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        request
    };
    let protocol = ("sec-websocket-protocol", "graphql-transport-ws");
    let foreign = request(&[protocol, ("origin", "https://elsewhere.example")]);
    assert!(tokio_tungstenite::connect_async(foreign).await.is_err());

    let signed_in = request(&[protocol, ("user", "ada8")]);
    let (mut socket, _) = tokio_tungstenite::connect_async(signed_in).await.unwrap();
    let query = "subscription { ticketChanged { kind record { subject } } }";
    for message in [
        json!({"type": "connection_init"}),
        json!({"type": "subscribe", "id": "1", "payload": {"query": query}}),
        // The answer to this comes after the subscription has begun.
        json!({"type": "subscribe", "id": "2", "payload": {"query": "{ tickets { count } }"}}),
    ] {
        socket.send(Message::text(message.to_string())).await.unwrap();
    }
    let mut next = async || {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next()).await;
        serde_json::from_str::<Json>(message.unwrap().unwrap().unwrap().to_text().unwrap()).unwrap()
    };
    assert_eq!(next().await["type"], "connection_ack");
    assert_eq!(next().await["payload"], json!({"data": {"tickets": {"count": 0}}}));
    assert_eq!(next().await, json!({"type": "complete", "id": "2"}));
    open("ada8", "Socket").await;
    let change = json!({"kind": "CREATED", "record": {"subject": "Socket"}});
    let expected =
        json!({"type": "next", "id": "1", "payload": {"data": {"ticketChanged": change}}});
    assert_eq!(next().await, expected);
}

resource! {
    pub Twin, domain: Doubles, data_layer: Ets, extensions: [Expose];
    api { actions [:read, :make_it, :makeIt]  name "twins" }
    attributes { uuid_primary_key :id }
    actions { defaults [:read]  create :make_it  create :makeIt }
}
resource! {
    pub Sheep, domain: Doubles, data_layer: Ets, extensions: [Expose];
    api { actions [:read] }
    attributes { uuid_primary_key :id }
    actions { defaults [:read] }
}
domain! { pub Doubles; resources { resource Twin  resource Sheep } }

#[tokio::test]
async fn names_and_options() {
    let error = |resource: ash::Resource, actions: &[&str]| {
        let api = Api::new(actions.iter().map(|action| (resource, *action))).unwrap();
        GraphQl::new(api).unwrap_err().to_string()
    };
    let same = error(Twin::resource(), &["read", "make_it", "makeIt"]);
    assert!(same.contains("`make_it`") && same.contains("`makeIt`"), "{same}");
    assert!(error(Sheep::resource(), &["read"]).contains("plural_name"));

    let options = Options { introspection: false, max_depth: 3, ..Default::default() };
    let small = GraphQl::with_options(Api::of([Support::domain()]).unwrap(), options).unwrap();
    for query in [
        "{ __schema { types { name } } }",
        "{ tickets { records { comments { ticket { id } } } } }",
        "{ tickets { records { subjekt } } }",
    ] {
        let answer = json!(small.execute(query, scope("ada9")).await);
        let found =
            answer["data"]["__schema"].is_object() || answer.to_string().contains("subject");
        assert!(!found, "{answer}");
    }
}
