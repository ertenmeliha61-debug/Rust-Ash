//! Runs scenarios, like `Diff.Run` in `tools/differential/writes/run.exs` does it.

use super::support::{self, add_hooks, add_late_hooks, log, take_log};
use super::{decode, domain, encode};
use ash::bulk::{BatchItem, BulkStatus, BulkStream};
use ash::data_layer::ets::Ets;
use ash::data_layer::mnesia::Mnesia;
use ash::prelude::*;
use ash::resource::{ActionType, MultitenancyStrategy};
use ash::{ActionInput, BulkResult, BulkTarget, Domain};
use serde_json::{Map as Object, Value as Json, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

type Snapshot = BTreeMap<String, Vec<(Vec<Json>, Record)>>;

/// A running scenario.
pub struct Run {
    domain: Domain,
    /// What was stored before each operation, the latest last.
    history: RefCell<Vec<Snapshot>>,
}
/// Thrown when an operation needs a record that does not exist.
struct Skipped;

/// Runs a scenario, and returns what the original writes for it.
pub fn scenario(scenario: &Json) -> Json {
    let domain = match scenario["layer"].as_str() {
        Some("Ets") => domain::ets::Domain::domain(),
        Some("Tx") => domain::tx::Domain::domain(),
        _ => domain::mnesia::Domain::domain(),
    };
    let run = Run { domain, history: RefCell::new(vec![]) };
    support::set_next_id(1);
    run.clear();
    for seed in scenario["seed"].as_array().into_iter().flatten() {
        let resource = run.resource(seed[0].as_str().expect("a resource"));
        let mut attributes = seed[1].clone();
        let tenant = attributes.as_object_mut().expect("a map").remove("$tenant");
        let options = Opts::new().tenant(tenant.map(|tenant| decode::value(&tenant, &run)));
        ash::seed::seed(resource, atom_keys(&attributes, &run), options).expect("the seed works");
    }
    take_log();
    let mut before = run.snapshot();
    let mut results = vec![];
    for (index, op) in scenario["ops"].as_array().expect("operations").iter().enumerate() {
        run.history.borrow_mut().push(before.clone());
        support::set_next_id((index as i64 + 1) * 1000);
        let result = run.op(op);
        let log = by_resource(take_log());
        let now = run.snapshot();
        take_log();
        let mut entry = Object::new();
        entry.insert("result".into(), result);
        if !log.is_empty() {
            entry.insert("log".into(), log.into());
        }
        let changes = changes(&before, &now);
        if !changes.is_empty() {
            entry.insert("state".into(), changes.into());
        }
        results.push(Json::from(entry));
        before = now;
    }
    json!({"id": scenario["id"], "results": results})
}
/// Notifications are sent grouped by resource. The original has no particular order for the resources.
fn by_resource(mut log: Vec<Json>) -> Vec<Json> {
    for entries in log.chunk_by_mut(|a, b| (a[0] == "notified") == (b[0] == "notified")) {
        if entries[0][0] == "notified" {
            entries.sort_by_key(|entry| entry[1]["resource"].to_string());
        }
    }
    log
}
fn atom_keys(json: &Json, run: &Run) -> Map {
    let entries = json.as_object().expect("a map").iter();
    entries.map(|(key, item)| (Value::atom(key.as_str()), decode::value(item, run))).collect()
}
/// The records that are different now. Removed ones are `null`.
fn changes(before: &Snapshot, now: &Snapshot) -> Object<String, Json> {
    let mut changes = Object::new();
    for (name, records) in now {
        let old = &before[name];
        let find = |records: &[(Vec<Json>, Record)], key: &[Json]| {
            records.iter().find(|(k, _)| k == key).map(|(_, record)| encode::record(record))
        };
        let mut changed = vec![];
        for (key, record) in records {
            let record = encode::record(record);
            if find(old, key).as_ref() != Some(&record) {
                changed.push(json!([key, record]));
            }
        }
        for (key, _) in old {
            if find(records, key).is_none() {
                changed.push(json!([key, null]));
            }
        }
        changed.sort_by_key(|change| {
            let key = change[0].as_array().expect("a key").iter();
            key.map(|key| (key.as_i64(), key.as_str().map(str::to_owned))).collect::<Vec<_>>()
        });
        if !changed.is_empty() {
            changes.insert(name.clone(), changed.into());
        }
    }
    changes
}

/// The tenants of resources that store the records of each one separately.
fn tenants(resource: Resource) -> Vec<Option<Value>> {
    if resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context) {
        vec![Some("t1".into()), Some("t2".into())]
    } else {
        vec![None]
    }
}

impl Run {
    fn resources(&self) -> Vec<Resource> {
        self.domain.resources().to_vec()
    }
    pub fn resource(&self, name: &str) -> Resource {
        let suffix = format!(".{}", name.trim_start_matches(':'));
        let found = self.resources().into_iter().find(|r| r.name().as_str().ends_with(&suffix));
        found.unwrap_or_else(|| panic!("no resource {name}"))
    }
    fn clear(&self) {
        for resource in self.resources() {
            if resource.data_layer().name().as_str().contains("Mnesia") {
                Mnesia::delete_table(resource).ok();
                Mnesia::create_table(resource).expect("the table can be created");
            } else {
                for tenant in tenants(resource) {
                    Ets::stop_tenant(resource, tenant.as_ref(), None).expect("the table is free");
                }
            }
        }
    }
    /// Everything that is stored.
    fn snapshot(&self) -> Snapshot {
        let resources = self.resources().into_iter().map(|resource| {
            let action = if resource.action("all").is_some() { "all" } else { "read" };
            let mut all = vec![];
            for tenant in tenants(resource) {
                let options = opts! { authorize: false, page: false, tenant: tenant.clone() };
                let query = Query::for_read(Query::new(resource), action, (), ());
                for record in ash::read(query, options).expect("the read works").into_records() {
                    let values = resource.primary_key().iter().map(|key| record.value(*key));
                    let key = tenant.clone().into_iter().chain(values);
                    all.push((key.map(|value| encode::value(&value)).collect(), record));
                }
            }
            let name = resource.name().as_str().rsplit('.').next().expect("a name").to_owned();
            (name, all)
        });
        resources.collect()
    }
    /// A record as it was some operations ago, read for a tenant or for none.
    pub fn record(&self, reference: &Json) -> Record {
        let name = reference[0].as_str().expect("a resource");
        let key = match &reference[1] {
            Json::Array(key) => key.clone(),
            key => vec![key.clone()],
        };
        let back = reference[2].as_u64().expect("a number") as usize;
        let history = self.history.borrow();
        let found = history.iter().rev().skip(back).find_map(|snapshot| {
            snapshot[name].iter().find(|(k, _)| *k == key).map(|(_, record)| record.clone())
        });
        drop(history);
        let mut found = found.unwrap_or_else(|| resume_unwind(Box::new(Skipped)));
        if let Some(tenant) = reference.get(3) {
            found.put_metadata("tenant", decode::value(tenant, self));
        }
        found
    }

    fn op(&self, op: &Json) -> Json {
        match catch_unwind(AssertUnwindSafe(|| self.run(op))) {
            Ok(result) => result,
            Err(panic) if panic.is::<Skipped>() => json!("skipped"),
            Err(panic) => {
                let text = panic.downcast_ref::<String>().cloned();
                let text = text.or_else(|| panic.downcast_ref::<&str>().map(|t| t.to_string()));
                json!({"panic": text})
            }
        }
    }
    fn run(&self, op: &Json) -> Json {
        let action = || decode::name(&op["action"]);
        let resource = || self.resource(op["resource"].as_str().expect("a resource"));
        let input = || decode::map(&op["input"], self);
        let options = || decode::options(&op["options"], self);
        let stream = op["options"]["return_stream?"] == true;
        match op["op"].as_str().expect("an operation") {
            "create" => {
                let (seen, changeset, opts) =
                    self.changeset(Changeset::new(resource()), ActionType::Create, op);
                let result = ash::create_returning_notifications(changeset, opts);
                single(seen, result.map(|(record, sent)| (record.into(), sent)), op)
            }
            "update" => {
                let record = self.record(&op["record"]);
                let (seen, changeset, opts) =
                    self.changeset(Changeset::new(record), ActionType::Update, op);
                let result = ash::update_returning_notifications(changeset, opts);
                single(seen, result.map(|(record, sent)| (record.into(), sent)), op)
            }
            "destroy" => {
                let record = self.record(&op["record"]);
                let (seen, changeset, opts) =
                    self.changeset(Changeset::new(record), ActionType::Destroy, op);
                let result = ash::destroy_returning_notifications(changeset, opts);
                single(seen, result.map(|(record, sent)| (record.into(), sent)), op)
            }
            "bulk_create" => {
                let inputs = op["inputs"].as_array().expect("inputs").iter();
                let inputs: Vec<Map> = inputs.map(|input| decode::map(input, self)).collect();
                if stream {
                    return self::stream(ash::bulk_create_stream(
                        inputs,
                        resource(),
                        action(),
                        options(),
                    ));
                }
                bulk(ash::bulk_create(inputs, resource(), action(), options()))
            }
            "bulk_update" if stream => {
                self::stream(ash::bulk_update_stream(self.target(op), action(), input(), options()))
            }
            "bulk_update" => bulk(ash::bulk_update(self.target(op), action(), input(), options())),
            "bulk_destroy" if stream => self::stream(ash::bulk_destroy_stream(
                self.target(op),
                action(),
                input(),
                options(),
            )),
            "bulk_destroy" => {
                bulk(ash::bulk_destroy(self.target(op), action(), input(), options()))
            }
            "update_many" => {
                let inputs = op["inputs"].as_array().expect("inputs").iter();
                let inputs: Vec<(Value, Map)> = inputs
                    .map(|pair| (decode::value(&pair[0], self), decode::map(&pair[1], self)))
                    .collect();
                bulk(ash::update_many(inputs, resource(), action(), options()))
            }
            "action" => {
                let input = ActionInput::for_action(resource(), action(), input(), options());
                match ash::run_action(input, ()) {
                    Ok(value) => json!({"ok": encode::value(&value)}),
                    Err(error) => json!({"error": encode::error(&error)}),
                }
            }
            "transaction" => {
                let result = ash::transact(&self.resources(), || {
                    let mut results = vec![];
                    for op in op["ops"].as_array().expect("operations") {
                        results.push(self.op(op));
                        // The original does not go on after a rollback.
                        if ash::read(Query::new(self.resource("Group")).limit(1), ()).is_err() {
                            return Ok(results);
                        }
                    }
                    if op["fail"] == true {
                        Err(support::error("transaction"))
                    } else {
                        Ok(results)
                    }
                });
                match result {
                    Ok(results) => json!({"ok": results}),
                    Err(error) => {
                        json!({"error": encode::error(&ash::error::to_error_class(error))})
                    }
                }
            }
            other => panic!("unknown operation {other}"),
        }
    }
    fn target(&self, op: &Json) -> BulkTarget {
        if let Some(records) = op["records"].as_array() {
            let records: Vec<Record> = records.iter().map(|record| self.record(record)).collect();
            return records.into();
        }
        let mut query = Query::new(self.resource(op["resource"].as_str().expect("a resource")));
        for (name, json) in op["query"].as_object().expect("a query") {
            let size = || json.as_u64().expect("a number") as usize;
            query = match name.as_str() {
                "filter" => query.filter(decode::value(json, self)),
                "sort" => query.sort(decode::sort(json)),
                "limit" => query.limit(size()),
                "offset" => query.offset(size()),
                "tenant" => query.set_tenant(decode::value(json, self)),
                "action" => Query::for_read(query, json.as_str().expect("a name"), (), ()),
                other => panic!("unknown part of a query {other}"),
            };
        }
        query.into()
    }

    /// The changeset to run, with the options to run it with. When the scenario asks for a
    /// changeset, also what it looks like.
    fn changeset(
        &self,
        initial: Changeset,
        type_: ActionType,
        op: &Json,
    ) -> (Option<Json>, Changeset, Opts) {
        let action = decode::name(&op["action"]);
        let input = decode::map(&op["input"], self);
        let opts = decode::options(&op["options"], self);
        let steps = op["changeset"].as_array();
        if steps.is_none() && type_ != ActionType::Destroy {
            return (None, initial, opts.action(action).params(input));
        }
        let steps = steps.map(Vec::as_slice).unwrap_or_default();
        let build = steps.iter().position(|step| step == "build").unwrap_or(steps.len());
        let (before, later) = steps.split_at(build);
        let apply = |changeset, steps: &[Json]| {
            steps.iter().fold(changeset, |changeset, step| self.step(changeset, step))
        };
        let changeset = apply(initial, before);
        let build = Opts {
            context: opts.context.clone(),
            actor: opts.actor.clone(),
            tenant: opts.tenant.clone(),
            authorize: opts.authorize,
            private_arguments: opts.private_arguments.clone(),
            skip_unknown_inputs: opts.skip_unknown_inputs.clone(),
            upsert: opts.upsert,
            upsert_identity: opts.upsert_identity,
            upsert_fields: opts.upsert_fields.clone(),
            upsert_condition: opts.upsert_condition.clone(),
            return_skipped_upsert: opts.return_skipped_upsert,
            ..Opts::new()
        };
        let opts = Opts {
            context: None,
            actor: None,
            tenant: None,
            authorize: None,
            private_arguments: None,
            skip_unknown_inputs: None,
            ..opts
        };
        let changeset = match type_ {
            ActionType::Create => Changeset::for_create(changeset, action, input, build),
            ActionType::Update => Changeset::for_update(changeset, action, input, build),
            _ => Changeset::for_destroy(changeset, action, input, build),
        };
        let changeset = apply(changeset, later.get(1..).unwrap_or_default());
        let mut defaults: Vec<&str> = changeset.defaults.iter().map(|name| name.as_str()).collect();
        defaults.sort();
        let atomics: Vec<&str> = changeset.atomics.iter().map(|(name, _)| name.as_str()).collect();
        let seen = json!({
            "valid": changeset.valid,
            "changes": encode::attributes(&changeset.attributes),
            "arguments": encode::attributes(&changeset.arguments),
            "atomics": atomics,
            "defaults": defaults,
        });
        log(json!(["changeset"]));
        (Some(seen), changeset, opts)
    }
    fn step(&self, changeset: Changeset, step: &Json) -> Changeset {
        let argument = |index: usize| decode::value(&step[index], self);
        let name = || decode::name(&step[1]);
        let names = || {
            let names = step[1].as_array().expect("names").iter();
            names.map(|name| decode::name(name).as_str()).collect::<Vec<&str>>()
        };
        match step[0].as_str().expect("a step") {
            "change" => changeset.change_attribute(name(), argument(2)),
            "force" => changeset.force_change_attribute(name(), argument(2)),
            "new" => changeset.change_new_attribute(name(), argument(2)),
            "atomic" => changeset.atomic_update(name(), Expr::from(argument(2))),
            "argument" => changeset.set_argument(name(), argument(2)),
            "filter" => changeset.filter(argument(1)),
            "select" => changeset.select(&names()),
            "load" => changeset.load(decode::names(&step[1])),
            "error" => {
                let error =
                    Keyword::new().with("field", atom!("name")).with("message", argument(1));
                changeset.add_error(error)
            }
            "clear" => changeset.clear_change(name()),
            "delete_argument" => changeset.delete_argument(name()),
            "manage" => support::manage(changeset, &argument(1), &argument(2), &argument(3)),
            "hooks" => add_hooks(changeset, step[1].as_str().expect("a text")),
            "late_hooks" => add_late_hooks(changeset, step[1].as_str().expect("a text")),
            other => panic!("unknown step {other}"),
        }
    }
}

fn single(
    seen: Option<Json>,
    result: ash::Result<(Value, Vec<ash::notifier::Notification>)>,
    op: &Json,
) -> Json {
    let mut json = Object::new();
    match result {
        Ok((value, notifications)) => {
            json.insert("ok".into(), encode::value(&value));
            if op["options"]["return_notifications?"] == true && !notifications.is_empty() {
                let notifications = notifications.iter().map(encode::notification);
                json.insert("notifications".into(), notifications.collect());
            }
        }
        Err(error) => {
            json.insert("error".into(), encode::error(&error));
        }
    }
    json.extend(seen.map(|seen| ("changeset".to_owned(), seen)));
    json.into()
}
fn bulk(result: BulkResult) -> Json {
    let mut json = Object::new();
    let status = match result.status {
        BulkStatus::Success => "success",
        BulkStatus::PartialSuccess => "partial_success",
        BulkStatus::Error => "error",
    };
    json.insert("status".into(), json!(status));
    json.insert("error_count".into(), json!(result.error_count));
    if let Some(errors) = &result.errors {
        json.insert("errors".into(), encode::errors(errors));
    }
    if let Some(records) = &result.records {
        json.insert("records".into(), records.iter().map(encode::record).collect());
    }
    if let Some(notifications) = result.notifications.filter(|sent| !sent.is_empty()) {
        let notifications = notifications.iter().map(encode::notification);
        json.insert("notifications".into(), notifications.collect());
    }
    json.into()
}
fn stream(stream: ash::Result<BulkStream<'_>>) -> Json {
    let stream = match stream {
        Ok(stream) => stream,
        Err(error) => return json!({"error": encode::error(&error)}),
    };
    let items = stream.map(|item| match item {
        BatchItem::Ok(record) => json!(["ok", encode::record(&record)]),
        BatchItem::Error(error) => json!(["error", encode::error(&error)]),
        BatchItem::Notification(notification) => {
            json!(["notification", encode::notification(&notification)])
        }
    });
    json!({"stream": items.collect::<Json>()})
}
