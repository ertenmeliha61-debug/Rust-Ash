//! Tests of notifiers, and of when notifications are sent.

use ash::changeset::{AfterAction, BeforeAction, ManageOpts, ManageType};
use ash::data_layer::mnesia::Mnesia;
use ash::load::LoadStatement;
use ash::notifier::{Notification, Notifier};
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::{ActionType, BulkStrategy};
use ash::tracer::telemetry;
use parking_lot::Mutex;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

thread_local! {
    static RECEIVED: RefCell<Vec<(&'static str, Notification)>> = const { RefCell::new(vec![]) };
}
/// The notifications that this thread sent since the last call.
fn received() -> Vec<Notification> {
    RECEIVED.take().into_iter().map(|(_, notification)| notification).collect()
}
fn names(notifications: &[Notification]) -> Vec<Value> {
    notifications.iter().filter_map(|n| Some(n.data.as_ref()?["name"].clone())).collect()
}
/// Defines notifiers that remember what they receive.
macro_rules! notifiers {
    ($($notifier:ident: $load:expr),* $(,)?) => {$(
        struct $notifier;
        impl Notifier for $notifier {
            fn notify(&self, notification: &Notification) {
                RECEIVED.with_borrow_mut(|all| {
                    all.push((stringify!($notifier), notification.clone()))
                });
            }
            fn load(&self, _resource: Resource, _action: &Action) -> LoadStatement {
                $load
            }
        }
    )*};
}
notifiers! {
    Recorder: LoadStatement::new(),
    Recorder2: LoadStatement::new(),
    LoadingRecorder: LoadStatement::from("comments"),
    LoadingRecorder2: LoadStatement::from("comments"),
}

domain! {
    NotifierDomain;
    resources { allow_unregistered? true }
}

resource! {
    PostLink, domain: NotifierDomain, data_layer: Ets, simple_notifiers: [Recorder];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        update :update { primary? true  require_atomic? false }
    }
    relationships {
        belongs_to :source_post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, Post, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    Comment, domain: NotifierDomain, data_layer: Ets, notifiers: [Recorder];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        update :update { primary? true  require_atomic? false }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships { belongs_to :post, Post, public?: true }
}
resource! {
    Post, domain: NotifierDomain, data_layer: Ets, simple_notifiers: [Recorder];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :update { primary? true  require_atomic? false }
        destroy :destroy { primary? true  notifiers [Recorder2] }
        create :create_with_comment {
            change load(:comments)
            change |changeset, _context| {
                changeset.after_action(|_, post: Record| {
                    let input = map! { post_id: post["id"].clone(), name: "auto" };
                    ash::create(Changeset::for_create(Comment, "create", input, ()), ())?;
                    Ok(post)
                })
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        many_to_many :related_posts, Post {
            public? true
            through PostLink
            source_attribute_on_join_resource :source_post_id
            destination_attribute_on_join_resource :destination_post_id
        }
        has_many :comments, Comment, destination_attribute: :post_id, public?: true
    }
}
resource! {
    PostWithLoads, domain: NotifierDomain, data_layer: Ets,
        notifiers: [LoadingRecorder, LoadingRecorder2, Recorder];

    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships { has_many :comments, Comment, destination_attribute: :post_id, public?: true }
}

fn create_inner() -> Result<Record> {
    let input = map! { name: "inner" };
    ash::create(Changeset::for_create(TransactionalPost, "create", input, ()), ())
}
resource! {
    TransactionalPost, domain: NotifierDomain, data_layer: Mnesia, notifiers: [Recorder];

    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_with_nested {
            change |changeset, _context| {
                changeset.after_action(|_, post: Record| create_inner().map(|_| post))
            }
        }
        create :create_then_fail {
            change |changeset, _context| {
                changeset.after_action(|_, _| -> Result<Record> {
                    create_inner()?;
                    Err("boom".into())
                })
            }
        }
        create :create_then_panic {
            change |changeset, _context| {
                changeset.after_action(|_, _| -> Result<Record> {
                    create_inner()?;
                    panic!("boom")
                })
            }
        }
        read :read_and_create {
            transaction? true
            prepare |query, _context| {
                query.before_action(|query: Query| {
                    create_inner().unwrap();
                    query
                })
            }
        }
        read :read_create_then_panic {
            transaction? true
            prepare |query, _context| {
                query.after_action(|_, _| -> Result<Vec<Record>> {
                    create_inner()?;
                    panic!("boom")
                })
            }
        }
        action :generic_create_then_panic {
            transaction? true
            run |_input, _context| -> Result<Value> {
                create_inner()?;
                panic!("boom")
            }
        }
        action :generic_create_then_fail {
            transaction? true
            run |_input, _context| -> Result<Value> {
                create_inner()?;
                Err("boom".into())
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}
/// Makes sure that the table exists. Tests that use it run one after the other.
fn start_mnesia() -> impl Sized {
    static TEST: Mutex<()> = Mutex::new(());
    let guard = TEST.lock();
    let store = crate::support::start_mnesia(&[TransactionalPost::resource()]);
    // Remove what earlier tests left behind.
    let opts = opts! { strategy: &[BulkStrategy::Stream], return_errors: true };
    let result = ash::bulk_destroy(TransactionalPost::resource(), "destroy", (), opts);
    assert!(result.is_success(), "{result:?}");
    (store, guard)
}

fn create(resource: impl ResourceModule, input: Map) -> Record {
    ash::create(Changeset::for_create(resource, "create", input, ()), ()).unwrap()
}
fn custom(resource: Resource, metadata: Map) -> Notification {
    Notification { domain: resource.domain(), metadata, ..Notification::new(resource) }
}

#[test]
fn writes_send_notifications() {
    let types = || -> Vec<ActionType> {
        received().iter().map(|n| n.action.as_ref().unwrap().type_).collect()
    };
    let post = create(Post, map! { name: "foo" });
    assert_eq!(types(), [ActionType::Create]);
    let post =
        ash::update(Changeset::for_update(&post, "update", map! { name: "bar" }, ()), ()).unwrap();
    assert_eq!(types(), [ActionType::Update]);
    // The action has a notifier of its own.
    ash::destroy(Changeset::for_destroy(&post, "destroy", (), ()), ()).unwrap();
    assert_eq!(types(), [ActionType::Destroy, ActionType::Destroy]);
}

#[test]
fn hooks_can_return_notifications() {
    let changeset = Changeset::for_create(Comment, "create", (), ())
        .before_action(|changeset: Changeset| {
            let notifications = vec![custom(changeset.resource, map! { phase: "before" })];
            BeforeAction { subject: changeset, notifications }
        })
        .after_action(|changeset, record: Record| {
            let notification = |phase| custom(changeset.resource, map! { phase: phase });
            let notifications = vec![notification("after"), notification("later")];
            Ok(AfterAction::with_notifications(record, notifications))
        });
    ash::create(changeset, ()).unwrap();
    let mut phases: Vec<Value> =
        received().iter().filter_map(|n| n.metadata.get_atom("phase").cloned()).collect();
    phases.sort();
    assert_eq!(phases, ["after".into(), "before".into(), "later".into()]);
}

#[test]
fn notifications_without_an_action_have_telemetry() {
    let events = Arc::new(Mutex::new(vec![]));
    let sink = events.clone();
    let this = std::thread::current().id();
    telemetry::attach("notifier_hooks", &["ash", "notifier", "start"], false, move |_, _, data| {
        if std::thread::current().id() == this {
            sink.lock().push(data.clone())
        }
    });
    let changeset =
        Changeset::for_create(Comment, "create", (), ()).before_action(|changeset: Changeset| {
            let notifications = vec![custom(changeset.resource, map! { "custom?": true })];
            BeforeAction { subject: changeset, notifications }
        });
    ash::create(changeset, ()).unwrap();
    telemetry::detach("notifier_hooks");
    assert!(received().iter().any(|n| n.metadata == map! { "custom?": true }));
    let events = events.lock();
    let custom = events.iter().find(|data| data.get_atom("action") == Some(&Value::Nil)).unwrap();
    assert_eq!(custom.get_atom("resource"), Some(&Value::from(Comment::resource())));
}

#[test]
fn nested_actions_send_notifications() {
    let changeset = Changeset::for_create(Post, "create_with_comment", map! { name: "foobar" }, ());
    ash::create(changeset, ()).unwrap();
    let received = received();
    assert!(names(&received).contains(&"auto".into()));
    let post = received.iter().find(|n| n.resource == Some(Post::resource())).unwrap();
    assert_eq!(post.data.as_ref().unwrap().related_list("comments").len(), 1);
}

#[test]
fn notifications_have_unselected_data_and_the_final_changeset() {
    let changeset = Changeset::for_create(Comment, "create", map! { name: "foobar" }, ())
        .before_action(|changeset: Changeset| changeset.set_context(map! { foobar: atom!("baz") }))
        .select(&["id"]);
    ash::create(changeset, ()).unwrap();
    let received = received();
    assert_eq!(names(&received), ["foobar".into()]);
    let context = &received[0].changeset.as_ref().unwrap().context;
    assert_eq!(context.get_atom("foobar"), Some(&Value::atom("baz")));
}

#[test]
fn notifiers_only_see_what_they_load() {
    create(PostWithLoads, map! { name: "test" });
    let received = RECEIVED.take();
    let comments = |notifier: &str| {
        let (_, notification) = received.iter().find(|(name, _)| *name == notifier).unwrap();
        notification.data.as_ref().unwrap()["comments"].clone()
    };
    assert_eq!(comments("LoadingRecorder"), list![]);
    assert_eq!(comments("LoadingRecorder2"), list![]);
    assert!(comments("Recorder").is_not_loaded());
}

#[test]
fn notifications_that_were_made_by_hand_are_loaded() {
    let post = create(PostWithLoads, map! { name: "test" });
    received();
    let resource = PostWithLoads::resource();
    let notification = Notification {
        data: Some(post),
        action: resource.action("create").cloned(),
        for_: Some(vec![&LoadingRecorder, &LoadingRecorder]),
        ..Notification::new(resource)
    };
    assert!(ash::notifier::notify(vec![notification]).is_empty());
    let received = received();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].data.as_ref().unwrap()["comments"], list![]);
}

fn append_and_remove() -> ManageOpts {
    ManageOpts::of_type(ManageType::AppendAndRemove)
}
fn has(notifications: &[Notification], resource: Resource, type_: ActionType) -> bool {
    notifications.iter().any(|n| {
        n.resource == Some(resource) && n.action.as_ref().is_some_and(|a| a.type_ == type_)
    })
}
#[test]
fn managed_relationships_send_notifications() {
    let comment = create(Comment, map! {});
    let changeset = Changeset::for_create(Post, "create", map! { name: "foo" }, ())
        .manage_relationship("comments", &comment, append_and_remove());
    let post = ash::create(changeset, ()).unwrap();
    assert!(has(&received(), Comment::resource(), ActionType::Update));

    let changeset = Changeset::for_create(Post, "create", map! { name: "foo" }, ())
        .manage_relationship("related_posts", vec![post], append_and_remove());
    let post = ash::create(changeset, ()).unwrap();
    assert!(has(&received(), PostLink::resource(), ActionType::Create));

    let post = ash::load(post, "related_posts", ()).unwrap();
    assert_eq!(post.related_list("related_posts").len(), 1);
    let changeset = Changeset::for_update(&post, "update", (), ()).manage_relationship(
        "related_posts",
        Vec::<Record>::new(),
        append_and_remove(),
    );
    let post = ash::update(changeset, ()).unwrap();
    assert!(post.related_list("related_posts").is_empty());
    assert!(has(&received(), PostLink::resource(), ActionType::Destroy));
}

/// The next action only sends its own notification.
fn assert_nothing_was_queued() {
    assert!(received().is_empty());
    create(TransactionalPost, map! { name: "next" });
    assert_eq!(names(&received()), ["next".into()]);
    let posts = ash::read(TransactionalPost, ()).unwrap();
    assert_eq!(posts.iter().map(|post| post["name"].clone()).collect::<Vec<_>>(), ["next".into()]);
}

#[test]
fn rolled_back_writes_do_not_notify() {
    let _guard = start_mnesia();
    let changeset =
        Changeset::for_create(TransactionalPost, "create_then_fail", map! { name: "outer" }, ());
    ash::create(changeset, ()).unwrap_err();
    assert_nothing_was_queued();
}
#[test]
fn rolled_back_generic_actions_do_not_notify() {
    let _guard = start_mnesia();
    let input = ActionInput::for_action(TransactionalPost, "generic_create_then_fail", (), ());
    ash::run_action(input, ()).unwrap_err();
    assert_nothing_was_queued();
}
#[test]
fn rolled_back_reads_do_not_notify() {
    let _guard = start_mnesia();
    let read = || ash::read(TransactionalPost, opts! { action: "read_create_then_panic" });
    assert!(catch_unwind(AssertUnwindSafe(read)).is_err());
    assert_nothing_was_queued();
}
#[test]
fn committed_reads_notify() {
    let _guard = start_mnesia();
    ash::read(TransactionalPost, opts! { action: "read_and_create" }).unwrap();
    assert_eq!(names(&received()), ["inner".into()]);
}
#[test]
fn panics_do_not_notify() {
    let _guard = start_mnesia();
    let resources = [TransactionalPost::resource()];
    let outer = || map! { name: "outer" };
    let actions: [(&str, &dyn Fn()); 5] = [
        ("create", &|| {
            let action = "create_then_panic";
            let changeset = Changeset::for_create(TransactionalPost, action, outer(), ());
            let _ = ash::create(changeset, ());
        }),
        ("generic", &|| {
            let action = "generic_create_then_panic";
            let _ = ash::run_action(ActionInput::for_action(TransactionalPost, action, (), ()), ());
        }),
        ("transact", &|| {
            let _ = ash::transact(&resources, || -> Result<()> {
                create_inner()?;
                panic!("boom")
            });
        }),
        ("bulk_create", &|| {
            let opts = opts! { transaction: BulkTransaction::All, notify: true };
            ash::bulk_create(vec![outer()], TransactionalPost, "create_then_panic", opts);
        }),
        ("bulk_create in batches", &|| {
            let opts = opts! { transaction: BulkTransaction::Batch, notify: true };
            ash::bulk_create(vec![outer()], TransactionalPost, "create_then_panic", opts);
        }),
    ];
    for (name, action) in actions {
        assert!(catch_unwind(AssertUnwindSafe(action)).is_err(), "{name}");
        assert_nothing_was_queued();
        ash::bulk_destroy(resources[0], "destroy", (), opts! { strategy: &[BulkStrategy::Stream] });
    }
}
#[test]
fn custom_transactions_notify_when_they_are_committed() {
    let _guard = start_mnesia();
    let resources = [TransactionalPost::resource()];
    let failed: Result<()> = ash::transact(&resources, || {
        create_inner()?;
        Err("boom".into())
    });
    failed.unwrap_err();
    assert_nothing_was_queued();

    let _guard = (drop(_guard), start_mnesia()).1;
    let failed = ash::transact(&resources, || {
        create_inner()?;
        ash::create_input(TransactionalPost, map! { nope: 1 }, ())
    });
    assert_eq!(failed.unwrap_err().class(), ErrorClass::Invalid);
    assert_nothing_was_queued();

    let _guard = (drop(_guard), start_mnesia()).1;
    let failed = ash::transact(&resources, || {
        create_inner()?;
        ash::data_layer::rollback(resources[0], "something went wrong");
        Ok(())
    });
    failed.unwrap_err();
    assert_nothing_was_queued();

    ash::transact(&resources, || {
        create_inner()?;
        assert!(received().is_empty());
        Ok(())
    })
    .unwrap();
    assert_eq!(names(&received()), ["inner".into()]);
}
#[test]
fn notifications_are_sent_in_order() {
    let _guard = start_mnesia();
    let resources = [TransactionalPost::resource()];
    let create = |name: &str| create(TransactionalPost, map! { name: name });
    let result = ash::transact(&resources, || {
        let first = create("first");
        create("second");
        ash::transact(&resources, || Ok(create("nested")))?;
        ash::update_input(&first, map! { name: "first updated" }, ())?;
        create("third");
        Ok("the last value")
    });
    assert_eq!(result.unwrap(), "the last value");
    let expected = ["first", "second", "nested", "first updated", "third"].map(Value::from);
    assert_eq!(names(&received()), expected);
}
#[test]
fn notifications_of_a_transaction_can_be_returned() {
    let _guard = start_mnesia();
    let opts = opts! { return_notifications: true };
    let created = || Ok(create(TransactionalPost, map! { name: "it" }));
    let (post, notifications) =
        ash::transact_with(&[TransactionalPost::resource()], opts, created).unwrap();
    assert_eq!(post["name"], "it".into());
    assert_eq!(names(&notifications), ["it".into()]);
    assert!(received().is_empty());
}
#[test]
fn notifications_of_nested_actions_are_returned() {
    let _guard = start_mnesia();
    let changeset =
        Changeset::for_create(TransactionalPost, "create_with_nested", map! { name: "outer" }, ());
    let opts = opts! { return_notifications: true };
    let (_, notifications) = ash::create_returning_notifications(changeset, opts).unwrap();
    let mut names = names(&notifications);
    names.sort();
    assert_eq!(names, ["inner".into(), "outer".into()]);
    assert!(received().is_empty());
}
#[test]
fn bulk_creates_in_one_transaction_notify_afterwards() {
    let _guard = start_mnesia();
    let opts = opts! { transaction: BulkTransaction::All, notify: true, return_errors: true };
    let result = ash::bulk_create(vec![map! { name: "bulk" }], TransactionalPost, "create", opts);
    assert!(result.is_success(), "{result:?}");
    assert_eq!(names(&received()), ["bulk".into()]);
    create(TransactionalPost, map! { name: "next" });
    assert_eq!(names(&received()), ["next".into()]);
}
