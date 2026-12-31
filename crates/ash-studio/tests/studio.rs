//! The document about a small shop, compared with what really happens.

use ash::changeset::Changeset;
use ash::data_layer::ets::Ets;
use ash::describe::{
    self, ActionDescription, Feature, FeatureKind, Place, ResourceDescription, Runs, Said,
    StateMachine, Transition, Trigger, TriggerKind,
};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::change::Change;
use ash::resource::preparation::Preparation;
use ash::resource::transformers::Transformer;
use ash::resource::validation::SubjectKind;
use ash::resource::{Action, ChangeDef, Extension, ResourceDsl};
use ash_api::{Api, Expose, Interface};
use ash_graphql::GraphQl;
use ash_mcp::Mcp;
use ash_realtime::Realtime;
use ash_rest::Rest;
use ash_studio::Studio;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, Response, StatusCode, header};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::sync::LazyLock;
use tower::ServiceExt;

// ------------------------------------------------------------------------------------- The shop

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
/// The names are also in the source of the steps, where the tests find them again.
fn log(name: &str) {
    LOG.with_borrow_mut(|log| log.push(name.to_owned()));
}

/// Tells everybody in the kitchen.
struct RingBell;
impl Notifier for RingBell {
    fn notify(&self, _: &Notification) {
        log("bell");
    }
}
struct NormalizeSku;
impl Change for NormalizeSku {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
    }
}
struct LimitSearch;
impl Preparation for LimitSearch {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
}

enum_type! { pub OrderStatus { placed: "Just came in", paid: "Has the money", shipped: "Gone" } }
signals! {
    pub SalesSignals {
        signal :order_shipped { phase :after_action  argument :id, :uuid, allow_nil?: false }
    }
}
signals! { pub UnusedSignals { signal :nothing { } } }

resource! {
    /// What somebody has bought.
    pub Order, domain: Sales, data_layer: Ets, authorizers: [PolicyAuthorizer],
        extensions: [Expose], notifiers: [RingBell];
    ets { transaction_group :studio }
    api { actions [:read, :logged, :place, :ship, :pay, :cancel, :checkout]  name "orders" }
    attributes {
        uuid_primary_key :id
        attribute :status, OrderStatus, public?: true, allow_nil?: false, default: :placed
        attribute :quantity, :integer, public?: true, allow_nil?: false, constraints: [min: 1]
        attribute :pin, :string, public?: true, sensitive?: true, default: "hunter2"
        attribute :owner, :string, public?: true
        attribute :reference, :string, public?: true
        update_timestamp :updated_at
    }
    relationships { has_many :items, Item, public?: true }
    calculations { calculate :double, :integer, expr(quantity * 2) }
    aggregates { count :item_count, :items }
    identities { identity :one_reference, [:reference], eager_check?: true }
    pipelines {
        pipeline :tidy {
            change |changeset, _| { log("pipeline change"); changeset }
            validate |_, _| { log("pipeline validation"); Ok(()) }
        }
    }
    actions {
        defaults [:read]
        read :logged {
            prepare |query, _| { log("prepare"); query }
            prepare before_action(|query, _| { log("before read"); query })
            prepare after_action(|_, records, _| { log("after read"); Ok(records) })
            validate |_, _| { log("read validation"); Ok(()) }
            filter expr(quantity > 0)
        }
        create :place {
            description "Buys something."
            accept [:quantity, :pin, :reference]
            argument :note, :string
            change after_transaction(|_, result, _| { log("after transaction"); result })
            change after_action(|_, record, _| { log("after"); Ok(record) })
            change |changeset, _| { log("change"); changeset }
            pipe_through [:tidy]
            validate |_, _| { log("late validation"); Ok(()) } { before_action? true }
            change before_action(|changeset, _| {
                log("before");
                changeset
            }) { where present(:note) }
            change before_transaction(|changeset, _| { log("before transaction"); Ok(changeset) })
            validate |_, _| { log("validation"); Ok(()) } { message "is not possible" }
            change set_attribute(:owner, actor(:name))
        }
        update :ship {
            accept []
            require_atomic? false
            delay_global_validations? true
            validate attribute_equals(:status, :placed) { message "is gone already" }
            change set_attribute(:status, :shipped)
            change before_action(|changeset, _| { log("ship before"); changeset })
            change |changeset, _| { log("ship change"); changeset }
            change after_action(|_, record, _| { log("ship after"); Ok(record) })
            emit SalesSignals, :order_shipped
        }
        update :pay { accept []  require_atomic? false  change set_attribute(:status, :paid) }
        destroy :cancel {
            change after_action(|_, record, _| { log("cancel after"); Ok(record) })
            change before_action(|changeset, _| { log("cancel before"); changeset })
            validate |_, _| { log("cancel validation"); Ok(()) }
            change after_transaction(|_, result, _| { log("cancel after transaction"); result })
        }
        action :count_up, :integer {
            transaction? true
            argument :by, :integer, allow_nil?: false, constraints: [max: 10]
            prepare after_action(|_, value, _| { log("after run"); Ok(value) })
            validate |_, _| { log("generic validation"); Ok(()) }
            prepare |input, _| { log("generic prepare"); input }
            prepare before_action(|input, _| { log("before run"); input })
            run |input, _| { log("run"); Ok(input.get_argument("by")) }
        }
        action :checkout {
            argument :quantity, :integer, allow_nil?: false
            run Checkout
        }
        create :from_checkout { accept [:quantity]  change NormalizeSku }
        create :undo_it { public? false }
        destroy :forget
    }
    changes {
        change |changeset, _| { log("global change"); changeset } { on [:create, :update] }
    }
    preparations {
        prepare |query, _| { log("global prepare"); query }
        prepare LimitSearch, on: [:action]
    }
    validations {
        validate |_, _| { log("global validation"); Ok(()) } { on [:create, :update, :destroy, :read, :action] }
    }
    policies {
        bypass actor_attribute_equals(:admin, true) { authorize_if always() }
        policy action_type([:read, :destroy, :action]) {
            description "Logged"
            authorize_if matches("the log knows it", |_, _| { log("policy"); true })
        }
        policy action_type([:create, :update]) { authorize_if actor_present() }
        policy action(:place) {
            forbid_if matches("it is late", |_, _| { log("place policy"); false })
            authorize_if always()
        }
        policy action(:read) { authorize_if expr(owner == ^actor(:name)) }
    }
}
resource! {
    pub Item, domain: Sales, data_layer: Ets;
    ets { transaction_group :studio }
    attributes { uuid_primary_key :id  attribute :order_id, :uuid }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Account, domain: Internal, data_layer: Ets, notifiers: [RingBell];
    ets { transaction_group :studio }
    attributes { uuid_primary_key :id  attribute :balance, :integer, default: 0 }
    actions {
        defaults [:read, create: :*]
        update :deposit {
            change after_transaction(|_, result, _| { log("deposit after transaction"); result })
            change after_action(|_, record, _| { log("deposit after"); Ok(record) })
            change increment(:balance)
        }
    }
}
resource! {
    /// Without a transaction, a destroy tells others earlier.
    pub Note, domain: Internal, data_layer: Ets, notifiers: [RingBell];
    attributes { uuid_primary_key :id }
    actions {
        defaults [create: :*]
        destroy :drop {
            change after_action(|_, record, _| { log("drop after"); Ok(record) })
            change before_action(|changeset, _| { log("drop before"); changeset })
        }
    }
}
/// The macro does not know where all of this was written.
macro_rules! tagged {
    ($name:ident, $change:ident) => {
        resource! {
            pub $name, domain: Internal, data_layer: Ets;
            attributes { uuid_primary_key :id  attribute :tag, :string }
            actions {
                create :make { change set_attribute(:tag, "a") }
                create :other { change $change }
            }
        }
    };
}
tagged!(Tag, NormalizeSku);

/// Adds one of everything that an extension can say about itself.
struct Extra;
/// Only the transformer of the extension uses it, so nobody has written it anywhere.
struct Hurry;
impl Change for Hurry {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
    }
}
struct Whisper;
impl Notifier for Whisper {
    fn notify(&self, _: &Notification) {}
}
struct AddHurry;
impl Transformer for AddHurry {
    fn transform(&self, dsl: &mut ResourceDsl) -> ash::Result<()> {
        dsl.changes.push(ChangeDef::new(Hurry));
        Ok(())
    }
}
fn all(text: &str) -> Said {
    Said::new(&format!("{text} ko"), text, text, &format!("{text} tw"), text)
}
impl Extension for Extra {
    fn name(&self) -> Atom {
        atom!("Studio.Extra")
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddHurry]
    }
    fn notifier(&self) -> Option<&'static dyn Notifier> {
        Some(&Whisper)
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        if action.name != "send" {
            return ActionDescription::default();
        }
        let time = all("{number} minutes").with("number", "5");
        let kinds = [
            (Place::Logic, FeatureKind::State),
            (Place::Before, FeatureKind::Lock),
            (Place::After, FeatureKind::History),
        ];
        let limit = Feature::new(Place::First, FeatureKind::Limit, all("At most 10"));
        let cache = Feature::new(
            Place::Run,
            FeatureKind::Cache,
            all("Cache for {time}").with("time", time),
        );
        let job = Feature::new(Place::Committed, FeatureKind::Job, all("Read it later"));
        let mut described = ActionDescription::default()
            .feature(limit.refuses(429, "too_many_requests", "slow down"))
            .feature(cache.code("the key").note(all("A note")).case(all("there"), all("take it")))
            .feature(
                job.link(resource, Some(atom!("read")), all("runs {what}").with("what", "it"))
                    .link(Stamp.into(), None, all("needs")),
            )
            .trigger(Trigger {
                kind: TriggerKind::Schedule,
                name: atom!("nightly"),
                title: all("Every night"),
                code: Some("0 3 * * *".to_owned()),
                timezone: Some("Asia/Seoul".to_owned()),
                condition: None,
                notes: vec![],
            });
        for (place, kind) in kinds {
            described = described.feature(Feature::new(place, kind, all(kind.as_str())));
        }
        described
    }
    fn describe_resource(&self, _: Resource) -> ResourceDescription {
        let state =
            |name: &str| (Atom::new(name), ash::Labels::new([("en", format!("Is {name}"))]));
        let machine = StateMachine {
            field: atom!("state"),
            states: vec![state("draft"), state("sent")],
            initial: vec![atom!("draft")],
            transitions: vec![Transition {
                action: atom!("send"),
                from: vec![atom!("draft")],
                to: vec![atom!("sent")],
            }],
        };
        ResourceDescription { states: vec![machine], notes: vec![all("Kept forever")] }
    }
}
resource! {
    /// The studio only knows about it because an extension has a link to it.
    pub Stamp, domain: Desk, data_layer: Ets;
    attributes { uuid_primary_key :id }
}
domain! { pub Desk; resources { resource Stamp } }
resource! {
    pub Letter, domain: Internal, data_layer: Ets, extensions: [Extra];
    ets { transaction_group :studio }
    attributes { uuid_primary_key :id  attribute :state, :string }
    actions {
        defaults [:read]
        update :send { accept []  require_atomic? false  change NormalizeSku }
        update :keep { accept []  require_atomic? false }
    }
}
resource! {
    pub Audit, domain: Internal, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :order, :uuid }
    actions { create :write { argument :id, :uuid  change set_attribute(:order, arg(:id)) } }
    signals_in { from SalesSignals { on :order_shipped, :write, inputs: [:id] } }
}
reactor! {
    /// Takes an order.
    pub Checkout;
    input :quantity
    step :check, |arguments, _| Ok(arguments["quantity"].clone()) { argument :quantity, input(:quantity) }
    create :order, Order, :from_checkout {
        inputs %{quantity: result(:check)}
        undo :always
        undo_action :forget
    }
    switch :gift {
        on result(:order, [:quantity])
        matches? |quantity| *quantity == Value::from(1) { step :wrap, |_, _| Ok(Value::Nil) }
        default { step :plain, |_, _| Ok(Value::Nil) }
    }
    return :order
}
domain! {
    /// Orders, and what is in them.
    pub Sales;
    resources {
        resource Order {
            define :place_order, action: :place, type: :create
            define :count_up, type: :action, args: [:by]
        }
        resource Item
    }
}
domain! { pub Internal; resources { resource Audit  resource Account  resource Note  resource Tag  resource Letter } }

// ------------------------------------------------------------------------------------- Helpers

struct App {
    rest: Rest,
    graphql: GraphQl,
    mcp: Mcp,
    studio: Studio,
}
static APP: LazyLock<App> = LazyLock::new(|| {
    let api = Api::of([Sales::domain()]).unwrap();
    let rest = Rest::new(api.clone());
    let graphql = GraphQl::new(api.clone()).unwrap();
    let mcp = Mcp::new(api.clone()).unwrap();
    let realtime = Realtime::new(api.clone());
    let studio = Studio::new(api)
        .title("Shop")
        .version("1.0.0")
        .domains([Internal::domain()])
        .interface("/api", &rest)
        .interface("/graphql", &graphql)
        .interface("/mcp", &mcp)
        .interface("/live", &realtime);
    App { rest, graphql, mcp, studio }
});
static BLUEPRINT: LazyLock<Json> = LazyLock::new(|| APP.studio.blueprint());

fn list(json: &Json) -> &[Json] {
    json.as_array().unwrap()
}
fn text(json: &Json) -> &str {
    json.as_str().unwrap()
}
/// A text of the developer, or the English one of the studio.
fn said(json: &Json) -> &str {
    json.as_str().or_else(|| json["text"].as_str()).unwrap_or_else(|| panic!("no text: {json}"))
}
#[track_caller]
fn named<'a>(items: &'a Json, name: &str) -> &'a Json {
    let found = list(items).iter().find(|item| item["name"] == name);
    found.unwrap_or_else(|| panic!("there is no `{name}`"))
}
#[track_caller]
fn action(name: &str) -> &'static Json {
    action_of("Order", name)
}
fn action_of(resource: &str, name: &str) -> &'static Json {
    let id = format!("studio::{resource}.{name}");
    list(&BLUEPRINT["actions"]).iter().find(|action| action["id"] == id).unwrap()
}
fn steps(action: &Json) -> impl Iterator<Item = &Json> {
    list(&action["stages"]).iter().flat_map(|stage| list(&stage["steps"]))
}
#[track_caller]
fn step<'a>(action: &'a Json, title: &str) -> &'a Json {
    let titles: Vec<&str> = steps(action).map(|step| said(&step["title"])).collect();
    steps(action)
        .find(|step| said(&step["title"]) == title)
        .unwrap_or_else(|| panic!("there is no step `{title}`: {titles:#?}"))
}
/// The names that the steps write to the log, in the order of the document.
fn documented(action: &Json) -> Vec<String> {
    let of_step = |step: &Json| {
        if step["title"] == "Ring bell" {
            return vec!["bell".to_owned()];
        }
        let code = step["source"]["code"].as_str().unwrap_or_default().to_owned();
        let names =
            code.split("log(\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_owned());
        names.collect()
    };
    steps(action).flat_map(of_step).collect()
}
#[track_caller]
fn assert_order(name: &str, run: impl FnOnce()) {
    LOG.take();
    run();
    assert_eq!(documented(action(name)), LOG.take(), "the order of `{name}`");
}
fn ada() -> Opts {
    opts! { actor: map! { name: "Ada" } }
}
fn order(pin: &str) -> Record {
    ash::create_input(Order, map! { quantity: 2, pin: pin }, ada().action("place")).unwrap()
}
async fn ask(router: Router, request: Request<Body>) -> Response<Body> {
    router.oneshot(request).await.unwrap()
}
fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

// --------------------------------------------------------------------------------------- Tests

#[test]
fn a_create_happens_in_the_documented_order() {
    assert_order("place", || {
        let input = map! { quantity: 1, pin: "create", note: "quick" };
        ash::create_input(Order, input, ada().action("place")).unwrap();
    });
    let place = action("place");
    let kinds: Vec<(&str, bool)> = list(&place["stages"])
        .iter()
        .map(|stage| (text(&stage["kind"]), stage["in_transaction"] == true))
        .collect();
    let expected = [
        ("input", false),
        ("logic", false),
        ("authorize", false),
        ("before", false),
        ("before", true),
        ("run", true),
        ("after", true),
        ("after", false),
        ("notify", false),
        ("result", false),
    ];
    assert_eq!(kinds, expected);
}
#[test]
fn an_update_happens_in_the_documented_order() {
    let order = order("update");
    assert_order("ship", || _ = ash::update_input(&order, (), ada().action("ship")).unwrap());
}
#[test]
fn an_update_in_one_statement_happens_in_the_documented_order() {
    let account = ash::create_input(Account, (), ()).unwrap();
    LOG.take();
    let account = ash::update_input(&account, (), opts! { action: "deposit" }).unwrap();
    assert_eq!(account["balance"], 1.into());
    let deposit = action_of("Account", "deposit");
    assert_eq!(documented(deposit), LOG.take());
    // The database adds it, so nothing happens before the write.
    let stage = list(&deposit["stages"]).iter().find(|stage| stage["kind"] == "logic").unwrap();
    assert_eq!(said(&stage["steps"][0]["title"]), "Increase balance by 1");
}
#[test]
fn a_destroy_happens_in_the_documented_order() {
    let order = order("destroy");
    assert_order("cancel", || {
        let changeset = Changeset::for_destroy(&order, "cancel", (), ada());
        ash::destroy(changeset, ada()).unwrap();
    });
}
#[test]
fn a_destroy_without_a_transaction_happens_in_the_documented_order() {
    let note = ash::create_input(Note, (), ()).unwrap();
    LOG.take();
    ash::destroy(Changeset::for_destroy(&note, "drop", (), ()), ()).unwrap();
    assert_eq!(documented(action_of("Note", "drop")), LOG.take());
}
#[test]
fn a_read_happens_in_the_documented_order() {
    assert_order("logged", || _ = ash::read(Query::new(Order), ada().action("logged")).unwrap());
}
#[test]
fn a_generic_action_happens_in_the_documented_order() {
    assert_order("count_up", || assert_eq!(Sales::count_up(3, (), ada()).unwrap(), 3.into()));
}

#[test]
fn extensions_describe_themselves() {
    let send = action_of("Letter", "send");
    let kinds: Vec<(&str, &str)> = list(&send["stages"])
        .iter()
        .flat_map(|stage| {
            let steps = list(&stage["steps"]).iter();
            steps.map(|step| (said(&stage["title"]), text(&step["kind"])))
        })
        .collect();
    let expected = [
        ("Before anything else", "limit"),
        ("Decide what changes", "change"),
        ("Decide what changes", "state"),
        ("Before the write", "lock"),
        ("Write", "cache"),
        ("Write", "write"),
        ("After the write", "history"),
        ("Once it has worked", "job"),
        ("Answer", "return"),
    ];
    assert_eq!(kinds, expected);
    // What somebody has written in the resource stays, and what the extension has added is only said by it.
    step(send, "Normalize sku");
    step(action_of("Letter", "keep"), "Hurry");
    step(action_of("Letter", "keep"), "Whisper");

    let limit = step(send, "At most 10");
    let failure = json!({"status": 429, "code": "too_many_requests", "message": "slow down"});
    assert_eq!((&limit["failure"], &limit["origin"]), (&failure, &json!("extension")));
    let cache = step(send, "Cache for 5 minutes");
    assert_eq!(cache["title"]["texts"]["zh-TW"], "Cache for {time} tw");
    assert_eq!(cache["title"]["values"]["time"]["values"]["number"], "5");
    assert_eq!(cache["detail"], "the key");
    assert_eq!(said(&cache["notes"][0]), "A note");
    assert_eq!(said(&cache["cases"][0]["then"]), "take it");
    let links = &step(send, "Read it later")["links"];
    assert_eq!(links[0]["id"], "studio::Letter.read");
    assert_eq!(said(&links[0]["label"]), "runs it");
    assert_eq!(links[1]["id"], "studio::Stamp");
    named(&BLUEPRINT["resources"], "Stamp");

    let trigger = &send["triggers"][0];
    assert_eq!((said(&trigger["title"]), &trigger["kind"]), ("Every night", &json!("schedule")));
    assert_eq!(
        (&trigger["code"], &trigger["timezone"]),
        (&json!("0 3 * * *"), &json!("Asia/Seoul"))
    );

    let letter = named(&BLUEPRINT["resources"], "Letter");
    let states = &letter["states"][0];
    assert_eq!(
        states["states"][0],
        json!({"name": "draft", "labels": {"en": "Is draft"}, "initial": true})
    );
    let transition = json!({"action": "studio::Letter.send", "from": ["draft"], "to": ["sent"]});
    assert_eq!(states["transitions"], json!([transition]));
    assert_eq!(said(&letter["notes"][0]), "Kept forever");
}
#[tokio::test]
async fn the_page_can_ask_what_runs() {
    let ask = async || {
        let answer = ask(APP.studio.router(), get("/runs.json")).await;
        let bytes = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice::<Json>(&bytes).unwrap()
    };
    assert_eq!(ask().await, json!({"queue": "none", "runs": []}));
    describe::report_runs_with(|| {
        Ok(vec![Runs {
            resource: Letter.into(),
            action: atom!("send"),
            trigger: Some(atom!("nightly")),
            next: Some("2027-01-01T03:00:00+09:00".parse().unwrap()),
            last: None,
            worked: Some(false),
            error: Some("no paper".to_owned()),
            waiting: 1,
            running: 0,
            failed: 2,
        }])
    });
    let report = ask().await;
    let run = &report["runs"][0];
    assert_eq!(
        (&report["queue"], &run["action"]),
        (&json!("works"), &json!("studio::Letter.send"))
    );
    assert_eq!((&run["next"], &run["failed"]), (&json!("2026-12-31T18:00:00Z"), &json!(2)));
    // The reason is not for everybody who can see the page.
    describe::report_runs_with(|| Err(AshError::framework("password=hunter2")));
    assert_eq!(ask().await, json!({"queue": "failed", "runs": []}));
}

#[test]
fn steps_say_what_they_do() {
    let ship = action("ship");
    let validation = step(ship, "Check that status is :placed");
    assert_eq!(validation["failure"]["message"], "is gone already");
    assert_eq!(validation["failure"]["status"], 422);
    step(ship, "Set status to :shipped");
    step(ship, "Always allowed if actor.admin == true");
    let signal = step(ship, "Emit order_shipped");
    assert_eq!(signal["links"][0]["id"], "studio::SalesSignals.order_shipped");
    assert_eq!(step(ship, "Find Order by its key")["failure"]["code"], "not_found");

    let place = action("place");
    step(place, "Set owner to name of the actor");
    assert_eq!(step(place, "Is not possible")["failure"]["message"], "is not possible");
    let policy = step(place, "Whoever is signed in may do this");
    assert_eq!(policy["failure"]["status"], 401);
    let late = step(place, "Several checks decide");
    assert_eq!(late["failure"]["code"], "forbidden");
    let pipeline: Vec<&Json> = steps(place).filter(|step| step["origin"] == "pipeline").collect();
    assert_eq!(pipeline.len(), 2);
    let is_conditional =
        |step: &&Json| list(&step["conditions"]).iter().any(|c| said(c) == "note has a value");
    let before = steps(place).find(is_conditional).unwrap();
    assert_eq!(before["kind"], "hook");

    step(action("from_checkout"), "Normalize sku");
    let own = step(action("read"), "Allowed if owner == ^actor(:name)");
    assert_eq!(
        (&own["policy"]["checks"][0]["filters"], &own["failure"]),
        (&true.into(), &Json::Null)
    );
    assert!(
        steps(action("read"))
            .all(|step| said(&step["title"]) != "Whoever is signed in may do this")
    );
    assert_eq!(action("place")["output"]["type"], "Order");
    assert_eq!(said(&action("logged")["output"]["type"]), "page of Order");
}
#[test]
fn the_source_of_a_closure_is_its_text() {
    let place = action("place");
    let hook = steps(place).find(|step| documented_name(step) == Some("before")).unwrap();
    let code = "change before_action(|changeset, _| {
                log(\"before\");
                changeset
            }) { where present(:note) }";
    assert_eq!(hook["source"]["code"], code);
    let lines: Vec<&str> = include_str!("studio.rs").lines().collect();
    let line = |json: &Json| lines[json["source"]["line"].as_u64().unwrap() as usize - 1].trim();
    assert_eq!(line(hook), "change before_action(|changeset, _| {");
    assert!(text(&hook["source"]["file"]).ends_with("tests/studio.rs"));
    assert_eq!(line(place), "create :place {");
    assert!(text(&place["source"]["code"]).ends_with("actor(:name))\n        }"));
    assert_eq!(line(named(&BLUEPRINT["resources"], "Order")), "resource! {");
    let check = &BLUEPRINT["reactors"][0]["steps"][0];
    assert!(line(check).starts_with("step :check, |arguments, _|"));
}
#[test]
fn code_that_another_macro_makes_is_left_out_when_it_is_not_in_one_piece() {
    let source = |name: &str, title: &str| &step(action_of("Tag", name), title)["source"]["code"];
    assert_eq!(source("make", "Set tag to \"a\""), "change set_attribute(:tag, \"a\")");
    assert_eq!(*source("other", "Normalize sku"), Json::Null);
}
fn documented_name(step: &Json) -> Option<&str> {
    step["source"]["code"].as_str()?.split("log(\"").nth(1)?.split('"').next()
}
#[test]
fn a_sensitive_default_is_never_shown() {
    let pin = named(&named(&BLUEPRINT["resources"], "Order")["fields"], "pin");
    assert_eq!((&pin["sensitive"], &pin["default"]), (&true.into(), &Json::Null));
    assert!(!BLUEPRINT.to_string().contains("hunter2"));
}
#[test]
fn reactors_show_their_steps_and_what_they_use() {
    let run = step(action("checkout"), "Run the reactor Checkout");
    assert_eq!(run["links"][0]["id"], "studio::Checkout");
    let checkout = &BLUEPRINT["reactors"][0];
    let names: Vec<&str> =
        list(&checkout["steps"]).iter().map(|step| text(&step["name"])).collect();
    assert_eq!(names, ["check", "order", "gift"]);
    let order = named(&checkout["steps"], "order");
    assert_eq!(said(&order["title"]), "Create Order with from_checkout");
    assert_eq!(order["after"][0], "studio::Checkout/check");
    assert_eq!(
        (&order["arguments"][0]["from"], &order["arguments"][0]["text"]),
        (&"step".into(), &"check".into())
    );
    assert_eq!(order["undo"], true);
    assert_eq!(order["links"][1]["id"], "studio::Order.forget");
    let gift = named(&checkout["steps"], "gift");
    assert_eq!(gift["arguments"][0]["text"], "order.quantity");
    assert_eq!(gift["branches"][0]["steps"][0]["name"], "wrap");
    assert_eq!(said(&gift["branches"][1]["label"]), "otherwise");
}
#[test]
fn signals_know_who_listens() {
    let signals = list(&BLUEPRINT["signals"]);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0]["emitted_by"][0], "studio::Order.ship");
    assert_eq!(signals[0]["heard_by"][0]["action"], "studio::Audit.write");
}
#[test]
fn references_lead_somewhere_and_ids_are_unique() {
    fn collect(json: &Json, ids: &mut Vec<String>, links: &mut Vec<String>) {
        match json {
            Json::Object(fields) => {
                if let Some(Json::String(id)) = fields.get("id") {
                    let is_link = fields.contains_key("label") && fields.len() == 3;
                    if is_link { &mut *links } else { &mut *ids }.push(id.clone());
                }
                for name in ["destination", "resource", "domain", "action", "returns"] {
                    links.extend(fields.get(name).and_then(Json::as_str).map(str::to_owned));
                }
                for name in ["after", "emitted_by"] {
                    let names = fields.get(name).and_then(Json::as_array).into_iter().flatten();
                    links.extend(names.filter_map(Json::as_str).map(str::to_owned));
                }
                // What is in a sentence are names for people.
                let inside = fields.iter().filter(|(name, _)| *name != "values");
                inside.for_each(|(_, value)| collect(value, ids, links));
            }
            Json::Array(items) => items.iter().for_each(|item| collect(item, ids, links)),
            _ => {}
        }
    }
    let (mut ids, mut links) = (vec![], vec![]);
    collect(&BLUEPRINT, &mut ids, &mut links);
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count);
    for link in links {
        assert!(ids.contains(&link), "there is no `{link}`");
    }
}
#[test]
fn it_is_the_same_every_time() {
    let again = APP.studio.blueprint();
    assert_eq!(*BLUEPRINT, again);
    assert_eq!(text(&again["app"]["revision"]).len(), 16);
    let other = APP.studio.clone().title("Other").blueprint();
    assert_ne!(again["app"]["revision"], other["app"]["revision"]);
}

fn entries(protocol: &str) -> Vec<(&'static str, &'static str, &'static str)> {
    let actions = list(&BLUEPRINT["actions"]).iter();
    let entries = actions.flat_map(|action| {
        list(&action["entries"]).iter().map(move |entry| (text(&action["id"]), entry))
    });
    let entries = entries.filter(|(_, entry)| entry["protocol"] == protocol);
    entries.map(|(id, entry)| (id, text(&entry["method"]), text(&entry["target"]))).collect()
}
#[tokio::test]
async fn every_entry_of_rest_is_a_route() {
    let router = Router::new().nest("/api", APP.rest.router());
    let entries = entries("rest");
    assert!(entries.contains(&("studio::Order.ship", "POST", "/api/orders/{key}/actions/ship")));
    for (id, method, target) in entries {
        let path = target.replace("{key}", "8b6e6c5c-3d5f-4f0f-8a55-0d6e6f1f3a77");
        let request = Request::builder().method(method).uri(&path).body(Body::empty()).unwrap();
        let response = ask(router.clone(), request).await;
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        // No such record is another answer than no such route, which nobody has to sign in for.
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{id}: {method} {target}");
        let has_key = target.contains("{key}");
        assert!(status != StatusCode::NOT_FOUND || has_key, "{id}: {method} {target}: {body:?}");
    }
}
#[test]
fn the_other_entries_are_the_names_that_are_served() {
    let sdl = APP.graphql.sdl();
    let names = entries("graphql");
    assert!(names.contains(&("studio::Order.ship", "mutation", "shipOrder")));
    assert!(names.contains(&("studio::Order.read", "query", "orders")));
    for (_, _, name) in &names {
        assert!(
            sdl.contains(&format!("\t{name}(")) || sdl.contains(&format!("\t{name}:")),
            "{name}"
        );
    }
    let mut tools: Vec<&str> = entries("mcp").into_iter().map(|(_, _, target)| target).collect();
    let mut offered = APP.mcp.tool_names();
    tools.sort();
    offered.sort();
    assert_eq!(tools, offered);
    let live = entries("realtime");
    let read = "studio::Order.read";
    assert_eq!(live, [(read, "SSE", "/live/events/orders"), (read, "WS", "/live/socket")]);
    assert!(entries("rust").contains(&("studio::Order.place", "fn", "Sales::place_order")));
    assert_eq!(APP.rest.entries().len(), entries("rest").len());
}

#[tokio::test]
async fn the_page_and_the_document_are_served_where_the_router_is() {
    let app = Router::new().nest_service("/studio", APP.studio.router());
    let nested = Router::new().nest("/tools/studio", APP.studio.router());
    for path in ["/studio", "/studio/", "/tools/studio"] {
        let app = if path.starts_with("/tools") { &nested } else { &app };
        let response = ask(app.clone(), get(path)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
        assert!(
            response.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html")
        );
    }
    assert_eq!(ask(app.clone(), get("/studio/nothing")).await.status(), StatusCode::NOT_FOUND);

    let response = ask(app.clone(), get("/studio/blueprint.json")).await;
    let tag = response.headers()[header::ETAG].clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert_eq!(serde_json::from_slice::<Json>(&body).unwrap(), *BLUEPRINT);
    let mut request = get("/studio/blueprint.json");
    request.headers_mut().insert(header::IF_NONE_MATCH, tag.clone());
    let response = ask(app.clone(), request).await;
    assert_eq!(
        (response.status(), &response.headers()[header::ETAG]),
        (StatusCode::NOT_MODIFIED, &tag)
    );
    let mut request = get("/studio/blueprint.json");
    request.headers_mut().insert(header::IF_NONE_MATCH, "\"old\"".parse().unwrap());
    assert_eq!(ask(app, request).await.status(), StatusCode::OK);

    // For a page of somebody else
    let data = Router::new().nest("/admin/studio", APP.studio.clone().data_router());
    for (path, status) in
        [("blueprint.json", 200), ("types.ts", 200), ("runs.json", 200), ("", 404)]
    {
        let response = ask(data.clone(), get(&format!("/admin/studio/{path}"))).await;
        assert_eq!(response.status().as_u16(), status, "{path}");
    }
}

resource! {
    /// The signal has another phase, and there is no such action to forbid.
    pub Broken, domain: Unfinished, data_layer: Ets, authorizers: [PolicyAuthorizer];
    attributes { uuid_primary_key :id }
    actions { create :make { emit SalesSignals, :order_shipped, phase: :before_action } }
    policies { policy action(:mke) { forbid_if always() }  policy always() { authorize_if always() } }
}
domain! { pub Unfinished; resources { resource Broken } }

#[test]
fn mistakes_in_definitions_are_in_the_document() {
    assert_eq!(BLUEPRINT["problems"], Json::Array(vec![]));
    let studio = Studio::new(Api::of([]).unwrap()).domains([Unfinished::domain()]);
    let blueprint = studio.blueprint();
    let [problem, rule] = list(&blueprint["problems"]) else { panic!("{}", blueprint["problems"]) };
    assert!(said(&rule["message"]).contains("no action `mke` on `studio::Broken`"), "{rule}");
    assert_eq!(problem["resource"], "studio::Broken");
    assert!(said(&problem["message"]).contains("order_shipped"), "{problem}");
}

resource! {
    pub Badge, domain: Trapped, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :code, :string  attribute :uses, :integer, default: 0 }
    identities { identity :one_code, [:code], pre_check?: true }
    actions {
        defaults [:read, :destroy, create: [:code]]
        update :punch { accept []  change atomic_update(:uses, expr(uses + 1)) }
        update :punch_slowly { accept []  require_atomic? false  change atomic_update(:uses, expr(uses + 1)) }
        destroy :retire { soft? true  change set_attribute(:uses, 0) }
    }
}
domain! { pub Trapped; resources { resource Badge } }

#[test]
fn updates_that_can_never_work_are_mistakes() {
    let blueprint = Studio::new(Api::of([]).unwrap()).domains([Trapped::domain()]).blueprint();
    let is_named = |action: &str| {
        let problems = list(&blueprint["problems"]).iter();
        let name = format!("{action} always fails");
        problems.filter(|problem| said(&problem["message"]).starts_with(&name)).count() == 1
    };
    let badge = || ash::create_input(Badge, map! { code: "a" }, ()).unwrap();
    let update = |action: &str, badge: Record| {
        ash::update(Changeset::for_update(&badge, action, (), ()), ()).is_err()
    };
    let destroy = |action: &str, badge: Record| {
        ash::destroy(Changeset::for_destroy(&badge, action, (), ()), ()).is_err()
    };
    // What the page says is what happens.
    let punched = badge();
    assert_eq!((is_named("punch"), update("punch", punched.clone())), (true, true));
    assert_eq!((is_named("punch_slowly"), update("punch_slowly", punched.clone())), (false, false));
    assert_eq!((is_named("retire"), destroy("retire", punched.clone())), (true, true));
    assert_eq!((is_named("destroy"), destroy("destroy", punched)), (false, false));
}

reactor! {
    pub Outer;
    input :quantity
    compose :inner, Checkout { argument :quantity, input(:quantity) }
    compose :kept, Checkout { argument :quantity, input(:quantity)  support_undo? false }
}
resource! {
    pub Composed, domain: Composing;
    actions { action :run { argument :quantity, :integer, allow_nil?: false  run Outer } }
}
domain! { pub Composing; resources { resource Composed } }

#[test]
fn composed_reactors_are_undone_unless_they_say_otherwise() {
    let blueprint = Studio::new(Api::of([]).unwrap()).domains([Composing::domain()]).blueprint();
    let steps = &named(&blueprint["reactors"], "Outer")["steps"];
    assert_eq!(
        (&named(steps, "inner")["undo"], &named(steps, "kept")["undo"]),
        (&true.into(), &false.into())
    );
}

#[test]
fn sentences_say_what_was_filled_in() {
    let title = &step(action("ship"), "Check that status is :placed")["title"];
    assert_eq!(title["phrase"], "check");
    let claim = &title["values"]["claim"];
    assert_eq!(
        (&claim["phrase"], &claim["values"]["value"]),
        (&"equals".into(), &":placed".into())
    );
    // What the developer has written is the same for everybody.
    assert_eq!(step(action("place"), "Is not possible")["title"], "Is not possible");
}
