//! Runs stories, like `Q.Story` in `tools/differential/stories/run.exs`.

use super::support::{org_to_tenant, take_seen};
use super::worlds;
use crate::reading::Layer;
use crate::reading::codec::*;
use crate::reading::run as requests;
use ash::bulk::BulkStatus;
use ash::data_layer::{self, ets::Ets, mnesia::Mnesia};
use ash::load::LoadedOpts;
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::{BulkStrategy, MultitenancyStrategy, UpsertFields};
use ash::{ActionInput, AsOf, BulkResult, BulkTarget, Domain, Subject};
use chrono::{DateTime, Utc};
use serde_json::{Map as Object, Value as Json, json};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Once;

/// The records of each resource, by a text with the tenant and the key.
type Snapshot = BTreeMap<String, BTreeMap<String, Json>>;
/// Thrown when an operation needs a record that does not exist.
struct Skipped;

/// Runs a story, and returns the results of its operations.
pub fn run(story: &Json) -> Vec<Json> {
    let (layer, domain) = world(text(&story["world"]));
    let resources: Vec<Resource> =
        domain.resources().iter().copied().filter(|resource| !resource.is_embedded()).collect();
    resources.iter().for_each(|resource| clear(*resource));
    for seed in story["seed"].as_array().into_iter().flatten() {
        go(seed, layer).expect("the seed works");
    }
    take_seen();
    let mut before = snapshot(&resources);
    let run = |op| {
        let mut result = match catch_unwind(AssertUnwindSafe(|| go(op, layer))) {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => requests::failed(error),
            Err(panic) if panic.is::<Skipped>() => json!({ "skipped": true }),
            Err(panic) => {
                let text = panic.downcast_ref::<String>().cloned();
                let text = text.or_else(|| panic.downcast_ref::<&str>().map(|t| t.to_string()));
                json!({ "panic": text })
            }
        };
        let seen = take_seen();
        if !seen.is_empty() {
            result["seen"] = encode(&Value::list(seen));
        }
        let writes = ["create", "update", "destroy", "update_many", "seed", "action"];
        let name = text(&op["op"]);
        if writes.contains(&name) || name.starts_with("bulk_") {
            let now = snapshot(&resources);
            let changes = changes(&before, &now);
            if !changes.is_empty() {
                result["state"] = changes.into();
            }
            before = now;
        }
        result
    };
    items(&story["ops"]).iter().map(run).collect()
}
fn world(name: &str) -> (Layer, Domain) {
    macro_rules! world {
        ($($name:literal => $module:ident,)*) => {
            match name {
                $($name => (Layer(worlds::$module::reference), worlds::$module::Domain::domain()),)*
                name => panic!("unknown world: {name}"),
            }
        };
    }
    static CONVERTERS: Once = Once::new();
    CONVERTERS.call_once(|| {
        use worlds::{layers, layers_mnesia, tenants, tenants_mnesia, tenants_tx};
        let orgs = [
            tenants::Org::resource(),
            tenants_mnesia::Org::resource(),
            tenants_tx::Org::resource(),
        ];
        for org in orgs {
            ash::tenant::register_converter(org, org_to_tenant);
        }
        let domains = [
            tenants_mnesia::Domain::domain(),
            layers::Domain::domain(),
            layers_mnesia::Domain::domain(),
        ];
        for domain in domains {
            Mnesia::start(Some(domain), &[]).expect("the store starts");
        }
    });
    world! {
        "Temporal" => temporal,
        "TemporalTx" => temporal_tx,
        "Tenants" => tenants,
        "TenantsTx" => tenants_tx,
        "TenantsMnesia" => tenants_mnesia,
        "Loads" => loads,
        "Layers" => layers,
        "LayersMnesia" => layers_mnesia,
    }
}

// Tables

fn tenants(resource: Resource) -> Vec<Option<Value>> {
    let by_context = resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context);
    let tenants = [1.into(), 2.into(), "t1".into(), "t2".into()];
    std::iter::once(None).chain(tenants.map(Some).into_iter().filter(|_| by_context)).collect()
}
fn clear(resource: Resource) {
    if resource.data_layer().name().as_str().contains("Mnesia") {
        Mnesia::delete_table(resource).ok();
        Mnesia::create_table(resource).expect("the table can be created");
        return;
    }
    for tenant in tenants(resource) {
        Ets::stop_tenant(resource, tenant.as_ref(), None).expect("the table is free");
    }
}
/// Between them, and long before and after, records are read to see everything that is stored.
fn instants() -> Vec<DateTime<Utc>> {
    let mut dates: Vec<String> =
        ["1990-01-01T00", "2020-06-15T06", "2095-01-01T00"].map(Into::into).into();
    let months = (2020..=2021).flat_map(|year| (1..=12).map(move |month| (year, month)));
    dates.extend(months.map(|(year, month)| format!("{year}-{month:02}-01T00")));
    let dates = dates.iter().map(|date| format!("{date}:00:00Z").parse().expect("a time"));
    dates.chain([ash::temporal::utc_now()]).collect()
}
/// All records, with every version of temporal ones.
fn snapshot(resources: &[Resource]) -> Snapshot {
    let instants = instants();
    let mut all = Snapshot::new();
    for resource in resources.iter().copied() {
        let mut records = BTreeMap::new();
        let instants: Vec<Option<DateTime<Utc>>> = match resource.is_temporal() {
            true => instants.iter().copied().map(Some).collect(),
            false => vec![None],
        };
        for tenant in &tenants(resource) {
            for instant in &instants {
                for record in stored(resource, tenant.as_ref(), *instant) {
                    let mut fields = encode_record(&record)["f"].take();
                    let fields = fields.as_object_mut().expect("fields");
                    fields.retain(|_, value| !value.is_null());
                    let names = resource.primary_key().iter().copied();
                    let names = names.chain(resource.temporal_attribute());
                    let tenant = tenant.as_ref().map(encode);
                    let mut key = vec![json!(tenant)];
                    key.extend(
                        names.map(|name| fields.get(name.as_str()).cloned().unwrap_or_default()),
                    );
                    if let Some(tenant) = tenant {
                        fields.insert("$tenant".into(), json!(tenant));
                    }
                    records.insert(Json::from(key).to_string(), Json::from(fields.clone()));
                }
            }
        }
        let name = resource.name().as_str().rsplit('.').next().expect("a name").to_owned();
        all.insert(name, records);
    }
    all
}
/// What a data layer finds without any filter.
fn stored(
    resource: Resource,
    tenant: Option<&Value>,
    instant: Option<DateTime<Utc>>,
) -> Vec<Record> {
    let query = data_layer::resource_to_query(resource, None);
    let read = || {
        let mut query = data_layer::set_context(resource, query, &Map::new())?;
        if let Some(tenant) = tenant {
            query = data_layer::set_tenant(resource, query, tenant)?;
        }
        if let Some(instant) = instant {
            query = data_layer::set_as_of(resource, query, instant)?;
        }
        data_layer::run_query(query, resource)
    };
    read().unwrap_or_else(|_| panic!("{resource:?} can be read"))
}
fn changes(before: &Snapshot, now: &Snapshot) -> Object<String, Json> {
    let changes = now.iter().filter_map(|(name, records)| {
        let old = &before[name];
        let added = records.iter().filter(|(key, record)| old.get(*key) != Some(record));
        let added: Vec<&Json> = added.map(|(_, record)| record).collect();
        let removed: Vec<&String> = old.keys().filter(|key| !records.contains_key(*key)).collect();
        let changed = !added.is_empty() || !removed.is_empty();
        changed.then(|| (name.clone(), json!({ "+": added, "-": removed })))
    });
    changes.collect()
}

// Operations

fn go(op: &Json, l: Layer) -> Result<Json> {
    let resource = || l.resource(text(&op["r"]));
    let action = || text(&op["a"]);
    let ok = |value: Value| Ok(json!({ "ok": encode(&value) }));
    let (late, early) = late(op, l);
    match text(&op["op"]) {
        "seed" => ok(ash::seed::seed(resource(), input(op, l), options(op, l))?.into()),
        "create" if op["via"] == "input" => {
            ok(ash::create_input(resource(), input(op, l), options(op, l).action(action()))?.into())
        }
        "create" => {
            let (own, build) = own(early, &late);
            let changeset = Changeset::for_create(resource(), action(), input(op, l), build);
            ok(ash::create(at(changeset, op, l), own)?.into())
        }
        "update" if op["via"] == "input" => {
            let opts = options(op, l).action(action());
            ok(ash::update_input(&record(&op["rec"], l), input(op, l), opts)?.into())
        }
        "update" => {
            let (own, build) = own(early, &late);
            let record = record(&op["rec"], l);
            let changeset = Changeset::for_update(record, action(), input(op, l), build);
            ok(ash::update(at(changeset, op, l), own)?.into())
        }
        "destroy" => {
            let (own, build) = own(early, &late);
            let record = record(&op["rec"], l);
            let changeset = Changeset::for_destroy(record, action(), input(op, l), build);
            let destroyed = ash::destroy(at(changeset, op, l), own)?;
            ok(destroyed.map_or(Value::Nil, Value::from))
        }
        "bulk_create" => {
            let inputs: Vec<Map> = items(&op["inputs"]).iter().map(|input| map(input, l)).collect();
            Ok(bulk(ash::bulk_create(inputs, resource(), action(), options(op, l))))
        }
        "bulk_update" => {
            Ok(bulk(ash::bulk_update(target(op, l), action(), input(op, l), options(op, l))))
        }
        "bulk_destroy" => {
            Ok(bulk(ash::bulk_destroy(target(op, l), action(), input(op, l), options(op, l))))
        }
        "update_many" => {
            let input = |pair: &Json| {
                let target = match pair[0].get("r") {
                    Some(_) => record(&pair[0], l).into(),
                    None => decode(&pair[0], l),
                };
                (target, map(&pair[1], l))
            };
            let inputs: Vec<(Value, Map)> = items(&op["inputs"]).iter().map(input).collect();
            Ok(bulk(ash::update_many(inputs, resource(), action(), options(op, l))))
        }
        "action" => {
            let input = ActionInput::for_action(resource(), action(), input(op, l), early);
            ok(ash::run_action(input, late)?)
        }
        "build" => {
            let mut subject = subject(op, l);
            for step in op["then"].as_array().into_iter().flatten() {
                let as_of = AsOf::from(decode(&step[1], l));
                subject = match subject {
                    Subject::Changeset(changeset) => changeset.as_of(as_of).into(),
                    Subject::Query(query) => query.as_of(as_of).into(),
                    Subject::ActionInput(input) => input.as_of(as_of).into(),
                };
            }
            let subject = subject.as_ref();
            let changes = subject.as_changeset().map(|changeset| {
                let changes = changeset.attributes.iter();
                let changes: Map =
                    changes.map(|(name, value)| (Value::from(*name), value.clone())).collect();
                let atomics = changeset.atomics.iter().map(|(name, _)| Value::from(*name));
                encode(&Value::list([Value::map(changes), Value::list(atomics)]))
            });
            let as_of = subject.as_of().cloned().map_or(Value::Nil, Value::from);
            let shared = subject.context().get_atom("shared").and_then(Value::as_map);
            let shared = shared.and_then(|shared| shared.get_atom("as_of")).cloned();
            let known = [as_of, shared.unwrap_or(Value::Nil), subject.valid().into()];
            Ok(json!({
                "ok": encode(&Value::list(known)),
                "changes": changes,
                "errors": subject.errors().iter().map(encode_error).collect::<Json>(),
            }))
        }
        "can" => {
            let mut opts = options(op, l);
            let actor = match op.get("actor") {
                Some(actor) => record(actor, l).into(),
                None => opts.actor.take().unwrap_or(Value::Nil),
            };
            let can = if op.get("subject").is_some() {
                ash::can(subject(op, l), actor, opts)?
            } else if let Some(reference) = op.get("rec") {
                ash::can((&record(reference, l), action(), input(op, l)), actor, opts)?
            } else {
                ash::can((resource(), action(), input(op, l)), actor, opts)?
            };
            Ok(json!({ "ok": can }))
        }
        "loaded" => {
            let record = ash::load(record(&op["rec"], l), requests::load(&op["load"], l), ())?;
            let given = &op["opts"];
            let opts = LoadedOpts {
                strict: given["strict?"] == true,
                any: given["lists"] == json!({ "a": "any" }),
                unknown: given["unknown"] == true,
                ..LoadedOpts::default()
            };
            let loaded = |path: &Json| {
                let path = atoms(path);
                record.is_loaded_with(LoadStatement::at_path(&path, LoadStatement::new()), &opts)
            };
            ok(Value::list(items(&op["paths"]).iter().map(loaded)))
        }
        "again" => {
            let record = record(&op["rec"], l);
            match op.get("load") {
                Some(load) => {
                    ok(ash::load(record, requests::load(load, l), options(op, l))?.into())
                }
                None => ok(ash::reload(&record, options(op, l))?.into()),
            }
        }
        _ => requests::go(op, l),
    }
}
fn at(changeset: Changeset, op: &Json, l: Layer) -> Changeset {
    match op.get("as_of") {
        Some(as_of) => changeset.as_of(AsOf::from(decode(as_of, l))),
        None => changeset,
    }
}
fn subject(op: &Json, l: Layer) -> Subject {
    let resource = || l.resource(text(&op["r"]));
    let (action, input, opts) = (text(&op["a"]), input(op, l), options(op, l));
    match text(&op["subject"]) {
        "create" => Changeset::for_create(resource(), action, input, opts).into(),
        "update" => Changeset::for_update(record(&op["rec"], l), action, input, opts).into(),
        "destroy" => Changeset::for_destroy(record(&op["rec"], l), action, input, opts).into(),
        "read" => Query::new(resource()).for_read(action, input, opts).into(),
        _ => ActionInput::for_action(resource(), action, input, opts).into(),
    }
}
/// The options that are only given when the action runs, and the others.
fn late(op: &Json, l: Layer) -> (Opts, Opts) {
    let late: Vec<&str> = op["late"].as_array().into_iter().flatten().map(text).collect();
    let part = |is_late: bool| {
        let opts = op["opts"].as_object().into_iter().flatten();
        let opts = opts.filter(|(name, _)| late.contains(&name.as_str()) == is_late);
        let opts: Object<_, _> = opts.map(|(name, value)| (name.clone(), value.clone())).collect();
        options(&json!({ "opts": opts }), l)
    };
    (part(true), part(false))
}
/// The options to run a changeset with, and the ones to build it with.
fn own(opts: Opts, late: &Opts) -> (Opts, Opts) {
    let own =
        Opts { return_destroyed: opts.return_destroyed, load: opts.load.clone(), ..Opts::new() };
    (own.or(late.clone()), Opts { return_destroyed: None, load: None, ..opts })
}
fn map(json: &Json, l: Layer) -> Map {
    match decode(json, l) {
        Value::Map(map) => (*map).clone(),
        other => panic!("not a map: {other:?}"),
    }
}
fn input(op: &Json, l: Layer) -> Map {
    op.get("input").map(|input| map(input, l)).unwrap_or_default()
}
fn target(op: &Json, l: Layer) -> BulkTarget {
    match op["recs"].as_array() {
        Some(records) => records.iter().map(|r| record(r, l)).collect::<Vec<_>>().into(),
        None => requests::query(&op["q"], l).into(),
    }
}
/// A record, as it was at some time and for some tenant.
fn record(reference: &Json, l: Layer) -> Record {
    let opts = options(reference, l).authorize(false);
    let resource = l.resource(text(&reference["r"]));
    match ash::get_optional(resource, decode(&reference["id"], l), opts) {
        Ok(Some(record)) => record,
        _ => resume_unwind(Box::new(Skipped)),
    }
}

fn options(op: &Json, l: Layer) -> Opts {
    let Some(given) = op["opts"].as_object() else { return Opts::new() };
    let mut others = Object::new();
    let mut opts = Opts::new();
    for (name, option) in given {
        let flag = option.as_bool();
        match name.as_str() {
            "strategy" => {
                let strategy = |name: &Json| match text(name) {
                    "atomic" => BulkStrategy::Atomic,
                    "atomic_batches" => BulkStrategy::AtomicBatches,
                    _ => BulkStrategy::Stream,
                };
                opts.strategy = Some(items(option).iter().map(strategy).collect());
            }
            "transaction" => {
                opts.transaction = Some(match option.as_str() {
                    Some("all") => BulkTransaction::All,
                    Some("batch") => BulkTransaction::Batch,
                    _ => BulkTransaction::None,
                })
            }
            "upsert_fields" => opts.upsert_fields = Some(UpsertFields::Fields(atoms(option))),
            "upsert_identity" => opts.upsert_identity = Some(Atom::new(text(option))),
            "upsert_condition" => opts.upsert_condition = Some(expr(option, l)),
            "upsert?" => opts.upsert = flag,
            "return_skipped_upsert?" => opts.return_skipped_upsert = flag,
            "select" => opts.select = Some(atoms(option)),
            "return_nothing?" => opts.return_nothing = flag,
            "return_records?" => opts.return_records = flag,
            "return_errors?" => opts.return_errors = flag,
            "return_destroyed?" => opts.return_destroyed = flag,
            "stop_on_error?" => opts.stop_on_error = flag,
            "sorted?" => opts.sorted = flag,
            "atomic_upgrade?" => opts.atomic_upgrade = flag,
            "maybe_is" => opts.maybe_is = Some(decode(option, l)),
            // See `loaded`
            "unknown" | "lists" => {}
            "authorize_query?" => opts.authorize_query = flag,
            _ => {
                others.insert(name.clone(), option.clone());
            }
        }
    }
    opts.or(requests::options(&json!({ "opts": others }), l))
}

fn bulk(result: BulkResult) -> Json {
    let status = match result.status {
        BulkStatus::Success => "success",
        BulkStatus::PartialSuccess => "partial_success",
        BulkStatus::Error => "error",
    };
    let class = |error: &AshError| encode_error(&ash::error::to_error_class(error.clone()));
    json!({
        "status": status,
        "error_count": result.error_count,
        "errors": result.errors.map(|errors| errors.iter().map(class).collect::<Json>()),
        "records": result.records.map(|records| encode_records(&records)),
    })
}
