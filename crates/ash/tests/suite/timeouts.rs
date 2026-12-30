//! Once an action has failed with a timeout, nothing is written, and no statement runs any more.

use crate::database::{Database, SLOW, completed, statements};
use crate::support::stored_values;
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::{BulkResult, ErrorKind, process};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

domain! { pub Work; resources { allow_unregistered? true } }

macro_rules! jobs {
    ($name:ident, $group:ident) => {
        resource! {
            pub $name, domain: Work, data_layer: Database;
            ets { transaction_group :$group }
            attributes {
                uuid_primary_key :id
                attribute :state, :string, public?: true
            }
            actions {
                defaults [:read, :destroy, create: :*, update: :*]
                create :create_outside { accept [:state]  transaction? false }
                update :plain { accept [:state]  require_atomic? false  atomic_upgrade? false }
                update :outside {
                    accept [:state]  require_atomic? false  atomic_upgrade? false  transaction? false
                }
                update :atomic_outside { accept [:state]  transaction? false }
                update :hooked {
                    accept [:state]  require_atomic? false
                    change before_action(|changeset, _| changeset)
                }
                destroy :destroy_outside { transaction? false }
            }
        }
    };
}
/// Fails after 40 ms, although everything that is slow takes longer.
fn soon() -> Opts {
    opts! { timeout: 40, return_errors: true, return_records: true }
}
/// Fails unless there was a timeout, and no slow statement ran longer than that. How long the action
/// took says nothing on a busy machine.
fn failed_in_time(resource: Resource, error: AshError) {
    assert!(error.has_kind(ErrorKind::Timeout), "{error}");
    // What still runs would be done by now.
    thread::sleep(SLOW + Duration::from_millis(20));
    assert_eq!(completed(resource), 0);
}
/// Waits for something that another thread does.
fn wait_until(is_done: impl Fn() -> bool) {
    let started = Instant::now();
    while !is_done() && started.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(5));
    }
}
fn error_of(result: BulkResult) -> AshError {
    assert_eq!(result.records.unwrap_or_default(), []);
    result.errors.unwrap().remove(0)
}

jobs!(Created, created);
#[test]
fn creates() {
    let slow = || map! { state: "slow" };
    for action in ["create", "create_outside"] {
        let result = ash::create_input(Created, slow(), soon().action(action));
        failed_in_time(Created::resource(), result.unwrap_err());
    }
    for transaction in [BulkTransaction::Batch, BulkTransaction::All, BulkTransaction::None] {
        let opts = soon().transaction(transaction);
        let result = ash::bulk_create([map! { state: "a" }, slow()], Created, "create", opts);
        failed_in_time(Created::resource(), error_of(result));
    }
    assert_eq!(stored_values(Created::resource(), "state"), []);
    ash::create_input(Created, slow(), opts! { timeout: 10_000 }).unwrap();
    assert_eq!(stored_values(Created::resource(), "state"), ["slow".into()]);
}

jobs!(Updated, updated);
#[test]
fn updates() {
    let job = ash::create_input(Updated, map! { state: "new" }, ()).unwrap();
    let slow = || map! { state: "slow" };
    for action in ["update", "plain", "hooked", "outside", "atomic_outside"] {
        let result = ash::update_input(&job, slow(), soon().action(action));
        failed_in_time(Updated::resource(), result.unwrap_err());
        assert_eq!(stored_values(Updated::resource(), "state"), ["new".into()], "{action}");
    }
    for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
        for transaction in [BulkTransaction::Batch, BulkTransaction::All, BulkTransaction::None] {
            let opts = soon().transaction(transaction).strategy(&[strategy]);
            let result = ash::bulk_update(Updated, "update", slow(), opts);
            failed_in_time(Updated::resource(), error_of(result));
            let stored = stored_values(Updated::resource(), "state");
            assert_eq!(stored, ["new".into()], "{strategy:?} {transaction:?}");
        }
    }
    ash::update_input(&job, slow(), opts! { timeout: 10_000, action: "plain" }).unwrap();
    assert_eq!(stored_values(Updated::resource(), "state"), ["slow".into()]);
}

jobs!(Destroyed, destroyed);
#[test]
fn destroys() {
    let job = ash::create_input(Destroyed, map! { state: "slow" }, ()).unwrap();
    assert_eq!(completed(Destroyed::resource()), 1);
    for action in ["destroy", "destroy_outside"] {
        failed_in_time(
            Destroyed::resource(),
            ash::destroy(&job, soon().action(action)).unwrap_err(),
        );
    }
    let opts = soon().strategy(&[BulkStrategy::Stream]);
    failed_in_time(
        Destroyed::resource(),
        error_of(ash::bulk_destroy(Destroyed, "destroy", (), opts)),
    );
    assert_eq!(stored_values(Destroyed::resource(), "state"), ["slow".into()]);
    ash::destroy(&job, opts! { timeout: 10_000 }).unwrap();
    assert_eq!(stored_values(Destroyed::resource(), "state"), []);
}

jobs!(SlowJob, slow_jobs);
#[test]
fn reads_end_their_statement() {
    let resource = SlowJob::resource();
    failed_in_time(SlowJob::resource(), ash::read(SlowJob, soon()).unwrap_err());
    assert_eq!(statements(resource), ["read in transaction, deadline"]);
    let page = soon().page(ash::page::PageOpts {
        limit: Some(1),
        count: Some(true),
        ..Default::default()
    });
    failed_in_time(
        SlowJob::resource(),
        ash::read(SlowJob::query().sort("state"), page).unwrap_err(),
    );
    let ran = statements(resource);
    assert!(ran.iter().all(|statement| statement.ends_with("in transaction, deadline")), "{ran:?}");
    // Without a timeout, a read needs no transaction.
    ash::read(SlowJob, ()).unwrap();
    assert_eq!(statements(resource), ["read in nothing"]);
}

jobs!(Job, jobs);
#[test]
fn nothing_begins_after_the_timeout() {
    static LATE: Mutex<Vec<String>> = Mutex::new(vec![]);
    let query = Job::query().after_action(|_, records: Vec<Record>| {
        thread::sleep(Duration::from_millis(80));
        for result in [
            ash::read(Job, ()).map(|_| ()),
            ash::create_input(Job, map! { state: "late" }, ()).map(|_| ()),
            ash::transact(&[Job::resource()], || Ok(())),
        ] {
            LATE.lock().unwrap().push(result.unwrap_err().to_string());
        }
        Ok(records)
    });
    let error = ash::read(query, soon()).unwrap_err();
    assert!(error.has_kind(ErrorKind::Timeout), "{error}");
    wait_until(|| LATE.lock().unwrap().len() == 3);
    let late = std::mem::take(&mut *LATE.lock().unwrap());
    assert_eq!(late.len(), 3);
    assert!(late.iter().all(|error| error.contains("Job.read timed out after 40ms")), "{late:?}");
    assert_eq!(stored_values(Job::resource(), "state"), []);
}

jobs!(Followed, followed);
#[test]
fn what_an_action_leaves_behind_goes_on_when_it_was_done_in_time() {
    static FOLLOWED_UP: AtomicUsize = AtomicUsize::new(0);
    let query = Followed::query().after_action(|_, records: Vec<Record>| {
        process::spawn(&[], || {
            thread::sleep(Duration::from_millis(600));
            ash::create_input(Followed, map! { state: "later" }, ()).unwrap();
            FOLLOWED_UP.fetch_add(1, Ordering::SeqCst);
        });
        Ok(records)
    });
    ash::read(query, opts! { timeout: 500 }).unwrap();
    wait_until(|| FOLLOWED_UP.load(Ordering::SeqCst) > 0);
    assert_eq!(FOLLOWED_UP.load(Ordering::SeqCst), 1);
}

resource! {
    pub Note, domain: Work, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    actions {
        defaults [:read]
        create :create {
            primary? true
            accept [:text]
            change before_action(|changeset, _| {
                thread::sleep(Duration::from_millis(80));
                changeset
            })
        }
    }
}
/// `Ets` can not end anything, but a write that has not begun yet does not happen.
#[test]
fn layers_without_deadlines_do_not_begin_to_write() {
    let result = ash::create_input(Note, map! { text: "late" }, soon());
    let error = result.unwrap_err();
    assert!(error.has_kind(ErrorKind::Timeout), "{error}");
    thread::sleep(Duration::from_millis(150));
    assert_eq!(stored_values(Note::resource(), "text"), []);
}
