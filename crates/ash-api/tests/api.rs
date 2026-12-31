//! What clients can do with a small application, and above all, what they can not.

use ash::data_layer::ets::Ets;
use ash::http::RequestScope;
use ash::prelude::*;
use ash::resource::ActionType;
use ash_api::schema::Schemas;
use ash_api::{
    Api, Call, ClientError, Event, Expose, Limits, List, Page, Problem, Reply, Selected, Selection,
    Status, Watch,
};
use serde_json::{Value as Json, json};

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
    api { actions [:read, :open, :close, :rename, :destroy, :greet, :assign]  name "tickets" }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string, public?: true, allow_nil?: false, constraints: [min_length: 3],
            labels: [ko: "제목", zh_TW: "主旨"]
        attribute :status, TicketStatus, public?: true, allow_nil?: false, default: :open
        attribute :owner, :string, public?: true, allow_nil?: false
        attribute :address, Address, public?: true
        attribute :contact, :union, public?: true, constraints: [
            types: [phone: [type: :integer], mail: [type: :string]]
        ]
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
        calculate :leak, :string, expr(password)
    }
    aggregates {
        count :comment_count, :comments { public? true }
        sum :stars, :comments, :stars { public? true }
        max :most_stars, :comments, :stars { public? true }
    }
    actions {
        defaults [:destroy]
        read :read { primary? true  pagination keyset?: true, offset?: true, countable: true, required?: false }
        read :hidden
        create :open { accept [:subject, :owner, :address, :contact] }
        update :close { accept []  change set_attribute(:status, :closed) }
        update :rename { accept [:subject] }
        action :greet, :string {
            argument :name, :string, allow_nil?: false
            run |input, _| Ok(format!("Hello {}", input.get_argument("name")))
        }
        action :assign, :string { argument :to, :string, allow_nil?: false  run reactor(Assign) }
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
        attribute :stars, :integer, public?: true, constraints: [min: 1, max: 5]
        attribute :draft, :string, default: "not yet"
    }
    relationships { belongs_to :ticket, Ticket { public? true  attribute_public? true } }
    actions { defaults [:read, create: :*] }
}
reactor! {
    pub Assign;
    input :to
    step :find {
        argument :to, input(:to)
        run |arguments| match arguments["to"].as_text() {
            Some("nobody") => Err(AshError::invalid_argument("to", "does not work here")),
            Some("everybody") => Err("the password is hunter2".into()),
            _ => Ok(arguments["to"].clone()),
        }
    }
}
// Related, public, but nobody has exposed it.
resource! {
    pub Audit, domain: Support, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :what, :string, public?: true }
    relationships { belongs_to :ticket, Ticket }
    actions { defaults [:read, create: :*] }
}
// Each customer has its own names, and nobody has to know that there are others.
resource! {
    pub Label, domain: Support, data_layer: Ets, extensions: [Expose];
    api { actions [:create, :of_customer] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :color, :string, public?: true
        attribute :shelf, :integer, public?: true
        attribute :customer_id, :integer
    }
    identities {
        identity :unique_name, [:name], pre_check_with: Support
        identity :unique_place, [:color, :shelf], pre_check_with: Support, message: "is not free"
        identity :unique_color, [:customer_id, :color], pre_check_with: Support
    }
    actions {
        defaults [:read, create: :*]
        create :of_customer { accept [:color]  change set_attribute(:customer_id, 7) }
    }
}
domain! { pub Support; resources { resource Ticket  resource Comment  resource Audit  resource Label } }

fn api() -> Api {
    Api::of([Support::domain()]).unwrap()
}
fn call(user: &str, action: &str, input: Json) -> Call {
    let mut call = Call::new(Ticket, action);
    if !user.is_empty() {
        call.scope = RequestScope { actor: Some(map! { name: user }.into()), ..Default::default() };
    }
    call.input = input.as_object().unwrap().clone();
    call
}
fn send(call: Call) -> Result<Json, ClientError> {
    api().call_blocking(call).map(Reply::into_json)
}
fn open(user: &str, subject: &str) -> Json {
    send(call(user, "open", json!({"subject": subject, "owner": user}))).unwrap()
}
fn page(user: &str, list: List, fields: &str) -> Result<Page, ClientError> {
    let mut call = call(user, "read", json!({}));
    (call.list, call.selection) = (list, Selection::parse(fields)?);
    match api().call_blocking(call)? {
        Reply::Page(page) => Ok(page),
        other => panic!("{other:?}"),
    }
}
fn on(mut call: Call, record: &Json) -> Call {
    call.key = Some(record.as_object().unwrap().clone());
    call
}
fn filter(filter: Json) -> List {
    List { filter: Some(filter), ..Default::default() }
}
/// The status, and the code and field of the first problem.
fn refused<T: std::fmt::Debug>(
    result: Result<T, ClientError>,
) -> (Status, &'static str, Option<String>) {
    let error = result.unwrap_err();
    // The name that the client has given is no secret.
    let known =
        error.clone().problems.into_iter().map(|problem| Problem { field: None, ..problem });
    let text = ClientError { problems: known.collect(), ..error }.to_json().to_string();
    for secret in ["hunter2", "password", "secret place", "policy", "not yet", "Support"] {
        assert!(!text.contains(secret), "{text}");
    }
    let problem = error.problems[0].clone();
    (error.status, problem.code, problem.field)
}

#[test]
fn records_only_have_what_is_public() {
    let input = json!({"subject": "Printer", "owner": "ada1", "address": {"city": "Taipei"},
        "contact": {"type": "phone", "value": 5}});
    let ticket = send(call("ada1", "open", input)).unwrap();
    let expected = json!({"id": ticket["id"], "subject": "Printer", "owner": "ada1", "status": "open",
        "address": {"city": "Taipei"}, "contact": {"type": "phone", "value": 5}});
    assert_eq!(ticket, expected);
    assert_eq!(page("ada1", List::default(), "").unwrap().records, [expected]);

    let comment = Call {
        input: json!({"text": "Hm", "ticket_id": ticket["id"]}).as_object().unwrap().clone(),
        ..Call::new(Comment, "create")
    };
    let comment = send(comment).unwrap();
    let expected =
        json!({"id": comment["id"], "text": "Hm", "stars": null, "ticket_id": ticket["id"]});
    assert_eq!(comment, expected);
    let fields = "subject,comment_count,shout,comments.text,comments.ticket.owner";
    let found = page("ada1", List::default(), fields).unwrap().records;
    let comments = json!([{"text": "Hm", "ticket": {"owner": "ada1"}}]);
    let expected = json!({"subject": "Printer", "comment_count": 1, "shout": "Printer!", "comments": comments});
    assert_eq!(found, [expected]);

    for field in ["password", "leak", "audits.what", "comments.draft", "nothing", "api_0"] {
        let (status, code, _) = refused(page("ada1", List::default(), field));
        assert_eq!((status, code), (Status::Invalid, "unknown_field"), "{field}");
    }
    let mut twice = call("ada1", "read", json!({}));
    let shout = |mark: &str, alias: &str| Selected {
        alias: Some(alias.into()),
        args: json!({"mark": mark}).as_object().unwrap().clone(),
        ..Selected::new("shout")
    };
    twice.selection = Selection(vec![shout("?", "a"), shout(".", "b")]);
    assert_eq!(send(twice.clone()).unwrap(), json!([{"a": "Printer?", "b": "Printer."}]));
    twice.selection = Selection(vec![shout("?", "a"), shout(".", "a")]);
    assert_eq!(refused(send(twice)).1, "invalid");
}

#[test]
fn nobody_reaches_the_records_of_others() {
    let ticket = open("ada2", "Mouse");
    assert_eq!(page("bob2", List::default(), "").unwrap().records, Vec::<Json>::new());
    let not_found = (Status::NotFound, "not_found", None);
    for action in ["read", "close", "destroy"] {
        assert_eq!(
            refused(send(on(call("bob2", action, json!({})), &ticket))),
            not_found,
            "{action}"
        );
    }
    for key in
        [json!({"id": "nonsense"}), json!({}), json!({"id": {"not_eq": 1}}), json!({"id": null})]
    {
        assert_eq!(refused(send(on(call("ada2", "read", json!({})), &key))), not_found, "{key}");
    }
    assert_eq!(
        refused(send(call("", "open", json!({"subject": "Desk", "owner": "x"})))).0,
        Status::Unauthenticated
    );
    // Neither do these exist for a client.
    for action in ["hidden", "nothing"] {
        assert_eq!(refused(send(call("ada2", action, json!({})))), not_found);
    }
    assert_eq!(refused(api().call_blocking(Call::new(Audit, "read"))), not_found);

    let closed = send(on(call("ada2", "close", json!({})), &ticket)).unwrap();
    assert_eq!(closed["status"], "closed");
    let gone = api().call_blocking(on(call("ada2", "destroy", json!({})), &ticket)).unwrap();
    assert_eq!(gone, Reply::Deleted(json!({"id": ticket["id"]})));
}

#[test]
fn filters_and_sorts_only_know_what_is_exposed() {
    for subject in ["Cable", "Lamp", "Chair"] {
        open("ada3", subject);
    }
    let subjects = |list: List| -> Vec<Json> {
        let page = page("ada3", list, "subject").unwrap();
        page.records.into_iter().map(|record| record["subject"].clone()).collect()
    };
    let by = |sort: &str| List { sort: Some(sort.into()), ..Default::default() };
    assert_eq!(subjects(by("-subject")), ["Lamp", "Chair", "Cable"]);
    let or = json!({"or": [{"subject": {"eq": "Lamp"}}, {"subject": {"contains": "hai"}}], "status": "open"});
    assert_eq!(subjects(List { sort: by("subject").sort, ..filter(or) }), ["Chair", "Lamp"]);
    assert_eq!(subjects(filter(json!({"comments": {"text": "x"}}))), Vec::<Json>::new());

    for private in [
        json!({"password": "hunter2"}),
        json!({"or": [{"not": {"password": {"contains": "h"}}}]}),
        json!({"audits": {"what": "x"}}),
        json!({"comments": {"draft": "not yet"}}),
        json!({"comments": {"ticket": {"password": "x"}}}),
        json!({"leak": "x"}),
    ] {
        assert_eq!(
            refused(page("ada3", filter(private.clone()), "")).1,
            "unknown_field",
            "{private}"
        );
    }
    for sort in ["password", "-leak", "audits.what", "subject,password", "ticket.password"] {
        assert_eq!(refused(page("ada3", by(sort), "")).1, "unknown_field", "{sort}");
    }
    assert_eq!(refused(page("ada3", filter(json!("x")), "")).1, "invalid_filter");
    let deep = (0..40).fold(json!({"subject": "x"}), |inner, _| json!({"not": inner}));
    assert_eq!(refused(page("ada3", filter(deep), "")).1, "invalid_filter");
    let deep = ["comments.ticket"; 10].join(".");
    assert_eq!(refused(page("ada3", List::default(), &deep)).1, "too_large");
    // These would use up the stack.
    for text in ["a.".repeat(100_000), "a,b.".repeat(100_000)] {
        assert_eq!(refused(Selection::parse(&text)).1, "too_large");
    }
    assert_eq!(refused(page("ada3", by(&["subject"; 20].join(",")), "")).1, "invalid_sort");
}

#[test]
fn pages() {
    for number in 1..=5 {
        open("ada4", &format!("Page {number}"));
    }
    let list =
        List { sort: Some("subject".into()), limit: Some(2), count: true, ..Default::default() };
    let first = page("ada4", list.clone(), "subject").unwrap();
    assert_eq!((first.records.len(), first.more, first.count), (2, true, Some(5)));
    let next = page("ada4", List { after: first.after, ..list.clone() }, "subject").unwrap();
    assert_eq!(next.records, [json!({"subject": "Page 3"}), json!({"subject": "Page 4"})]);
    let offset = page("ada4", List { offset: Some(4), ..list.clone() }, "subject").unwrap();
    assert_eq!((offset.records.len(), offset.more), (1, false));
    let small = api().with_limits(Limits { max_page_size: 3, ..Default::default() });
    let mut all = call("ada4", "read", json!({}));
    all.list.limit = Some(1000);
    let Reply::Page(limited) = small.call_blocking(all).unwrap() else { panic!() };
    assert_eq!((limited.records.len(), limited.more), (3, true));
    for wrong in [
        List { limit: Some(0), ..Default::default() },
        List { after: Some("nonsense".into()), ..Default::default() },
        List { after: Some("x".into()), offset: Some(1), ..Default::default() },
    ] {
        assert_eq!(refused(page("ada4", wrong, "")).1, "invalid_page");
    }
}

#[test]
fn errors_are_about_the_input() {
    let short = refused(send(call("ada5", "open", json!({"subject": "x", "owner": "ada5"}))));
    assert_eq!(short, (Status::Invalid, "invalid", Some("subject".into())));
    let error = send(call("ada5", "open", json!({"subject": "x", "owner": "ada5"}))).unwrap_err();
    assert_eq!(error.problems[0].message, "length must be greater than or equal to 3");
    let missing = refused(send(call("ada5", "open", json!({"owner": "ada5"}))));
    assert_eq!(missing, (Status::Invalid, "required", Some("subject".into())));
    let input = json!({"subject": "Fine", "owner": "ada5", "secret_option": 1});
    let unknown = refused(send(call("ada5", "open", input)));
    assert_eq!(unknown, (Status::Invalid, "unknown_input", Some("secret_option".into())));
    assert_eq!(send(call("ada5", "greet", json!({"name": "Ada"}))).unwrap(), "Hello Ada");
}

#[tokio::test]
async fn changes_say_what_happened_and_not_more() {
    let mut changes = ash_api::changes();
    let ticket = open("ada6", "Feed");
    send(on(call("ada6", "close", json!({})), &ticket)).unwrap();
    send(on(call("ada6", "destroy", json!({})), &ticket)).unwrap();
    let mut types = vec![];
    while types.len() < 3 {
        let Some(change) = changes.next().await else { continue };
        if change.key.get("id") == Some(&ticket["id"]) {
            types.push(change.type_);
        }
    }
    assert_eq!(types, [ActionType::Create, ActionType::Update, ActionType::Destroy]);
    let message = json!({"origin": "elsewhere", "resource": Ticket::resource().name().as_str(),
        "action": "close", "key": {"id": "1"}, "tenant": null});
    ash_api::receive(&message.to_string()).unwrap();
    loop {
        let Some(change) = changes.next().await else { continue };
        if change.key.get("id") == Some(&json!("1")) {
            assert_eq!((change.type_, change.tenant.clone()), (ActionType::Update, None));
            break;
        }
    }
    assert!(ash_api::receive("{}").is_err());
}

#[test]
fn schemas() {
    let api = api();
    let schemas = Schemas::new(&api, "#/$defs/");
    let definitions = schemas.definitions();
    let names: Vec<&str> = definitions.keys().map(String::as_str).collect();
    assert_eq!(names, ["Address", "AddressInput", "Comment", "Label", "Ticket", "TicketStatus"]);
    let ticket = &definitions["Ticket"]["properties"];
    assert_eq!(ticket["status"], json!({"$ref": "#/$defs/TicketStatus"}));
    assert_eq!(ticket["comments"], json!({"type": "array", "items": {"$ref": "#/$defs/Comment"}}));
    assert!(ticket.get("password").is_none() && ticket.get("audits").is_none());
    let tickets = api.resource("tickets").unwrap();
    let inputs = schemas.inputs(tickets.action("open").unwrap());
    assert_eq!(inputs["required"], json!(["subject", "owner"]));
    assert_eq!(inputs["properties"]["subject"], json!({"type": "string", "minLength": 3}));
    let text = json!(definitions).to_string();
    assert!(!text.contains("geo_hash") && !text.contains("draft"), "{text}");
    // Five stars are the most for one comment, but not for all of them.
    assert_eq!(ticket["most_stars"]["maximum"], 5);
    assert!(ticket["stars"].get("maximum").is_none(), "{}", ticket["stars"]);

    // Only who asks for them gets the names of the fields.
    assert!(!text.contains("x-labels"), "{text}");
    let schemas = schemas.with_labels();
    let labels = json!({"ko": "제목", "zh-TW": "主旨"});
    assert_eq!(schemas.definitions()["Ticket"]["properties"]["subject"]["x-labels"], labels);
    let inputs = schemas.inputs(tickets.action("open").unwrap());
    assert_eq!(inputs["properties"]["subject"]["x-labels"], labels);
    assert!(inputs["properties"]["owner"].get("x-labels").is_none());
}

#[test]
fn only_public_actions_can_be_exposed() {
    Ticket::resource().verify().unwrap();
    assert!(Api::new([(Ticket, "nothing")]).is_err());
    let one = Api::new([(Ticket, "read")]).unwrap();
    let ticket = &one.resources()[0];
    assert_eq!((ticket.name.as_str(), ticket.actions.len()), ("tickets", 1));
    assert_eq!(one.relationships(ticket).count(), 0);
    assert_eq!(ticket.key_from_text("7"), json!({"id": "7"}).as_object().cloned());
    assert_eq!(ticket.key_to_text(&json!({"id": 7})), Some("7".into()));
}

/// The events until something has happened to this record.
async fn until(watching: &mut ash_api::Watching, id: &Json) -> Vec<Event> {
    let mut seen = vec![];
    loop {
        let next = tokio::time::timeout(std::time::Duration::from_secs(10), watching.next()).await;
        seen.extend(next.expect("an event").unwrap());
        let is_it = |event: &Event| match event {
            Event::Created(record) | Event::Updated(record) | Event::Gone(record) => {
                record["id"] == *id
            }
            _ => false,
        };
        if seen.iter().any(is_it) {
            return seen;
        }
    }
}
#[tokio::test]
async fn watching() {
    let api = api();
    let watch = |user: &str, filter: Option<Json>| {
        let scope = call(user, "read", json!({})).scope;
        let selection = Selection::parse("id,subject").unwrap();
        api.watch(Watch { scope, filter, selection, ..Watch::new(Ticket) }).unwrap()
    };
    let run = async |call: Call| api.call(call).await.unwrap().into_json();
    let open = async |subject: &str| {
        run(call("ada7", "open", json!({"subject": subject, "owner": "ada7"}))).await
    };
    let first = open("First").await;
    let shown = |ticket: &Json, subject: &str| json!({"id": ticket["id"], "subject": subject});
    let mut everything = Watch { snapshot: Some(List::default()), ..Watch::new(Ticket) };
    everything.scope = call("ada7", "read", json!({})).scope;
    everything.selection = Selection::parse("subject").unwrap();
    let mut snapshot = api.watch(everything).unwrap();
    let events = snapshot.next().await.unwrap();
    let records = vec![json!({"subject": "First"})];
    assert_eq!(events, [Event::Snapshot { records, more: false }]);

    let mut all = watch("ada7", None);
    let mut some = watch("ada7", Some(json!({"subject": {"contains": "Sec"}})));
    let mut bob = watch("bob7", None);
    let mut known = watch("ada7", None);
    let mut liar = watch("bob7", None);
    let second = open("Second").await;
    assert_eq!(until(&mut all, &second["id"]).await, [Event::Created(shown(&second, "Second"))]);
    assert_eq!(until(&mut some, &second["id"]).await, [Event::Created(shown(&second, "Second"))]);
    // It does not match any more.
    run(on(call("ada7", "rename", json!({"subject": "Other"})), &second)).await;
    assert_eq!(until(&mut all, &second["id"]).await, [Event::Updated(shown(&second, "Other"))]);
    let gone = |ticket: &Json| Event::Gone(json!({"id": ticket["id"]}));
    assert_eq!(until(&mut some, &second["id"]).await, [gone(&second)]);
    let late = |user: &str, watching: &mut ash_api::Watching| {
        let scope = call(user, "read", json!({})).scope;
        let known = vec![json!({"id": first["id"]}).as_object().unwrap().clone()];
        *watching = api.watch(Watch { scope, known, ..Watch::new(Ticket) }).unwrap();
    };
    late("ada7", &mut known);
    late("bob7", &mut liar);
    // The first look finds out what they know.
    let short = std::time::Duration::from_millis(300);
    assert!(tokio::time::timeout(short, known.next()).await.is_err());
    assert_eq!(liar.next().await.unwrap(), [gone(&first)]);
    run(on(call("ada7", "destroy", json!({})), &first)).await;
    assert_eq!(until(&mut known, &first["id"]).await, [gone(&first)]);
    // Nobody else hears of any of this.
    assert!(tokio::time::timeout(short, liar.next()).await.is_err());
    assert!(tokio::time::timeout(short, bob.next()).await.is_err());
    ash_api::missed();
    assert_eq!(bob.next().await.unwrap(), [Event::Missed]);

    assert_eq!(refused(api.watch(Watch::new(Audit)).map(|_| ())).0, Status::NotFound);
    let private = Watch { filter: Some(json!({"password": "x"})), ..Watch::new(Ticket) };
    assert_eq!(refused(api.watch(private).map(|_| ())).1, "unknown_field");
    let wrong = Watch { filter: Some(json!({"subject": {"nothing": 1}})), ..Watch::new(Ticket) };
    assert_eq!(refused(api.watch(wrong).map(|_| ())).0, Status::Invalid);
}

#[test]
fn errors_in_reactors_are_about_the_input_and_not_about_the_steps() {
    let assign = |to: &str| send(call("ada", "assign", json!({"to": to})));
    assert_eq!(assign("bob").unwrap(), "bob");
    let error = assign("nobody").unwrap_err();
    let problem = Problem::new("invalid", "does not work here").field("to");
    assert_eq!(error, ClientError::invalid(problem));
    assert_eq!(refused(assign("everybody")), (Status::Internal, "internal", None));
}

#[test]
fn what_is_taken_is_known_to_the_client() {
    let add = |action: &str, input: Json| {
        let call = Call { input: input.as_object().unwrap().clone(), ..Call::new(Label, action) };
        send(call).map_err(|error| error.to_json()["errors"].clone())
    };
    add("create", json!({"name": "Urgent", "color": "red", "shelf": 1})).unwrap();
    let taken = json!([{"code": "invalid", "message": "has already been taken", "field": "name"}]);
    assert_eq!(add("create", json!({"name": "Urgent"})).unwrap_err(), taken);
    // Each of them is fine without the other one.
    let error = add("create", json!({"name": "Later", "color": "red", "shelf": 1})).unwrap_err();
    let fields = json!(["color", "shelf"]);
    assert_eq!(error, json!([{"code": "invalid", "message": "is not free", "fields": fields}]));

    add("of_customer", json!({"color": "blue"})).unwrap();
    let taken = json!([{"code": "invalid", "message": "has already been taken", "field": "color"}]);
    assert_eq!(add("of_customer", json!({"color": "blue"})).unwrap_err(), taken);
}
