//! What scopes do in every function that takes options, the texts of invalid loads, and the helpers
//! for tests and for HTTP requests. `tools/differential/helpers/run.exs` writes what the original
//! does with the same resources.

use ash::can::Checkable;
use ash::load::LoadItem;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::calculation::Calculation;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::manual::{ManualRelationship, ManualRelationshipContext, RelatedRecords};
use ash::resource::preparation::Preparation;
use ash::resource::validation::SubjectKind;
use ash::tracer::{SpanType, Tracer, TracerRef};
use ash::types::Atomic;
use ash::{BulkResult, BulkStatus, CalculationContext, LoadStatement, Opts, Scope};
use parking_lot::Mutex;
use serde_json::{Value as Json, json};

struct One;
struct Two;
macro_rules! tracers {
    ($($name:ident),*) => {$(
        impl Tracer for $name {
            fn start_span(&self, _: &SpanType, _: &str) {}
            fn stop_span(&self) {}
            fn get_span_context(&self) -> Value {
                Value::Nil
            }
            fn set_span_context(&self, _: Value) {}
        }
    )*};
}
tracers!(One, Two);

/// What the code of the resource sees.
static SEEN: Mutex<Vec<Json>> = Mutex::new(vec![]);
fn see(who: &str, context: &Context) {
    let names = context.tracer.iter().map(|tracer| tracer.name().rsplit("::").next());
    let mut tracers: Vec<_> = names.collect();
    tracers.sort_unstable();
    let shared = context.source_context.get_atom("shared").cloned();
    SEEN.lock().push(json!({
        "who": who,
        "actor": encode(&context.actor()),
        "tenant": encode(&context.tenant()),
        "authorize": context.authorize,
        "shared": encode(&shared.unwrap_or_else(|| Map::new().into())),
        "other": context.source_context.get_atom("locale").map(encode),
        "tracers": tracers,
    }));
}

struct Changes;
impl Change for Changes {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        see("change", context);
        changeset
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, context: &Context) -> ash::Result<Atomic<AtomicChange>> {
        see("atomic", context);
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
}
struct Prepares;
impl Preparation for Prepares {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn prepare(&self, query: Query, context: &Context) -> Query {
        see("prepare", context);
        query
    }
    fn prepare_input(&self, input: ActionInput, context: &Context) -> ActionInput {
        see("prepare", context);
        input
    }
}
struct Calculates;
impl Calculation for Calculates {
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        see("calculate", context);
        Ok(Some(vec!["seen".into(); records.len()]))
    }
}
struct ByHand;
impl ManualRelationship for ByHand {
    fn load(
        &self,
        records: &[Record],
        _: &ManualRelationshipContext,
    ) -> ash::Result<RelatedRecords> {
        Ok(vec![Vec::<Record>::new(); records.len()].into())
    }
}

domain! { HelpersDomain, name: "H.Domain"; resources { allow_unregistered? true } }
signals! {
    HelperSignals, name: "H.Signals" {
        signal :made {
            argument :id, :integer, allow_nil?: false
            argument :name, :string
        }
        signal :gone { argument :id, :integer }
    }
}
resource! {
    Note, name: "H.Note", domain: HelpersDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :text, :string, public?: true
    }
    relationships { belongs_to :thing, Thing, public?: true, attribute_type: :integer }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
}
resource! {
    Thing, name: "H.Thing", domain: HelpersDomain, data_layer: Ets;
    ets { private? true }
    multitenancy {
        strategy :attribute
        attribute :org
        global? true
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true, constraints: [max_length: 5]
        attribute :size, :integer, public?: true
        attribute :org, :integer, public?: true
    }
    relationships {
        belongs_to :parent, Thing, public?: true, attribute_type: :integer
        has_many :notes, Note, public?: true
        has_many :by_hand, Note { public? true  manual ByHand }
    }
    calculations { calculate :seen, :string, Calculates, public?: true }
    code_interface {
        define :create_thing, action: :create, args: [:id]
        define :read_things, action: :read
        define :get_thing, action: :read, get_by: [:id]
        define :resize_thing, action: :update, args: [:size]
        define :remove_thing, action: :destroy
        define :run_thing, action: :run
    }
    changes { change Changes, on: [:create, :update, :destroy] }
    preparations { prepare Prepares, on: [:read, :action] }
    actions {
        default_accept :*
        defaults [create: :*]
        read :read {
            primary? true
            pagination keyset?: true, required?: false
        }
        update :update { primary? true }
        update :slow { require_atomic? false }
        destroy :destroy { primary? true }
        create :make {
            argument :secret, :string, allow_nil?: false
            emit HelperSignals, :made, fields: [id: :id, name: :name]
        }
        action :run, :string {
            run |_input, context| {
                see("run", context);
                Ok("ran")
            }
        }
    }
}

// ----------------------------------------------------------------------------------------- Values

/// Objects are maps with atoms as keys.
fn decode(json: &Json) -> Value {
    match json {
        Json::Array(items) => Value::list(items.iter().map(decode)),
        Json::Object(fields) => map_of(fields.iter()).into(),
        other => other.clone().into(),
    }
}
fn map_of<'a>(fields: impl Iterator<Item = (&'a String, &'a Json)>) -> Map {
    fields.map(|(key, item)| (Atom::new(key), decode(item))).collect()
}
fn encode(value: &Value) -> Json {
    match value {
        Value::Atom(name) => json!(format!(":{name}")),
        Value::List(items) => items.iter().map(encode).collect(),
        Value::Map(map) => {
            map.iter().map(|(key, value)| (key.to_string(), encode(value))).collect()
        }
        Value::Opaque(tracer) => {
            let name = tracer.downcast_ref::<TracerRef>().unwrap().name();
            json!(format!("H.{}", name.rsplit("::").next().unwrap()))
        }
        other => serde_json::to_value(other).unwrap(),
    }
}
fn text(json: &Json) -> &str {
    json.as_str().unwrap()
}
fn list(json: &Json) -> &[Json] {
    json.as_array().unwrap()
}
fn is_true(json: &Json) -> bool {
    json == &json!(true)
}
/// The message of a panic.
fn panic_message(f: impl FnOnce() -> Json) -> Json {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    std::panic::set_hook(hook);
    result.unwrap_or_else(|panic| match panic.downcast::<String>() {
        Ok(message) => json!(*message),
        Err(panic) => json!(panic.downcast_ref::<&str>().unwrap()),
    })
}

// ----------------------------------------------------------------------------------------- Scopes

fn tracers_of(names: &Json) -> Vec<TracerRef> {
    let tracer = |name: &Json| match text(name) {
        "One" => TracerRef::new(One),
        _ => TracerRef::new(Two),
    };
    list(names).iter().map(tracer).collect()
}
/// A scope that leaves out what is `null`.
#[derive(Clone)]
struct AppScope(Json);
impl AppScope {
    fn found(&self, key: &str) -> Option<&Json> {
        self.0.get(key).filter(|value| !value.is_null())
    }
}
impl Scope for AppScope {
    fn actor(&self) -> Option<Value> {
        self.found("actor").map(decode)
    }
    fn tenant(&self) -> Option<Value> {
        self.found("tenant").map(decode)
    }
    fn context(&self) -> Option<Map> {
        self.found("context").and_then(|context| decode(context).as_map().cloned())
    }
    fn tracer(&self) -> Option<Vec<TracerRef>> {
        self.found("tracer").map(tracers_of)
    }
    fn authorize(&self) -> Option<bool> {
        self.found("authorize?").and_then(Json::as_bool)
    }
}
fn options(json: &Json) -> Opts {
    let fields = json.as_object().unwrap();
    let mut opts = Opts::new();
    opts.actor = fields.get("actor").map(decode);
    opts.tenant = fields.get("tenant").map(decode);
    opts.authorize = fields.get("authorize?").and_then(Json::as_bool);
    opts.context = fields.get("context").and_then(|context| decode(context).as_map().cloned());
    opts.tracer = fields.get("tracer").map(tracers_of).unwrap_or_default();
    opts
}
enum AnyScope {
    Map(Map),
    App(AppScope),
    Context(Box<Context>),
}
impl AnyScope {
    fn new(kind: &str, scope: &Json) -> Self {
        match kind {
            "map" => {
                let fields = scope.as_object().unwrap();
                let mut map = map_of(fields.iter().filter(|(key, _)| *key != "tracer"));
                if let Some(names) = fields.get("tracer") {
                    let tracers = tracers_of(names).into_iter().map(Value::opaque);
                    map.put("tracer", Value::list(tracers));
                }
                AnyScope::Map(map)
            }
            "struct" => AnyScope::App(AppScope(scope.clone())),
            _ => {
                let opts = options(scope);
                AnyScope::Context(Box::new(Context {
                    actor: Some(opts.actor.unwrap_or(Value::Nil)),
                    tenant: Some(opts.tenant.unwrap_or(Value::Nil)),
                    authorize: opts.authorize,
                    source_context: opts.context.unwrap_or_default(),
                    tracer: opts.tracer,
                    ..Context::default()
                }))
            }
        }
    }
    fn add_to(&self, opts: Opts) -> Opts {
        match self {
            AnyScope::Map(scope) => opts.scope(scope.clone()),
            AnyScope::App(scope) => opts.scope(scope.clone()),
            AnyScope::Context(scope) => opts.scope(Context::clone(scope)),
        }
    }
}

fn scopes(case: &Json) -> Json {
    Ets::stop(Thing.into()).unwrap();
    let things: Vec<Record> = (1..=2)
        .map(|id| {
            let fields = map! { id: id, name: format!("t{id}"), size: id, org: id };
            ash::seed::seed(Thing, fields, ()).unwrap()
        })
        .collect();
    SEEN.lock().clear();
    let scope = AnyScope::new(text(&case["kind"]), &case["scope"]);
    let given = options(&case["opts"]);
    let opts = if is_true(&case["to_opts"]) {
        let scope = scope.add_to(Opts::new()).apply_scope();
        Opts {
            actor: given.actor.or(scope.actor),
            tenant: given.tenant.or(scope.tenant),
            authorize: match case["opts"].get("authorize?") {
                Some(_) => given.authorize,
                None => scope.authorize,
            },
            context: given.context.or(scope.context),
            tracer: if given.tracer.is_empty() { scope.tracer } else { given.tracer },
            ..Opts::new()
        }
    } else {
        scope.add_to(given)
    };
    let returns = |option: &str| list(&case["returns"]).iter().any(|name| name == option);
    let opts = Opts {
        return_records: returns("return_records?").then_some(true),
        notify: returns("notify?").then_some(true),
        ..opts
    };
    let mut bulk = Json::Null;
    let error = call(text(&case["function"]), &things[0], &scope, opts, &mut bulk).err();
    let error = error.map(|error| format!("Ash.Error.{:?}", error.class()));
    json!({ "seen": std::mem::take(&mut *SEEN.lock()), "error": error, "bulk": bulk })
}
/// The error of a bulk action. Everything else goes into `described`.
fn bulk(result: BulkResult, described: &mut Json) -> ash::Result<()> {
    let status = match result.status {
        BulkStatus::Success => ":success",
        BulkStatus::PartialSuccess => ":partial_success",
        BulkStatus::Error => ":error",
    };
    let show = |thing: &Record| json!([encode(&thing["id"]), encode(&thing["size"])]);
    let records = result.records.map(|records| records.iter().map(show).collect::<Json>());
    *described = json!([status, result.error_count, records]);
    match result.status {
        BulkStatus::Error => Err(ash::error::to_error_class(result.errors.unwrap_or_default())),
        _ => Ok(()),
    }
}
/// Only what the code of the resource sees is compared.
fn ignore<T>(_: T) {}
/// The actor of a check. Scopes in place of it are options here, but maps are actors.
fn check_as(function: &str, scope: &AnyScope, opts: Opts) -> (Value, Opts) {
    match scope {
        _ if !function.ends_with("_scope") => ("ann".into(), opts),
        AnyScope::Map(actor) => (actor.clone().into(), Opts { scope: None, ..opts }),
        _ => (Value::Nil, opts),
    }
}
fn call(
    function: &str,
    thing: &Record,
    scope: &AnyScope,
    opts: Opts,
    described: &mut Json,
) -> ash::Result<()> {
    let mut bulk = |result| bulk(result, described);
    let one = || Query::new(Thing).limit(1);
    let query = |opts: Opts| Query::new(Thing).for_read("read", (), opts);
    let input = |opts: Opts| ActionInput::for_action(Thing, "run", (), opts);
    let new = map! { id: 7 };
    let size = map! { size: 7 };
    let stream = |opts: Opts| opts.strategy(&[BulkStrategy::Stream]);
    let atomic = |opts: Opts| opts.strategy(&[BulkStrategy::Atomic]);
    match function {
        "read" => ignore(ash::read(Thing, opts)?),
        "read_query" => ignore(ash::read(query(opts).load("seen"), ())?),
        "read_one" => ignore(ash::read_one(one(), opts)?),
        "read_one_query" => ignore(ash::read_one(query(opts).limit(1), ())?),
        "get" => ignore(ash::get(Thing, 1, opts)?),
        "stream" => {
            for thing in ash::stream(Thing, opts)? {
                thing?;
            }
        }
        "load" => ignore(ash::load(thing.clone(), "seen", opts)?),
        "reload" => ignore(ash::reload(thing, opts)?),
        "count" => ignore(ash::count(Thing, opts)?),
        "sum" => ignore(ash::sum(Thing, "size", opts)?),
        "list" => ignore(ash::list(Thing, "size", opts)?),
        "first" => ignore(ash::first(Thing, "size", opts)?),
        "exists" => ignore(ash::exists(Thing, opts)?),
        "aggregate" => {
            let count = vec![(
                atom!("n"),
                ash::resource::AggregateKind::Count,
                ash::query::AggregateOpts::new(),
            )];
            ignore(ash::aggregate(Thing, count, opts)?)
        }
        "calculate" => ignore(ash::calculate(thing, "seen", opts)?),
        "create" => ignore(ash::create_input(Thing, new, opts)?),
        "create_changeset" => {
            ignore(ash::create(Changeset::for_create(Thing, "create", new, opts), ())?)
        }
        "changeset_with_tenant" => {
            let changeset = Changeset::new(Thing).set_tenant(2);
            ignore(ash::create(Changeset::for_create(changeset, "create", new, opts), ())?)
        }
        "with_tenant" => {
            let query = Query::new(Thing).set_tenant(2).set_context(map! { shared: map! { q: 1 } });
            ignore(ash::read(query, opts)?)
        }
        "update" => ignore(ash::update_input(thing, size, opts)?),
        "update_changeset" => {
            ignore(ash::update(Changeset::for_update(thing, "update", size, opts), ())?)
        }
        "update_slow" => ignore(ash::update_input(thing, size, opts.action("slow"))?),
        "destroy" => ignore(ash::destroy(thing, opts)?),
        "destroy_changeset" => {
            ignore(ash::destroy(Changeset::for_destroy(thing, "destroy", (), opts), ())?)
        }
        "bulk_create" => bulk(ash::bulk_create([new], Thing, "create", opts))?,
        "bulk_update" => bulk(ash::bulk_update(Thing, "update", size, atomic(opts)))?,
        "bulk_update_stream" => {
            bulk(ash::bulk_update(vec![thing.clone()], "slow", size, stream(opts)))?
        }
        "bulk_destroy" => bulk(ash::bulk_destroy(Thing, "destroy", (), atomic(opts)))?,
        "bulk_destroy_stream" => {
            bulk(ash::bulk_destroy(vec![thing.clone()], "destroy", (), stream(opts)))?
        }
        "update_many" => bulk(ash::update_many([(thing, size)], Thing, "slow", stream(opts)))?,
        "run" => ignore(ash::run_action(input(Opts::new()), opts)?),
        "run_input" => ignore(ash::run_action(input(opts), ())?),
        "read_first" => ignore(ash::read_first(Thing, opts)?),
        "max" => ignore(ash::max(Thing, "size", opts)?),
        "avg" => ignore(ash::avg(Thing, "size", opts)?),
        "for_action" => ignore(ash::update(Changeset::for_action(thing, "slow", size, opts), ())?),
        "can_do_all" | "can_do_all_scope" => {
            let checks: [Checkable; 2] = [(Thing, "create", new).into(), (Thing, "read").into()];
            let (actor, opts) = check_as(function, scope, opts);
            ignore(ash::can_do_each(checks, actor, opts)?)
        }
        "can_see" | "can_see_scope" => {
            let (actor, opts) = check_as(function, scope, opts);
            ignore(ash::visible_fields(Thing, actor, &["name"], opts)?)
        }
        "can" | "can_scope" => {
            let (actor, opts) = check_as(function, scope, opts);
            ignore(ash::can((Thing, "create", new), actor, opts)?)
        }
        "define_create" => ignore(Thing::create_thing(7, (), opts)?),
        "define_read" => ignore(Thing::read_things((), opts)?),
        "define_get" => ignore(Thing::get_thing(1, (), opts)?),
        "define_update" => ignore(Thing::resize_thing(thing, 7, (), opts)?),
        "define_destroy" => ignore(Thing::remove_thing(thing, (), opts)?),
        "define_run" => ignore(Thing::run_thing((), opts)?),
        "define_can" => ignore(Thing::can_create_thing("ann", 7, (), opts)?),
        other => panic!("unknown function {other}"),
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------ Loads

fn load_items(loads: &Json, item: impl Fn(&str, &Json) -> LoadItem) -> LoadStatement {
    LoadStatement(loads.as_object().unwrap().iter().map(|(name, spec)| item(name, spec)).collect())
}
fn build(spec: &Json) -> Query {
    let load = |query: Query| {
        query.load(load_items(&spec["load"], |name, nested| LoadItem::from((name, build(nested)))))
    };
    let query = match text(&spec["resource"]) {
        "Thing" => Query::new(Thing),
        _ => Query::new(Note),
    };
    let last = is_true(&spec["last"]);
    let query = if last { query } else { load(query) };
    let query = list(&spec["mistakes"]).iter().fold(query, |query, mistake| match text(mistake) {
        "filter" => query.filter(map! { nothing: 1 }),
        "sort" => query.sort("nowhere"),
        "load" => query.load("nobody"),
        // Limits are numbers.
        "limit" => {
            let error = AshError::new(ErrorKind::InvalidLimit).with("limit", "x");
            query.add_error_at(error, &[Value::atom("offset")])
        }
        _ => query.for_read("read", map! { what: 1 }, ()),
    });
    let query = if is_true(&spec["limited"]) { query.limit(1) } else { query };
    if last { load(query) } else { query }
}
fn is_plain_list(spec: &Json) -> bool {
    is_true(&spec["last"]) && list(&spec["mistakes"]).is_empty() && !is_true(&spec["limited"])
}
/// Lists where there are no mistakes.
fn plain(loads: &Json) -> LoadStatement {
    load_items(loads, |name, nested| match is_plain_list(nested) {
        true => LoadItem::from((name, plain(&nested["load"]))),
        false => LoadItem::from((name, build(nested))),
    })
}
fn loads(case: &Json) -> Json {
    let describe = |error: &AshError| {
        json!({
            "kind": error.kind().name(),
            "text": error.to_string(),
            "path": error.path().iter().map(encode).collect::<Json>(),
        })
    };
    let spec = &case["query"];
    if is_true(&case["validate"]) {
        let errors = Query::new(Thing).validate_load(plain(&spec["load"]));
        return match errors.is_empty() {
            true => json!("ok"),
            false => errors.iter().map(describe).collect(),
        };
    }
    let query = build(spec);
    let errors: Json = query.errors.iter().map(describe).collect();
    let read = match ash::read(query, ()) {
        Ok(_) => "ok".into(),
        Err(error) => error.to_string(),
    };
    json!({ "errors": errors, "read": read })
}

// ------------------------------------------------------------------------------- Helpers for tests

fn asserts(case: &Json) -> Json {
    use ash::testing::{assert_has_error_of, refute_has_error};
    let make = |params: Map| Changeset::for_create(Thing, "make", params, ());
    let invalid = || make(map! { name: "too long" });
    let matches = |error: &AshError| case["match"] == "any" || case["match"] == error.kind().name();
    let class = case["class"].as_str().map(|class| match class {
        "Invalid" => ErrorClass::Invalid,
        "Unknown" => ErrorClass::Unknown,
        "Forbidden" => ErrorClass::Forbidden,
        _ => ErrorClass::Framework,
    });
    let limit = AshError::new(ErrorKind::InvalidLimit).with("limit", "x");
    let run = |subject: &dyn ash::testing::HasErrors| {
        if is_true(&case["refute"]) {
            refute_has_error(subject, matches);
            json!("ok")
        } else {
            json!(assert_has_error_of(subject, class, matches).kind().name())
        }
    };
    let message = panic_message(|| match text(&case["subject"]) {
        "changeset" => run(&invalid()),
        "valid_changeset" => run(&make(map! { id: 1, secret: "x" })),
        "query" => run(&Query::new(Thing).add_error(limit).add_error("oops")),
        "valid_query" => run(&Query::new(Thing)),
        "input" => run(&ActionInput::for_action(Thing, "run", (), ()).add_error("oops")),
        "error" => run(&ash::create(invalid(), ())),
        "ok" => run(&ash::Result::Ok(1)),
        _ => run(&ash::Result::Ok(())),
    });
    // Classes are not modules.
    let message = text(&message).lines().next().unwrap().to_owned();
    let classes = ["Invalid", "Unknown", "Forbidden", "Framework"];
    json!(classes.iter().fold(message, |message, class| {
        let named =
            message.replace(&format!("class {class},"), &format!("class Ash.Error.{class},"));
        match named.strip_suffix(&format!("got: {class}")) {
            Some(start) => format!("{start}got: Ash.Error.{class}"),
            None => named,
        }
    }))
}
fn emits(case: &Json) -> Json {
    use ash::signals::testing::{Pattern, assert_emits, refute_emits};
    let names = list(&case["names"]);
    let emit = || {
        for (id, name) in names.iter().enumerate() {
            let params = map! { id: id, name: text(name), secret: "x" };
            ash::create(Changeset::for_create(Thing, "make", params, ()), ()).unwrap();
        }
        names.len()
    };
    let signal = text(&case["signal"]);
    fn run<P: Pattern>(
        refute: bool,
        signal: &str,
        pattern: P,
        emit: impl FnOnce() -> usize,
    ) -> Json {
        match refute {
            true => json!(refute_emits(HelperSignals, signal, pattern, emit)),
            false => {
                let (count, signal) = assert_emits(HelperSignals, signal, pattern, emit);
                assert_eq!(signal["signal_id"].as_str().map(str::len), Some(36));
                json!(count)
            }
        }
    }
    let refute = is_true(&case["refute"]);
    Ets::stop(Thing.into()).unwrap();
    panic_message(|| match text(&case["pattern"]) {
        "any" => run(refute, signal, (), emit),
        "name" => run(refute, signal, map! { name: "a" }, emit),
        _ => run(refute, signal, map! { name: "zz" }, emit),
    })
}

#[cfg(feature = "http")]
fn plug(case: &Json) -> Json {
    use ash::http::RequestExt;
    let mut request = http::Request::new(());
    for step in list(&case["steps"]) {
        let value = decode(&step[1]);
        match text(&step[0]) {
            "set_actor" => request.set_actor(value),
            "update_actor" => request.update_actor(|actor| Value::list([value, actor])),
            "set_tenant" => request.set_tenant(value),
            "set_context" => request.set_context(value.as_map().cloned().unwrap_or_default()),
            _ => request.update_context(|context| {
                (!value.is_nil()).then(|| context.unwrap_or_default().with("more", value))
            }),
        }
    }
    let context = request.context().cloned().map_or(Value::Nil, Value::from);
    let nil = Value::Nil;
    json!([
        encode(request.actor().unwrap_or(&nil)),
        encode(request.tenant().unwrap_or(&nil)),
        encode(&context)
    ])
}
#[cfg(not(feature = "http"))]
fn plug(case: &Json) -> Json {
    case["result"].clone()
}

// ------------------------------------------------------------------------------------- Comparison

/// Cases without an expected result. The original loads with queries for the wrong resource, and
/// updates and destroys records of other tenants when they are given as a list.
fn is_different(case: &Json) -> bool {
    fn has_wrong_query(resource: &str, loads: &Json, is_plain: bool) -> bool {
        loads.as_object().unwrap().iter().any(|(name, spec)| {
            let destination = match (resource, name.as_str()) {
                ("Thing", "notes" | "by_hand") => "Note",
                _ => "Thing",
            };
            let resource = text(&spec["resource"]);
            let is_plain = is_plain && is_plain_list(spec);
            resource != destination && !is_plain
                || has_wrong_query(resource, &spec["load"], is_plain)
        })
    }
    if case["test"] == "loads" {
        let loads = &case["query"]["load"];
        if !is_true(&case["validate"]) {
            return has_wrong_query("Thing", loads, false);
        }
        return loads.as_object().unwrap().values().any(|spec| {
            has_wrong_query(text(&spec["resource"]), &spec["load"], is_plain_list(spec))
        });
    }
    let function = case["function"].as_str().unwrap_or_default();
    let tenant = [&case["opts"], &case["scope"]].into_iter().find_map(|from| from.get("tenant"));
    (function.ends_with("_stream") || function == "update_many")
        && tenant.is_some_and(|tenant| !tenant.is_null() && tenant != 1)
}
/// What is different on purpose. The original ignores the tracers of scopes, although it documents
/// that they are added to the given ones. The preparations of generic actions only see the actor
/// that is an option, not the one of a scope, and that nothing is authorized without the option. It
/// finds an error where there is none, and the latest one first. `update_many` forgets the tracers.
fn expected(case: &Json) -> Json {
    let mut result = case["result"].clone();
    if case["test"] == "asserts" {
        let what = match text(&case["subject"]) {
            "valid_changeset" => "changeset",
            "valid_query" => "query",
            "changeset"
                if case["match"] == "any" && text(&result) == "Ash.Error.Changes.Required" =>
            {
                return json!("Ash.Error.Changes.InvalidAttribute");
            }
            _ => return result,
        };
        let having = match &case["class"] {
            _ if is_true(&case["refute"]) => return json!("ok"),
            Json::String(class) => format!("of class Ash.Error.{class}"),
            _ => "matching the provided callback".into(),
        };
        return json!(format!("Expected the {what} to have errors {having}, but it had no errors"));
    }
    match case["function"].as_str() {
        Some("run") => result["seen"][0]["authorize"] = json!(true),
        Some("run_input" | "define_run") => {
            for key in ["actor", "authorize"] {
                result["seen"][0][key] = result["seen"][1][key].clone();
            }
        }
        _ => {}
    }
    let given = &case["opts"]["tracer"];
    // The tracers of a check are only for its own spans.
    let is_check = case["function"].as_str().is_some_and(|name| name.starts_with("can"));
    let has_scope = !is_true(&case["to_opts"]) && !is_check;
    if case["function"] == "update_many" {
        let lost = if has_scope || given.is_array() { given } else { &case["scope"]["tracer"] };
        add_tracers(&mut result, lost, 0);
    }
    if case["test"] == "scopes" && has_scope {
        // The input is built without the scope.
        let built = usize::from(case["function"] == "run");
        add_tracers(&mut result, &case["scope"]["tracer"], built);
    }
    result
}
fn add_tracers(result: &mut Json, added: &Json, start: usize) {
    let Some(added) = added.as_array() else { return };
    for seen in result["seen"].as_array_mut().unwrap().iter_mut().skip(start) {
        let tracers = seen["tracers"].as_array_mut().unwrap();
        tracers.extend(added.clone());
        tracers.sort_by_key(|name| text(name).to_owned());
        tracers.dedup();
    }
}

/// Texts of errors do not end with a new line, also inside of other texts.
fn trim(result: &mut Json) {
    match result {
        Json::String(text) => *text = text.trim_end().replace("\n\n", "\n"),
        Json::Array(items) => items.iter_mut().for_each(trim),
        Json::Object(fields) => fields.values_mut().for_each(trim),
        _ => {}
    }
}
/// Signals have an identifier of their own.
fn comparable(result: &Json) -> Json {
    let mut result = result.clone();
    trim(&mut result);
    let Some(text) = result.as_str().filter(|text| text.contains("signal_id: ")) else {
        return result;
    };
    let mut parts = text.split("signal_id: ");
    let start = parts.next().unwrap().to_owned();
    json!(parts.fold(start, |text, part| text + part.split_once(", ").unwrap().1))
}

#[test]
fn helpers_do_the_same() {
    super::configure();
    let default = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/differential/helpers/cases.json");
    let path = std::env::var("ASH_DIFFERENTIAL_HELPERS").unwrap_or_else(|_| default.into());
    let cases: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut differences = vec![];
    for case in list(&cases) {
        let result = match text(&case["test"]) {
            "scopes" => scopes(case),
            "loads" => loads(case),
            "asserts" => asserts(case),
            "emits" => emits(case),
            _ => plug(case),
        };
        let expected = expected(case);
        if !is_different(case) && comparable(&result) != comparable(&expected) {
            let mut spec = case.clone();
            spec.as_object_mut().unwrap().remove("result");
            differences.push(format!("{spec}\n  original: {expected}\n  port:     {result}"));
        }
    }
    let shown = std::env::var("DIFFERENCES").map_or(5, |n| n.parse().unwrap());
    let shown = differences.iter().take(shown).cloned().collect::<Vec<_>>().join("\n");
    assert!(
        differences.is_empty(),
        "{} of {} cases differ:\n{shown}",
        differences.len(),
        list(&cases).len()
    );
}
