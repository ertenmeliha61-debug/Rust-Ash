//! Random calls of actions that emit signals, with everything their listeners do.

use super::encode::{self, decode, encode, log, map, opts, params, take_log};
use super::{Differences, read, silence_panics};
use ash::action_input::InputPhase;
use ash::prelude::*;
use ash::resource::SignalListener;
use ash::resource::preparation::Preparation;
use ash::resource::validation::SubjectKind;
use ash::signals::testing::{Only, ReactOpts, react_to_signal};
use ash::signals::{self, Delivery, DeliveryContext, SignalsRef};
use ash::types::TypedStructDef;
use ash::value::StructValue;
use ash::{Map, SubjectRef, Value};
use serde_json::{Value as Json, json};
use std::sync::Arc;

domain! {
    SigDomain, name: "Sig.Domain";
    resources {
        resource Audit
        resource Guarded
        resource Order
        resource Receipt
        resource Stock
    }
}
signals! {
    Shop, name: "Sig.Shop" {
        signal :placed {
            description "An order was placed."
            argument :order, :string, allow_nil?: false
            argument :title, :ci_string
            argument :score, :integer, constraints: [max: 100]
            argument :tags, {:array, :string}, default: ["none"], constraints: [max_length: 3]
            argument :kind, :atom {
                allow_nil? false
                default :plain
                constraints [one_of: [:plain, :rush]]
            }
            argument :due, :date
        }
        signal :placing {
            phase :before_action
            argument :title, :string, allow_nil?: false
            argument :score, :integer
        }
        signal :done {
            phase :after_transaction
            argument :order, :string, allow_nil?: false
            argument :note, :string, constraints: [min_length: 2]
        }
        signal :changed {
            argument :order, :string, allow_nil?: false
            argument :title, :string
            argument :was, :string
            argument :by, :string
            argument :note, :string
        }
        signal :ignored {}
    }
}
signals! {
    Stocks, name: "Sig.Stocks" {
        signal :taken { argument :title, :string  argument :left, :integer }
        signal :checked { argument :title, :string }
        signal :unchecked { argument :title, :string }
    }
}

/// What a listener knows about the signal that it runs for.
fn context_of<'a>(subject: impl Into<SubjectRef<'a>>) -> Json {
    let subject = subject.into();
    let private = subject.private();
    let mut context = Map::new()
        .with("actor", private.actor.clone())
        .with("tenant", subject.tenant().cloned())
        .with("authorize?", private.authorize);
    for name in ["signal_path", "shared", "extra"] {
        if let Some(value) = subject.context().get_atom(name) {
            context.put(name, value.clone());
        }
    }
    encode(&context.into())
}

struct Queue {
    name: &'static str,
    run: bool,
}
impl Delivery for Queue {
    fn key(&self) -> Value {
        Value::tuple([Value::atom("Sig.Queue"), self.name.into(), self.run.into()])
    }
    fn deliver(
        &self,
        signals: &[StructValue],
        listeners: &[Arc<SignalListener>],
        context: &DeliveryContext,
    ) -> Result<()> {
        let names: Vec<String> = listeners.iter().map(|l| l.name.to_string()).collect();
        let described = map! {
            signal_module: context.signal_module.name(),
            signal: context.signal.name,
            resource: context.resource,
            action: context.action,
            actor: context.actor.clone(),
            tenant: context.tenant.clone(),
            "authorize?": context.authorize,
            source_context: context.source_context.clone(),
            signal_path: context.to_opts().context.unwrap()["signal_path"].clone(),
        };
        let described = encode(&described.into());
        log(json!(["deliver", self.name, encode(&signals.into()), names, described]));
        if !self.run {
            let bad = signals.iter().any(|s| s.get("title") == Some(&"undeliverable".into()));
            return if bad { Err("delivery failed".into()) } else { Ok(()) };
        }
        let (module, name) = (context.signal_module, context.signal.name);
        let through_json =
            |value: Value| Value::from(params(&json!({ "it": value.to_json() }))).field("it");
        let dumped = through_json(signals::dump(module, name, signals)?.into());
        let signals = signals::load(module, name, dumped.wrap_list())?;
        let path = through_json(signals::dump_signal_path(&context.signal_path));
        let context =
            DeliveryContext { signal_path: signals::load_signal_path(&path), ..context.clone() };
        listeners.iter().try_for_each(|l| signals::run_listener(l, &signals, context.to_opts()))
    }
}

/// Emits what the context of the action says, during the phase that it says.
fn emit_dynamically<'a>(subject: impl Into<SubjectRef<'a>>, phase: &str) -> Result<()> {
    let subject = subject.into();
    let emits = subject.context().get_atom("emits").cloned().unwrap_or_default();
    for emit in emits.wrap_list() {
        if emit.field("phase") != Value::atom(phase) {
            continue;
        }
        let mut opts = Opts::new();
        let given = emit.field("opts");
        let given = given.as_map().unwrap();
        for (name, value) in given {
            opts = match name.as_text().unwrap() {
                "actor" => opts.actor(value.clone()),
                "tenant" => opts.tenant(value.clone()),
                "authorize?" => opts.authorize(value == &true.into()),
                "context" => opts.context(value.as_map().unwrap()),
                "scope" => opts.scope(value.as_map().unwrap().clone()),
                other => panic!("unknown option {other}"),
            };
        }
        let signal = emit.field("signal");
        let signal = Atom::new(signal.as_text().unwrap());
        let payloads = emit.field("payloads").wrap_list();
        let mut payloads: Vec<Map> =
            payloads.iter().map(|payload| payload.as_map().unwrap().clone()).collect();
        let result = match payloads.len() {
            1 => signals::emit(subject, module(&signal), signal, payloads.remove(0), opts),
            _ => signals::emit_many(subject, module(&signal), signal, payloads, opts),
        };
        if let Err(error) = &result
            && let text = error.message_text()
            && ["Action `", "Signal `", "Sig."].iter().any(|start| text.starts_with(start))
        {
            log(json!(["refused", text.trim()]));
            continue;
        }
        result?;
    }
    Ok(())
}
fn module(signal: &str) -> SignalsRef {
    match signal {
        "taken" | "checked" | "unchecked" => Stocks::signals(),
        _ => Shop::signals(),
    }
}
struct Dynamic;
impl Preparation for Dynamic {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, _: &Context) -> ActionInput {
        input
            .before_action(|input: ActionInput| match emit_dynamically(&input, "before_action") {
                Ok(()) => input,
                Err(error) => input.add_error(error),
            })
            .after_action(|input, result| emit_dynamically(input, "after_action").map(|()| result))
            .after_transaction(|input, result| {
                assert!(input.phase == InputPhase::AfterTransaction);
                let result = result?;
                emit_dynamically(input, "after_transaction").map(|()| result)
            })
    }
}
fn dynamic(changeset: Changeset, _: &Context) -> Changeset {
    changeset
        .before_action(|changeset: Changeset| match emit_dynamically(&changeset, "before_action") {
            Ok(()) => changeset,
            Err(error) => changeset.add_error(error),
        })
        .after_action(|changeset, record| {
            emit_dynamically(changeset, "after_action").map(|()| record)
        })
        .after_transaction(|changeset, result| {
            let record = result?;
            emit_dynamically(changeset, "after_transaction").map(|()| record)
        })
}

resource! {
    Order, domain: SigDomain, data_layer: Ets, name: "Sig.Order";
    ets { private? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :kind, :atom {
            public? true
            default :rush
            constraints [one_of: [:plain, :rush, :odd]]
        }
        attribute :due, :date, public?: true
        attribute :state, :string, public?: true
    }
    actions {
        default_accept [:id, :title, :score, :tags, :kind, :due, :state]
        defaults [:read, create: :*, update: :*]
        create :place { emit Shop, :placed, fields: [order: :id] }
        create :place_high {
            emit Shop, :placed, fields: [order: :id], where: [compare(:score, greater_than: 5)]
        }
        create :start { emit Shop, :placing, phase: :before_action }
        create :finish {
            argument :note, :string
            emit Shop, :done {
                phase :after_transaction
                fields [order: :id]
                values [note: arg(:note)]
                description "Orders that are finished at once."
            }
        }
        create :everything {
            argument :note, :string
            emit Shop, :done {
                phase :after_transaction
                fields [order: :id]
                values [note: arg(:note)]
            }
            emit Shop, :changed {
                fields [order: :id]
                values [by: actor(:name), note: arg(:note)]
            }
            emit Shop, :placed, fields: [order: :id, title: :state]
            emit Shop, :placing, phase: :before_action, values: [score: 1]
        }
        create :several {
            emit Shop, :done, phase: :after_transaction, fields: [order: :id]
            emit Shop, :changed {
                fields [order: :id]
                values [by: actor(:name), note: "renamed"]
            }
            emit Shop, :placed, fields: [order: :id, title: :state]
            emit Shop, :placing, phase: :before_action, values: [score: 1]
        }
        create :put { upsert? true  emit Shop, :placed, fields: [order: :id] }
        update :change {
            argument :note, :string
            emit Shop, :changed {
                fields [order: :id]
                values [by: actor(:name), note: arg(:note)]
            }
        }
        update :rename {
            require_atomic? false
            emit Shop, :changed {
                fields [order: :id]
                values [was: previous(:title), by: actor(:name), note: "renamed"]
            }
        }
        update :restart { require_atomic? false  emit Shop, :placing, phase: :before_action }
        update :complete {
            require_atomic? false
            argument :note, :string
            emit Shop, :done {
                phase :after_transaction
                fields [order: :id]
                values [note: arg(:note)]
            }
        }
        destroy :cancel {
            primary? true
            emit Shop, :changed, fields: [order: :id], values: [by: actor(:name)]
        }
        destroy :close {
            require_atomic? false
            emit Shop, :done {
                phase :after_transaction
                fields [order: :id]
                values [note: "closed"]
            }
        }
        destroy :hide {
            soft? true
            change set_attribute(:state, "hidden")
            emit Shop, :changed, fields: [order: :id, note: :state]
        }
        action :ask, :map {
            argument :title, :string
            argument :score, :integer
            argument :reply, :map
            emit Shop, :placed, fields: [order: :id, kind: :kind]
            run |input, _context| match input.get_argument("title") == "refuse".into() {
                true => Err("refused".into()),
                false => Ok(input.get_argument("reply")),
            }
        }
        action :tell {
            argument :order, :string
            argument :title, :string
            argument :note, :string
            emit Shop, :done, phase: :after_transaction
            emit Shop, :changed, values: [by: actor(:name)]
            emit Shop, :placing, phase: :before_action, where: [present(:title)]
            run |input, _context| match input.get_argument("title") == "refuse".into() {
                true => Err("refused".into()),
                false => Ok(()),
            }
        }
        create :dynamic {
            emit Shop, :placed, dynamic?: true
            emit Shop, :placing, phase: :before_action, dynamic?: true
            emit Shop, :done, phase: :after_transaction, dynamic?: true
            emit Stocks, :checked, dynamic?: true
            emit Stocks, :unchecked, dynamic?: true
            change dynamic
        }
        update :dynamic_update {
            require_atomic? false
            emit Shop, :changed, dynamic?: true
            emit Shop, :done, phase: :after_transaction, dynamic?: true
            change dynamic
        }
        action :dynamic_action, :string {
            emit Shop, :placed, dynamic?: true
            emit Shop, :placing, phase: :before_action, dynamic?: true
            emit Shop, :done, phase: :after_transaction, dynamic?: true
            emit Stocks, :checked, dynamic?: true
            prepare Dynamic
            run |_input, _context| Ok("did it")
        }
    }
}

fn hear(input: &ActionInput) -> Result<()> {
    let action = input.action.as_ref().unwrap().name;
    let given = input.arguments.values().next().unwrap();
    log(json!(["listen", action.to_string(), encode(given), context_of(input)]));
    Ok(())
}
fn listen(input: &ActionInput) -> Result<()> {
    hear(input)?;
    let action = input.action.as_ref().unwrap().name;
    let given = input.arguments.values().next().unwrap().clone().wrap_list();
    let is_bad =
        |title: &str| given.iter().any(|signal| signal.field("title").to_string() == title);
    if is_bad("fail") && action != "note_all" {
        return Err("failed to listen".into());
    }
    if is_bad("fail all") && action == "note_all" {
        return Err(AshError::new(ash::ErrorKind::InvalidArgument)
            .with("field", Value::atom("title"))
            .with("value", "fail all")
            .message("is not good"));
    }
    if is_bad("raise") { panic!("it broke") } else { Ok(()) }
}
resource! {
    Audit, domain: SigDomain, name: "Sig.Audit";
    signals_in {
        from Shop {
            on :placed, :note_placed
            on :placed, :note_all, batch?: true
            on :changed, :note_changed {
                delivery (Queue { name: "changes", run: false })
                description "Keeps\nchanges."
            }
            on :done, :note_done, delivery: (Queue { name: "later", run: true })
            on :placing, :check, argument: :order
            on :done, :note_done_again {
                action :note_done
                delivery (Queue { name: "later", run: true })
            }
        }
        from Stocks { on :taken, :note_taken }
    }
    actions {
        action :note_placed {
            argument :signal, Shop::payload("placed"), allow_nil?: false
            run |input, _context| listen(input)
        }
        action :note_all {
            argument :signals, {:array, Shop::payload("placed")}, allow_nil?: false
            run |input, _context| listen(input)
        }
        action :note_changed {
            argument :signal, Shop::payload("changed"), allow_nil?: false
            run |input, _context| listen(input)
        }
        action :note_done {
            argument :signal, Shop::payload("done"), allow_nil?: false
            run |input, _context| listen(input)
        }
        action :check {
            argument :order, Shop::payload("placing"), allow_nil?: false
            run |input, _context| listen(input)
        }
        action :note_taken {
            argument :signal, Stocks::payload("taken"), allow_nil?: false
            run |input, _context| listen(input)
        }
    }
}
fn written(changeset: Changeset, _: &Context) -> Changeset {
    changeset.after_action(|changeset, record| {
        let action = changeset.action.as_ref().unwrap().name.to_string();
        log(json!(["wrote", action, encode::record(&record), context_of(changeset)]));
        Ok(record)
    })
}
resource! {
    Receipt, domain: SigDomain, data_layer: Ets, name: "Sig.Receipt";
    ets { private? true }
    multitenancy { strategy :attribute  attribute :shop  global? true }
    signals_in {
        from Shop {
            on :placed, :record
            on :done, :record_done {
                action :record
                inputs [:order, label: :note, signal: :signal_id]
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :shop, :string
        attribute :order, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :label, :string, public?: true
        attribute :signal, :uuid, public?: true
    }
    actions {
        defaults [:read]
        create :record {
            accept [:order, :score, :label, :signal]
            validate compare(:score, less_than: 50), message: "is too much"
            change written
        }
    }
}
resource! {
    Stock, domain: SigDomain, data_layer: Ets, name: "Sig.Stock";
    ets { private? true }
    signals_in {
        from Shop {
            on :placed, :take, get_by: [:title]
            on :changed, :rename {
                read_action :named
                args [name: :was]
                inputs [:title, by: :by]
            }
            on :changed, :discard, get_by: [:title, by: :note]
        }
    }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        attribute :left, :integer, public?: true
        attribute :by, :string, public?: true
    }
    actions {
        defaults [:read, create: :*]
        read :named {
            argument :name, :string
            filter expr(title == ^arg(:name))
            pagination keyset?: true, required?: false
        }
        update :take {
            accept []
            change atomic_update(:left, expr(left - 1))
            validate compare(:left, greater_than: 0), message: "is empty"
            emit Stocks, :taken
        }
        update :rename { require_atomic? false  accept [:title, :by]  change written }
        destroy :discard { require_atomic? false  change written }
    }
}
resource! {
    Guarded, domain: SigDomain, authorizers: [PolicyAuthorizer], name: "Sig.Guarded";
    signals_in {
        from Stocks {
            on :checked, :guarded
            on :unchecked, :guarded_too, action: :guarded_too
        }
    }
    policies {
        policy always() {
            authorize_if signal_in(Stocks, :checked)
            authorize_if actor_attribute_equals(:name, "Root")
        }
    }
    actions {
        action :guarded {
            argument :signal, Stocks::payload("checked")
            run |input, _context| hear(input)
        }
        action :guarded_too {
            argument :signal, Stocks::payload("unchecked")
            run |input, _context| hear(input)
        }
    }
}

// --------------------------------------------------------------------------------------- Running

fn table(resource: Resource) -> Json {
    let records = ash::read(resource, opts! { authorize: false }).unwrap();
    records.iter().map(encode::record).collect()
}
fn run_op(op: &Json) -> Result<Option<Value>> {
    let opts = opts(&op["opts"]);
    let action = op["action"].as_str().unwrap_or_default();
    let get = || ash::get(Order, op["id"].as_str().unwrap(), opts! { authorize: false });
    let target = || match op["from"] == "query" {
        true => ash::BulkTarget::from(Query::new(Order).sort("id")),
        false => ash::read(Query::new(Order).sort("id"), opts! { authorize: false })
            .unwrap()
            .to_vec()
            .into(),
    };
    let bulk = |result: BulkResult| Ok(Some(Value::Opaque(ash::value::Opaque::new(result))));
    match op["op"].as_str().unwrap() {
        "create" => {
            let changeset =
                Changeset::for_create(Order::resource(), action, params(&op["input"]), opts);
            ash::create(changeset, ()).map(|record| Some(record.into()))
        }
        "update" => {
            let changeset = Changeset::for_update(&get()?, action, params(&op["input"]), opts);
            ash::update(changeset, ()).map(|record| Some(record.into()))
        }
        "destroy" => ash::destroy(get()?, opts.action(action)).map(|_| None),
        "run" => {
            let input =
                ActionInput::for_action(Order::resource(), action, params(&op["input"]), opts);
            let returns = input.action.as_ref().is_some_and(|action| action.returns.is_some());
            ash::run_action(input, ()).map(|value| returns.then_some(value))
        }
        "bulk_create" => {
            let inputs: Vec<Map> = op["input"].as_array().unwrap().iter().map(params).collect();
            bulk(ash::bulk_create(inputs, Order, action, opts))
        }
        "bulk_update" => bulk(ash::bulk_update(target(), action, params(&op["input"]), opts)),
        "bulk_destroy" => bulk(ash::bulk_destroy(target(), action, params(&op["input"]), opts)),
        "react" => {
            let mut react = ReactOpts::new().opts(opts).inline(op["inline"] == true);
            for only in op["only"].as_array().into_iter().flatten() {
                let resource = |name: &Json| Resource::lookup(name.as_str().unwrap()).unwrap();
                react = react.only(match only {
                    Json::Array(only) => {
                        Only::Listener(resource(&only[0]), only[1].as_str().unwrap().into())
                    }
                    name => Only::Resource(resource(name)),
                });
            }
            let signal = decode(&op["signal"]).to_string();
            let payloads: Vec<Map> = op["payloads"].as_array().unwrap().iter().map(map).collect();
            react_to_signal(module(&signal), signal.as_str(), payloads, react).map(|()| None)
        }
        "dump" => {
            let signal = decode(&op["signal"]).to_string();
            let type_ = module(&signal).payload(signal.as_str());
            let payload = |json: &Json| {
                let mut payload = map(json);
                if !payload.contains_key(&Value::atom("signal_id")) {
                    payload.put("signal_id", "00000000-0000-7000-8000-000000000005");
                }
                TypedStructDef::of(&type_).unwrap().new_value(payload)
            };
            let payloads = op["payloads"].as_array().unwrap().iter();
            let signals = payloads.map(payload).collect::<Result<Vec<_>>>()?;
            let dumped = Value::from(signals::dump(module(&signal), signal.as_str(), &signals)?);
            log(json!(["dumped", encode(&dumped)]));
            let change = |dumped: &Json| {
                let mut fields = dumped.as_object().unwrap().clone();
                for name in op["drop"].as_array().unwrap() {
                    fields.remove(name.as_str().unwrap());
                }
                fields.extend(op["put"].as_object().unwrap().clone());
                params(&fields.into()).into()
            };
            let dumped = dumped.to_json().as_array().unwrap().iter().map(change).collect();
            let signals = signals::load(module(&signal), signal.as_str(), dumped)?;
            Ok(Some(signals.as_slice().into()))
        }
        other => panic!("unknown operation {other}"),
    }
}
fn run(case: &Json) -> Json {
    let stores = [Order::resource(), Receipt::resource(), Stock::resource()];
    for store in stores {
        ash::data_layer::ets::Ets::stop(store).unwrap();
    }
    for (name, store) in [("orders", Order::resource()), ("stocks", Stock::resource())] {
        for record in case[name].as_array().unwrap() {
            ash::seed::seed(store, encode::seeded(store, record), ()).unwrap();
        }
    }
    take_log();
    let ops = case["ops"].as_array().unwrap().iter();
    let results: Vec<Json> = ops.map(|op| encode::result(|| run_op(op))).collect();
    let log = take_log();
    let tables = stores.map(|store| (store.name().to_string(), table(store))).into_iter();
    let mut report = json!({
        "results": results, "log": log, "tables": tables.collect::<serde_json::Map<_, _>>()
    });
    encode::sort_errors(&mut report["results"]);
    encode::number_ids(&mut report);
    for records in report["tables"].as_object_mut().unwrap().values_mut() {
        records.as_array_mut().unwrap().sort_by_key(|record| record["id"].to_string());
    }
    report
}

#[test]
fn signals_do_the_same() {
    crate::configure();
    silence_panics();
    ash::tracer::telemetry::attach(
        "differential signals",
        &["ash", "signal", "emitted"],
        false,
        |_, _, metadata| log(json!(["emitted", encode(&metadata.clone().into())])),
    );
    let file = read("signals");
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let mut port = run(case);
        let results = port["results"].as_array_mut().unwrap().iter_mut();
        for (original, port) in case["expected"]["results"].as_array().unwrap().iter().zip(results)
        {
            if encode::same_result(original, port) {
                *port = original.clone();
            }
        }
        if case["expected"] != port {
            differences.add(format!("case {}", case["id"]), &case["expected"], &port);
        }
    }
    differences.finish(cases.len());
}
#[test]
fn graphs_of_signals_are_the_same() {
    SigDomain::domain().resources();
    let entries = signals::graph::build(Some(&[Shop::definition(), Stocks::definition()]));
    let file = read("signals");
    pretty_assertions(&file["text"], &signals::graph::text(&entries));
    pretty_assertions(&file["mermaid"], &signals::graph::mermaid(&entries));
}
fn pretty_assertions(original: &Json, port: &str) {
    let original = original.as_str().unwrap();
    for (a, b) in original.lines().zip(port.lines()) {
        assert_eq!(a, b, "in:\n{port}");
    }
    assert_eq!(original, port);
}
