//! Runs the requests of a case, like `Diff.Run` in `tools/differential/policies/support.exs`.

use super::build::*;
use super::results;
use ash::Scope;
use ash::can::{CanOutcome, Checkable, FieldsSubject};
use ash::load::LoadItem;
use ash::opts::{BulkTransaction, StreamStrategy};
use ash::page::PageOpts;
use ash::prelude::*;
use ash::query::AggregateOpts;
use ash::resource::BulkStrategy;
use ash::{ActionInput, BulkResult, BulkStatus, BulkTarget, LoadStatement, Record, Value};
use serde_json::{Value as Json, json};
use std::sync::Arc;

/// Only has what the case gives.
struct Given {
    actor: Option<Value>,
    tenant: Option<Value>,
    context: Option<Map>,
    authorize: Option<bool>,
}
impl Scope for Given {
    fn actor(&self) -> Option<Value> {
        self.actor.clone()
    }
    fn tenant(&self) -> Option<Value> {
        self.tenant.clone()
    }
    fn context(&self) -> Option<Map> {
        self.context.clone()
    }
    fn authorize(&self) -> Option<bool> {
        self.authorize
    }
}

fn ok(result: Result<Json>) -> Json {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": results::error(&error) }),
    }
}
fn stream_strategy(json: &Json) -> StreamStrategy {
    match text(json) {
        "keyset" => StreamStrategy::Keyset,
        "offset" => StreamStrategy::Offset,
        _ => StreamStrategy::FullRead,
    }
}
fn records(records: &[Record]) -> Json {
    records.iter().map(results::record).collect()
}

impl World<'_> {
    /// The result of a request, with the resources that it changed. `initial` is what is stored
    /// before every request.
    pub fn request(&self, json: &Json, initial: &Json) -> Json {
        let fresh = json["fresh"] == true;
        if fresh {
            self.reset();
        }
        super::take_logs();
        super::authorizers::take_events();
        let mut result = self.run(json);
        if self.json["config"]["logs"] == true {
            result["logs"] = super::take_logs();
        }
        if self.json["events"] == true {
            result["events"] = super::authorizers::take_events();
        }
        if fresh {
            let mut stored = self.dump();
            if let Some(stored) = stored.as_object_mut() {
                stored.retain(|name, records| initial[name] != *records);
            }
            result["stored"] = stored;
            self.reset();
        }
        result
    }

    // ------------------------------------------------------------------------------- Options

    /// The actor of the request, or else the one of its scope.
    fn actor(&self, json: &Json) -> Value {
        match json.get("actor") {
            None => self.value(&json["scope"]["actor"]),
            Some(actor) => self.value(actor),
        }
    }
    fn common(&self, json: &Json) -> Opts {
        let scope = json["scope"].is_object().then(|| self.scope(&json["scope"]));
        let is_given = |name: &str| scope.is_none() || json.get(name).is_some();
        Opts {
            actor: is_given("actor").then(|| self.actor(json)),
            tenant: self.value(&json["tenant"]).into_option(),
            context: json["context"].is_object().then(|| self.map(&json["context"])),
            authorize: json["authorize"].as_bool(),
            as_of: json["as_of"].is_number().then(|| at(&json["as_of"]).into()),
            scope,
            ..Opts::default()
        }
    }
    fn scope(&self, json: &Json) -> Arc<dyn Scope> {
        Arc::new(Given {
            actor: json.get("actor").map(|actor| self.value(actor)),
            tenant: self.value(&json["tenant"]).into_option(),
            context: json["context"].is_object().then(|| self.map(&json["context"])),
            authorize: json["authorize"].as_bool(),
        })
    }
    /// The options for running something that was built before, which knows them already.
    fn again(&self, json: &Json) -> Opts {
        let opts = if json["built"] == true { Opts::default() } else { self.common(json) };
        self.with_opts(json, opts)
    }
    fn opts(&self, json: &Json) -> Opts {
        self.with_opts(json, self.common(json))
    }
    fn with_opts(&self, json: &Json, mut opts: Opts) -> Opts {
        for (name, value) in json["opts"].as_object().into_iter().flatten() {
            let flag = value.as_bool();
            match name.as_str() {
                "authorize_with" => opts.authorize_with = authorize_with(value),
                "authorize_query_with" => opts.authorize_query_with = authorize_with(value),
                "authorize_changeset_with" => opts.authorize_changeset_with = authorize_with(value),
                "filter_with" => opts.filter_with = authorize_with(value),
                "read_action" => opts.read_action = Some(atom(value)),
                "field" => opts.field = Some(atom(value)),
                "maybe_is" => {
                    opts.maybe_is =
                        Some(flag.map_or_else(|| Value::Atom(atom(value)), Value::Bool));
                }
                "allow_stream_with" => opts.allow_stream_with = Some(stream_strategy(value)),
                "stream_with" => opts.stream_with = Some(stream_strategy(value)),
                "reuse_values?" => opts.reuse_values = flag,
                "lazy?" => opts.lazy = flag,
                "strict?" => opts.strict = flag,
                "return_records?" => opts.return_records = flag,
                "return_errors?" => opts.return_errors = flag,
                "return_destroyed?" => opts.return_destroyed = flag,
                "stop_on_error?" => opts.stop_on_error = flag,
                "sorted?" => opts.sorted = flag,
                "authorize_query?" => opts.authorize_query = flag,
                "validate?" => opts.validate = flag,
                "pre_flight?" => opts.pre_flight = flag,
                "run_queries?" => opts.run_queries = flag,
                "return_forbidden_error?" => opts.return_forbidden_error = flag,
                "filter_is" => opts.filter_is = flag,
                "atomic_upgrade?" => opts.atomic_upgrade = flag,
                "authorize_fields?" => opts.authorize_fields = flag,
                "batch_size" => opts.batch_size = value.as_u64().map(|size| size as usize),
                "transaction" => {
                    opts.transaction = Some(match value {
                        Json::Bool(_) => BulkTransaction::None,
                        name if text(name) == "all" => BulkTransaction::All,
                        _ => BulkTransaction::Batch,
                    });
                }
                "strategy" => {
                    let strategy = |name: &Json| match text(name) {
                        "atomic" => BulkStrategy::Atomic,
                        "atomic_batches" => BulkStrategy::AtomicBatches,
                        _ => BulkStrategy::Stream,
                    };
                    opts.strategy = Some(items(value).iter().map(strategy).collect());
                }
                "page" => {
                    opts.page = Some(PageOpts {
                        limit: value["limit"].as_u64().map(|limit| limit as usize),
                        offset: value["offset"].as_u64().map(|offset| offset as usize),
                        count: value["count"].as_bool(),
                        after: value["after"].as_str().map(str::to_owned),
                        before: value["before"].as_str().map(str::to_owned),
                        ..PageOpts::new()
                    });
                }
                "load" => opts.load = Some(self.loads(value)),
                "log?" => opts.log = flag,
                "log_policy_breakdown?" => opts.log_policy_breakdown = flag,
                "upsert?" => opts.upsert = flag,
                "upsert_identity" => opts.upsert_identity = Some(atom(value)),
                "upsert_fields" => {
                    opts.upsert_fields = Some(ash::resource::UpsertFields::Fields(atoms(value)));
                }
                "upsert_condition" => opts.upsert_condition = Some(self.expr(value)),
                "return_skipped_upsert?" => opts.return_skipped_upsert = flag,
                "data" => {
                    let ids = items(&value[1]).iter().map(|id| id.as_i64().unwrap());
                    opts.data = Some(ids.map(|id| self.record(text(&value[0]), id)).collect());
                }
                name => panic!("unknown option: {name}"),
            }
        }
        opts
    }

    // ------------------------------------------------------------------------------- Queries

    fn loads(&self, json: &Json) -> LoadStatement {
        let item = |item: &Json| -> LoadItem {
            let Json::Array(parts) = item else { return atom(item).into() };
            let name = atom(&parts[0]);
            match &parts[1] {
                Json::Array(_) => (name, self.loads(&parts[1])).into(),
                query if query["r"].is_string() => (name, self.query(query)).into(),
                args => (name, self.map(&args["args"])).into(),
            }
        };
        LoadStatement(items(json).iter().map(item).collect())
    }
    /// Untrusted input has strings as keys.
    fn filter_input(&self, json: &Json) -> Value {
        match json {
            Json::Object(object) if !object.contains_key("a") => {
                let item = |(name, value): (&String, &Json)| {
                    (Value::from(name.as_str()), self.filter_input(value))
                };
                Value::map(object.iter().map(item).collect())
            }
            Json::Array(items) => Value::list(items.iter().map(|item| self.filter_input(item))),
            other => self.value(other),
        }
    }
    fn query(&self, json: &Json) -> Query {
        let names = |json: &Json| -> Vec<Atom> { atoms(json) };
        let mut query = Query::new(self.resource(text(&json["r"])));
        for step in items(&json["q"]) {
            let argument = &step[1];
            query = match text(&step[0]) {
                "filter" => query.filter(self.expr(argument)),
                "filter_input" => query.filter_input(self.filter_input(argument)),
                "filter_input_expr" => query.filter_input(self.expr(argument)),
                "sort" => query.sort(sort(argument)),
                "sort_input" => query.sort_input(text(argument)),
                "load" => query.load(self.loads(argument)),
                "select" => {
                    let names = names(argument);
                    query.select(&names.iter().map(Atom::as_str).collect::<Vec<_>>())
                }
                "limit" => query.limit(argument.as_u64().map(|limit| limit as usize)),
                "offset" => query.offset(argument.as_u64().map(|offset| offset as usize)),
                "distinct" => query.distinct(names(argument)),
                "aggregate" => {
                    let path = names(&step[3]);
                    let path: Vec<&str> = path.iter().map(Atom::as_str).collect();
                    let opts = self.aggregate_opts(&step[4]);
                    query.aggregate(atom(argument), aggregate_kind(&step[2]), &path, opts)
                }
                "calculate" => {
                    let expr = self.expr(&step[3]);
                    query.calculate(atom(argument), text(&step[2]), expr, Map::new())
                }
                "accessing_from" => {
                    let source = self.resource(text(argument));
                    query.private.accessing_from = Some((source, atom(&step[2])));
                    query
                }
                kind => panic!("unknown part of a query: {kind}"),
            };
        }
        query
    }
    fn for_read(&self, json: &Json) -> Query {
        let query = self.query(json);
        match opt_atom(&json["action"]) {
            Some(action) => query.for_read(action, self.map(&json["args"]), self.common(json)),
            None => query,
        }
    }

    // ------------------------------------------------------------------------------ Requests

    fn changeset(&self, json: &Json) -> Changeset {
        let resource = text(&json["r"]);
        let target = match json["id"].as_i64() {
            Some(id) => Changeset::from(self.record_at(resource, id, &json["as_of"])),
            None => Changeset::new(self.resource(resource)),
        };
        Changeset::for_action(
            target,
            atom(&json["action"]),
            self.map(&json["input"]),
            self.common(json),
        )
    }
    fn action_input(&self, json: &Json) -> ActionInput {
        ActionInput::for_action(
            self.resource(text(&json["r"])),
            atom(&json["action"]),
            self.map(&json["input"]),
            self.common(json),
        )
    }

    fn run(&self, json: &Json) -> Json {
        let resource = || self.resource(text(&json["r"]));
        let id = || json["id"].as_i64().unwrap();
        let optional = |record: Option<Record>| match record {
            Some(record) => results::record(&record),
            None => Json::Null,
        };
        match text(&json["op"]) {
            "read" => {
                ok(ash::read(self.for_read(json), self.again(json)).map(|r| results::results(&r)))
            }
            "read_one" => ok(ash::read_one(self.for_read(json), self.again(json)).map(optional)),
            "get" => ok(ash::get(resource(), id(), self.opts(json)).map(|r| results::record(&r))),
            "stream" => ok(ash::stream(self.for_read(json), self.again(json))
                .and_then(|stream| stream.collect::<Result<Vec<Record>>>())
                .map(|all| records(&all))),
            "load" => {
                let ids = items(&json["ids"]).iter().map(|id| id.as_i64().unwrap());
                let data: Vec<Record> = ids.map(|id| self.record(text(&json["r"]), id)).collect();
                let load = self.loads(&json["load"]);
                ok(ash::load(data, load, self.opts(json)).map(|all| records(&all)))
            }
            "calculate" => {
                let record = self.record(text(&json["r"]), id());
                let opts = self.common(json).args(self.map(&json["args"]));
                ok(ash::calculate(record, atom(&json["name"]), opts).map(|v| results::value(&v)))
            }
            "aggregate" => {
                let aggregate = |a: &Json| -> (Atom, ash::resource::AggregateKind, AggregateOpts) {
                    (atom(&a[0]), aggregate_kind(&a[1]), self.aggregate_opts(&a[2]))
                };
                let aggregates = items(&json["aggregates"]).iter().map(aggregate).collect();
                ok(ash::aggregate(self.for_read(json), aggregates, self.again(json))
                    .map(|map| results::value(&Value::map(map))))
            }
            "count" => ok(ash::count(self.for_read(json), self.again(json)).map(|n| json!(n))),
            "create" => {
                ok(ash::create(self.changeset(json), self.again(json)).map(|r| results::record(&r)))
            }
            "update" => {
                ok(ash::update(self.changeset(json), self.again(json)).map(|r| results::record(&r)))
            }
            "destroy" => {
                let returns = json["opts"]["return_destroyed?"] == true;
                ok(ash::destroy(self.changeset(json), self.again(json))
                    .map(|record| if returns { optional(record) } else { json!({ "a": "ok" }) }))
            }
            "bulk_create" => {
                let inputs: Vec<Map> =
                    items(&json["inputs"]).iter().map(|input| self.map(input)).collect();
                bulk(ash::bulk_create(inputs, resource(), atom(&json["action"]), self.opts(json)))
            }
            kind @ ("bulk_update" | "bulk_destroy") => {
                let mut opts = self.opts(json);
                let target = if json["ids"].is_null() {
                    BulkTarget::from(self.query(json))
                } else {
                    opts.resource = Some(resource());
                    let ids = items(&json["ids"]).iter().map(|id| id.as_i64().unwrap());
                    let all: Vec<Record> =
                        ids.map(|id| self.record(text(&json["r"]), id)).collect();
                    BulkTarget::from(all)
                };
                let (action, input) = (atom(&json["bulk_action"]), self.map(&json["input"]));
                bulk(if kind == "bulk_update" {
                    ash::bulk_update(target, action, input, opts)
                } else {
                    ash::bulk_destroy(target, action, input, opts)
                })
            }
            "action" => ok(ash::run_action(self.action_input(json), self.again(json))
                .map(|value| results::value(&value))),
            "can" => self.can(json),
            "pages" => json!({ "ok": self.pages(json) }),
            "interface" => self.interface_call(json),
            "altered" => {
                let opts = Opts {
                    alter_source: Some(true),
                    run_queries: Some(false),
                    return_forbidden_error: Some(true),
                    ..self.can_opts(json)
                };
                let answer = ash::can_outcome(self.for_read(json), self.actor(json), opts);
                match answer.map(|answer| match answer {
                    CanOutcome::Yes(Some(query)) => query.into_query().ok_or(CanOutcome::Maybe),
                    other => Err(other),
                }) {
                    Ok(Ok(query)) => {
                        let mut opts = self.common(json).apply_scope();
                        (opts.context, opts.authorize) = (None, Some(false));
                        ok(ash::read(query, opts).map(|r| results::results(&r)))
                    }
                    Ok(Err(other)) => can(Ok(other)),
                    Err(error) => can(Err(error)),
                }
            }
            "can?" => ok(ash::can(self.subject(json), self.actor(json), self.can_opts(json))
                .map(|answer| json!(answer))),
            "strict_check" => {
                let actor = self.actor(json);
                let Checkable::Subject(subject) = self.subject(json) else { unreachable!() };
                ok(ash::policy::info::strict_check(&actor, *subject, self.domain())
                    .map(|answer| answer.map_or(json!({ "a": "maybe" }), Json::from)))
            }
            "can_see_fields" => {
                let subject = match json["on"].as_str() {
                    Some("resource") => FieldsSubject::Resource(resource()),
                    _ => self.subject(json).into(),
                };
                let fields = atoms(&json["fields"]);
                let fields: Vec<&str> = fields.iter().map(Atom::as_str).collect();
                let visible =
                    ash::visible_fields(subject, self.actor(json), &fields, self.can_opts(json));
                ok(visible.map(|visible| {
                    let map = visible.into_iter().map(|(k, v)| (Value::Atom(k), Value::Bool(v)));
                    results::value(&Value::map(map.collect::<Map>()))
                }))
            }
            "chart" => json!({ "ok": ash::policy::chart::mermaid(resource()) }),
            "describe" => {
                let domain = Some(self.domain());
                json!({ "ok": ash::policy::info::describe_resource(domain, resource()) })
            }
            kind => panic!("unknown request: {kind}"),
        }
    }

    /// All pages, each from the keyset of the last record of the one before it.
    fn pages(&self, json: &Json) -> Vec<Json> {
        let query = self.for_read(json);
        let limit = json["limit"].as_u64().unwrap() as usize;
        let (mut pages, mut keyset) = (vec![], None);
        while pages.len() < 12 {
            let page = PageOpts { after: keyset.take(), ..PageOpts::new().limit(limit) };
            let found = match ash::read(query.clone(), self.opts(json).page(page)) {
                Ok(found) => found,
                Err(error) => {
                    pages.push(json!({ "error": results::error(&error) }));
                    break;
                }
            };
            let result = results::results(&found);
            let keysets: Vec<Value> = found
                .into_records()
                .iter()
                .map(|record| record.get_metadata("keyset").cloned().unwrap_or_default())
                .collect();
            let Some(last) = keysets.last() else { break };
            keyset = last.as_str().map(str::to_owned);
            let keysets: Vec<Json> = keysets.iter().map(shown).collect();
            pages.push(json!({ "ok": result, "keysets": keysets }));
        }
        pages
    }
    fn interface_call(&self, json: &Json) -> Json {
        use ash::code_interface::{self, InterfaceConfig, InterfaceResult, Reference};
        let resource = self.resource(text(&json["r"]));
        let name = atom(&json["function"]);
        let mut interfaces = resource.def().dsl.interfaces.iter();
        let interface = interfaces.find(|i| i.name == name).unwrap().clone();
        let names = interface.get_by.iter().copied();
        let names = names.chain(interface.args.iter().map(|arg| arg.name()));
        let args: Map = names
            .zip(items(&json["args"]))
            .map(|(name, value)| (Value::Atom(name), self.value(value)))
            .collect();
        let reference = match json["id"].as_i64() {
            Some(id) => self.record(text(&json["r"]), id).into(),
            None if json["q"].is_array() => self.query(json).into(),
            None => Reference::None,
        };
        let config = InterfaceConfig { domain: Some(self.domain()), resource, interface };
        let params = self.map(&json["input"]);
        let opts = self.opts(json);
        if let Some(ask) = json["ask"].as_str() {
            let opts = Opts { actor: None, ..opts };
            let actor = if json["scope"].is_null() { self.actor(json) } else { Value::Nil };
            let answer = code_interface::can(&config, actor, reference, args, params, opts);
            return match (ask, json["question"] == true, answer) {
                (_, true, Ok(answer)) => json!({ "ok": answer.as_bool().unwrap_or(true) }),
                (_, _, answer) => can(answer),
            };
        }
        match code_interface::call(&config, reference, args, params, opts) {
            Err(error) => ok(Err(error)),
            Ok(InterfaceResult::Bulk(result)) => bulk(result),
            Ok(result) => json!({ "ok": match result {
                InterfaceResult::Record(record) => results::record(&record),
                InterfaceResult::Records(found) => results::results(&found),
                InterfaceResult::Value(value) => results::value(&value),
                _ => match config.interface.action.as_str() {
                    "destroy" => json!({ "a": "ok" }),
                    _ => Json::Null,
                },
            } }),
        }
    }

    fn can_opts(&self, json: &Json) -> Opts {
        let common = Opts { actor: None, authorize: None, ..self.common(json) };
        // The scope is given in place of the actor.
        let common = if json.get("actor").is_none() {
            Opts { actor: None, authorize: None, ..common.apply_scope() }
        } else {
            common
        };
        self.with_opts(json, common)
    }
    fn subject(&self, json: &Json) -> Checkable {
        let resource = text(&json["r"]);
        let input = self.map(&json["input"]);
        match text(&json["on"]) {
            "action" => (self.resource(resource), text(&json["action"]), input).into(),
            "record" => {
                let record = self.record(resource, json["id"].as_i64().unwrap());
                (record, text(&json["action"]), input).into()
            }
            "query" => self.for_read(json).into(),
            _ => self.changeset(json).into(),
        }
    }
    fn can(&self, json: &Json) -> Json {
        can(ash::can_outcome(self.subject(json), self.actor(json), self.can_opts(json)))
    }
}

/// Without a secret, everybody can see what is in a keyset.
fn shown(keyset: &Value) -> Json {
    use base64::Engine;
    let Some(keyset) = keyset.as_str() else { return Json::Null };
    let bytes = base64::engine::general_purpose::STANDARD.decode(keyset).unwrap();
    match bytes.starts_with(b"AKE1") {
        true => "encrypted".into(),
        false => String::from_utf8(bytes).unwrap().into(),
    }
}

fn can(answer: Result<CanOutcome>) -> Json {
    match answer {
        Ok(CanOutcome::Yes(_)) => json!({ "ok": true }),
        Ok(CanOutcome::No(None)) => json!({ "ok": false }),
        Ok(CanOutcome::No(Some(error))) => json!({ "ok": false, "error": results::error(&error) }),
        Ok(CanOutcome::Maybe) => json!({ "ok": { "a": "maybe" } }),
        Err(error) => json!({ "error": results::error(&error) }),
    }
}

fn bulk(result: BulkResult) -> Json {
    let status = match result.status {
        BulkStatus::Success => "success",
        BulkStatus::PartialSuccess => "partial_success",
        BulkStatus::Error => "error",
    };
    json!({
        "status": status,
        "count": result.error_count,
        "records": result.records.map(|all| {
            let mut all: Vec<Json> = all.iter().map(results::record).collect();
            all.sort_by_key(|record| record["v"]["id"].to_string());
            all
        }),
        "errors": result.errors.map(|all| all.iter().map(results::error).collect::<Vec<_>>()),
    })
}
