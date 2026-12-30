//! What bulk actions write to the log. The logger is global, so these tests have their own program.

use ash::bulk::BulkStatus;
use ash::config::LogLevel;
use ash::data_layer::{self, TransactionReason};
use ash::notifier::{Notification, Notifier};
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use std::cell::RefCell;
use std::sync::{Arc, Once};

thread_local! {
    static LOGGED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
/// Runs something, and returns the warnings that it logged.
fn warnings<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        ash::config::update(|config| {
            config.logger = Arc::new(|level, message| {
                if level >= LogLevel::Warn {
                    LOGGED.with_borrow_mut(|logged| logged.push(message.to_owned()));
                }
            });
        });
    });
    LOGGED.take();
    let result = f();
    (result, LOGGED.take())
}
#[track_caller]
fn assert_logged(logged: &[String], parts: &[&str]) {
    let [message] = logged else { panic!("expected one message: {logged:?}") };
    for part in parts {
        assert!(message.contains(part), "{part:?} is missing in {message}");
    }
}

struct Quiet;
impl Notifier for Quiet {
    fn notify(&self, _: &Notification) {}
}
domain! {
    pub Shop;
    resources { allow_unregistered? true }
}
resource! {
    pub Customer, domain: Shop, data_layer: Ets;
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    ets { private? true  transaction_group :bulk_logs }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :orders, Order }
    aggregates { count :order_count, :orders }
}
resource! {
    pub Order, domain: Shop, data_layer: Ets, simple_notifiers: [Quiet];
    ets { private? true  transaction_group :bulk_logs }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_hook { change after_transaction(|_changeset, result, _context| result) }
        update :update_hook {
            require_atomic? false
            change after_transaction(|_changeset, result, _context| result)
        }
        destroy :destroy_hook {
            require_atomic? false
            change after_transaction(|_changeset, result, _context| result)
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships { belongs_to :customer, Customer, public?: true }
}
fn orders() -> Vec<Map> {
    vec![map! { title: "a" }]
}

#[test]
fn streams_that_only_contain_errors() {
    let stream =
        |opts: Opts| ash::bulk_create_stream(orders(), Order, "create", opts).unwrap().count();
    let (_, logged) = warnings(|| stream(Opts::new()));
    assert_logged(&logged, &["no `return_*` options were set", "set `return_nothing`"]);
    for opts in [
        Opts::new().return_nothing(true),
        Opts::new().return_records(true),
        Opts::new().return_errors(true),
        Opts::new().return_notifications(true),
    ] {
        assert_eq!(warnings(|| stream(opts)).1, Vec::<String>::new());
    }
}

/// With a transaction around all batches, the hooks run inside of it.
#[test]
fn hooks_inside_of_the_transaction() {
    let actions: [(&str, fn(Opts) -> ash::BulkResult); 3] = [
        ("create_hook", |opts| ash::bulk_create(orders(), Order, "create_hook", opts)),
        ("update_hook", |opts| ash::bulk_update(Order, "update_hook", map! { title: "b" }, opts)),
        ("destroy_hook", |opts| ash::bulk_destroy(Order, "destroy_hook", map! {}, opts)),
    ];
    for (name, run) in actions {
        let run = |transaction| {
            ash::bulk_create(orders(), Order, "create", ());
            let opts = Opts::new().strategy(&[BulkStrategy::Stream]).transaction(transaction);
            let (result, logged) = warnings(|| run(opts.batch_size(10)));
            assert_eq!(result.status, BulkStatus::Success, "{result:?}");
            ash::bulk_destroy(Order, "destroy", map! {}, ());
            logged
        };
        assert_eq!(run(BulkTransaction::Batch), Vec::<String>::new());
        assert_eq!(run(BulkTransaction::None), Vec::<String>::new());
        let logged = run(BulkTransaction::All);
        let expected = ["One or more `after_transaction` hooks", name, "ongoing transaction still"];
        assert!(!logged.is_empty());
        logged.into_iter().for_each(|message| assert_logged(&[message], &expected));
    }
}

/// When records are destroyed by a statement, it is too late for their aggregates.
#[test]
fn aggregates_of_destroyed_records() {
    for (strategy, logs) in [
        (BulkStrategy::Atomic, true),
        (BulkStrategy::AtomicBatches, true),
        (BulkStrategy::Stream, false),
    ] {
        ash::create_input(Customer, map! { name: "fred" }, ()).unwrap();
        let opts = Opts::new().strategy(&[strategy]).load("order_count");
        let destroy = |opts: Opts| ash::bulk_destroy(Customer, "destroy", map! {}, opts);
        let (result, logged) = warnings(|| destroy(opts.clone().return_records(true)));
        assert_eq!(result.records.unwrap().len(), 1);
        if logs {
            assert_logged(&logged, &["Customer.destroy is being bulk destroyed", "order_count"]);
        } else {
            assert!(logged.is_empty(), "{logged:?}");
        }
        assert!(warnings(|| destroy(opts)).1.is_empty());
    }
}

/// Notifications can not be sent before the transaction of somebody else is done.
#[test]
fn missed_notifications() {
    const ATOMIC: &[BulkStrategy] = &[BulkStrategy::Atomic];
    let order = || ash::create_input(Order, map! { title: "a" }, ()).unwrap();
    // The messages, and how many notifications are part of the result.
    let in_transaction = |run: &dyn Fn(Opts) -> ash::BulkResult, opts: Opts| {
        let transaction = || {
            let result = run(opts.clone());
            assert!(result.is_success(), "{result:?}");
            Ok(result.notifications.map(|notifications| notifications.len()))
        };
        let reason = TransactionReason::custom();
        let resources = [Order::resource()];
        let run = || data_layer::transaction::<_, AshError>(&resources, None, &reason, transaction);
        let (result, logged) = warnings(run);
        (logged, result.unwrap())
    };
    let notify = || Opts::new().notify(true);
    let (updated, destroyed) = (order(), [order(), order(), order()].to_vec());
    let update =
        |opts| ash::bulk_update(vec![updated.clone()], "update", map! { title: "b" }, opts);
    let destroyed = std::cell::RefCell::new(destroyed);
    let destroy = |opts| {
        let order = destroyed.borrow_mut().pop().unwrap();
        ash::bulk_destroy(vec![order], "destroy", map! {}, opts)
    };
    let update_all = |opts| ash::bulk_update(Order, "update", map! { title: "b" }, opts);
    let destroy_all = |opts| ash::bulk_destroy(Order, "destroy", map! {}, opts);
    for (run, name) in
        [(&update as &dyn Fn(Opts) -> ash::BulkResult, "Order.update"), (&destroy, "Order.destroy")]
    {
        let (logged, _) = in_transaction(run, notify().strategy(&[BulkStrategy::AtomicBatches]));
        assert_logged(&logged, &["Missed 1 notifications in action", name]);
        let opts = notify().strategy(ATOMIC).return_notifications(true);
        assert_eq!(in_transaction(run, opts), (vec![], Some(1)));
        // The strategy that goes through the records leaves them to the transaction.
        let (logged, _) = in_transaction(run, notify().strategy(&[BulkStrategy::Stream]));
        assert!(logged.is_empty(), "{logged:?}");
    }
    ash::bulk_destroy(Order, "destroy", map! {}, ());
    order();
    for (run, name) in [
        (&update_all as &dyn Fn(Opts) -> ash::BulkResult, "Order.update"),
        (&destroy_all, "Order.destroy"),
    ] {
        let (logged, missed) = in_transaction(run, notify().strategy(ATOMIC));
        assert_logged(&logged, &["Missed 1 notifications in action", name]);
        assert_eq!(missed, Some(1));
    }

    // Nobody misses the ones of a resource without notifiers.
    ash::create_input(Customer, map! { name: "fred" }, ()).unwrap();
    let update = |opts| ash::bulk_update(Customer, "update", map! { name: "b" }, opts);
    assert_eq!(in_transaction(&update, notify().strategy(ATOMIC)), (vec![], None));
    let destroy = |opts| ash::bulk_destroy(Customer, "destroy", map! {}, opts);
    assert_eq!(in_transaction(&destroy, notify().strategy(ATOMIC)), (vec![], None));
}
