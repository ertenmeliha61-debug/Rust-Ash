//! `documentation/dsls/DSL-Ash.Notifier.PubSub.md`

use super::*;
use crate::support::{see, seen};
use ash::notifier::Notification;
use ash::notifier::pub_sub::{Broker, Payload};

/// Remembers what is broadcast, as `topic event`.
struct Endpoint;
impl Broker for Endpoint {
    fn broadcast(&self, topic: &str, event: &str, _: Payload, _: Option<Atom>) {
        see(format!("{topic} {event}"));
    }
}
/// Shows what the payload looks like.
struct Shapes;
impl Broker for Shapes {
    fn broadcast(&self, topic: &str, _: &str, payload: Payload, _: Option<Atom>) {
        see(format!("{topic} {payload:?}"));
    }
}

/// A resource whose actions are published.
macro_rules! published {
    ($name:ident { $($pub_sub:tt)* } $($sections:tt)*) => {
        resource! {
            pub $name, domain: Guides, data_layer: Ets, notifiers: [PubSub];
            ets { private? true }
            pub_sub { $($pub_sub)* }
            attributes {
                integer_primary_key :id, writable?: true
                attribute :user_id, :integer, public?: true
                attribute :team_id, :integer, public?: true
                attribute :name, :string, public?: true
            }
            actions {
                default_accept :*
                defaults [:read, :destroy, create: :*, update: :*]
                update :assign { accept [:name]  require_atomic? false }
            }
            $($sections)*
        }
    };
}
published! {
    User {
        module Endpoint
        prefix "user"
        publish :update, ["updated", :_pkey]
    }
}
published! {
    Topics {
        module Endpoint
        prefix "user"
        publish :create, ["created", :user_id]
        publish :update, ["updated", :user_id], previous_values?: true
    }
}
published! {
    Alternatives {
        module Endpoint
        publish :create, [[:team_id, :_tenant], "updated", [:id, nil]]
    }
    multitenancy { strategy :context }
}
published! {
    Rabbit {
        module Endpoint
        prefix "user"
        delimiter "."
        publish :create, ["created", :id]
    }
}
published! {
    Events {
        module Endpoint
        prefix "post"
        publish :destroy, ["destroyed", :id]
        publish :update, ["updated", :name], event: "name_change"
        publish "my_event", :assign, "assigned"
        publish_all :create, "created"
        publish_all "my_creates", :create, "created"
    }
}
published! {
    Loading {
        module Endpoint
        prefix "post"
        publish :create, ["created", :name] {
            load [:comment_count, author: [:shout]]
            filter |notification: &Notification| {
                let post = notification.data.as_ref().unwrap();
                see(format!("{} by {}", post["comment_count"], post["author"].field("shout")));
                true
            }
        }
    }
    relationships {
        belongs_to :author, Author { public? true  attribute_type :integer }
        has_many :comments, User { destination_attribute :team_id }
    }
    aggregates { count :comment_count, :comments }
}
resource! {
    pub Author, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :name, :string, public?: true
    }
    calculations { calculate :shout, :string, expr(name <> "!") }
}
published! {
    Shaped {
        module Shapes
        broadcast_type :broadcast
        filter |notification: &Notification| {
            notification.data.as_ref().unwrap()["name"] != "secret".into()
        }
        transform |notification: &Notification| notification.data.as_ref().unwrap().value("name")
        publish :create, "created"
        publish :update, "updated" {
            transform |notification: &Notification| {
                Value::from(notification.action_name().unwrap())
            }
        }
    }
}

fn create_in<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::create_input(T::resource(), input, ()).unwrap()
}
fn sent(f: impl FnOnce()) -> Vec<String> {
    seen();
    f();
    let mut sent = seen();
    sent.sort();
    sent
}

#[test]
fn primary_keys() {
    let user = create_in(User, map! { id: 1 });
    let sent = sent(|| drop(ash::update_input(&user, map! { name: "x" }, ()).unwrap()));
    assert_eq!(sent, ["user:updated:1 update"]);
}

#[test]
fn topics() {
    let mut post = None;
    let created = sent(|| post = Some(create_in(Topics, map! { id: 1, user_id: 1, team_id: 5 })));
    assert_eq!(created, ["user:created:1 create"]);
    let mut post = post.unwrap();
    let mut update = |action: &str, input: Map| {
        sent(|| post = ash::update_input(&post, input, opts! { action: action }).unwrap())
    };
    // Both values, when it changes
    let moved = update("update", map! { user_id: 2 });
    assert_eq!(moved, ["user:updated:1 update", "user:updated:2 update"]);
    assert_eq!(update("update", map! { name: "x" }), ["user:updated:2 update"]);
    // Nothing is sent for a `nil`
    assert_eq!(update("update", map! { user_id: Value::Nil }), ["user:updated:2 update"]);
    assert!(sent(|| drop(create_in(Topics, map! { id: 2 }))).is_empty());
}

#[test]
fn every_combination_of_changes() {
    resource! {
        pub Moving, domain: Guides, data_layer: Ets, notifiers: [PubSub];
        ets { private? true }
        pub_sub {
            module Endpoint
            publish :update, [:user_id, :team_id], previous_values?: true
        }
        attributes {
            integer_primary_key :id, writable?: true
            attribute :user_id, :integer, public?: true
            attribute :team_id, :integer, public?: true
        }
        actions { default_accept :*  defaults [create: :*, update: :*] }
    }
    let record = create_in(Moving, map! { id: 1, user_id: 1, team_id: 5 });
    let sent = sent(|| {
        ash::update_input(&record, map! { user_id: 2, team_id: 6 }, ()).unwrap();
    });
    assert_eq!(sent, ["1:5 update", "1:6 update", "2:5 update", "2:6 update"]);
}

#[test]
fn alternatives() {
    let sent = sent(|| {
        let input = map! { id: 50, team_id: 1 };
        ash::create_input(Alternatives, input, opts! { tenant: "org_1" }).unwrap();
    });
    let expected = ["1:updated", "1:updated:50", "org_1:updated", "org_1:updated:50"];
    assert_eq!(sent, expected.map(|topic| format!("{topic} create")));
}

#[test]
fn delimiters() {
    let sent = sent(|| drop(create_in(Rabbit, map! { id: 1 })));
    assert_eq!(sent, ["user.created.1 create"]);
}

#[test]
fn events() {
    let mut post = None;
    let created = sent(|| post = Some(create_in(Events, map! { id: 1, name: "a" })));
    assert_eq!(created, ["post:created create", "post:created my_creates"]);
    let post = post.unwrap();
    let update = |action: &str| {
        let opts = opts! { action: action };
        sent(|| drop(ash::update_input(&post, map! { name: "b" }, opts).unwrap()))
    };
    assert_eq!(update("update"), ["post:updated:b name_change"]);
    assert_eq!(update("assign"), ["post:assigned my_event"]);
    let destroyed = sent(|| drop(ash::destroy(&post, ()).unwrap()));
    assert_eq!(destroyed, ["post:destroyed:1 destroy"]);
}

#[test]
fn loading_data() {
    create_in(Author, map! { id: 7, name: "ted" });
    create_in(User, map! { id: 1, team_id: 1 });
    let sent = sent(|| drop(create_in(Loading, map! { id: 1, name: "a", author_id: 7 })));
    assert_eq!(sent, ["1 by ted!", "post:created:a create"]);
}

#[test]
fn payloads() {
    let mut post = None;
    let created = sent(|| post = Some(create_in(Shaped, map! { id: 1, name: "a" })));
    assert_eq!(created.len(), 1);
    for part in ["created", "create", "\"a\""] {
        assert!(created[0].contains(part), "{created:?}");
    }
    // The transform of a publication wins.
    let updated = sent(|| {
        ash::update_input(&post.unwrap(), map! { name: "b" }, ()).unwrap();
    });
    assert!(updated[0].contains(":update") && !updated[0].contains("\"b\""), "{updated:?}");
    assert!(sent(|| drop(create_in(Shaped, map! { id: 2, name: "secret" }))).is_empty());
}
