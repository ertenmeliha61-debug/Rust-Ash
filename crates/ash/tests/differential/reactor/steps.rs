//! Random reactors with steps for actions: tables, notifications, results and errors.

use super::{Differences, error_json, read, value_of};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::reactor::{
    self, ActionStep, Arguments, Builder, ForEach, IntoSteps, Options, Reactor, Source, Step,
    SuccessState, Template, Undo, element, input, result,
};
use ash::{BulkStatus, Map, Value};
use serde_json::{Value as Json, json};
use std::cell::RefCell;

thread_local! {
    static LOG: RefCell<Vec<Json>> = const { RefCell::new(vec![]) };
}
fn log(entry: Json) {
    LOG.with_borrow_mut(|log| log.push(entry));
}

struct Recorder;
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        let resource = notification.resource.unwrap().short_name().to_string();
        let resource = if resource.contains("author") { "\"Author\"" } else { "\"Post\"" };
        log(json!([
            "notify",
            resource,
            notification.action_name().map(|name| name.to_string()),
            notification.data.as_ref().map(|data| data["id"].to_string()),
            report(&notification.metadata.clone().into())
        ]));
    }
}

domain! { StepsDomain; resources { allow_unregistered? true } }
resource! {
    Author, domain: StepsDomain, data_layer: Ets, notifiers: [Recorder];
    ets { private? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, allow_nil?: false, public?: true
    }
    relationships { has_many :posts, Post, public?: true }
    aggregates { count :post_count, :posts, public?: true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}
/// Copies values of another record.
fn restore(changeset: Changeset, names: &[&str], from: impl Fn(&str) -> Value) -> Changeset {
    names
        .iter()
        .fold(changeset, |changeset, name| changeset.force_change_attribute(*name, from(name)))
}
resource! {
    Post, domain: StepsDomain, data_layer: Ets, notifiers: [Recorder];
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org  global? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :score, :integer, default: 0, public?: true
        attribute :org, :string, public?: true
        attribute :owner, :string, public?: true
        attribute :deleted, :boolean, default: false, public?: true
    }
    relationships { belongs_to :author, Author, attribute_type: :string, public?: true }
    identities { identity :unique_title, [:title], pre_check_with: StepsDomain }
    calculations { calculate :label, :string, expr(title <> "!"), public?: true }
    changes {
        change |changeset, _context| changeset.after_action(|changeset, record| {
            let action = changeset.action.as_ref().unwrap().name.to_string();
            log(json!(["action", action, record["id"].to_string()]));
            Ok(record)
        }), on: [:create, :update, :destroy]
    }
    actions {
        default_accept :*
        defaults [create: :*]
        read :read { primary? true  prepare build(sort: [id: :asc]) }
        read :by_score {
            argument :min, :integer, allow_nil?: false
            filter expr(score >= ^arg(:min))
            prepare build(sort: [id: :asc])
        }
        create :put {
            upsert? true
            upsert_identity :unique_title
            upsert_fields [:score, :author_id]
        }
        create :strict { validate compare(:score, greater_than: 0) }
        create :as_actor { change set_attribute(:owner, actor(:name)) }
        create :restore {
            accept []
            argument :record, :struct, constraints: [instance_of: Post]
            change |changeset, _context| {
                let record = changeset.get_argument("record");
                let names = ["id", "title", "score", "org", "owner", "deleted", "author_id"];
                restore(changeset, &names, |name| record.field(name))
            }
        }
        update :update { primary? true  require_atomic? false }
        update :bump {
            accept []
            require_atomic? false
            argument :by, :integer, default: 1
            change |changeset, _context| {
                let score = changeset.get_data("score").as_int().unwrap_or(0);
                let by = changeset.get_argument("by").as_int().unwrap();
                changeset.change_attribute("score", score + by)
            }
        }
        update :revert {
            accept []
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            change |changeset, _context| {
                let Value::Opaque(original) = changeset.get_argument("changeset") else {
                    return changeset;
                };
                let original = original.downcast_ref::<Changeset>().unwrap();
                restore(changeset, &["title", "score", "deleted"], |name| original.get_data(name))
            }
        }
        update :retire {
            accept []
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            change set_attribute(:deleted, true)
        }
        update :fail_to_revert {
            accept []
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            validate attribute_equals(:title, "nothing has this title")
        }
        destroy :destroy { primary? true  require_atomic? false }
        destroy :remove {
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
        }
        destroy :refuse { require_atomic? false  validate attribute_equals(:deleted, true) }
        action :total, :integer {
            argument :factor, :integer, default: 1
            run |input, _context| {
                let factor = input.get_argument("factor").as_int().unwrap();
                let posts = ash::read(Post, ())?;
                let total: i128 = posts.iter().map(|p| p["score"].as_int().unwrap_or(0)).sum();
                log(json!(["action", "total", (total * factor) as i64]));
                if factor == 0 { Err("the factor is zero".into()) } else { Ok(total * factor) }
            }
        }
        action :forget_total {
            argument :result_to_undo, :integer
            argument :input_to_undo, :map
            run |input, _context| {
                let result = report(&input.get_argument("result_to_undo"));
                let given = report(&input.get_argument("input_to_undo"));
                log(json!(["action", "forget_total", result, given]));
                Ok(())
            }
        }
        action :forget_result {
            argument :result_to_undo, :integer
            run |input, _context| {
                let result = report(&input.get_argument("result_to_undo"));
                log(json!(["action", "forget_result", result]));
                Err::<(), _>("it is not forgotten".into())
            }
        }
        action :undo_bulk {
            argument :bulk_result, :struct, constraints: [instance_of: "Ash.BulkResult"]
            run |input, _context| {
                let Value::Opaque(result) = input.get_argument("bulk_result") else {
                    return Err("there is no result".into());
                };
                let result = result.downcast_ref::<BulkResult>().unwrap();
                let ids: Option<Vec<String>> = (result.records.as_ref())
                    .map(|records| records.iter().map(|record| record["id"].to_string()).collect());
                log(json!(["action", "undo_bulk", status(result), ids]));
                for record in result.records.iter().flatten() {
                    let opts = opts! { action: "destroy", return_notifications: true };
                    let _ = ash::destroy_returning_notifications(record.clone(), opts);
                }
                Ok(())
            }
        }
    }
}

// --------------------------------------------------------------------------------------- Reports

fn status(result: &BulkResult) -> &'static str {
    match result.status {
        BulkStatus::Success => "success",
        BulkStatus::PartialSuccess => "partial_success",
        BulkStatus::Error => "error",
    }
}
fn report(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Int(n) => json!(*n as i64),
        Value::Bool(value) => json!(value),
        Value::Str(text) => json!(&**text),
        Value::Atom(name) => json!(format!(":{name}")),
        Value::List(items) => items.iter().map(report).collect(),
        Value::Map(map) => {
            let fields = map.iter().map(|(key, value)| (key.to_string(), report(value)));
            Json::Object(fields.collect())
        }
        Value::Record(record) => {
            let (names, loaded): (&[&str], &[&str]) = if record.resource == Post::resource() {
                (
                    &["id", "title", "score", "org", "owner", "deleted", "author_id"],
                    &["label", "author"],
                )
            } else {
                (&["id", "name"], &["post_count"])
            };
            let field = |name: &&str| (name.to_string(), report(&record[*name]));
            let mut fields: serde_json::Map<_, _> = names.iter().map(field).collect();
            let is_loaded = |name: &&&str| !record[**name].is_not_loaded();
            fields.extend(loaded.iter().filter(is_loaded).map(field));
            fields.into()
        }
        Value::Opaque(opaque) => {
            if let Some(result) = opaque.downcast_ref::<BulkResult>() {
                let records = result.records.as_ref();
                return json!({
                    "status": status(result),
                    "error_count": result.error_count,
                    "records": records.map(|records| report(&records.as_slice().into())),
                    "errors": result.errors.as_ref().map_or(0, Vec::len),
                    "notifications": result.notifications.as_ref().map_or(0, Vec::len),
                });
            }
            match opaque.downcast_ref::<Changeset>() {
                Some(changeset) => json!({
                    "valid": changeset.valid,
                    "attributes": report(&Map::from(&changeset.attributes).into()),
                    "arguments": report(&Map::from(&changeset.arguments).into()),
                    "errors": changeset.errors.len(),
                }),
                None => json!("..."),
            }
        }
        _ => json!("..."),
    }
}
fn table() -> Json {
    let posts = ash::read(Query::new(Post), opts! { action: "read" }).unwrap();
    let mut posts: Vec<Json> = posts.iter().map(|post| report(&post.clone().into())).collect();
    posts.sort_by_key(|post| post["id"].to_string());
    posts.into()
}

// -------------------------------------------------------------------------------------- Building

pub(super) fn text<'a>(spec: &'a Json, key: &str) -> &'a str {
    spec[key].as_str().unwrap()
}
pub(super) fn list_of<'a>(spec: &'a Json, key: &str) -> &'a [Json] {
    spec[key].as_array().map(Vec::as_slice).unwrap_or_default()
}
pub(super) fn is_true(spec: &Json, key: &str) -> bool {
    spec[key].as_bool() == Some(true)
}
pub(super) fn template(spec: &Json) -> Template {
    let source = spec[1].as_str();
    let template = match text(&json!({ "kind": spec[0] }), "kind") {
        "input" => input(source.unwrap()),
        "result" => result(source.unwrap()),
        "element" => element(source.unwrap()),
        _ => return Template::from(value_of(&spec[1])),
    };
    let path = spec.as_array().unwrap()[2..].iter();
    path.fold(template, |template, key| template.at(key.as_str().unwrap()))
}
fn shout(inputs: Map) -> ash::Result<Map> {
    if inputs.get_name("title") == Some(&"raise".into()) {
        panic!("not that title");
    }
    let shout = |(key, value): (Value, Value)| match (&value, key.as_text()) {
        (Value::Str(text), Some("title")) => (key.clone(), text.to_uppercase().into()),
        _ => (key.clone(), value.clone()),
    };
    Ok(inputs.into_iter().map(shout).collect())
}
fn load(spec: &Json) -> Option<LoadStatement> {
    let names: Vec<Value> =
        spec["load"].as_array()?.iter().map(|n| Atom::new(n.as_str().unwrap()).into()).collect();
    Some(LoadStatement::from_value(&names.into()).unwrap())
}
/// The options of all steps for actions.
macro_rules! common {
    ($step:expr, $spec:expr) => {{
        let mut step = $step.configure(|step| step.run_async(false));
        if let Some(action) = $spec["action"].as_str() {
            step = step.action(action);
        }
        if $spec["actor"].is_array() {
            step = step.actor(template(&$spec["actor"]));
        }
        if $spec["tenant"].is_array() {
            step = step.tenant(template(&$spec["tenant"]));
        }
        for name in list_of($spec, "wait_for") {
            step = step.wait_for(name.as_str().unwrap());
        }
        if $spec["where"] == json!(false) {
            step = step.where_(|_, _| false);
        }
        step
    }};
}
macro_rules! with_inputs {
    ($step:expr, $spec:expr) => {{
        let mut step = $step;
        for block in list_of($spec, "inputs") {
            let fields = block["fields"].as_object().unwrap();
            let sources: Vec<(&str, Source)> =
                fields.iter().map(|(name, s)| (name.as_str(), template(s).into())).collect();
            step = match is_true(block, "transform") {
                true => step.inputs_with(sources, shout),
                false => step.inputs(sources),
            };
        }
        step
    }};
}
macro_rules! with_load {
    ($step:expr, $spec:expr) => {{
        let step = $step;
        match load($spec) {
            Some(load) => step.load(load),
            None => step,
        }
    }};
}
macro_rules! with_undo {
    ($step:expr, $spec:expr) => {{
        let step = $step;
        match $spec["undo"].as_str() {
            Some("always") => step.undo(Undo::Always, text($spec, "undo_action")),
            Some("outside_transaction") => {
                step.undo(Undo::OutsideTransaction, text($spec, "undo_action"))
            }
            _ => step,
        }
    }};
}
macro_rules! with_bulk_options {
    ($step:expr, $spec:expr) => {{
        let options = &$spec["options"];
        let step = $step.success_state(match text(options, "success_state") {
            "success" => SuccessState::Success,
            _ => SuccessState::PartialSuccess,
        });
        step.options(|mut opts| {
            opts.return_records = options["return_records?"].as_bool();
            opts.return_errors = options["return_errors?"].as_bool();
            opts.notify = options["notify?"].as_bool();
            opts.stop_on_error = options["stop_on_error?"].as_bool();
            opts.sorted = options["sorted?"].as_bool();
            let names = list_of(options, "select").iter();
            opts.select = Some(names.map(|name| name.as_str().unwrap().into()).collect());
            if options["strategy"].is_array() {
                opts = opts.strategy(&[ash::resource::BulkStrategy::Stream]);
            }
            opts
        })
    }};
}
fn initial(spec: &Json) -> Template {
    template(&spec["initial"])
}
fn step(spec: &Json) -> Vec<Step<Value>> {
    let name = text(spec, "name").to_owned();
    let resource = if spec["resource"] == "author" { Author::resource() } else { Post::resource() };
    let steps = match text(spec, "kind") {
        "create" => {
            let mut step: ActionStep<reactor::Create> =
                reactor::create(&*name, resource).upsert(is_true(spec, "upsert"));
            if is_true(spec, "upsert") {
                step = step.upsert_identity("unique_title");
            }
            if spec["initial"].is_array() {
                step = step.initial(initial(spec));
            }
            with_load!(with_undo!(with_inputs!(common!(step, spec), spec), spec), spec).into_steps()
        }
        "update" => {
            let step = reactor::update(&*name, resource, initial(spec));
            with_load!(with_undo!(with_inputs!(common!(step, spec), spec), spec), spec).into_steps()
        }
        "destroy" => {
            let step = reactor::destroy(&*name, resource, initial(spec))
                .return_destroyed(is_true(spec, "return_destroyed"));
            with_undo!(with_inputs!(common!(step, spec), spec), spec).into_steps()
        }
        "read" => {
            let step = reactor::read(&*name, resource);
            with_load!(with_inputs!(common!(step, spec), spec), spec).into_steps()
        }
        "read_one" => {
            let step = reactor::read_one(&*name, resource)
                .fail_on_not_found(is_true(spec, "fail_on_not_found"));
            with_load!(with_inputs!(common!(step, spec), spec), spec).into_steps()
        }
        "get" => {
            let mut step = reactor::get(&*name, resource)
                .fail_on_not_found(is_true(spec, "fail_on_not_found"));
            for (name, source) in spec["by"].as_object().unwrap() {
                step = step.by(name.as_str(), template(source));
            }
            with_load!(with_inputs!(common!(step, spec), spec), spec).into_steps()
        }
        "action" => {
            let step = reactor::action(&*name, resource, text(spec, "action"));
            with_undo!(with_inputs!(common!(step, spec), spec), spec).into_steps()
        }
        "load" => {
            let mut step = reactor::load(&*name, initial(spec), load(spec).unwrap())
                .configure(|step| step.run_async(false));
            for name in list_of(spec, "wait_for") {
                step = step.wait_for(name.as_str().unwrap());
            }
            if spec["where"] == json!(false) {
                step = step.configure(|step| step.when(|_, _| false));
            }
            step.into_steps()
        }
        "change" => {
            let start = match spec["initial"].is_array() {
                true => initial(spec),
                false => Template::from(Value::from(resource)),
            };
            let attribute = Atom::new(text(spec, "attribute"));
            let fixed = (spec["value"] != "arg").then(|| Value::from(text(spec, "value")));
            let change = ash::resource::change::change_fn(move |changeset, _| {
                let value = fixed.clone().unwrap_or_else(|| changeset.get_argument("given"));
                changeset.force_change_attribute(attribute, value)
            });
            let mut step = reactor::change(&*name, start, change)
                .configure(|step| step.run_async(false))
                .only_when_valid(is_true(spec, "only_when_valid"))
                .fail_if_invalid(is_true(spec, "fail_if_invalid"));
            for (name, source) in spec["args"].as_object().unwrap() {
                step = step.argument(name.as_str(), template(source));
            }
            if let Some(wanted) = spec["where_equals"].as_str().map(str::to_owned) {
                let is_wanted = move |subject: ash::SubjectRef<'_>, _: &ash::Context| match subject
                    .get_argument("given")
                    == wanted.as_str().into()
                {
                    true => Ok(()),
                    false => Err(AshError::from("it is something else")),
                };
                step = step.where_(ash::resource::validation::validation_fn(is_wanted));
            }
            step.into_steps()
        }
        "bulk_create" => {
            let step = reactor::bulk_create(&*name, resource, initial(spec));
            let step = with_bulk_options!(common!(step, spec), spec);
            with_load!(with_undo!(step, spec), spec).into_steps()
        }
        "bulk_update" => {
            let step = reactor::bulk_update(&*name, resource, initial(spec));
            let step = with_bulk_options!(with_inputs!(common!(step, spec), spec), spec);
            with_load!(with_undo!(step, spec), spec).into_steps()
        }
        "bulk_destroy" => {
            let step = reactor::bulk_destroy(&*name, resource, initial(spec));
            with_bulk_options!(with_inputs!(common!(step, spec), spec), spec).into_steps()
        }
        "step" => {
            let fail = is_true(spec, "fail");
            let own = name.clone();
            let mut step = Step::new(&*name, move |arguments: &Arguments<Value>, _| {
                log(json!(["step", own, report(&arguments.to_value())]));
                if fail { Err("changed my mind") } else { Ok(arguments.to_value()) }
            })
            .run_async(false);
            for name in list_of(spec, "wait_for") {
                step = step.wait_for(name.as_str().unwrap());
            }
            step.into_steps()
        }
        "map" => list_of(spec, "steps")
            .iter()
            .fold(ForEach::new(&*name, template(&spec["source"])), |map, spec| map.step(step(spec)))
            .returns(text(spec, "return"))
            .into_steps(),
        other => panic!("unknown step {other}"),
    };
    steps.unwrap_or_else(|error| panic!("{name}: {error}"))
}
fn build(spec: &Json) -> Reactor {
    let mut builder: Builder = reactor::builder("main");
    for name in list_of(spec, "inputs") {
        builder = builder.input(name.as_str().unwrap());
    }
    let builder = list_of(spec, "steps").iter().fold(builder, |all, spec| all.step(step(spec)));
    builder.returns(text(spec, "return")).build().unwrap()
}

// --------------------------------------------------------------------------------------- Running

fn seed() {
    for resource in [Post::resource(), Author::resource()] {
        ash::data_layer::ets::Ets::stop(resource).unwrap();
    }
    for (id, name) in [("a1", "Ann"), ("a2", "Bert")] {
        ash::seed::seed(Author, map! { id: id, name: name }, ()).unwrap();
    }
    for (id, score) in [("p1", 1), ("p2", 20), ("p3", 50)] {
        let author = if id == "p3" { Value::Nil } else { "a1".into() };
        let title = format!("{id} title");
        let post = map! { id: id, title: title, score: score, author_id: author };
        ash::seed::seed(Post, post, ()).unwrap();
    }
}
fn run(case: &Json) -> Json {
    seed();
    LOG.take();
    let reactor = build(&case["reactor"]);
    let mut opts = Opts::new();
    if case["opts"]["actor"].is_object() {
        opts = opts.actor(value_of(&case["opts"]["actor"]));
    }
    if case["opts"]["tenant"].is_string() {
        opts = opts.tenant(value_of(&case["opts"]["tenant"]));
    }
    let inputs = value_of(&case["inputs"]).as_map().unwrap().clone();
    let result = reactor::run_with(&reactor, inputs, opts, &Options::sync());
    let log = LOG.take();
    let mut report = match result {
        Ok(value) => json!({ "ok": report(&value) }),
        Err(error) => {
            let mut error = error_json(&error);
            for failure in error["errors"].as_array_mut().into_iter().flatten() {
                hide_errors(failure, &case["reactor"]);
            }
            json!({ "error": error })
        }
    };
    report["log"] = log.into();
    report["posts"] = table();
    report
}

/// The original does not say why a bulk step failed when the step does not ask for errors.
fn hide_errors(failure: &mut Json, reactor: &Json) {
    let steps = list_of(reactor, "steps").iter();
    let mut failed = steps.filter(|step| failure["step"] == format!(":{}", text(step, "name")));
    let is_hidden = failed.any(|step| {
        text(step, "kind").starts_with("bulk_") && !is_true(&step["options"], "return_errors?")
    });
    if is_hidden && failure["error"] == "Reactor.Error.Invalid.RunStepError" {
        failure["errors"] = json!([{ "text": "hidden" }]);
    }
}

#[test]
fn steps_for_actions_do_the_same() {
    super::silence_panics();
    let file = read("steps");
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let port = run(case);
        if case["expected"] != port {
            differences.add(format!("case {}", case["id"]), &case["expected"], &port);
        }
    }
    differences.finish(cases.len());
}
