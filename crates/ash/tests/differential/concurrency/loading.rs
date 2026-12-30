//! Loading with helpers: calculations and relationships that are loaded at the same time, some of which
//! fail, panic or take a while. `tools/differential/concurrency/loading.exs` has the same resources, makes the
//! requests, and records what they return and who was asked for what.
//!
//! When several things fail, the first one to do so wins.

use super::encode;
use super::schedules::{lines, silence_panics};
use super::worker::{Json, alone};
use ash::data_layer::ets::Ets;
use ash::load::LoadItem;
use ash::page::Results;
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::resource::manual::{ManualRelationship, ManualRelationshipContext, RelatedRecords};
use ash::tracer::{SpanType, Tracer, TracerRef};
use ash::{CalculationContext, LoadStatement};
use parking_lot::Mutex;
use serde_json::json;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

/// What the current request wants to happen, and what happened.
static SPEC: Mutex<Json> = Mutex::new(Json::Null);
static LOG: Mutex<Vec<Json>> = Mutex::new(vec![]);
fn log(entry: Json) {
    LOG.lock().push(entry);
}

struct Spans;
thread_local! {
    static SPANS: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
impl Tracer for Spans {
    fn start_span(&self, type_: &SpanType, name: &str) {
        SPANS.with_borrow_mut(|spans| {
            if matches!(type_, SpanType::Action | SpanType::Calculate) {
                log(json!(["span", name, spans.last()]));
            }
            spans.push(name.into());
        });
    }
    fn stop_span(&self) {
        SPANS.with_borrow_mut(|spans| spans.pop().expect("a span is open"));
    }
    fn get_span_context(&self) -> Value {
        SPANS.with_borrow(|spans| spans.last().map_or(Value::Nil, |name| name.as_str().into()))
    }
    fn set_span_context(&self, context: Value) {
        SPANS.set(context.as_str().map(str::to_owned).into_iter().collect());
    }
}

/// Does what the request says when it is asked for a value.
fn act(name: &str, records: &[Record], actor: Option<&Value>, context: &Map) -> ash::Result<()> {
    struct End<'a>(&'a str);
    impl Drop for End<'_> {
        fn drop(&mut self) {
            log(json!(["end", self.0]));
        }
    }
    let mut ids: Vec<i64> = records.iter().map(|record| integer(record, "id")).collect();
    ids.sort();
    let actor = actor.map(Value::to_string);
    let flag = context.get_atom("flag").and_then(Value::as_int).map(|flag| flag as i64);
    log(json!(["begin", name, ids, actor, flag]));
    let _end = End(name);
    let spec = SPEC.lock()[name].clone();
    match spec.as_str() {
        Some("fail") => Err(AshError::invalid_attribute(name, "failed")),
        Some(_) => panic!("boom {name}"),
        None => {
            std::thread::sleep(Duration::from_millis(spec.as_u64().unwrap_or(0)));
            Ok(())
        }
    }
}
fn integer(record: &Record, name: &str) -> i64 {
    let value = record.value(name);
    value.as_int().unwrap_or_else(|| panic!("{name} is {value:?}")) as i64
}

struct Probe {
    name: &'static str,
    add: i64,
    load: fn() -> LoadStatement,
    adds: fn(&Record) -> i64,
    reads: bool,
}
impl Probe {
    fn new(name: &'static str, add: i64) -> Self {
        Probe { name, add, load: || load![value], adds: |_| 0, reads: false }
    }
}
fn c3() -> Probe {
    Probe { load: || load![value, c1], adds: |record| integer(record, "c1"), ..Probe::new("c3", 0) }
}
fn c4() -> Probe {
    let adds = |record: &Record| {
        let children = record.related_list("children");
        integer(record, "c2") + children.iter().map(|child| integer(child, "c2")).sum::<i64>()
    };
    Probe { load: || load![value, c2, children: [c2]], adds, ..Probe::new("c4", 0) }
}
fn c5() -> Probe {
    let adds = |record: &Record| {
        integer(record, "e1") + record.related("parent").map_or(0, |parent| integer(parent, "c1"))
    };
    Probe { load: || load![value, e1, parent: [c1]], adds, ..Probe::new("c5", 0) }
}
impl Calculation for Probe {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        (self.load)()
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        let base = &context.base;
        act(self.name, records, base.actor.as_ref(), &base.source_context)?;
        if self.reads {
            // Another read inside of a calculation
            let query = Query::new(Node).sort("id").load(load![c2]);
            let nodes = ash::read(query, base.to_opts())?.into_records();
            let sum: i64 = nodes.iter().map(|node| integer(node, "c2")).sum();
            return Ok(Some(records.iter().map(|r| (integer(r, "id") + sum).into()).collect()));
        }
        let value = |r: &Record| (integer(r, "value") + self.add + (self.adds)(r)).into();
        Ok(Some(records.iter().map(value).collect()))
    }
}

struct Manual;
impl ManualRelationship for Manual {
    fn load(
        &self,
        records: &[Record],
        context: &ManualRelationshipContext,
    ) -> ash::Result<RelatedRecords> {
        act("manual", records, context.actor.as_ref(), &context.query.context)?;
        let nodes = ash::read(Query::new(context.query.resource).sort("id"), ())?.into_records();
        let related = records.iter().map(|record| {
            let is_related = |node: &&Record| integer(node, "id") % 2 == integer(record, "id") % 2;
            nodes.iter().filter(is_related).cloned().collect::<Vec<_>>()
        });
        Ok(related.collect::<Vec<_>>().into())
    }
}
fn prepare(query: Query, context: &Context) -> Query {
    let actor = context.actor.clone();
    query.before_action(move |query| match act("probed", &[], actor.as_ref(), &query.context) {
        Ok(()) => query,
        Err(error) => query.add_error(error),
    })
}

macro_rules! node {
    ($name:ident, $text:literal, { $($ets:tt)* }) => {
        resource! {
            $name, domain: Loading, data_layer: Ets, name: $text;
            ets { $($ets)* }
            attributes {
                attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true
                attribute :value, :integer, public?: true
                attribute :parent_id, :integer, public?: true
            }
            actions {
                defaults [:read]
                read :probed { prepare prepare }
            }
            relationships {
                belongs_to :parent, $name, define_attribute?: false, public?: true
                has_many :children, $name, destination_attribute: :parent_id, public?: true, sort: [id: :asc]
                has_many :probed, $name, destination_attribute: :parent_id, read_action: :probed, public?: true, sort: [id: :asc]
                has_many :first_child, $name, destination_attribute: :parent_id, public?: true, sort: [id: :asc], limit: 1
                has_many :manual, $name { manual Manual  public? true }
            }
            calculations {
                calculate :c1, :integer, (Probe::new("c1", 1)), public?: true, async?: true
                calculate :c2, :integer, (Probe::new("c2", 2)), public?: true
                calculate :c3, :integer, (c3()), public?: true, async?: true
                calculate :c4, :integer, (c4()), public?: true
                calculate :c5, :integer, (c5()), public?: true, async?: true
                calculate :c6, :integer, (Probe { reads: true, ..Probe::new("c6", 0) }), public?: true
                calculate :e1, :integer, expr(value * 2), public?: true
            }
        }
    };
}
node!(Node, "Loading.Node", { transaction_group :loading });
node!(Other, "Loading.Other", {});
node!(Private, "Loading.Private", { private? true });
domain! { Loading, name: "Loading.Domain"; resources { allow_unregistered? true } }

fn seed(resource: Resource) {
    Ets::stop_tenant(resource, None, None).unwrap();
    for (id, value, parent) in
        [(1, 10, None), (2, 20, Some(1)), (3, 30, Some(1)), (4, 40, Some(2)), (5, 50, Some(9))]
    {
        ash::seed::seed(resource, map! { id: id, value: value, parent_id: parent }, ()).unwrap();
    }
}
fn statement(load: &Json) -> LoadStatement {
    let mut statement = LoadStatement::new();
    for item in load.as_array().unwrap() {
        match item.as_str() {
            Some(name) => statement.push(LoadItem::field(name)),
            None => {
                let path = [Atom::new(item[0].as_str().unwrap())];
                statement.extend(LoadStatement::at_path(&path, self::statement(&item[1])))
            }
        };
    }
    statement
}
fn record(record: &Record) -> Json {
    let names = [
        "id",
        "value",
        "parent_id",
        "c1",
        "c2",
        "c3",
        "c4",
        "c5",
        "c6",
        "e1",
        "parent",
        "children",
        "probed",
        "first_child",
        "manual",
    ];
    let fields = names.into_iter().filter_map(|name| {
        Some((
            name.to_owned(),
            match record.value(name) {
                Value::NotLoaded(_) => return None,
                Value::Nil => Json::Null,
                Value::Record(related) => self::record(&related),
                Value::List(_) => record.related_list(name).iter().map(self::record).collect(),
                value => json!(value.as_int().unwrap() as i64),
            },
        ))
    });
    fields.collect::<serde_json::Map<_, _>>().into()
}

fn run(request: &Json) -> Json {
    let resource = match request["resource"].as_str().unwrap() {
        "Node" => Node::resource(),
        "Other" => Other::resource(),
        _ => Private::resource(),
    };
    seed(resource);
    seed(Node::resource());
    *SPEC.lock() = request["spec"].clone();
    let query = || Query::new(resource).sort("id");
    let load = statement(&request["load"]);
    let mut opts = opts! { actor: "ada", context: map! { flag: 7 } };
    opts.tracer = vec![TracerRef::new(Spans)];
    let call = || match request["how"].as_str().unwrap() {
        "read" => {
            let mut opts = opts.clone();
            opts.max_concurrency = request["limit"].as_u64().map(|limit| limit as usize);
            ash::read(query().load(load.clone()), opts).map(Results::into_records)
        }
        "load" => {
            let records = ash::read(query(), ())?.into_records();
            ash::load(records, load.clone(), opts.clone())
        }
        _ => {
            let first = ash::read(query().limit(1), ())?.into_records().remove(0);
            ash::load(first, load.clone(), opts.clone()).map(|record| vec![record])
        }
    };
    let in_transaction = request["transaction"] == true;
    let run = || if in_transaction { ash::transact(&[resource], call) } else { call() };
    LOG.lock().clear();
    let result = catch_unwind(AssertUnwindSafe(run));
    let mut log = std::mem::take(&mut *LOG.lock());
    let count = |what: &str| log.iter().filter(|entry| entry[0] == what).count();
    assert_eq!(count("begin"), count("end"), "a helper goes on after {request}");
    match result {
        Ok(Ok(records)) => {
            log.retain(|entry| entry[0] != "end");
            log.sort_by_key(sort_key);
            json!({ "ok": records.iter().map(record).collect::<Json>(), "log": log })
        }
        Ok(Err(error)) => json!({ "error": encode::error(&error) }),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned().unwrap_or_default();
            json!({ "error": format!("unknown | {text}") })
        }
    }
}
fn sort_key(entry: &Json) -> String {
    entry.to_string()
}
/// What the original recorded. Its process can crash with what it has started. When several things fail, the
/// first one can be any of them.
fn is_allowed(request: &Json, result: &Json) -> bool {
    let failing = |(name, what): (&String, &Json)| match what.as_str()? {
        "fail" => Some(format!("({name}) Invalid value provided for {name}: failed.")),
        _ => Some(format!("unknown | boom {name}")),
    };
    let failing: Vec<String> =
        request["spec"].as_object().into_iter().flatten().filter_map(failing).collect();
    let failed =
        result["error"].as_str().is_some_and(|text| failing.iter().any(|f| text.contains(f)));
    if failing.len() > 1 && failed && request["results"][0]["error"].is_string() {
        return true;
    }
    request["results"].as_array().unwrap().iter().any(|expected| {
        let mut expected = expected.clone();
        if let Some(Json::Array(log)) = expected.get_mut("log") {
            log.sort_by_key(sort_key);
        }
        expected == *result || expected["error"] == "exit" && result["error"].is_string()
    })
}

fn compare(path: &str) {
    crate::configure();
    silence_panics();
    let _alone = alone();
    let (mut count, mut differences) = (0, vec![]);
    for request in lines(path) {
        count += 1;
        // The first failure is another one every time
        let results: Vec<Json> = (0..3).map(|_| run(&request)).collect();
        if !results.iter().any(|result| is_allowed(&request, result)) {
            let expected = &request["results"][0];
            let mut asked = request.clone();
            asked.as_object_mut().unwrap().remove("results");
            // What only one of them did
            let of = |result: &Json| result["log"].as_array().cloned().unwrap_or_default();
            let without = |a: &Json, b: &Json| {
                let mut rest = of(b);
                let is_new = |entry: &Json| match rest.iter().position(|other| other == entry) {
                    Some(position) => {
                        rest.remove(position);
                        false
                    }
                    None => true,
                };
                Json::from(of(a).into_iter().filter(is_new).collect::<Vec<_>>())
            };
            let answer = |result: &Json| match &result["error"] {
                Json::Null => result["ok"].clone(),
                error => error.clone(),
            };
            let port = &results[0];
            differences.push(format!(
                "== {asked}\noriginal: {}\n          {}\nport:     {}\n          {}",
                if answer(expected) == answer(port) {
                    "(the same)".into()
                } else {
                    answer(expected)
                },
                without(expected, port),
                if answer(expected) == answer(port) { "(the same)".into() } else { answer(port) },
                without(port, expected),
            ));
        }
    }
    let shown = differences.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
    assert!(differences.is_empty(), "{} of {count} requests differ:\n{shown}", differences.len());
}

#[test]
fn helpers_load_the_same() {
    compare(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/differential/concurrency/loading.jsonl"));
}
#[test]
#[ignore = "needs a file with other requests"]
fn compare_loading() {
    compare(&std::env::var("REQUESTS").expect("set REQUESTS"));
}
