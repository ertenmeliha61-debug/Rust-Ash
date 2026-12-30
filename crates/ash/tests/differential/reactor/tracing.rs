//! Random calls of actions, with the spans and telemetry events that they cause.

use super::encode::{self, decode, encode, log, map, params, take_log};
use super::{Differences, error_json, read, silence_panics};
use ash::load::LoadStatement;
use ash::notifier::{Notification, Notifier};
use ash::policy::{Check, CheckOutcome, PolicyState};
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::preparation::Preparation;
use ash::resource::validation::SubjectKind;
use ash::tracer::{SpanType, Tracer, TracerRef, telemetry};
use ash::types::Atomic;
use ash::{CalculationContext, Map, Value};
use serde_json::{Value as Json, json};
use std::cell::Cell;

struct Recorder;
impl Tracer for Recorder {
    fn start_span(&self, type_: &SpanType, name: &str) {
        log(json!(["start", name_of(type_), name]));
    }
    fn stop_span(&self) {
        log(json!(["stop"]));
    }
    fn get_span_context(&self) -> Value {
        Value::Nil
    }
    fn set_span_context(&self, _: Value) {}
    fn set_metadata(&self, _: &SpanType, metadata: &Map) {
        log(json!(["metadata", encode(&metadata.clone().into())]));
    }
    fn set_error(&self, error: &AshError) {
        log(json!(["error", { "text": error.message_text() }]));
    }
    fn set_handled_error(&self, error: &AshError) {
        let mut error = error_json(error);
        encode::sort_errors(&mut error);
        log(json!(["handled", error]));
    }
}
/// Only sees some of the spans.
struct Actions;
impl Tracer for Actions {
    fn trace_type(&self, type_: &SpanType) -> bool {
        use SpanType::*;
        matches!(type_, Action | BulkCreate | BulkUpdate | BulkDestroy)
    }
    fn start_span(&self, type_: &SpanType, name: &str) {
        log(json!(["actions start", name_of(type_), name]));
    }
    fn stop_span(&self) {
        log(json!(["actions stop"]));
    }
    fn get_span_context(&self) -> Value {
        Value::Nil
    }
    fn set_span_context(&self, _: Value) {}
    fn set_error(&self, _: &AshError) {
        log(json!(["actions error"]));
    }
}
pub(super) fn name_of(type_: &SpanType) -> String {
    match type_ {
        SpanType::Authorization(operation) => format!("authorization:{operation}"),
        SpanType::BulkCreate => "bulk_create".into(),
        SpanType::BulkUpdate => "bulk_update".into(),
        SpanType::BulkDestroy => "bulk_destroy".into(),
        SpanType::BulkBatch => "bulk_batch".into(),
        SpanType::BeforeTransaction => "before_transaction".into(),
        SpanType::BeforeAction => "before_action".into(),
        SpanType::AfterAction => "after_action".into(),
        SpanType::AfterTransaction => "after_transaction".into(),
        // The names that the original really uses for these
        SpanType::Notifier => "notification".into(),
        SpanType::Calculate => "calculation".into(),
        SpanType::Custom(name) => name.to_string(),
        other => format!("{other:?}").to_lowercase(),
    }
}

domain! { TraceDomain, name: "Trace.Domain"; resources { allow_unregistered? true } }
domain! {
    Other, name: "Trace.Other";
    execution { trace_name "elsewhere" }
    resources { allow_unregistered? true }
}

struct Quiet;
impl Notifier for Quiet {
    fn name(&self) -> Atom {
        "Trace.Notifier".into()
    }
    fn notify(&self, _: &Notification) {}
}
#[derive(Clone)]
struct Checked;
impl Check for Checked {
    fn describe(&self) -> String {
        "is checked".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(
        &self,
        _: &Value,
        records: Vec<Record>,
        _: &Map,
        _: &PolicyState,
    ) -> Result<Vec<Record>> {
        Ok(records.into_iter().filter(|post| post["title"] != "hidden".into()).collect())
    }
}
struct Refuse;
impl Change for Refuse {
    fn name(&self) -> Atom {
        "Trace.Change".into()
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        match changeset.get_argument("fail") == "change".into() {
            true => {
                let error = AshError::new(ash::ErrorKind::InvalidAttribute);
                changeset.add_error(error.field("title").message("is refused").value(Value::Nil))
            }
            false => changeset,
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
}
struct Slow;
impl Calculation for Slow {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ["title"].into()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let length = |post: &Record| (post["title"].to_string().chars().count() as i64).into();
        Ok(Some(records.iter().map(length).collect()))
    }
}
struct Nested;
impl Calculation for Nested {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ["title", "slow"].into()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let nested = |post: &Record| format!("{}{}", post["title"], post["slow"]).into();
        Ok(Some(records.iter().map(nested).collect()))
    }
}

fn fails(argument: Value, kind: &str) -> bool {
    argument == kind.into()
}
fn changeset_hooks(changeset: Changeset, _: &Context) -> Changeset {
    let fail = changeset.get_argument("fail");
    let stop = |kind: &str, message: &'static str| {
        let stop = fails(fail.clone(), kind);
        move |changeset: Changeset| if stop { changeset.add_error(message) } else { changeset }
    };
    let before = stop("before_transaction", "stopped before");
    let (late, raise, far) = (
        fails(fail.clone(), "after_action"),
        fails(fail.clone(), "raise"),
        fails(fail.clone(), "after_transaction"),
    );
    changeset
        .before_transaction(move |changeset| Ok(before(changeset)))
        .before_action(stop("before_action", "stopped"))
        .after_action(move |_, post| if late { Err("too late".into()) } else { Ok(post) })
        .after_action(move |_, post: Record| if raise { panic!("it broke") } else { Ok(post) })
        .after_transaction(move |_, result| if far { Err("far too late".into()) } else { result })
}
fn query_hooks(query: Query, _: &Context) -> Query {
    let fail = query.get_argument("fail");
    let (stop, late) = (fails(fail.clone(), "before_action"), fails(fail, "after_action"));
    query
        .before_transaction(|query: Query| Ok(query))
        .before_action(move |query: Query| if stop { query.add_error("stopped") } else { query })
        .after_action(move |_, posts| if late { Err("too late".into()) } else { Ok(posts) })
        .after_transaction(|_, result| result)
}
struct InputHooks;
impl Preparation for InputHooks {
    fn name(&self) -> Atom {
        "Trace.InputHooks".into()
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, _: &Context) -> ActionInput {
        let fail = input.get_argument("fail");
        let (stop, late) = (fails(fail.clone(), "before_action"), fails(fail, "after_action"));
        input
            .before_transaction(|input: ActionInput| Ok(input))
            .before_action(
                move |input: ActionInput| {
                    if stop { input.add_error("stopped") } else { input }
                },
            )
            .after_action(move |_, result| if late { Err("too late".into()) } else { Ok(result) })
            .after_transaction(|_, result| result)
    }
}

resource! {
    Author, domain: Other, data_layer: Ets, name: "Trace.Author";
    ets { private? true }
    resource { short_name :writer }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
    }
    relationships { has_many :posts, Post, public?: true }
    aggregates { count :post_count, :posts, public?: true }
    calculations { calculate :shout, :string, expr(name <> "!"), public?: true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
}
resource! {
    Post, domain: TraceDomain, data_layer: Ets, notifiers: [Quiet], authorizers: [PolicyAuthorizer],
    name: "Trace.Post";
    ets { private? true }
    resource { trace_name "blog post" }
    multitenancy { strategy :attribute  attribute :org  global? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        attribute :score, :integer, public?: true, default: 1
        attribute :org, :string, public?: true
    }
    relationships {
        belongs_to :author, Author {
            public? true
            attribute_type :string
            attribute_writable? true
        }
    }
    calculations {
        calculate :label, :string, expr(title <> "."), public?: true
        calculate :slow, :integer, Slow, public?: true
        calculate :nested, :string, Nested, public?: true
    }
    changes { change Refuse }
    validations { validate present(:title), on: [:create] }
    preparations { prepare build(sort: [id: :asc]) }
    policies {
        policy action(:strict) { authorize_if expr(score < 50) }
        policy action(:checked) { authorize_if Checked }
        policy action([:edit, :drop]) {
            authorize_if expr(score < 50)
            authorize_if actor_attribute_equals(:name, "Root")
        }
        policy action([:create, :guarded]) { authorize_if actor_present() }
        policy always() { authorize_if always() }
    }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        create :write {
            argument :fail, :string
            argument :writer, :map
            validate compare(:score, less_than: 100), where: [present(:score)]
            change set_attribute(:org, "home"), where: [attribute_equals(:title, "one")]
            change changeset_hooks
            change manage_relationship(:writer, :author, type: :create)
        }
        create :put { upsert? true  upsert_fields [:title] }
        update :edit {
            require_atomic? false
            argument :fail, :string
            validate match(:title, r"^[a-z ]*$")
            change changeset_hooks
        }
        update :bump {
            accept []
            change atomic_update(:score, expr(score + 1))
            validate compare(:score, less_than: 40)
        }
        destroy :destroy { primary? true }
        destroy :drop {
            require_atomic? false
            argument :fail, :string
            change changeset_hooks
        }
        read :strict
        read :checked
        read :hooked {
            argument :fail, :string
            argument :least, :integer, default: 0
            validate argument_does_not_equal(:least, 13)
            filter expr(score >= ^arg(:least))
            prepare query_hooks
            pagination offset?: true, countable: true, required?: false
        }
        action :guarded, :string {
            argument :fail, :string
            validate argument_does_not_equal(:fail, "validation")
            prepare InputHooks
            run |input, _context| match fails(input.get_argument("fail"), "run") {
                true => Err("no result".into()),
                false => Ok("result"),
            }
        }
        action :broken { run |_input, _context| -> Result<()> { panic!("it broke") } }
    }
}

// --------------------------------------------------------------------------------------- Running

thread_local! {
    static TRACING: Cell<bool> = const { Cell::new(false) };
}
fn attach() {
    telemetry::attach("differential tracing", &["ash"], true, |event, _, metadata| {
        if TRACING.get() && event[1] != "signal" {
            let is_start = event.last().is_some_and(|kind| kind == "start");
            let metadata = is_start.then(|| encode(&metadata.clone().into()));
            log(json!(["event", event.join("."), metadata]));
        }
    });
}

const LATE: [&str; 9] = [
    "load",
    "page",
    "return_destroyed?",
    "return_errors?",
    "return_records?",
    "notify?",
    "batch_size",
    "stop_on_error?",
    "strategy",
];
fn run_op(op: &Json) -> Json {
    let tracers = match op["tracers"].as_i64() {
        Some(2) => vec![TracerRef::new(Recorder), TracerRef::new(Actions)],
        _ => vec![TracerRef::new(Recorder)],
    };
    let (late, early): (serde_json::Map<_, _>, serde_json::Map<_, _>) = op["opts"]
        .clone()
        .as_object()
        .unwrap()
        .clone()
        .into_iter()
        .partition(|(name, _)| LATE.contains(&name.as_str()));
    let all = Opts { tracer: tracers.clone(), ..encode::opts(&op["opts"]) }.max_concurrency(0);
    let mut early = encode::opts(&early.into());
    if op["early"] == true {
        early.tracer = tracers.clone();
    }
    let late = Opts { tracer: tracers, ..encode::opts(&late.into()) }.max_concurrency(0);
    let posts = ash::read(Post, opts! { authorize: false }).unwrap();
    let post = posts.iter().find(|post| post["id"].as_text() == op["id"].as_str()).cloned();
    let action = op["action"].as_str().unwrap_or_default();
    let input = || params(&op["input"]);
    let bulk = |result: BulkResult| Ok(Some(Value::Opaque(ash::value::Opaque::new(result))));
    let resource = Post::resource();

    take_log();
    TRACING.set(true);
    let result = encode::result(|| match op["op"].as_str().unwrap() {
        "create" => {
            let changeset = Changeset::for_create(resource, action, input(), early);
            ash::create(changeset, late).map(|_| None)
        }
        "update" => {
            let Some(post) = &post else { return Ok(None) };
            let changeset = Changeset::for_update(post, action, input(), early);
            ash::update(changeset, late).map(|_| None)
        }
        "destroy" => {
            let Some(post) = &post else { return Ok(None) };
            let changeset = Changeset::for_destroy(post, action, input(), early);
            ash::destroy(changeset, late).map(|_| None)
        }
        "read" => {
            let query = Query::new(Post).for_read(action, input(), early);
            ash::read(query, late).map(|_| None)
        }
        "read_one" => {
            let query = Query::new(Post).for_read(action, (), early);
            ash::read_one(query.filter(map! { id: decode(&op["id"]) }), late).map(|_| None)
        }
        "get" => ash::get(Post, decode(&op["id"]), all).map(|_| None),
        "load" => ash::load(posts, encode::load(&op["what"]), all).map(|_| None),
        "run" => {
            let input = ActionInput::for_action(resource, action, input(), early);
            ash::run_action(input, late).map(|_| None)
        }
        "bulk_create" => {
            let inputs: Vec<Map> = op["input"].as_array().unwrap().iter().map(params).collect();
            bulk(ash::bulk_create(inputs, resource, action, all))
        }
        "bulk_update" => bulk(ash::bulk_update(Query::new(Post).sort("id"), action, input(), all)),
        "bulk_destroy" => {
            bulk(ash::bulk_destroy(Query::new(Post).sort("id"), action, input(), all))
        }
        "count" => ash::count(Post, all).map(|_| None),
        "aggregate" => ash::max(Post, "score", all).map(|_| None),
        "calculate" => {
            let Some(post) = &post else { return Ok(None) };
            ash::calculate(post, op["name"].as_str().unwrap(), all).map(|_| None)
        }
        _ => {
            let changeset =
                Changeset::for_create(Author::resource(), "create", map(&op["input"]), early);
            ash::create(changeset, late).map(|_| None)
        }
    });
    TRACING.set(false);
    // Results are part of other comparisons
    let result = match (&result["ok"]["status"], &result["ok"]["error_count"]) {
        (Json::String(status), count) => json!(format!("{status} {count}")),
        _ if result["error"].is_object() => json!("error"),
        _ if result["raised"].is_object() => json!("raised"),
        _ => json!("ok"),
    };
    let (events, spans): (Vec<Json>, Vec<Json>) =
        take_log().into_iter().partition(|entry| entry[0] == "event");
    let events: Vec<Json> = events.into_iter().map(|event| json!([event[1], event[2]])).collect();
    json!({ "result": result, "spans": spans, "events": events })
}
fn run(case: &Json) -> Json {
    for store in [Post::resource(), Author::resource()] {
        ash::data_layer::ets::Ets::stop(store).unwrap();
    }
    ash::seed::seed(Author, map! { id: "a1", name: "Ada" }, ()).unwrap();
    for post in case["posts"].as_array().unwrap() {
        ash::seed::seed(Post, map(post), ()).unwrap();
    }
    let mut report: Json = case["ops"].as_array().unwrap().iter().map(run_op).collect();
    encode::number_ids(&mut report);
    report
}

/// Some spans and events of the original have less metadata.
fn leave_out_additions(original: &Json, port: &mut Json) {
    match (original, port) {
        (Json::Array(original), Json::Array(port)) => {
            original.iter().zip(port).for_each(|(a, b)| leave_out_additions(a, b));
        }
        (Json::Object(original), Json::Object(port)) if original.contains_key("spans") => {
            for key in ["spans", "events"] {
                leave_out_additions(&original[key], &mut port[key]);
            }
        }
        (Json::Object(original), Json::Object(port)) => {
            let general = [":domain", ":resource", ":actor", ":tenant", ":authorize?"];
            for key in general {
                if original.get(key).is_none_or(Json::is_null) && port.contains_key(key) {
                    match original.get(key) {
                        Some(_) => port.insert(key.into(), Json::Null),
                        None => port.remove(key),
                    };
                }
            }
        }
        _ => {}
    }
}

#[test]
fn actions_are_traced_in_the_same_way() {
    crate::configure();
    silence_panics();
    attach();
    let file = read("tracing");
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let mut port = run(case);
        leave_out_additions(&case["expected"], &mut port);
        if case["expected"] != port {
            differences.add(format!("case {}", case["id"]), &case["expected"], &port);
        }
    }
    differences.finish(cases.len());
}
