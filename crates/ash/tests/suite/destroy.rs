//! Destroy actions.

use crate::support::{
    AdminByRecord, AtomicOnly, assert_error, clear, see, seen, stored, stored_values,
};
use ash::changeset::{ManageOpts, ManageType};
use ash::data_layer::ets::Ets;
use ash::notifier::{Notification, Notifier};
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::resource::manual::ManualResult;
use ash::value::RecordState;

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

struct Recorder;
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        see(notification.action_name().map(|name| name.to_string()).unwrap_or_default());
    }
}

resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :soft_with_confirm {
            accept []
            soft? true
            require_atomic? false
            argument :confirm, :string, allow_nil?: false
            change |changeset, _context| changeset.before_action(|changeset| {
                if changeset.get_argument("confirm") == Value::from("CONFIRM") {
                    return changeset;
                }
                changeset.add_error(AshError::invalid_attribute("confirm", "Type CONFIRM to confirm"))
            })
        }
        destroy :manual {
            accept []
            manual |changeset, _context| {
                let data = changeset.data_record().unwrap();
                Ok(ash::destroy(data, Opts::new().return_destroyed(true))?.unwrap())
            }
        }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :posts, Post, destination_attribute: :author_id, public?: true }
}
resource! {
    pub Post, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :soft { soft? true  require_atomic? false  change set_attribute(:tag, "archived") }
        destroy :soft_atomic { soft? true  change set_attribute(:tag, "archived") }
        destroy :manual_with_notifications {
            accept []
            require_atomic? false
            manual |changeset, _context| {
                let record = changeset.data_record().unwrap().clone();
                let mut extra = Notification::new(changeset.resource);
                extra.metadata = map! { manual: true };
                extra.action = changeset.action.clone();
                Ok(ManualResult { record, notifications: vec![extra] })
            }
        }
        destroy :only_garbage { change filter(expr(tag == "garbage")) }
        destroy :hooks {
            require_atomic? false
            change |changeset, _context| changeset
                .before_action(|changeset| { see("before_action"); changeset })
                .after_action(|_, record| { see("after_action"); Ok(record) })
                .after_transaction(|_, result| { see(format!("after_transaction {}", result.is_ok())); result })
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :tag, :string, default: "garbage", public?: true
    }
    relationships { belongs_to :author, Author, public?: true }
}

fn post(title: &str) -> Record {
    let created = ash::create_input(Post, map! { title: title }, ()).unwrap();
    seen();
    created
}
fn destroy(record: &Record, action: &str, opts: Opts) -> ash::Result<Option<Record>> {
    ash::destroy(record, opts.action(action))
}

#[test]
fn removes_the_record() {
    let (first, second) = (post("a"), post("b"));
    assert!(ash::destroy(&first, ()).unwrap().is_none());
    assert_eq!(stored_values(Post::resource(), "title"), [second["title"].clone()]);
    assert_eq!(seen(), ["destroy"]);
}

#[test]
fn returns_the_record_and_notifications_on_request() {
    let created = post("a");
    let opts = Opts::new().return_destroyed(true).return_notifications(true);
    let (destroyed, notifications) = ash::destroy_returning_notifications(&created, opts).unwrap();
    let destroyed = destroyed.unwrap();
    assert_eq!(destroyed["id"], created["id"]);
    assert_eq!(destroyed.state, RecordState::Deleted);
    assert_eq!(notifications.len(), 1);
    assert!(seen().is_empty() && stored(Post::resource()).is_empty());
}

#[test]
fn filters_have_to_match() {
    let created = post("a");
    let updated = ash::update_input(&created, map! { tag: "gold" }, ()).unwrap();
    let error = destroy(&updated, "only_garbage", Opts::new()).unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    assert_eq!(stored(Post::resource()).len(), 1);
    assert!(destroy(&post("b"), "only_garbage", Opts::new()).is_ok());
}

#[test]
fn hooks_run_in_order() {
    destroy(&post("a"), "hooks", Opts::new()).unwrap();
    // Without a transaction, notifications are sent as soon as the record is gone.
    assert_eq!(seen(), ["before_action", "hooks", "after_action", "after_transaction true"]);
}

#[test]
fn hooks_can_refuse() {
    let fred = ash::create_input(Author, map! { name: "fred" }, ()).unwrap();
    let confirm = |text: &str| {
        let changeset =
            Changeset::for_destroy(&fred, "soft_with_confirm", map! { confirm: text }, ());
        ash::destroy(changeset, ())
    };
    assert_error(confirm("NOT CONFIRMED"), "Type CONFIRM to confirm");
    assert!(confirm("CONFIRM").is_ok());
}

#[test]
fn soft_destroys_update() {
    for action in ["soft", "soft_atomic"] {
        let created = post("a");
        assert!(destroy(&created, action, Opts::new()).unwrap().is_none());
        let opts = Opts::new().action(action).return_destroyed(true).return_notifications(true);
        let (destroyed, notifications) =
            ash::destroy_returning_notifications(&created, opts).unwrap();
        assert_eq!(destroyed.unwrap()["tag"], Value::from("archived"));
        assert_eq!(notifications.len(), 1);
    }
    assert_eq!(stored_values(Post::resource(), "tag"), vec![Value::from("archived"); 2]);
}

#[test]
fn manual_destroys_replace_the_data_layer() {
    let fred = ash::create_input(Author, map! { name: "fred" }, ()).unwrap();
    assert!(destroy(&fred, "manual", Opts::new()).unwrap().is_none());
    assert!(stored(Author::resource()).is_empty());
}

#[test]
fn notifications_of_manual_destroys_are_kept() {
    let opts = Opts::new()
        .action("manual_with_notifications")
        .return_destroyed(true)
        .return_notifications(true);
    let (_, notifications) = ash::destroy_returning_notifications(post("a"), opts).unwrap();
    assert_eq!(notifications.len(), 2);
    assert!(notifications.iter().any(|n| n.metadata == map! { manual: true }));
    destroy(&post("b"), "manual_with_notifications", Opts::new()).unwrap();
    assert_eq!(seen(), ["manual_with_notifications"; 2]);
}

#[test]
fn relationships_are_loaded_before_the_record_is_gone() {
    let posts = list![post("b"), post("a")];
    let changeset = Changeset::for_create(Author, "create", map! { name: "fred" }, ())
        .manage_relationship("posts", posts, ManageOpts::of_type(ManageType::AppendAndRemove));
    let fred = ash::create(changeset, ()).unwrap();
    let load = ("posts", Query::new(Post).sort("title"));
    let opts = Opts::new().return_destroyed(true).load(load);
    let destroyed = ash::destroy(&fred, opts).unwrap().unwrap();
    let titles: Vec<Value> =
        destroyed.related_list("posts").iter().map(|post| post["title"].clone()).collect();
    assert_eq!(titles, ["a", "b"].map(Value::from));
}

// ----------------------------------------------------------------------------------- Authorization

resource! {
    pub Guarded, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        destroy :soft { soft? true  require_atomic? false  change set_attribute(:name, "gone") }
    }
    validations { validate AtomicOnly, on: [:destroy] }
    policies {
        policy action_type([:create, :read]) { authorize_if always() }
        policy action_type(:destroy) { authorize_if AdminByRecord }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}

#[test]
fn destroys_are_authorized() {
    for (action, left) in [("destroy", vec![]), ("soft", vec![Value::from("gone")])] {
        clear(Guarded::resource());
        let record = ash::create_input(Guarded, map! { name: "bar" }, ()).unwrap();
        let run = |admin: bool| {
            let opts = Opts::new().actor(map! { admin: admin }).authorize(true);
            destroy(&record, action, opts)
        };
        assert_eq!(run(false).unwrap_err().class(), ErrorClass::Forbidden, "{action}");
        assert_eq!(stored_values(Guarded::resource(), "name"), [Value::from("bar")]);
        run(true).unwrap();
        assert_eq!(stored_values(Guarded::resource(), "name"), left, "{action}");
    }
}
