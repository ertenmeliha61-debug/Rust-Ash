//! Tests of the pub sub notifier.

use ash::changeset::BeforeAction;
use ash::load::LoadStatement;
use ash::notifier::pub_sub::{Broker, Payload, PubSub, PublishOn};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::calculation::Calculation;
use ash::{BulkStatus, CalculationContext};
use std::cell::RefCell;

/// Remembers what this thread broadcasts.
struct Messages;
struct Message {
    topic: String,
    event: String,
    payload: Payload,
}
thread_local! {
    static MESSAGES: RefCell<Vec<Message>> = const { RefCell::new(vec![]) };
}
impl Broker for Messages {
    fn broadcast(&self, topic: &str, event: &str, payload: Payload, _dispatcher: Option<Atom>) {
        let message = Message { topic: topic.into(), event: event.into(), payload };
        MESSAGES.with_borrow_mut(|messages| messages.push(message));
    }
}
/// The messages since the last call.
fn messages() -> Vec<Message> {
    MESSAGES.take()
}
/// The topics and events of messages, sorted.
fn sent(messages: &[Message]) -> Vec<(String, String)> {
    let mut sent: Vec<(String, String)> =
        messages.iter().map(|m| (m.topic.clone(), m.event.clone())).collect();
    sent.sort();
    sent
}
fn was_sent(messages: &[Message], topic: &str, event: &str) -> bool {
    messages.iter().any(|message| message.topic == topic && message.event == event)
}
fn data(message: &Message) -> &Record {
    message.payload.notification().unwrap().data.as_ref().unwrap()
}

domain! {
    PubSubDomain;
    resources { allow_unregistered? true }
}

resource! {
    Post, domain: PubSubDomain, data_layer: Ets, notifiers: [PubSub];

    pub_sub {
        module Messages
        prefix "post"

        publish :destroy, ["foo", :id]
        publish :update, ["foo", :id], previous_values?: true
        publish :update, ["bar", :name], event: "name_change", previous_values?: true
        publish :update_pkey, ["foo", :_pkey], previous_values?: true
        publish :update_with_transform, ["update_with_transform", :name] {
            transform |notification: &Notification| {
                Value::from(notification.data.clone().unwrap())
            }
            filter |notification: &Notification| {
                notification.data.as_ref().unwrap()["name"] == Value::from("george")
            }
        }
        publish_all :update, ["baz", :id], event: "any_update", except: [:update_pkey]
        publish_all :update, ["fiz", :id], event: "any_update", except: [:doesnotexist]
    }
    ets { private? true }
    actions {
        defaults [:read, :destroy]
        create :create { accept :* }
        update :update { require_atomic? false  accept :* }
        update :update_with_transform { require_atomic? false  accept :* }
        update :update_pkey { require_atomic? false  accept :* }
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :name, :string, public?: true
    }
}
resource! {
    User, domain: PubSubDomain, data_layer: Ets, notifiers: [PubSub];

    pub_sub {
        module Messages
        prefix "users"
        delimiter "."
        publish :create, [:id, "created"]
    }
    ets { private? true }
    actions { defaults [create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}
resource! {
    PostWithLoad, domain: PubSubDomain, data_layer: Ets, notifiers: [PubSub];

    pub_sub {
        module Messages
        prefix "post_load"
        publish "named_create", :create, "created", load: [:name], public?: true
        publish :update, "updated", load: [:name]
        publish :destroy, "destroyed", load: [:same_name_count, :has_same_name?]
        publish_all :any_create, :create, "any_created", load: [:name]
    }
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        has_many :same_name_posts, PostWithLoad {
            source_attribute :name
            destination_attribute :name
        }
    }
    aggregates { count :same_name_count, :same_name_posts }
    calculations { calculate :has_same_name?, :boolean, expr(exists(same_name_posts, true)) }
}
resource! {
    TenantPost, domain: PubSubDomain, data_layer: Ets, notifiers: [PubSub];

    multitenancy { strategy :context }
    pub_sub {
        module Messages
        prefix "mt_post"
        publish :update, "updated", load: [:name]
        publish :create, [[:id, :_tenant, :missing], "created", ["all", nil]]
    }
    ets { private? true }
    actions { defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :missing, :string, public?: true
    }
}

struct UpcaseName;
impl Calculation for UpcaseName {
    fn load(&self, _query: &Query, _context: &CalculationContext) -> LoadStatement {
        LoadStatement::from("name")
    }
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let upcase = |record: &Record| record["name"].as_str().unwrap_or_default().to_uppercase();
        Ok(Some(records.iter().map(|record| upcase(record).into()).collect()))
    }
}
resource! {
    PostWithCalcTopic, domain: PubSubDomain, data_layer: Ets, notifiers: [PubSub];

    pub_sub {
        module Messages
        prefix "calc_post"
        // The calculation is only used in the topic, and not loaded explicitly.
        publish_all :create, ["created", :upcased_name]
        publish :update, "updated", transform: :upcased_name
    }
    ets { private? true }
    actions { defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    calculations { calculate :upcased_name, :string, UpcaseName }
}

fn create(resource: Resource, name: &str) -> Record {
    ash::create(Changeset::for_create(resource, "create", map! { name: name }, ()), ()).unwrap()
}
fn update(record: &Record, action: &str, name: &str) -> Record {
    ash::update(Changeset::for_update(record, action, map! { name: name }, ()), ()).unwrap()
}
fn id(record: &Record) -> String {
    record["id"].to_string()
}

#[test]
fn a_topic_contains_values_of_the_record() {
    let post = create(Post::resource(), "ted");
    assert!(messages().is_empty());
    let changeset = Changeset::for_destroy(&post, "destroy", (), ());
    ash::destroy(changeset, opts! { notification_metadata: map! { foo: atom!("bar") } }).unwrap();

    let messages = messages();
    assert_eq!(sent(&messages), [(format!("post:foo:{}", id(&post)), "destroy".to_string())]);
    let notification = messages[0].payload.notification().unwrap();
    assert_eq!(notification.from, Some(std::thread::current().id()));
    assert_eq!(notification.metadata, map! { foo: atom!("bar") });
}

#[test]
fn publications_can_filter_and_transform() {
    let post = create(Post::resource(), "ted");
    update(&post, "update_with_transform", "george");
    update(&post, "update_with_transform", "fred");
    let messages = messages();
    let transformed: Vec<&Message> =
        messages.iter().filter(|m| m.event == "update_with_transform").collect();
    assert_eq!(transformed.len(), 1);
    assert_eq!(transformed[0].topic, "post:update_with_transform:george");
    let record = transformed[0].payload.value().and_then(Value::as_record).unwrap();
    assert_eq!(record["name"], Value::from("george"));
}

#[test]
fn previous_values_publish_to_old_and_new_topics() {
    let post = create(Post::resource(), "ted");
    update(&post, "update", "joe");
    let id = id(&post);
    let expected = [
        ("post:bar:joe".to_string(), "name_change"),
        ("post:bar:ted".to_string(), "name_change"),
        (format!("post:baz:{id}"), "any_update"),
        (format!("post:fiz:{id}"), "any_update"),
        (format!("post:foo:{id}"), "update"),
    ];
    assert_eq!(sent(&messages()), expected.map(|(topic, event)| (topic, event.to_string())));
}

#[test]
fn primary_keys_can_be_part_of_a_topic() {
    let post = create(Post::resource(), "ted");
    let new_id = ash::uuid::generate();
    let changeset = Changeset::for_update(&post, "update_pkey", map! { id: &new_id }, ());
    ash::update(changeset, ()).unwrap();
    let messages = messages();
    assert!(was_sent(&messages, &format!("post:foo:{}", id(&post)), "update_pkey"));
    assert!(was_sent(&messages, &format!("post:foo:{new_id}"), "update_pkey"));
    assert!(!was_sent(&messages, &format!("post:baz:{new_id}"), "any_update"));
    assert!(was_sent(&messages, &format!("post:fiz:{new_id}"), "any_update"));
}

#[test]
fn previous_values_need_the_original_data() {
    create(Post::resource(), "ted");
    let resource = Post::resource();
    let action = |name: &str| resource.action(name).unwrap();
    assert!(PubSub.requires_original_data(resource, action("update")));
    assert!(!PubSub.requires_original_data(resource, action("destroy")));
    messages();

    let opts = || opts! { strategy: &[BulkStrategy::Atomic], return_errors: true };
    let result = ash::bulk_update(resource, "update", map! { name: "fred" }, opts());
    assert_eq!(result.status, BulkStatus::Success, "{result:?}");
    let names: Vec<Value> =
        ash::read(resource, ()).unwrap().iter().map(|post| post["name"].clone()).collect();
    assert_eq!(names, [Value::from("fred")]);
    assert!(messages().is_empty());

    let result = ash::bulk_update(resource, "update", map! { name: "george" }, opts().notify(true));
    assert_eq!(result.status, BulkStatus::Error);
}

#[test]
fn the_delimiter_can_be_changed() {
    let user = create(User::resource(), "Dave");
    let topic = format!("users.{}.created", id(&user));
    assert_eq!(sent(&messages()), [(topic, "create".to_string())]);
}

#[test]
fn alternatives_publish_to_every_combination() {
    let changeset = Changeset::for_create(TenantPost, "create", (), opts! { tenant: "org" });
    let post = ash::create(changeset, ()).unwrap();
    let mut topics: Vec<String> = messages().into_iter().map(|message| message.topic).collect();
    topics.sort();
    // There is no topic for `missing`, which is nil.
    let id = id(&post);
    let mut expected = vec![
        format!("mt_post:{id}:created"),
        format!("mt_post:{id}:created:all"),
        "mt_post:org:created".to_string(),
        "mt_post:org:created:all".to_string(),
    ];
    expected.sort();
    assert_eq!(topics, expected);
}

#[test]
fn publications_load_what_they_ask_for() {
    let post = create(PostWithLoad::resource(), "alice");
    let created = messages();
    let expected = [("post_load:any_created", "any_create"), ("post_load:created", "named_create")];
    assert_eq!(sent(&created), expected.map(|(topic, e)| (topic.to_string(), e.to_string())));
    assert!(created.iter().all(|message| data(message)["name"] == Value::from("alice")));

    update(&post, "update", "bob");
    let updated = messages();
    assert_eq!(updated.len(), 1);
    assert_eq!(data(&updated[0])["name"], Value::from("bob"));

    let opts = opts! { strategy: &[BulkStrategy::Atomic], notify: true, return_errors: true };
    let result = ash::bulk_update(PostWithLoad::resource(), "update", map! { name: "carol" }, opts);
    assert!(result.is_success(), "{result:?}");
    let updated = messages();
    assert_eq!(data(&updated[0])["name"], Value::from("carol"));
}

#[test]
fn a_streaming_bulk_destroy_loads_before_destroying() {
    create(PostWithLoad::resource(), "erin");
    messages();
    let opts = opts! { strategy: &[BulkStrategy::Stream], notify: true, return_errors: true };
    let result = ash::bulk_destroy(PostWithLoad::resource(), "destroy", (), opts);
    assert!(result.is_success(), "{result:?}");
    let messages = messages();
    assert_eq!(messages[0].topic, "post_load:destroyed");
    let data = data(&messages[0]);
    assert_eq!(data["same_name_count"], Value::from(1));
    assert_eq!(data.calculations.get_atom("has_same_name?"), Some(&Value::from(true)));
}

#[test]
fn calculations_can_be_topics_and_payloads() {
    let post = create(PostWithCalcTopic::resource(), "ted");
    assert_eq!(sent(&messages()), [("calc_post:created:TED".to_string(), "create".to_string())]);
    update(&post, "update", "joe");
    let messages = messages();
    assert_eq!(messages[0].payload.value(), Some(&Value::from("JOE")));
}

#[test]
fn loads_use_the_tenant() {
    let tenant = || opts! { tenant: "test_tenant" };
    let changeset = Changeset::for_create(TenantPost, "create", map! { name: "alice" }, tenant());
    let post = ash::create(changeset, ()).unwrap();
    messages();
    let changeset = Changeset::for_update(&post, "update", map! { name: "bob" }, tenant());
    ash::update(changeset, ()).unwrap();
    assert_eq!(data(&messages()[0])["name"], Value::from("bob"));

    let opts = tenant().strategy(&[BulkStrategy::Atomic]).notify(true).return_errors(true);
    let result = ash::bulk_update(TenantPost::resource(), "update", map! { name: "carol" }, opts);
    assert!(result.is_success(), "{result:?}");
    assert_eq!(data(&messages()[0])["name"], Value::from("carol"));
}

#[test]
fn publications_take_the_type_of_their_calculation() {
    let dsl = &PostWithCalcTopic::resource().def().dsl;
    let publications = &dsl.pub_sub.as_ref().unwrap().publications;
    let update = publications.iter().find(|p| p.on == PublishOn::Action(atom!("update"))).unwrap();
    assert_eq!(update.returns, Some(TypeRef::from("string")));
    let publications = &PostWithLoad::resource().def().dsl.pub_sub.as_ref().unwrap().publications;
    let public: Vec<bool> = publications.iter().map(|publication| publication.public).collect();
    assert_eq!(public, [true, false, false, false]);
}

resource! {
    ActionPublisher, domain: PubSubDomain, data_layer: Ets;
    pub_sub { module Messages  publish :create, "created"  publish :update, "updated" }
    ets { private? true }
    actions {
        defaults [:read, :update]
        create :create { notifiers [PubSub] }
    }
    attributes { uuid_primary_key :id }
}
#[test]
fn actions_can_have_the_notifier() {
    // There is only a warning when nothing uses the publications
    for resource in [ActionPublisher::resource(), Post::resource()] {
        assert!(resource.verification().warnings.is_empty());
    }
    let changeset = Changeset::for_create(ActionPublisher, "create", (), ());
    let record = ash::create(changeset, ()).unwrap();
    assert_eq!(sent(&messages()), [("created".to_string(), "create".to_string())]);
    ash::update(Changeset::for_update(&record, "update", (), ()), ()).unwrap();
    assert!(messages().is_empty());
}

#[test]
fn hooks_can_send_to_pub_sub_themselves() {
    let changeset = Changeset::for_create(User, "create", map! { name: "x" }, ());
    let changeset = changeset.before_action(|changeset: Changeset| {
        let notification = Notification {
            action: changeset.action.clone(),
            data: Some(Record::build(changeset.resource, map! { id: "custom" })),
            for_: Some(vec![&PubSub]),
            ..Notification::new(changeset.resource)
        };
        BeforeAction { subject: changeset, notifications: vec![notification] }
    });
    ash::create(changeset, ()).unwrap();
    assert!(was_sent(&messages(), "users.custom.created", "create"));
}
