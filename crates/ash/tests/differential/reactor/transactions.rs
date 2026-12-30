//! Random reactors on data layers with transactions: hooks, notifications, results and tables.

use super::steps::{is_true, list_of, template, text};
use super::{Differences, error_json, read};
use ash::data_layer::mnesia::Mnesia;
use ash::data_layer::{self, TransactionReason};
use ash::notifier::{Notification, Notifier};
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::reactor::{
    self, Arguments, Builder, Compensation, IntoSteps, Options, Reactor, Source, Step,
    SuccessState, Undo, Undone,
};
use ash::resource::action_impl::ActionResult;
use ash::{ActionInput, BulkStatus, Context, Map, Resource, Value};
use serde_json::{Value as Json, json};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    static LOG: RefCell<Vec<Json>> = const { RefCell::new(vec![]) };
    static NOTES: Cell<usize> = const { Cell::new(0) };
}
fn log(entry: Json) {
    LOG.with_borrow_mut(|log| log.push(entry));
}
fn short(resource: Resource) -> &'static str {
    if resource.short_name() == "post" { "Post" } else { "Note" }
}

struct Recorder;
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        let resource = notification.resource.unwrap();
        log(json!([
            "notify",
            short(resource),
            notification.action_name().map(|name| name.to_string()),
            notification.data.as_ref().map(|data| data["id"].to_string()),
            data_layer::in_transaction(resource)
        ]));
    }
}

domain! { TxDomain; resources { allow_unregistered? true } }

/// The same resources for a data layer.
macro_rules! resources {
    ($module:ident, $layer:ident, $section:ident { $($post:tt)* } { $($note:tt)* }) => {
        mod $module {
            use super::*;
            resource! {
                pub Note, domain: TxDomain, data_layer: $layer, notifiers: [Recorder];
                $section { $($note)* }
                attributes {
                    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
                    attribute :text, :string, public?: true
                }
                actions { default_accept :*  defaults [:read, :destroy, create: :*] }
            }
            resource! {
                pub Post, domain: TxDomain, data_layer: $layer, notifiers: [Recorder];
                $section { $($post)* }
                attributes {
                    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
                    attribute :title, :string, allow_nil?: false, public?: true
                    attribute :score, :integer, default: 0, public?: true
                }
                actions {
                    default_accept :*
                    read :read { primary? true  prepare build(sort: [id: :asc]) }
                    create :create {
                        primary? true
                        argument :script, :map
                        change script
                    }
                    create :create_alone {
                        transaction? false
                        argument :script, :map
                        change script
                    }
                    create :restore {
                        accept []
                        argument :record, :struct, constraints: [instance_of: Post]
                        change |changeset, _context| {
                            let record = changeset.get_argument("record");
                            copy(changeset, &["id", "title", "score"], |name| record.field(name))
                        }
                        change script
                    }
                    update :update {
                        primary? true
                        require_atomic? false
                        argument :script, :map
                        change script
                    }
                    update :update_alone {
                        transaction? false
                        require_atomic? false
                        argument :script, :map
                        change script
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
                            copy(changeset, &["title", "score"], |name| original.get_data(name))
                        }
                        change script
                    }
                    update :fail_to_revert {
                        accept []
                        require_atomic? false
                        argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
                        validate attribute_equals(:title, "nothing has this title")
                    }
                    destroy :destroy {
                        primary? true
                        require_atomic? false
                        argument :script, :map
                        change script
                    }
                    destroy :remove {
                        require_atomic? false
                        argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
                        change script
                    }
                    action :count, :integer {
                        transaction? true
                        argument :id, :string
                        argument :fail, :string
                        run count
                    }
                    action :count_alone, :integer {
                        argument :id, :string
                        argument :fail, :string
                        run count
                    }
                    action :uncount {
                        transaction? true
                        argument :result_to_undo, :integer
                        run |input, _context| {
                            let result = input.get_argument("result_to_undo").as_int().unwrap();
                            let inside = data_layer::in_transaction(input.resource);
                            log(json!(["action", "uncount", result as i64, inside]));
                            Ok(())
                        }
                    }
                }
            }
        }
    };
}
resources!(ets, Ets, ets { private? true  transaction_group :tx } { private? true  transaction_group :tx });
resources!(mnesia, Mnesia, mnesia { table :tx_posts } { table :tx_notes });

/// Copies values of another record.
fn copy(changeset: Changeset, names: &[&str], from: impl Fn(&str) -> Value) -> Changeset {
    names
        .iter()
        .fold(changeset, |changeset, name| changeset.force_change_attribute(*name, from(name)))
}
fn note_resource(resource: Resource) -> Resource {
    if resource == mnesia::Post::resource() { mnesia::Note.into() } else { ets::Note.into() }
}
/// Only possible inside of a transaction.
fn roll_back(resource: Resource) -> AshError {
    match data_layer::in_transaction(resource) {
        true => data_layer::rollback(resource, "rolled back"),
        false => "there is no transaction".into(),
    }
}

// ----------------------------------------------------------------------------------------- Hooks

/// Runs an action for another resource, as a hook.
fn note(changeset: &Changeset, hook: &str) -> (Changeset, Opts) {
    // The same record can be written several times.
    let count = NOTES.get() + 1;
    NOTES.set(count);
    let id = format!("{}-{hook}-{count}", changeset.get_attribute("id"));
    let note = Changeset::for_create(
        note_resource(changeset.resource),
        "create",
        map! { id: id, text: hook },
        (),
    );
    (note, Opts::new())
}
fn note_quietly(changeset: &Changeset, hook: &str) -> Vec<Notification> {
    let (note, opts) = note(changeset, hook);
    let opts = Opts { return_notifications: Some(true), ..opts };
    ash::create_returning_notifications(note, opts).unwrap().1
}
fn before(behaviour: &str, changeset: Changeset, hook: &'static str) -> Changeset {
    match behaviour {
        "" => changeset,
        "error" => changeset.add_error(hook),
        "raise" => panic!("{hook}"),
        "rollback" if data_layer::in_transaction(changeset.resource) => {
            let error = roll_back(changeset.resource);
            changeset.add_error(error)
        }
        "rollback" => changeset.add_error(hook),
        "nested" => {
            note_quietly(&changeset, hook);
            changeset
        }
        other => panic!("unknown behaviour {other}"),
    }
}
/// Hooks that log when they run, and do what the argument `script` says.
fn script(changeset: Changeset, _context: &Context) -> Changeset {
    let script = changeset.get_argument("script");
    let behaviour = move |hook: &str| match &script {
        Value::Map(script) => script.get_name(hook).map(ToString::to_string).unwrap_or_default(),
        _ => String::new(),
    };
    let name = changeset.action.as_ref().unwrap().name.to_string();
    let (resource, id) = (changeset.resource, changeset.get_attribute("id").to_string());
    let entry = move |hook: &str, id: &str, more: Option<&str>| {
        let mut entry = vec![
            json!("hook"),
            json!(hook),
            json!(name),
            json!(id),
            json!(data_layer::in_transaction(resource)),
        ];
        entry.extend(more.map(Json::from));
        log(entry.into());
    };
    let outcome = |result: &ash::Result<Record>| if result.is_ok() { "ok" } else { "error" };
    let [first, second, third, fourth, fifth] =
        std::array::from_fn(|_| (entry.clone(), id.clone()));
    let behaviours = ["before_transaction", "before_action", "after_action", "after_transaction"];
    let [on_start, on_before, on_after, on_end] = behaviours.map(behaviour);
    changeset
        .before_transaction(move |changeset| {
            first.0("before_transaction", &first.1, None);
            Ok(before(&on_start, changeset, "before_transaction"))
        })
        .around_transaction(move |changeset, run| {
            second.0("around_transaction", &second.1, Some("start"));
            let result = run(changeset);
            // In the original, an error inside of another transaction ends that one, without coming
            // back here.
            if result.is_ok() {
                second.0("around_transaction", &second.1, Some("ok"));
            }
            result
        })
        .before_action(move |changeset| {
            third.0("before_action", &third.1, None);
            before(&on_before, changeset, "before_action")
        })
        .after_action(move |changeset, record| {
            fourth.0("after_action", &record["id"].to_string(), None);
            let mut notifications = vec![];
            match &*on_after {
                "" => {}
                "error" => return Err("after_action".into()),
                "raise" => panic!("after_action"),
                "rollback" => return Err(roll_back(changeset.resource)),
                "nested" => notifications = note_quietly(changeset, "after_action"),
                "nested_failure" => {
                    let opts = opts! { action: "create", return_notifications: true };
                    let note = note_resource(changeset.resource);
                    let _ = ash::create_returning_notifications(
                        Changeset::for_create(
                            note,
                            "create",
                            map! { id: (), text: "after_action" },
                            (),
                        ),
                        opts,
                    );
                }
                other => panic!("unknown behaviour {other}"),
            }
            Ok(ash::changeset::AfterAction::with_notifications(record, notifications))
        })
        .after_transaction(move |changeset, result| {
            fifth.0("after_transaction", &fifth.1, Some(outcome(&result)));
            match (&*on_end, result) {
                ("error", Ok(_)) => Err("after_transaction".into()),
                ("raise", _) => panic!("after_transaction"),
                ("recover", Err(_)) => {
                    let mut record =
                        changeset.data_record().cloned().unwrap_or(Record::new(changeset.resource));
                    record.put("id", fifth.1.as_str());
                    record.put("title", "recovered");
                    record.put("score", 0);
                    Ok(record)
                }
                ("nested", result) => {
                    let (note, opts) = note(changeset, "after_transaction");
                    // Not possible in a transaction that is rolled back.
                    let _ = ash::create(note, opts);
                    result
                }
                ("rename", Ok(mut record)) => {
                    record.put("title", "renamed");
                    Ok(record)
                }
                (_, result) => result,
            }
        })
}
/// Counts the records, and leaves a note.
fn count(input: &ActionInput, _context: &Context) -> ash::Result<ActionResult> {
    let inside = data_layer::in_transaction(input.resource);
    log(json!(["action", input.action.as_ref().unwrap().name.to_string(), inside]));
    let note = map! { id: input.get_argument("id"), text: "count" };
    let note = Changeset::for_create(note_resource(input.resource), "create", note, ());
    let (_, notifications) =
        ash::create_returning_notifications(note, opts! { return_notifications: true })?;
    let count = ash::read(Query::new(input.resource), ())?.iter().count() as i64;
    match input.get_argument("fail").as_str() {
        None => Ok(ActionResult { value: count.into(), notifications }),
        Some("error") => Err("count".into()),
        Some("raise") => panic!("count"),
        _ => Err(roll_back(input.resource)),
    }
}

// --------------------------------------------------------------------------------------- Reports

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
            let is_post = record.resource.short_name() == "post";
            let names: &[&str] = if is_post { &["id", "title", "score"] } else { &["id", "text"] };
            let field = |name: &&str| (name.to_string(), report(&record[*name]));
            Json::Object(names.iter().map(field).collect())
        }
        Value::Opaque(opaque) => match opaque.downcast_ref::<BulkResult>() {
            Some(result) => json!({
                "status": match result.status {
                    BulkStatus::Success => "success",
                    BulkStatus::PartialSuccess => "partial_success",
                    BulkStatus::Error => "error",
                },
                "error_count": result.error_count,
                "records": result.records.as_ref().map(|all| report(&all.as_slice().into())),
                "errors": result.errors.as_ref().map_or(0, Vec::len),
            }),
            None => json!("..."),
        },
        _ => json!("..."),
    }
}
fn table(resource: Resource) -> Json {
    let records = ash::read(Query::new(resource), ()).unwrap();
    let mut rows: Vec<Json> = records.iter().map(|row| report(&row.clone().into())).collect();
    rows.sort_by_key(|row| row["id"].to_string());
    rows.into()
}

// -------------------------------------------------------------------------------------- Building

fn sources(spec: &Json) -> Vec<(&str, Source)> {
    let inputs = spec["inputs"].as_object().into_iter().flatten();
    inputs.map(|(name, source)| (name.as_str(), template(source).into())).collect()
}
/// The options of all steps for actions.
macro_rules! common {
    ($step:expr, $spec:expr) => {{
        let mut step = $step.configure(|step| step.run_async(false)).action(text($spec, "action"));
        for name in list_of($spec, "wait_for") {
            step = step.wait_for(name.as_str().unwrap());
        }
        step
    }};
}
macro_rules! writes {
    ($step:expr, $spec:expr) => {{
        let mut step = common!($step, $spec);
        if $spec["inputs"].as_object().is_some_and(|inputs| !inputs.is_empty()) {
            step = step.inputs(sources($spec));
        }
        match $spec["undo"].as_str() {
            Some("always") => step.undo(Undo::Always, text($spec, "undo_action")),
            Some("outside_transaction") => {
                step.undo(Undo::OutsideTransaction, text($spec, "undo_action"))
            }
            _ => step,
        }
    }};
}
fn step(spec: &Json, post: Resource) -> Vec<Step<Value>> {
    let name = text(spec, "name").to_owned();
    let initial = || template(&spec["initial"]);
    let steps = match text(spec, "kind") {
        "create" => writes!(reactor::create(&*name, post), spec).into_steps(),
        "update" => writes!(reactor::update(&*name, post, initial()), spec).into_steps(),
        "destroy" => {
            let step = reactor::destroy(&*name, post, initial())
                .return_destroyed(is_true(spec, "return_destroyed"));
            writes!(step, spec).into_steps()
        }
        "action" => writes!(reactor::action(&*name, post, text(spec, "action")), spec).into_steps(),
        "read" => common!(reactor::read(&*name, post), spec).into_steps(),
        "bulk_create" => {
            let options = spec["options"].clone();
            let step = reactor::bulk_create(&*name, post, initial()).success_state(
                match text(&options, "success_state") {
                    "success" => SuccessState::Success,
                    _ => SuccessState::PartialSuccess,
                },
            );
            let step = step.options(|mut opts| {
                opts.return_records = Some(true);
                opts.return_errors = Some(true);
                opts.notify = Some(true);
                opts.sorted = Some(true);
                opts.stop_on_error = options["stop_on_error?"].as_bool();
                opts.transaction = Some(match options["transaction"].as_str() {
                    Some("all") => BulkTransaction::All,
                    Some("batch") => BulkTransaction::Batch,
                    _ => BulkTransaction::None,
                });
                opts
            });
            common!(step, spec).into_steps()
        }
        "step" => plain_step(spec, post).into_steps(),
        "transaction" => {
            let resources = list_of(spec, "resources")
                .iter()
                .map(|resource| if resource == "Post" { post } else { note_resource(post) });
            let mut transaction = reactor::transaction(&*name, resources);
            for name in list_of(spec, "wait_for") {
                transaction = transaction.wait_for(name.as_str().unwrap());
            }
            for spec in list_of(spec, "steps") {
                transaction = transaction.step(step(spec, post));
            }
            if let Some(name) = spec["return"].as_str() {
                transaction = transaction.returns(name);
            }
            transaction.into_steps()
        }
        other => panic!("unknown step {other}"),
    };
    steps.unwrap_or_else(|error| panic!("{name}: {error}"))
}
fn plain_step(spec: &Json, post: Resource) -> Step<Value> {
    let name = text(spec, "name").to_owned();
    let event = {
        let name = name.clone();
        move |event: &str| log(json!([event, name, data_layer::in_transaction(post)]))
    };
    let (events, fail) = (event.clone(), spec["fail"].as_str().map(str::to_owned));
    let runs = AtomicUsize::new(0);
    let mut step = Step::new(&*name, move |arguments: &Arguments<Value>, _| {
        events("run");
        let is_first = runs.fetch_add(1, Ordering::Relaxed) == 0;
        match fail.as_deref() {
            Some("raise") => panic!("it broke"),
            Some("error") => Err("changed my mind"),
            Some("once") if is_first => Err("changed my mind"),
            _ => Ok(arguments.to_value()),
        }
    })
    .run_async(false);
    step.max_retries = spec["max_retries"].as_u64().map(|max| max as usize);
    if let Some(behaviour) = spec["compensate"].as_str().map(str::to_owned) {
        let events = event.clone();
        step = step.compensate(move |_, _, _| {
            events("compensate");
            Ok::<_, AshError>(match &*behaviour {
                "ok" => Compensation::Fail,
                "retry" => Compensation::retry(),
                _ => Compensation::Continue(7.into()),
            })
        });
    }
    if let Some(behaviour) = spec["undo"].as_str().map(str::to_owned) {
        step = step.undo(move |_, _, _| {
            event("undo");
            if behaviour == "error" { Err("it stays") } else { Ok(Undone::Done) }
        });
    }
    for (name, source) in spec["args"].as_object().into_iter().flatten() {
        step = step.argument(name.as_str(), template(source));
    }
    for name in list_of(spec, "wait_for") {
        step = step.wait_for(name.as_str().unwrap());
    }
    step
}
fn build(spec: &Json, post: Resource) -> Reactor {
    let builder: Builder = reactor::builder("main");
    let steps = list_of(spec, "steps").iter();
    let builder = steps.fold(builder, |all, spec| all.step(step(spec, post)));
    builder.returns(text(spec, "return")).build().unwrap()
}

// --------------------------------------------------------------------------------------- Running

fn run(case: &Json) -> Json {
    let post: Resource =
        if case["layer"] == "Mnesia" { mnesia::Post.into() } else { ets::Post.into() };
    let note = note_resource(post);
    for resource in [post, note] {
        if case["layer"] == "Mnesia" {
            Mnesia::delete_table(resource).unwrap();
            Mnesia::start(None, &[resource]).unwrap();
        } else {
            Ets::stop(resource).unwrap();
        }
    }
    LOG.take();
    NOTES.set(0);
    let reactor = build(&case["reactor"], post);
    let run = || reactor::run_with(&reactor, Map::new(), (), &Options::sync());
    let result = match case["within"].as_str() {
        None => run(),
        Some(_) => data_layer::transaction(&[post], None, &TransactionReason::custom(), || {
            run().map_err(|error| data_layer::rollback(post, error))
        }),
    };
    let log = LOG.take();
    let mut report = match result {
        Ok(value) => json!({ "ok": report(&value) }),
        Err(error) => json!({ "errors": leaves(&error_json(&error)) }),
    };
    report["log"] = log.into();
    report["posts"] = table(post);
    report["notes"] = table(note);
    report["in_transaction"] = data_layer::in_transaction(post).into();
    report
}

/// What went wrong, without the errors around it.
fn leaves(error: &Json) -> Vec<Json> {
    let inner = list_of(error, "errors");
    if !inner.is_empty() {
        return inner.iter().flat_map(leaves).collect();
    }
    let text = text(error, "text");
    let text = match text.split_once(" stale record of ") {
        Some((start, _)) => format!("{start} stale record"),
        None => text.split(" matching: ").next().unwrap().to_owned(),
    };
    vec![json!({ "text": text })]
}
/// The original turns some errors into texts. All that is known then is what is in them.
fn is_found(found: &Json, error: &Json) -> bool {
    let text = text(error, "text");
    let name = match text {
        "attribute title is required" => "required",
        text if text.starts_with("Invalid value provided") => "invalid",
        text if text.ends_with(" stale record") => "stale",
        text if text.starts_with("Record not found") => "not found",
        text => text,
    };
    found.as_array().is_some_and(|found| found.contains(&name.into()))
}
/// Takes away what is different on purpose.
///
/// In the original, giving up a transaction that surrounds the reactor or its step leaves all of them at
/// once. Here, the error goes through all of them, so that hooks hear of it, and steps that did more than to
/// write are undone. What fails then is part of the error.
fn normalize(original: &Json, mut port: Json, has_transactions: bool) -> Json {
    let is_after_rollback = |entry: &Json| match entry[0].as_str() {
        Some("undo") => entry[2] == true,
        Some("action") => entry[1] == "uncount" && entry[3] == true,
        _ => entry[1] == "after_transaction" && entry[5] == "error" && entry[4] == true,
    };
    // Nothing that a transaction takes back anyway is undone on its own.
    let is_undone = |entry: &Json| {
        let undoes = |name: &str| ["remove", "restore", "revert"].contains(&name);
        entry[2].as_str().is_some_and(undoes) && entry[4] == true
    };
    let mut logged = list_of(original, "log").iter().peekable();
    let mut goes_on = false;
    let explained = list_of(&port, "log").iter().all(|entry| {
        while logged.next_if(|logged| *logged != entry && is_undone(logged)).is_some() {
            goes_on = true;
        }
        let more = logged.next_if(|logged| *logged == entry).is_none();
        goes_on |= more;
        !more || is_after_rollback(entry)
    });
    goes_on |= logged.peek().is_some();
    goes_on &= explained && logged.all(is_undone);
    if goes_on {
        port["log"] = original["log"].clone();
    }
    let (expected, errors) = (list_of(original, "errors"), list_of(&port, "errors"));
    // A hook that is only reached here can fail as well.
    let replaced = |error: &Json| goes_on && error["text"] == "after_transaction";
    let is_same = |expected: &Json, error: &Json| {
        expected == error || is_found(&expected["found"], error) || replaced(error)
    };
    if !expected.is_empty()
        && expected.iter().all(|expected| errors.iter().any(|error| is_same(expected, error)))
        && (goes_on || errors.len() == expected.len() || has_transactions)
    {
        port["errors"] = original["errors"].clone();
    }
    port
}

#[test]
fn transactions_do_the_same() {
    crate::configure();
    super::silence_panics();
    let file = read("transactions");
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let has_transactions = case["within"].is_string()
            || case["reactor"].to_string().contains(r#""kind":"transaction""#);
        let port = normalize(&case["expected"], run(case), has_transactions);
        if case["expected"] != port {
            differences.add(format!("case {}", case["id"]), &case["expected"], &port);
        }
    }
    differences.finish(cases.len());
}
