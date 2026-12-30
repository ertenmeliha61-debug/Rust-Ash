//! Workers run the operations of a scenario one by one, like `Locks.Worker` in
//! `tools/differential/concurrency/worker.exs`. They ask for permission before each one, and before a
//! transaction ends.

use super::encode;
use super::resources::{Hasty, resource};
use ash::bulk::BulkStatus;
use ash::data_layer::{self, TransactionReason, ets::Ets};
use ash::opts::BulkTransaction;
use ash::page::Results;
use ash::prelude::*;
use ash::process::{self, is_rolled_back};
use ash::resource::{BulkStrategy, UpsertFields};
use ash::value::RecordState;
use ash::{ActionInput, BulkResult};
use parking_lot::{Condvar, Mutex, MutexGuard};
use serde_json::json;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any, resume_unwind};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub use serde_json::Value as Json;

// ------------------------------------------------------------------------ What the threads share

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    /// Asks for permission.
    Ready,
    Done,
    Dead,
}
#[derive(Default)]
pub struct Shared {
    /// Nobody has to ask for permission.
    pub free: bool,
    hooks: HashMap<String, Arc<Json>>,
    pub state: Mutex<Progress>,
    pub changed: Condvar,
}
#[derive(Default)]
pub struct Progress {
    pub workers: Vec<State>,
    pub log: Vec<Json>,
    /// Everybody has to stop.
    pub given_up: bool,
}
static SHARED: Mutex<Option<Arc<Shared>>> = Mutex::new(None);
fn shared() -> Arc<Shared> {
    SHARED.lock().clone().expect("a scenario is running")
}
/// The tests use the same tables, so only one of them can run at a time. There is no scenario yet, so that
/// nothing is written down.
pub fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let guard = ALONE.lock();
    *SHARED.lock() = None;
    guard
}

const WORKER: &str = "concurrency.worker";
thread_local! {
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
    /// The records as this thread saw them last.
    static RECORDS: RefCell<HashMap<(String, i64), Record>> = RefCell::default();
}
struct Killed;

/// Gives each operation with hooks a name, so that the actions find them.
fn register(json: &mut Json, path: &str, hooks: &mut HashMap<String, Arc<Json>>) {
    match json {
        Json::Array(items) => {
            for (n, item) in items.iter_mut().enumerate() {
                register(item, &format!("{path}{n}."), hooks);
            }
        }
        Json::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                register(value, &format!("{path}{key}."), hooks);
            }
            if fields.contains_key("op") {
                fields.insert("path".into(), path.into());
            }
            if let Some(found) = fields.get("hooks") {
                hooks.insert(path.to_owned(), Arc::new(found.clone()));
            }
        }
        _ => {}
    }
}
/// The operations that the hooks of an action run.
pub fn hooks(context: &Map) -> Arc<Json> {
    let path = context.get_atom("program").and_then(Value::as_str).map(str::to_owned);
    path.and_then(|path| shared().hooks.get(&path).cloned()).unwrap_or_default()
}

/// Starts the workers of a scenario.
pub fn start(scenario: &Json, seed: &[Record]) -> (Arc<Shared>, Vec<thread::JoinHandle<()>>) {
    let mut workers = scenario["workers"].clone();
    let mut shared = Shared { free: scenario["free"] == true, ..Shared::default() };
    register(&mut workers, "", &mut shared.hooks);
    let Json::Array(workers) = workers else { panic!("a list of workers") };
    shared.state.get_mut().workers = vec![State::Running; workers.len()];
    let shared = Arc::new(shared);
    *SHARED.lock() = Some(shared.clone());
    let start = |(index, ops): (usize, Json)| {
        let (shared, seed) = (shared.clone(), seed.to_vec());
        let run = move || {
            process::put(WORKER, index);
            IS_WORKER.set(true);
            seed.iter().for_each(remember);
            let (state, end) = match catch_unwind(AssertUnwindSafe(|| run(&ops))) {
                Ok(Ok(())) => (State::Done, "ok".to_owned()),
                Ok(Err(_)) => (State::Done, "stopped".to_owned()),
                Err(panic) if panic.is::<Killed>() => (State::Dead, "killed".to_owned()),
                Err(panic) => (State::Dead, message(&*panic)),
            };
            log("end", end.into());
            shared.state.lock().workers[index] = state;
            shared.changed.notify_all();
        };
        let thread = thread::Builder::new().name(format!("worker {index}"));
        thread.stack_size(8 << 20).spawn(run).expect("the thread starts")
    };
    let threads = workers.into_iter().enumerate().map(start).collect();
    (shared, threads)
}
fn message(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string())).unwrap_or_default()
}
/// Threads that a worker starts belong to it.
fn index() -> usize {
    process::get(WORKER).and_then(|index| index.as_int()).expect("belongs to a worker") as usize
}
pub fn log(what: &str, value: Json) {
    let Some(shared) = SHARED.lock().clone() else { return };
    let helper = if IS_WORKER.get() { "" } else { "'" };
    shared.state.lock().log.push(json!([index(), format!("{what}{helper}"), value]));
}
fn permit() {
    let shared = shared();
    if shared.free {
        return;
    }
    let index = index();
    let mut progress = shared.state.lock();
    progress.workers[index] = State::Ready;
    shared.changed.notify_all();
    while progress.workers[index] == State::Ready && !progress.given_up {
        shared.changed.wait(&mut progress);
    }
    if progress.given_up {
        drop(progress);
        panic_any(Killed);
    }
}

pub fn error(text: &str) -> AshError {
    AshError::invalid_attribute("name", format!("{text} failed"))
}

// ----------------------------------------------------------------------------------- Operations

pub fn is(op: &Json, name: &str) -> bool {
    op["op"] == name
}
/// Runs operations until one of them ends the function that they are in.
pub fn run(ops: &Json) -> ash::Result<()> {
    ops.as_array().into_iter().flatten().try_for_each(step)
}
fn step(op: &Json) -> ash::Result<()> {
    let name = op["op"].as_str().expect("an operation");
    match name {
        // They only say how a hook ends
        "notify" | "rescue" | "set_result" => return Ok(()),
        "log" => log("log", op["text"].clone()),
        "sleep" => {
            permit();
            thread::sleep(Duration::from_millis(op["ms"].as_u64().unwrap()));
        }
        "pause" => permit(),
        "fail" => {
            permit();
            return Err(error(op["text"].as_str().unwrap_or("hook")));
        }
        "raise" => {
            permit();
            panic!("boom");
        }
        "kill" => {
            permit();
            panic_any(Killed);
        }
        "rollback" => {
            permit();
            return Err(data_layer::rollback(resource_of(op), error("rollback")));
        }
        "try" => match catch_unwind(AssertUnwindSafe(|| run(&op["body"]))) {
            Ok(Ok(())) => log("try", "ok".into()),
            Ok(Err(error)) if is_rolled_back() => return Err(error),
            Ok(Err(error)) => log("try", encode::error(&error).into()),
            Err(panic) if panic.is::<Killed>() => resume_unwind(panic),
            Err(panic) => log("try", message(&*panic).into()),
        },
        _ => {
            if name != "transact" {
                permit();
            }
            let outcome = perform(name, op);
            let failed = outcome.error();
            if let Some(error) = failed.clone()
                && is_rolled_back()
            {
                return Err(error);
            }
            log(name, outcome.describe());
            outcome.remember();
            if let Some(error) = failed.filter(|_| op["must"] == true && outcome.is_failure()) {
                return Err(error);
            }
        }
    }
    Ok(())
}

enum Outcome {
    Value(ash::Result<Json>),
    Record(ash::Result<Option<Record>>),
    Records(ash::Result<Vec<Record>>),
    WithNotifications(ash::Result<(String, Vec<String>)>),
    Bulk(Box<BulkResult>),
}
impl Outcome {
    fn error(&self) -> Option<AshError> {
        match self {
            Outcome::Value(result) => result.as_ref().err().cloned(),
            Outcome::Record(result) => result.as_ref().err().cloned(),
            Outcome::Records(result) => result.as_ref().err().cloned(),
            Outcome::WithNotifications(result) => result.as_ref().err().cloned(),
            Outcome::Bulk(result) => result.errors.as_ref()?.first().cloned(),
        }
    }
    fn is_failure(&self) -> bool {
        !matches!(self, Outcome::Bulk(result) if result.status != BulkStatus::Error)
    }
    fn describe(&self) -> Json {
        match self {
            Outcome::Value(result) => encode::result(result, Json::clone),
            Outcome::Record(result) => encode::result(result, |record| match record {
                Some(record) => encode::record(record),
                None => "nil".into(),
            }),
            Outcome::Records(result) => encode::result(result, |r| encode::records(r)),
            Outcome::WithNotifications(result) => {
                encode::result(result, |(value, sent)| json!([value, sent]))
            }
            Outcome::Bulk(result) => encode::bulk(result),
        }
    }
    fn remember(&self) {
        match self {
            Outcome::Record(Ok(Some(record))) => remember(record),
            Outcome::Records(Ok(records)) => records.iter().for_each(remember),
            Outcome::Bulk(result) => result.records.iter().flatten().for_each(remember),
            _ => {}
        }
    }
}
fn remember(record: &Record) {
    let key = (encode::name(record.resource), record.value("id").as_int().unwrap_or(0) as i64);
    RECORDS.with_borrow_mut(|records| records.insert(key, record.clone()));
}
/// The record as this thread saw it last, or as it was at the beginning. The original writes all of it
/// when it updates a record in Mnesia, so there it is read again.
fn record(op: &Json) -> ash::Result<Record> {
    if is_mnesia(op) {
        let records = ash::read(Query::new(resource_of(op)), ())?;
        records.into_records().iter().for_each(remember);
    }
    let id = op["id"].as_i64().unwrap();
    let key = (op["r"].as_str().unwrap().to_owned(), id);
    Ok(RECORDS.with_borrow(|records| records.get(&key).cloned()).unwrap_or_else(|| {
        let mut record = Record::new(resource_of(op)).with("id", id);
        record.state = RecordState::Loaded;
        record.with("name", Value::Nil).with("n", 0).with("version", 1).with("ref", Value::Nil)
    }))
}

fn resource_of(op: &Json) -> Resource {
    resource(op["r"].as_str().expect("a resource"))
}
fn action(op: &Json, default: &str) -> Atom {
    Atom::new(op["action"].as_str().unwrap_or(default))
}
fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Nil,
        Json::Bool(value) => (*value).into(),
        Json::Number(number) => number.as_i64().unwrap().into(),
        Json::String(text) => text.as_str().into(),
        Json::Array(items) => items.iter().map(value).collect::<Vec<_>>().into(),
        Json::Object(_) => panic!("no input has maps"),
    }
}
fn input(json: &Json) -> Map {
    let fields = json.as_object().into_iter().flatten();
    fields.map(|(name, json)| (Value::atom(name.as_str()), value(json))).collect()
}
fn options(op: &Json) -> Opts {
    let mut opts = Opts::new();
    let names = |json: &Json| -> Vec<Atom> {
        json.as_array().unwrap().iter().map(|name| Atom::new(name.as_str().unwrap())).collect()
    };
    for (name, json) in op["opts"].as_object().into_iter().flatten() {
        let flag = json.as_bool();
        opts = match name.as_str() {
            "timeout" => opts.timeout(json.as_u64().unwrap()),
            "domain" => opts.domain(Hasty::domain()),
            "return_notifications?" => opts.return_notifications(flag.unwrap()),
            "return_records?" => opts.return_records(flag.unwrap()),
            "stop_on_error?" => opts.stop_on_error(flag.unwrap()),
            "rollback_on_error?" => opts.rollback_on_error(flag.unwrap()),
            "batch_size" => opts.batch_size(json.as_u64().unwrap() as usize),
            "upsert?" => opts.upsert(flag.unwrap()),
            "upsert_identity" => opts.upsert_identity(json.as_str().unwrap()),
            "upsert_fields" => opts.upsert_fields(UpsertFields::Fields(names(json))),
            "transaction" => opts.transaction(match json.as_str() {
                Some("all") => BulkTransaction::All,
                Some("batch") => BulkTransaction::Batch,
                _ => BulkTransaction::None,
            }),
            "strategy" => {
                let strategy = |name: &Json| match name.as_str().unwrap() {
                    "atomic" => BulkStrategy::Atomic,
                    "atomic_batches" => BulkStrategy::AtomicBatches,
                    _ => BulkStrategy::Stream,
                };
                let strategies: Vec<_> = json.as_array().unwrap().iter().map(strategy).collect();
                opts.strategy(&strategies)
            }
            "rollback" => opts,
            other => panic!("unknown option {other}"),
        };
    }
    if op["hooks"].is_object() {
        opts = opts.context(map! { program: op["path"].as_str().unwrap() });
    }
    opts
}
fn query(op: &Json) -> Query {
    let query = Query::new(resource_of(op));
    match &op["ids"] {
        Json::Null => query,
        // Otherwise it would only lock these records, and not the whole table
        ids if is_mnesia(op) => query.filter(expr!(id in ^value(ids) or version == -1)),
        ids => query.filter(expr!(id in ^value(ids))),
    }
}
fn is_mnesia(op: &Json) -> bool {
    op["r"] == "Vault" || op["r"] == "Item"
}
fn perform(name: &str, op: &Json) -> Outcome {
    if name == "transact" {
        return transact(op);
    }
    let resource = resource_of(op);
    let mut opts = options(op);
    match name {
        "read" => {
            let build = Opts { context: opts.context.take(), domain: opts.domain, ..Opts::new() };
            let query = query(op).sort("id");
            let query = query.for_read(action(op, "read"), input(&op["input"]), build);
            Outcome::Records(ash::read(query, opts).map(Results::into_records))
        }
        "get" => Outcome::Record(ash::get_optional(resource, op["id"].as_i64().unwrap(), ())),
        "create" => {
            let opts = opts.action(action(op, "create"));
            Outcome::Record(ash::create_input(resource, input(&op["input"]), opts).map(Some))
        }
        "update" => {
            let opts = opts.action(action(op, "update"));
            let update = |record| ash::update_input(&record, input(&op["input"]), opts);
            Outcome::Record(record(op).and_then(update).map(Some))
        }
        "destroy" => {
            let build = Opts { context: opts.context.take(), domain: opts.domain, ..Opts::new() };
            let (action, input) = (action(op, "destroy"), input(&op["input"]));
            let destroy = |record| {
                let changeset = Changeset::for_destroy(record, action, input, build);
                ash::destroy(changeset.timeout(op["changeset_timeout"].as_u64()), opts)
            };
            Outcome::Value(record(op).and_then(destroy).map(|_| "ok".into()))
        }
        "run" => {
            let build = Opts { context: opts.context.take(), domain: opts.domain, ..Opts::new() };
            let input = input(&op["input"]);
            let input = ActionInput::for_action(resource, action(op, "act_run"), input, build);
            let result = ash::run_action(input, opts);
            Outcome::Value(result.map(|value| value.to_string().into()))
        }
        "bulk_create" => {
            let inputs: Vec<Map> = op["inputs"].as_array().unwrap().iter().map(input).collect();
            let opts = opts.return_errors(true).notify(true);
            Outcome::Bulk(Box::new(ash::bulk_create(inputs, resource, action(op, "create"), opts)))
        }
        "bulk_update" => {
            let opts = opts.return_errors(true).notify(true);
            let (action, input) = (action(op, "update"), input(&op["input"]));
            Outcome::Bulk(Box::new(ash::bulk_update(query(op), action, input, opts)))
        }
        "bulk_destroy" => {
            let opts = opts.return_errors(true).notify(true);
            let (action, input) = (action(op, "destroy"), input(&op["input"]));
            Outcome::Bulk(Box::new(ash::bulk_destroy(query(op), action, input, opts)))
        }
        "stop" => Outcome::Value(Ets::stop_tenant(resource, None, None).map(|()| "ok".into())),
        other => panic!("unknown operation {other}"),
    }
}
fn transact(op: &Json) -> Outcome {
    permit();
    let resources: Vec<Resource> =
        op["rs"].as_array().unwrap().iter().map(|name| resource(name.as_str().unwrap())).collect();
    let body = || {
        let result = run(&op["body"]);
        if result.is_ok() || !is_rolled_back() {
            permit();
        }
        result
    };
    if op["api"] == "data_layer" {
        let timeout = op["opts"]["timeout"].as_u64();
        let rollback = op["opts"]["rollback"] == true;
        let reason = TransactionReason::custom();
        let result =
            data_layer::transaction_with(&resources, timeout, &reason, Some(rollback), body);
        return Outcome::Value(result.map(|()| ":done".into()));
    }
    let opts = options(op);
    let returned = Opts::is_true(opts.return_notifications);
    match ash::transact_with(&resources, opts, body) {
        Ok(((), sent)) if returned => {
            let sent = sent.iter().map(encode::notification).collect();
            Outcome::WithNotifications(Ok((":done".into(), sent)))
        }
        result => Outcome::Value(result.map(|_| ":done".into())),
    }
}
