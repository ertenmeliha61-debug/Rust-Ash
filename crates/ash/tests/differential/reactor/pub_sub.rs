//! Random publications of a resource, and what is broadcast when its actions run.

use super::encode::{self, decode, encode, log, opts, params, take_log};
use super::{Differences, read, silence_panics};
use ash::load::LoadStatement;
use ash::notifier::Notification;
use ash::notifier::pub_sub::{
    BroadcastType, Broker, Payload, PubSub, PubSubDsl, Publication, PublicationFilter,
    PublicationTransform, TopicPart,
};
use ash::prelude::*;
use ash::resource::ActionType;
use ash::{Map, Value};
use serde_json::{Value as Json, json};
use std::sync::Arc;

domain! { TopicsDomain, name: "Topics.Domain"; resources { allow_unregistered? true } }

resource! {
    Note, domain: TopicsDomain, data_layer: Ets, name: "Topics.Note";
    ets { private? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :post, :string, public?: true
    }
    actions { defaults [:read] }
}
// Every case has a copy with its own publications.
resource! {
    Base, domain: TopicsDomain, data_layer: Ets, notifiers: [PubSub], authorizers: [PolicyAuthorizer];
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org  global? true }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :region, :string {
            primary_key? true
            allow_nil? false
            default "eu"
            public? true
        }
        attribute :title, :ci_string, public?: true
        attribute :score, :integer, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :kind, :atom, public?: true, constraints: [one_of: [:plain, :rush]]
        attribute :due, :date, public?: true
        attribute :secret, :string, public?: true, select_by_default?: false
        attribute :org, :string, public?: true
    }
    relationships { has_many :notes, Note, destination_attribute: :post, public?: true }
    calculations {
        calculate :label, :string, expr(title <> "!"), public?: true
        calculate :double, :integer, expr(score * 2), public?: true
    }
    aggregates { count :note_count, :notes, public?: true }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :score { authorize_if actor_attribute_equals(:name, "Root") }
        field_policy :* { authorize_if always() }
    }
    actions {
        default_accept [:id, :region, :title, :score, :tags, :kind, :due, :secret, :org]
        defaults [:read, create: :*, update: :*]
        create :draft { action_select [:id, :title] }
        create :put { upsert? true  upsert_fields [:title, :score] }
        update :edit { require_atomic? false }
        update :bump { accept []  change atomic_update(:score, expr(score + 1)) }
        destroy :destroy { primary? true }
        destroy :drop { require_atomic? false }
        destroy :hide { soft? true  change set_attribute(:title, "hidden") }
    }
}

struct Messages;
impl Broker for Messages {
    fn broadcast(&self, topic: &str, event: &str, payload: Payload, dispatcher: Option<Atom>) {
        let dispatcher = dispatcher.map(|name| format!("{name:?}"));
        log(json!([null, topic, event, sent(&payload), dispatcher]));
    }
    // The original leaves out the event
    fn broadcast_named(
        &self,
        name: Atom,
        topic: &str,
        _event: &str,
        payload: Payload,
        dispatcher: Option<Atom>,
    ) {
        let dispatcher = dispatcher.map(|name| format!("{name:?}"));
        log(json!([format!("{name:?}"), topic, null, sent(&payload), dispatcher]));
    }
}

fn sent(payload: &Payload) -> Json {
    match payload {
        Payload::Notification(notification) => described(notification),
        Payload::Value(value) => json!({ "value": encode(value) }),
        Payload::Broadcast { type_, topic, event, payload } => {
            let type_ = match type_ {
                BroadcastType::PhoenixBroadcast => "phoenix_broadcast",
                _ => "broadcast",
            };
            json!({ "message": type_, "topic": topic, "event": event, "payload": sent(payload) })
        }
    }
}
fn described(notification: &Notification) -> Json {
    let changeset = notification.changeset.as_ref();
    let mut record = notification.data.clone().unwrap();
    let calculations = std::mem::take(&mut record.calculations).into_iter();
    record.calculations =
        calculations.filter(|(key, _)| matches!(key, Value::Atom(_))).collect::<Map>();
    let mut data = encode::record(&record);
    data.as_object_mut().unwrap().remove("secret");
    json!({
        "action": notification.action_name().unwrap().to_string(),
        "data": data,
        "metadata": encode(&notification.metadata.clone().into()),
        "actor": encode(&notification.actor.clone().unwrap_or_default()),
        "tenant": encode(&changeset.and_then(|c| c.tenant.clone()).unwrap_or_default()),
        "valid": changeset.map(|changeset| changeset.valid),
    })
}

// ----------------------------------------------------------------------------------- Definitions

fn filter(name: &str) -> PublicationFilter {
    match name {
        "titled" => Arc::new(|n| n.data.as_ref().unwrap().value("title").to_string().contains('o')),
        _ => Arc::new(|n| n.action.as_ref().unwrap().type_ == ActionType::Create),
    }
}
fn transform(name: &str) -> PublicationTransform {
    if let Some(name) = name.strip_prefix(':') {
        return PublicationTransform::Calculation(name.into());
    }
    let brief = name == "brief";
    PublicationTransform::Function(Arc::new(move |notification| {
        if !brief {
            return Value::Nil;
        }
        let title = notification.data.as_ref().unwrap().value("title");
        map! { title: title, action: notification.action_name() }.into()
    }))
}
fn topic(json: &Json) -> Vec<TopicPart> {
    let part = |part: &Json| match part {
        Json::Null => TopicPart::Nil,
        Json::Array(_) => TopicPart::AnyOf(topic(part)),
        text => match text.as_str().unwrap() {
            name if name.starts_with(':') => TopicPart::Field(name[1..].into()),
            text => TopicPart::Text(text.into()),
        },
    };
    match json {
        Json::Array(parts) => parts.iter().map(part).collect(),
        text => vec![part(text)],
    }
}
fn publication(spec: &Json) -> Publication {
    let on = decode(&spec["on"]).to_string();
    let topic = topic(&spec["topic"]);
    let publication = match (spec["all"] == true, on.as_str()) {
        (false, action) => Publication::action(action, topic),
        (true, "create") => Publication::all(ActionType::Create, topic),
        (true, "update") => Publication::all(ActionType::Update, topic),
        (true, _) => Publication::all(ActionType::Destroy, topic),
    };
    publication.tap(|publication| {
        publication.event = spec["event"].as_str().map(|_| decode(&spec["event"]).to_string());
        publication.previous_values = spec["previous_values?"] == true;
        publication.filter = spec["filter"].as_str().map(filter);
        publication.transform = spec["transform"].as_str().map(transform);
        publication.dispatcher = spec["dispatcher"].as_str().map(|name| name[1..].into());
        if spec["load"].is_array() {
            publication.load = LoadStatement::from_value(&decode(&spec["load"])).unwrap();
        }
        let except = decode(&spec["except"]).wrap_list();
        publication.except = except.iter().map(|name| name.as_text().unwrap().into()).collect();
    })
}
fn define(case: &Json) -> Resource {
    let mut dsl = Base::dsl();
    dsl.name = Atom::new(&format!("Topics.Post{}", case["id"]));
    if case["tenants"] == false {
        dsl.multitenancy = None;
    }
    if case["guarded"] == false {
        dsl.authorizers.clear();
        dsl.policies = Default::default();
    }
    if case["composite"] == false {
        let region = dsl.attributes.iter_mut().find(|a| a.name == "region").unwrap();
        region.primary_key = false;
        region.allow_nil = true;
        region.default = None;
    }
    let section = &case["section"];
    let mut pub_sub = PubSubDsl::new(&Messages);
    pub_sub.prefix = section["prefix"].as_str().map(str::to_owned);
    if let Some(delimiter) = section["delimiter"].as_str() {
        pub_sub.delimiter = delimiter.into();
    }
    pub_sub.broadcast_type = match section["broadcast_type"].as_str() {
        Some(":broadcast") => BroadcastType::Broadcast,
        Some(":phoenix_broadcast") => BroadcastType::PhoenixBroadcast,
        _ => BroadcastType::Notification,
    };
    pub_sub.name = section["name"].as_str().map(|name| name[1..].into());
    pub_sub.filter = section["filter"].as_str().map(filter);
    pub_sub.transform = section["transform"].as_str().map(transform);
    pub_sub.publications =
        case["publications"].as_array().unwrap().iter().map(publication).collect();
    dsl.pub_sub = Some(pub_sub);
    dsl.build().unwrap()
}

// --------------------------------------------------------------------------------------- Running

fn run_op(post: Resource, op: &Json) -> Result<Option<Value>> {
    let opts = opts(&op["opts"]);
    let action = op["action"].as_str().unwrap();
    let input = || params(&op["input"]);
    let get = || {
        let mut read = opts! { authorize: false };
        read.tenant = opts.tenant.clone();
        let posts = ash::read(post, read)?;
        let found = posts.iter().find(|post| post["id"].as_text() == op["id"].as_str());
        found.cloned().ok_or(AshError::from("gone"))
    };
    let bulk = |result: BulkResult| Ok(Some(Value::Opaque(ash::value::Opaque::new(result))));
    match op["op"].as_str().unwrap() {
        "create" => ash::create(Changeset::for_create(post, action, input(), opts), ())
            .map(|record| Some(record.into())),
        "update" => ash::update(Changeset::for_update(&get()?, action, input(), opts), ())
            .map(|record| Some(record.into())),
        "destroy" => ash::destroy(get()?, opts.action(action)).map(|_| None),
        "bulk_create" => {
            let inputs: Vec<Map> = op["input"].as_array().unwrap().iter().map(params).collect();
            bulk(ash::bulk_create(inputs, post, action, opts))
        }
        "bulk_update" => bulk(ash::bulk_update(Query::new(post).sort("id"), action, input(), opts)),
        _ => bulk(ash::bulk_destroy(Query::new(post).sort("id"), action, input(), opts)),
    }
}
fn run(case: &Json) -> Json {
    let post = define(case);
    ash::data_layer::ets::Ets::stop(Note::resource()).unwrap();
    for (name, store) in [("notes", Note::resource()), ("posts", post)] {
        for record in case[name].as_array().unwrap() {
            ash::seed::seed(store, encode::seeded(store, record), ()).unwrap();
        }
    }
    take_log();
    let run = |op: &Json| {
        let result = encode::result(|| run_op(post, op));
        // Results are part of other comparisons
        let result = match (&result["ok"]["status"], &result["ok"]["error_count"]) {
            (Json::String(status), count) => json!(format!("{status} {count}")),
            _ if result["ok"].is_object() => json!("ok"),
            _ => result,
        };
        json!({ "result": result, "sent": take_log() })
    };
    let mut report: Json = case["ops"].as_array().unwrap().iter().map(run).collect();
    encode::number_ids(&mut report);
    encode::rename(&mut report, &post.name());
    report
}
#[test]
fn publications_send_the_same() {
    crate::configure();
    silence_panics();
    let file = read("pub_sub");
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
