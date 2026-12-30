//! Random reactors whose steps run at the same time: the spans with the ones around them, what steps know of
//! the actor and tenant, notifications, results and tables.

use super::steps::{is_true, list_of, template, text};
use super::{Differences, clean, error_json, read, value_of};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::reactor::{
    self, Arguments, Builder, ContextExt, ForEach, IntoSteps, Options, Reactor, Source, Step, Undo,
};
use ash::tracer::{SpanType, Tracer, TracerRef, span};
use ash::{Map, Value};
use parking_lot::Mutex;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// What happened, in any thread.
#[derive(Default)]
struct Log {
    entries: Vec<Json>,
    /// Each with the one around it.
    spans: Vec<(usize, Option<usize>, String, String)>,
    errors: Vec<(Option<usize>, String)>,
}
static LOG: Mutex<Log> = Mutex::new(Log { entries: vec![], spans: vec![], errors: vec![] });
thread_local! {
    static SPANS: RefCell<Vec<usize>> = const { RefCell::new(vec![]) };
}
fn current() -> Option<usize> {
    SPANS.with_borrow(|spans| spans.last().copied())
}

/// Gives every span an id, and remembers the one around it.
struct Recorder;
impl Tracer for Recorder {
    fn start_span(&self, type_: &SpanType, name: &str) {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let type_ = super::tracing::name_of(type_);
        LOG.lock().spans.push((id, current(), type_, name.to_owned()));
        SPANS.with_borrow_mut(|spans| spans.push(id));
    }
    fn stop_span(&self) {
        SPANS.with_borrow_mut(|spans| spans.pop()).expect("an open span");
    }
    fn get_span_context(&self) -> Value {
        let spans = SPANS.with_borrow(Clone::clone);
        Value::list(spans.into_iter().map(|id| Value::from(id as i64)))
    }
    fn set_span_context(&self, spans: Value) {
        let spans = spans.as_list().into_iter().flatten();
        let spans = spans.map(|id| id.as_int().unwrap() as usize).collect();
        SPANS.set(spans);
    }
    fn set_error(&self, error: &AshError) {
        LOG.lock().errors.push((current(), clean(&error.message_text())));
    }
    fn set_handled_error(&self, _: &AshError) {
        LOG.lock().errors.push((current(), "handled".into()));
    }
}
struct Announcer;
impl Notifier for Announcer {
    fn notify(&self, notification: &Notification) {
        let id = notification.data.as_ref().map(|data| data["id"].to_string());
        let action = notification.action_name().map(|name| name.to_string());
        LOG.lock().entries.push(json!(["notify", action, id]));
    }
}

domain! { AsyncDomain, name: "Async.Domain"; resources { allow_unregistered? true } }
resource! {
    AsyncPost, name: "Async.Post", domain: AsyncDomain, data_layer: Ets, notifiers: [Announcer];
    ets { transaction_group :async_steps }
    multitenancy { strategy :attribute  attribute :org  global? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :owner, :string, public?: true
        attribute :org, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        create :as_actor { change set_attribute(:owner, actor(:name)) }
        create :with_another {
            change |changeset, context| {
                let opts = context.to_opts();
                changeset.after_action(move |_, mut post| {
                    // Not a part of the notifications of the reactor.
                    let opts = Opts { return_notifications: Some(true), ..opts.clone() };
                    let id = format!("{}+", post["id"]);
                    let another = map! { id: id.as_str(), title: "another" };
                    let another = Changeset::for_create(AsyncPost, "create", another, opts.clone());
                    ash::create_returning_notifications(another, opts)?;
                    post.put("title", format!("{} and {id}", post["title"]));
                    Ok(post)
                })
            }
        }
        update :rename { accept [:title]  require_atomic? false }
        destroy :remove {
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            require_atomic? false
        }
        action :greet, :string {
            argument :id, :string
            run |input, context| {
                let actor = context.actor.as_ref().map(|actor| actor.field("name").to_string());
                let tenant = input.tenant.as_ref().map(ToString::to_string);
                let id = input.get_argument("id");
                let id = if id.is_nil() { String::new() } else { id.to_string() };
                let (actor, tenant) = (actor.unwrap_or_default(), tenant.unwrap_or_default());
                Ok(format!("hello {actor} from {tenant} {id}"))
            }
        }
        action :break, :string { run |_input, _context| { Err::<String, _>("it is broken".into()) } }
    }
}

// -------------------------------------------------------------------------------------- Building

fn sources(spec: &Json) -> Vec<(&str, Source)> {
    let inputs = spec["inputs"].as_object().into_iter().flatten();
    inputs.map(|(name, source)| (name.as_str(), template(source).into())).collect()
}
/// The options of all steps for actions.
macro_rules! common {
    ($step:expr, $spec:expr) => {{
        let is_async = is_true($spec, "async");
        let mut step = $step.configure(|step| step.run_async(is_async));
        step = step.action(text($spec, "action"));
        for name in list_of($spec, "wait_for") {
            step = step.wait_for(name.as_str().unwrap());
        }
        if $spec["actor"].is_array() {
            step = step.actor(template(&$spec["actor"]));
        }
        if $spec["tenant"].is_array() {
            step = step.tenant(template(&$spec["tenant"]));
        }
        if $spec["inputs"].as_object().is_some_and(|inputs| !inputs.is_empty()) {
            step = step.inputs(sources($spec));
        }
        step
    }};
}
fn step(spec: &Json) -> Vec<Step<Value>> {
    let name = text(spec, "name").to_owned();
    let steps = match text(spec, "kind") {
        "create" => {
            let step = common!(reactor::create(&*name, AsyncPost), spec);
            let step = if is_true(spec, "undo") { step.undo(Undo::Always, "remove") } else { step };
            step.into_steps()
        }
        "update" => {
            let initial = template(&spec["initial"]);
            common!(reactor::update(&*name, AsyncPost, initial), spec).into_steps()
        }
        "action" => {
            let action = text(spec, "action");
            common!(reactor::action(&*name, AsyncPost, action), spec).into_steps()
        }
        "step" => plain_step(spec).into_steps(),
        "map" => {
            let map = ForEach::new(&*name, template(&spec["source"]))
                .batch_size(spec["batch_size"].as_u64().unwrap() as usize)
                .allow_async(is_true(spec, "async"));
            let steps = list_of(spec, "steps").iter();
            let map = steps.fold(map, |map, spec| map.step(step(spec)));
            map.returns(text(spec, "return")).into_steps()
        }
        "transaction" => {
            let mut transaction = reactor::transaction(&*name, [ash::Resource::from(AsyncPost)]);
            for name in list_of(spec, "wait_for") {
                transaction = transaction.wait_for(name.as_str().unwrap());
            }
            let steps = list_of(spec, "steps").iter();
            steps.fold(transaction, |all, spec| all.step(step(spec))).into_steps()
        }
        other => panic!("unknown step {other}"),
    };
    steps.unwrap_or_else(|error| panic!("{name}: {error}"))
}
fn plain_step(spec: &Json) -> Step<Value> {
    let name = text(spec, "name").to_owned();
    let (reads, fail, own) = (is_true(spec, "reads"), is_true(spec, "fail"), name.clone());
    let run = move |arguments: &Arguments<Value>, context: &reactor::Context| {
        let known = context.ash();
        let in_span = || {
            let actor = known.actor.as_ref().map(|actor| actor.field("name").to_string());
            let tenant = known.tenant.as_ref().map(ToString::to_string);
            let color = context.get("color").map(ToString::to_string);
            LOG.lock().entries.push(json!(["step", own, actor, tenant, color]));
            if reads {
                // An action that is called without a step.
                let opts = Opts { tracer: known.tracer.clone(), ..opts! { authorize: false } };
                ash::read(Query::new(AsyncPost), opts).unwrap();
            }
        };
        let custom = SpanType::Custom("custom".into());
        span(&known.tracer, custom, || format!("in {own}"), Map::new, in_span);
        if fail { Err("changed my mind") } else { Ok(arguments.iter().count() as i64) }
    };
    let mut step = Step::new(&*name, run).run_async(is_true(spec, "async"));
    for (name, source) in spec["args"].as_object().into_iter().flatten() {
        step = step.argument(name.as_str(), template(source));
    }
    for name in list_of(spec, "wait_for") {
        step = step.wait_for(name.as_str().unwrap());
    }
    step
}
fn build(spec: &Json) -> Reactor {
    let builder: Builder = reactor::builder("main");
    let steps = list_of(spec, "steps").iter();
    let builder = steps.fold(builder, |all, spec| all.step(step(spec)));
    builder.returns(text(spec, "return")).build().unwrap()
}

// --------------------------------------------------------------------------------------- Running

fn report(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Int(n) => json!(*n as i64),
        Value::Str(text) => json!(&**text),
        Value::List(items) => items.iter().map(report).collect(),
        Value::Record(record) => {
            let field = |name: &str| (name.to_owned(), report(&record[name]));
            Json::Object(["id", "title", "owner", "org"].map(field).into_iter().collect())
        }
        other => panic!("not a result: {other:?}"),
    }
}
/// The spans inside of another one. What happens at the same time has no order.
fn tree(parent: Option<usize>, log: &Log) -> Json {
    let inside = log.spans.iter().filter(|(_, around, ..)| *around == parent);
    let mut spans: Vec<Json> = inside
        .map(|(id, _, type_, name)| {
            let errors = log.errors.iter().filter(|(span, _)| *span == Some(*id));
            let mut errors: Vec<&str> = errors.map(|(_, error)| error.as_str()).collect();
            errors.sort();
            json!([type_, name, errors, tree(Some(*id), log)])
        })
        .collect();
    spans.sort_by_key(Json::to_string);
    spans.into()
}
fn run(case: &Json) -> Json {
    Ets::stop(AsyncPost::resource()).unwrap();
    *LOG.lock() = Log::default();
    let reactor = build(&case["reactor"]);
    let context = &case["context"];
    let tracer = TracerRef::new(Recorder);
    let mut opts = Opts { tracer: vec![tracer.clone()], ..Opts::new() };
    opts.actor = value_of(&context["actor"]).into_option();
    opts.tenant = value_of(&context["tenant"]).into_option();
    if let Some(color) = value_of(&context["color"]).into_option() {
        opts.context = Some(map! { color: color });
    }
    let concurrency = case["max_concurrency"].as_u64().unwrap() as usize;
    let options = match case["async"] == true {
        true => Options::new().max_concurrency(concurrency),
        false => Options::sync(),
    };
    let run = || reactor::run_with(&reactor, Map::new(), opts, &options);
    let result = match case["outer"].is_string() {
        true => {
            let custom = SpanType::Custom("custom".into());
            span(&[tracer], custom, || "outer".into(), Map::new, run)
        }
        false => run(),
    };
    let mut log = std::mem::take(&mut *LOG.lock());
    log.entries.sort_by_key(Json::to_string);
    let mut report_ = match result {
        Ok(value) => json!({ "ok": report(&value) }),
        Err(error) => json!({ "error": error_json(&error) }),
    };
    let posts = ash::read(Query::new(AsyncPost), ()).unwrap();
    let mut posts: Vec<Json> = posts.iter().map(|post| report(&post.clone().into())).collect();
    posts.sort_by_key(|post| post["id"].to_string());
    report_["posts"] = posts.into();
    report_["spans"] = tree(None, &log);
    report_["log"] = log.entries.into();
    report_
}

/// The two languages do not agree on how to order lists.
fn sort_spans(spans: &Json) -> Json {
    let mut spans: Vec<Json> = spans
        .as_array()
        .unwrap()
        .iter()
        .map(|span| json!([span[0], span[1], span[2], sort_spans(&span[3])]))
        .collect();
    spans.sort_by_key(Json::to_string);
    spans.into()
}

#[test]
fn asynchronous_steps_do_the_same() {
    super::silence_panics();
    let file = read("async");
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let mut expected = case["expected"].clone();
        expected["spans"] = sort_spans(&expected["spans"]);
        expected["log"].as_array_mut().unwrap().sort_by_key(Json::to_string);
        let port = run(case);
        if expected != port {
            differences.add(format!("case {}", case["id"]), &expected, &port);
        }
    }
    differences.finish(cases.len());
}
