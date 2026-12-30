//! Tests of the ETS data layer on its own, without running actions.

use ash::data_layer::ets::Ets;
use ash::data_layer::{
    self, BulkCreateOptions, BulkUpdateOptions, DlResult, Feature, TransactionReason, Upserted,
};
use ash::domain::DomainDsl;
use ash::prelude::*;
use ash::resource::*;
use ash::value::Range;
use ash::{AsOf, ErrorKind};
use chrono::{DateTime, TimeZone, Utc};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Barrier, LazyLock};
use std::thread;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------- Resources

static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    DomainDsl::new("EtsLayer").tap(|dsl| dsl.allow_unregistered = true).build().unwrap()
});
fn define(name: &str, options: Keyword) -> ResourceDsl {
    ResourceDsl::new(name)
        .tap(|dsl| {
            dsl.domain = Some((*DOMAIN).into());
            dsl.data_layer = Some(&Ets);
            let section = DslSection { options, ..Default::default() };
            dsl.sections.insert(atom!("ets"), section);
        })
        .add(Attribute { writable: true, ..Attribute::uuid_primary_key("id") })
        .add(DefaultAction { type_: ActionType::Read, accept: None })
        .add(DefaultAction { type_: ActionType::Create, accept: Some(Accept::All) })
        .add(DefaultAction { type_: ActionType::Update, accept: Some(Accept::All) })
        .add(DefaultAction { type_: ActionType::Destroy, accept: None })
}
fn public(attribute: Attribute) -> Attribute {
    Attribute { public: true, ..attribute }
}
fn private() -> Keyword {
    kw! { "private?": true }
}
fn group(name: &str) -> Keyword {
    kw! { transaction_group: Atom::new(name) }
}

static USER: LazyLock<Resource> = LazyLock::new(|| {
    define("EtsLayer.User", private())
        .add(public(Attribute::new("name", "string")))
        .add(public(Attribute::new("age", "integer")))
        .add(Attribute {
            writable: true,
            public: true,
            ..Attribute::update_timestamp("updated_at")
        })
        .build()
        .unwrap()
});
static EVENT: LazyLock<Resource> = LazyLock::new(|| {
    define("EtsLayer.Event", private())
        .tap(|dsl| {
            dsl.attributes.clear();
            dsl.default_actions.truncate(2);
            dsl.require_primary_key = false;
        })
        .add(public(Attribute::new("name", "string")))
        .build()
        .unwrap()
});

fn changeset(resource: Resource, params: Map) -> Changeset {
    let changeset = Changeset::for_create(resource, "create", params, ());
    assert!(changeset.valid, "{:?}", changeset.errors);
    changeset
}
fn create(resource: Resource, params: Map) -> DlResult<Record> {
    data_layer::create(resource, &changeset(resource, params))
}
fn update(record: &Record, params: Map) -> DlResult<Record> {
    let changeset = Changeset::for_update(record, "update", params, ());
    assert!(changeset.valid, "{:?}", changeset.errors);
    data_layer::update(record.resource, &changeset)
}
fn destroy(record: &Record) -> DlResult<()> {
    let changeset = Changeset::for_destroy(record, "destroy", (), ());
    data_layer::destroy(record.resource, &changeset)
}
fn read(query: impl Into<Query>) -> Vec<Record> {
    let query = query.into();
    data_layer::run_query(query.data_layer_query().unwrap(), query.resource).unwrap()
}
fn values(records: &[Record], field: &str) -> Vec<Value> {
    records.iter().map(|record| record.value(field)).collect()
}
fn names(query: impl Into<Query>) -> Vec<Value> {
    values(&read(query), "name")
}
fn strings<const N: usize>(values: [&str; N]) -> Vec<Value> {
    values.map(Value::from).to_vec()
}
fn transact<T>(resource: Resource, f: impl FnMut() -> Result<T>) -> Result<T> {
    data_layer::transaction(&[resource], None, &TransactionReason::custom(), f)
}
fn new_id() -> Value {
    ash::uuid::generate().into()
}
fn user(name: &str, age: i64) -> Record {
    create(*USER, map! { name: name, age: age }).unwrap()
}

// ---------------------------------------------------------------------------------- Records

#[test]
fn records_are_stored_in_the_order_of_their_keys() {
    let mut ids: Vec<Value> = (0..20).map(|_| new_id()).collect();
    for id in &ids {
        create(*USER, map! { id: id }).unwrap();
    }
    ids.sort();
    assert_eq!(values(&read(*USER), "id"), ids);
}

#[test]
fn creating_updating_and_destroying() {
    let mike = user("Mike", 37);
    assert_eq!(mike.state, ash::value::RecordState::Loaded);
    assert_eq!(read(*USER), vec![mike.clone()]);

    let error = create(*USER, map! { id: mike["id"].clone(), name: "Joe" }).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::InvalidChanges);
    assert_eq!(error.get_message(), Some("has already been taken"));
    assert_eq!(names(*USER), strings(["Mike"]));

    let joe = update(&mike, map! { name: "Joe" }).unwrap();
    assert_eq!((&joe["name"], &joe["age"]), (&"Joe".into(), &37.into()));
    assert_eq!(names(*USER), strings(["Joe"]));

    destroy(&mike).unwrap();
    assert_eq!(read(*USER), vec![]);
    let error = update(&mike, map! { name: "Zoe" }).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
    // Destroying what is gone is no problem, unless something is expected of the record.
    destroy(&mike).unwrap();
    let changeset = Changeset::for_destroy(&mike, "destroy", (), ()).filter(expr!(name == "Mike"));
    let error = data_layer::destroy(*USER, &changeset).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
}

#[test]
fn a_new_primary_key_moves_the_record() {
    let mike = user("Mike", 37);
    let taken = user("Joe", 11);
    let id = new_id();
    let moved = update(&mike, map! { id: id.clone() }).unwrap();
    assert_eq!(moved["id"], id);
    assert_eq!(read(*USER).len(), 2);
    assert!(values(&read(*USER), "id").contains(&id));

    let error = update(&moved, map! { id: taken["id"].clone() }).unwrap_err().error;
    assert_eq!(error.get_message(), Some("has already been taken"));
    assert_eq!(read(*USER).len(), 2);
}

#[test]
fn a_changeset_filter_has_to_match_the_stored_record() {
    let mike = user("Mike", 37);
    let changeset =
        |filter| Changeset::for_update(&mike, "update", map! { name: "Joe" }, ()).filter(filter);
    let error = data_layer::update(*USER, &changeset(expr!(age == 1))).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
    data_layer::update(*USER, &changeset(expr!(age == 37))).unwrap();
    assert_eq!(names(*USER), strings(["Joe"]));
}

#[test]
fn records_without_a_primary_key() {
    assert!(!data_layer::can(*EVENT, Feature::Update));
    for name in ["a", "b", "a"] {
        create(*EVENT, map! { name: name }).unwrap();
    }
    assert_eq!(names(*EVENT), strings(["a", "b", "a"]));
}

#[test]
fn queries() {
    for (name, age) in [("Mike", 37), ("Joe", 11), ("Matthew", 9), ("Zachary", 6)] {
        user(name, age);
    }
    let query = || Query::from(*USER);
    assert_eq!(names(query().sort("name")), strings(["Joe", "Matthew", "Mike", "Zachary"]));
    assert_eq!(names(query().sort("name").limit(2)), strings(["Joe", "Matthew"]));
    assert_eq!(names(query().sort("-age").offset(3)), strings(["Zachary"]));
    assert_eq!(names(query().sort("name").offset(10)), strings([]));
    assert_eq!(names(query().filter(expr!(age < 10)).sort("age")), strings(["Zachary", "Matthew"]));
    let joe = &read(query().filter(expr!(name == "Joe")))[0];
    let id = &joe["id"];
    assert_eq!(names(query().filter(expr!(id == ^id))), strings(["Joe"]));
    assert_eq!(names(query().filter(expr!(id == ^id and age > 20))), strings([]));
    assert_eq!(names(query().filter(expr!(id == ^(new_id())))), strings([]));
}

#[test]
fn private_tables_belong_to_a_thread_and_its_helpers() {
    user("Mike", 37);
    thread::spawn(|| assert_eq!(read(*USER), vec![])).join().unwrap();
    ash::process::spawn(&[], || {
        assert_eq!(names(*USER), strings(["Mike"]));
        user("Joe", 11);
    })
    .join();
    assert_eq!(read(*USER).len(), 2);

    Ets::stop(*USER).unwrap();
    Ets::stop(*USER).unwrap();
    assert_eq!(read(*USER), vec![]);
    user("Zoe", 1);
    create(*EVENT, map! {}).unwrap();
    assert_eq!(names(*USER), strings(["Zoe"]));
    Ets::stop_private();
    assert_eq!((read(*USER).len(), read(*EVENT).len()), (0, 0));
}

// ---------------------------------------------------------------------------------- Bulk writes

#[test]
fn bulk_creates() {
    let options = BulkCreateOptions { return_records: true, ..Default::default() };
    let inputs = |ids: &[&Value]| {
        ids.iter().map(|id| changeset(*USER, map! { id: *id })).collect::<Vec<_>>()
    };
    let (a, b) = (new_id(), new_id());
    let written = data_layer::bulk_create(*USER, inputs(&[&b, &a]), &options).unwrap();
    assert_eq!(values(&written.records.unwrap(), "id"), [b.clone(), a.clone()]);
    let written = data_layer::bulk_create(*USER, vec![], &options).unwrap();
    assert_eq!(written.records, Some(vec![]));
    let quiet = BulkCreateOptions::default();
    let written = data_layer::bulk_create(*USER, inputs(&[&new_id()]), &quiet).unwrap();
    assert_eq!(written.records, None);
    assert_eq!(read(*USER).len(), 3);
}

#[test]
fn updating_and_destroying_by_query() {
    for age in 1..=4 {
        user("Joe", age);
    }
    let options = BulkUpdateOptions { return_records: true, ..Default::default() };
    let old = Query::from(*USER).filter(expr!(age >= 3)).data_layer_query().unwrap();
    let mut older = Changeset::new(*USER);
    older.action_type = ActionType::Update;
    older.atomics = vec![(atom!("age"), expr!(age * 10))];
    let updated = data_layer::update_query(old.clone(), &older, &options).unwrap();
    let mut ages = values(&updated.records.unwrap(), "age");
    ages.sort();
    assert_eq!(ages, [30, 40].map(Value::from));

    let destroy = Changeset::new(*USER);
    let quiet = BulkUpdateOptions::default();
    assert!(data_layer::destroy_query(old, &destroy, &quiet).unwrap().records.is_none());
    let mut ages = values(&read(*USER), "age");
    ages.sort();
    assert_eq!(ages, [1, 2].map(Value::from));
}

// ---------------------------------------------------------------------------------- Upserts

fn upsert(changeset: Changeset) -> Upserted {
    data_layer::upsert(changeset.resource, &changeset, &[atom!("id")], None).unwrap()
}
fn upserted(changeset: Changeset) -> Record {
    match upsert(changeset) {
        Upserted::Record(record) => record,
        Upserted::Skipped(_) => panic!("the upsert was skipped"),
    }
}

#[test]
fn upserts() {
    let id = new_id();
    let created = upserted(changeset(*USER, map! { id: id.clone(), name: "Mike", age: 37 }));
    assert_eq!(created.get_metadata("upsert_action"), Some(&Value::atom("create")));
    let updated = upserted(changeset(*USER, map! { id: id.clone(), name: "Joe" }));
    assert_eq!(updated.get_metadata("upsert_action"), Some(&Value::atom("update")));
    assert_eq!((&updated["name"], &updated["age"]), (&"Joe".into(), &37.into()));
    assert_eq!(read(*USER).len(), 1);

    let fields = |fields: &[&str]| {
        let mut changeset = changeset(*USER, map! { id: id.clone(), name: "Zoe", age: 1 });
        changeset.private.upsert_fields =
            Some(fields.iter().map(|field| Atom::new(field)).collect());
        changeset
    };
    let updated = upserted(fields(&["age"]));
    assert_eq!((&updated["name"], &updated["age"]), (&"Joe".into(), &1.into()));
    let untouched = upserted(fields(&[]));
    assert_eq!(untouched["updated_at"], updated["updated_at"]);

    let mut condition = fields(&["age"]);
    condition.filter = Some(Filter::parse(*USER, expr!(age < upsert_conflict(:age))).unwrap());
    let Upserted::Skipped(get) = upsert(condition) else { panic!("1 is not less than 1") };
    let skipped = get().unwrap().unwrap();
    assert_eq!(skipped["name"], "Joe".into());
    assert_eq!(skipped.get_metadata("upsert_skipped"), Some(&true.into()));
}

// ---------------------------------------------------------------------------------- Tenants

#[test]
fn context_multitenancy_uses_a_table_per_tenant() {
    let ticket = define("EtsLayer.Ticket", kw! {})
        .tap(|dsl| dsl.multitenancy = Some(Multitenancy::default()))
        .add(public(Attribute::new("name", "string")))
        .build()
        .unwrap();
    let create = |name: &str, tenant: &str| {
        let opts = opts! { tenant: tenant };
        let changeset = Changeset::for_create(ticket, "create", map! { name: name }, opts);
        data_layer::create(ticket, &changeset).unwrap()
    };
    let names = |tenant: &str| names(Query::from(ticket).set_tenant(tenant));
    let record = create("a", "one");
    create("b", "two");
    assert_eq!(names("one"), strings(["a"]));
    assert_eq!(names("two"), strings(["b"]));
    assert_eq!(names("three"), strings([]));
    assert_eq!(Ets::row_count(ticket, Some(&"three".into())), None);

    // Writing to a record of a tenant without a table creates none.
    let opts = || opts! { tenant: "three" };
    let update = Changeset::for_update(&record, "update", map! { name: "c" }, opts());
    let error = data_layer::update(ticket, &update).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
    let destroy = Changeset::for_destroy(&record, "destroy", (), opts());
    data_layer::destroy(ticket, &destroy).unwrap();
    assert_eq!(Ets::row_count(ticket, Some(&"three".into())), None);

    Ets::stop_tenant(ticket, Some(&"one".into()), None).unwrap();
    assert_eq!(names("one"), strings([]));
    assert_eq!(names("two"), strings(["b"]));
}

// ---------------------------------------------------------------------------------- Transactions

/// Another thread that takes part in a test step by step.
struct Actor<T> {
    thread: thread::JoinHandle<T>,
    reached: Receiver<()>,
    go_on: Sender<()>,
}
/// Waits in the thread of an actor.
struct Steps {
    reached: Sender<()>,
    go_on: Receiver<()>,
}
impl Steps {
    fn pause(&self) {
        self.reached.send(()).unwrap();
        self.go_on.recv().unwrap();
    }
}
impl<T: Send + 'static> Actor<T> {
    fn new(f: impl FnOnce(Steps) -> T + Send + 'static) -> Self {
        let (reached_sender, reached) = mpsc::channel();
        let (go_on, go_on_receiver) = mpsc::channel();
        let steps = Steps { reached: reached_sender, go_on: go_on_receiver };
        Actor { thread: thread::spawn(move || f(steps)), reached, go_on }
    }
    /// Waits until the actor is paused.
    fn paused(self) -> Self {
        self.reached.recv_timeout(Duration::from_secs(5)).expect("the actor never paused");
        self
    }
    fn go_on(&self) {
        self.go_on.send(()).unwrap();
    }
    fn is_blocked(&self) -> bool {
        thread::sleep(Duration::from_millis(60));
        !self.thread.is_finished()
    }
    fn finish(self) -> T {
        self.thread.join().unwrap()
    }
}

/// Shared tables are named after the test, since tests run at the same time.
fn note(name: &str) -> Resource {
    note_dsl(name, name).build().unwrap()
}
fn note_dsl(name: &str, transaction_group: &str) -> ResourceDsl {
    define(&format!("EtsLayer.Note.{name}"), group(transaction_group))
        .add(public(Attribute::new("name", "string")))
}
fn note_with_unique_name(name: &str) -> Resource {
    note_dsl(name, name)
        .tap(|dsl| dsl.attributes[1].type_ = "ci_string".into())
        .add(Identity::new("unique_name", &["name"]))
        .build()
        .unwrap()
}

#[test]
fn only_groups_have_transactions() {
    let note = note("Capability");
    assert!(data_layer::can(note, Feature::Transact));
    assert!(!data_layer::can(*USER, Feature::Transact));
    assert!(!data_layer::in_transaction(note));
    transact(note, || {
        assert!(data_layer::in_transaction(note));
        assert!(ash::process::in_transaction());
        Ok(())
    })
    .unwrap();
    assert!(!data_layer::in_transaction(note));
}

#[test]
fn others_only_see_what_was_committed() {
    let note = note("Committed");
    let writer = Actor::new(move |steps| {
        transact(note, || {
            create(note, map! { name: "a" })?;
            assert_eq!(names(note), strings(["a"]));
            steps.pause();
            Ok(())
        })
    })
    .paused();
    assert_eq!(names(note), strings([]));
    transact(note, || {
        assert_eq!(names(note), strings([]));
        Ok(())
    })
    .unwrap();
    writer.go_on();
    writer.finish().unwrap();
    assert_eq!(names(note), strings(["a"]));
}

#[test]
fn an_error_rolls_back_every_write() {
    let note = note("Rollback");
    let kept = create(note, map! { name: "kept" }).unwrap();
    let destroyed = create(note, map! { name: "destroyed" }).unwrap();
    let error = transact(note, || {
        create(note, map! { name: "new" })?;
        update(&kept, map! { name: "changed" })?;
        destroy(&destroyed)?;
        assert_eq!(read(note).len(), 2);
        Err::<(), _>(AshError::unknown("no"))
    })
    .unwrap_err();
    assert_eq!(error.message_text(), "no");
    let mut names = names(note);
    names.sort();
    assert_eq!(names, strings(["destroyed", "kept"]));
}

#[test]
fn a_joined_transaction_leaves_errors_to_the_outer_one() {
    let note = note("Joined");
    transact(note, || {
        create(note, map! { name: "outer" })?;
        let inner = transact(note, || {
            create(note, map! { name: "inner" })?;
            Err::<(), _>(AshError::unknown("no"))
        });
        assert!(inner.is_err());
        Ok(())
    })
    .unwrap();
    assert_eq!(read(note).len(), 2);
}

#[test]
fn rolling_back_from_the_inside_can_not_be_undone() {
    let note = note("Inside");
    let error = transact(note, || {
        create(note, map! { name: "a" })?;
        let _ignored: Result<()> =
            transact(note, || Err(data_layer::rollback(note, AshError::unknown("stop"))));
        assert_eq!(create(note, map! { name: "b" }).unwrap_err().error.message_text(), "stop");
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.message_text(), "stop");
    assert_eq!(names(note), strings([]));
}

#[test]
fn errors_can_be_committed_or_roll_back_joined_transactions() {
    let note = note("OnError");
    let run = |rollback_on_error| {
        let reason = TransactionReason::custom();
        data_layer::transaction_with(&[note], None, &reason, rollback_on_error, || {
            create(note, map! { name: "a" })?;
            Err::<(), _>(AshError::unknown("no"))
        })
    };
    assert_eq!(run(Some(false)).unwrap_err().message_text(), "no");
    assert_eq!(read(note).len(), 1);
    assert_eq!(run(Some(true)).unwrap_err().message_text(), "no");
    assert_eq!(read(note).len(), 1);
    // The default is a setting, which is off.
    assert!(run(None).is_err());
    assert_eq!(read(note).len(), 2);

    let outer = transact(note, || {
        let _ignored = run(Some(true));
        Ok(())
    });
    assert_eq!(outer.unwrap_err().message_text(), "no");
    assert_eq!(read(note).len(), 2);
}

#[test]
fn transactions_over_several_groups() {
    let (left, right) = (note("Left"), note("Right"));
    let both = |fail: bool| {
        data_layer::transaction(&[left, right, *USER], None, &TransactionReason::custom(), || {
            assert!(data_layer::in_transaction(left) && data_layer::in_transaction(right));
            create(left, map! { name: "l" })?;
            create(right, map! { name: "r" })?;
            if fail { Err(data_layer::rollback(right, AshError::unknown("no"))) } else { Ok(()) }
        })
    };
    both(true).unwrap_err();
    assert_eq!((read(left).len(), read(right).len()), (0, 0));
    both(false).unwrap();
    assert_eq!((read(left).len(), read(right).len()), (1, 1));
    // A transaction of another group is independent.
    transact(left, || {
        create(left, map! { name: "l2" })?;
        create(right, map! { name: "r2" })?;
        Err::<(), _>(AshError::unknown("no"))
    })
    .unwrap_err();
    assert_eq!((read(left).len(), read(right).len()), (1, 2));
}

#[test]
fn a_panic_rolls_back_and_releases_locks() {
    let note = note("Panic");
    let record = create(note, map! { name: "a" }).unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| {
        transact(note, || -> Result<()> {
            update(&record, map! { name: "b" })?;
            panic!("in a transaction")
        })
    }));
    assert!(result.is_err());
    assert!(!data_layer::in_transaction(note) && !ash::process::in_transaction());
    assert_eq!(names(note), strings(["a"]));
    let other = Actor::new(move |_| update(&record, map! { name: "c" }).map(|_| ()));
    other.finish().unwrap();
    assert_eq!(names(note), strings(["c"]));
}

#[test]
fn helper_threads_take_part_in_the_transaction() {
    let note = note("Helpers");
    let error = transact(note, || {
        ash::process::spawn(&[], move || create(note, map! { name: "a" }).map(|_| ())).join()?;
        assert_eq!(names(note), strings(["a"]));
        Err::<(), _>(AshError::unknown("no"))
    });
    assert!(error.is_err());
    assert_eq!(names(note), strings([]));
}

#[test]
fn a_write_after_the_end_of_the_transaction_fails() {
    let note = note("Late");
    let task = transact(note, || {
        Ok(ash::process::spawn(&[], move || {
            thread::sleep(Duration::from_millis(50));
            create(note, map! { name: "late" }).map(|_| ())
        }))
    })
    .unwrap();
    assert_eq!(task.join().unwrap_err().error.message_text(), "the transaction has already ended");
    assert_eq!(names(note), strings([]));
}

#[test]
fn timeouts_are_checked_by_reads_and_the_commit() {
    let note = note("Timeout");
    let run = |reads: bool| {
        data_layer::transaction(&[note], Some(20), &TransactionReason::custom(), || {
            create(note, map! { name: "a" })?;
            thread::sleep(Duration::from_millis(40));
            if reads {
                let query = Query::from(note).data_layer_query()?;
                data_layer::run_query(query, note)?;
                unreachable!("the read fails");
            }
            Ok::<_, AshError>(())
        })
    };
    for reads in [true, false] {
        assert_eq!(run(reads).unwrap_err().kind(), ErrorKind::Timeout);
        assert_eq!(names(note), strings([]));
    }
}

// ---------------------------------------------------------------------------------- Locks

#[test]
fn writes_to_a_record_wait_for_each_other() {
    let note = note("Wait");
    let record = create(note, map! { name: "first" }).unwrap();
    let other = create(note, map! { name: "other" }).unwrap();
    let target = record.clone();
    let holder = Actor::new(move |steps| {
        transact(note, || {
            update(&target, map! { name: "second" })?;
            steps.pause();
            Ok(())
        })
    })
    .paused();
    let target = record.clone();
    let waiter = Actor::new(move |_| {
        transact(note, || update(&target, map! { name: "third" }).map_err(Into::into))
    });
    assert!(waiter.is_blocked());
    let target = record.clone();
    let destroyer = Actor::new(move |_| destroy(&target));
    assert!(destroyer.is_blocked());
    // Other records are not affected.
    update(&other, map! { name: "changed" }).unwrap();

    holder.go_on();
    holder.finish().unwrap();
    assert_eq!(waiter.finish().unwrap()["name"], "third".into());
    destroyer.finish().unwrap();
    assert_eq!(names(note), strings(["changed"]));
}

#[test]
fn waiting_for_each_other_is_a_deadlock() {
    let note = note("Deadlock");
    let (one, two) = (new_id(), new_id());
    let actor = |first: Value, second: Value| {
        Actor::new(move |steps| {
            transact(note, || {
                create(note, map! { id: first.clone() })?;
                steps.pause();
                create(note, map! { id: second.clone() })?;
                Ok(())
            })
        })
    };
    let first = actor(one.clone(), two.clone()).paused();
    let second = actor(two, one).paused();
    first.go_on();
    assert!(first.is_blocked());
    second.go_on();
    let error = second.finish().unwrap_err();
    assert_eq!(
        error.message_text(),
        "deadlock detected while waiting for a lock of EtsLayer.Note.Deadlock"
    );
    first.finish().unwrap();
    assert_eq!(read(note).len(), 2);
}

#[test]
fn deadlocks_between_transactions_of_nested_groups() {
    let (left, right) = (note("CrossLeft"), note("CrossRight"));
    let id = new_id();
    let actor = |outer: Resource, inner: Resource| {
        let id = id.clone();
        Actor::new(move |steps| {
            transact(outer, || {
                create(outer, map! { id: id.clone() })?;
                steps.pause();
                create(inner, map! { id: id.clone() })?;
                Ok(())
            })
        })
    };
    let first = actor(left, right).paused();
    let second = actor(right, left).paused();
    first.go_on();
    assert!(first.is_blocked());
    second.go_on();
    let error = second.finish().unwrap_err();
    assert!(error.message_text().starts_with("deadlock detected"), "{error}");
    first.finish().unwrap();
    assert_eq!((read(left).len(), read(right).len()), (1, 1));
}

#[test]
fn a_timeout_ends_the_wait_for_a_lock() {
    let note = note("LockTimeout");
    let record = create(note, map! { name: "a" }).unwrap();
    let target = record.clone();
    let holder = Actor::new(move |steps| {
        transact(note, || {
            update(&target, map! { name: "b" })?;
            steps.pause();
            Ok(())
        })
    })
    .paused();
    let started = Instant::now();
    let reason = TransactionReason::custom();
    let error = data_layer::transaction(&[note], Some(50), &reason, || {
        update(&record, map! { name: "late" }).map_err(AshError::from)
    })
    .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Timeout);
    assert!(started.elapsed() < Duration::from_secs(2));
    holder.go_on();
    holder.finish().unwrap();
}

#[test]
fn many_threads_increment_a_counter() {
    increment_from_many_threads("InGroup", group("counter"));
    increment_from_many_threads("Alone", kw! {});
}
fn increment_from_many_threads(name: &str, options: Keyword) {
    let counter = define(&format!("EtsLayer.Counter.{name}"), options)
        .add(public(Attribute::new("count", "integer")))
        .build()
        .unwrap();
    let record = create(counter, map! { count: 0 }).unwrap();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let record = record.clone();
            thread::spawn(move || {
                for _ in 0..25 {
                    let mut changeset = Changeset::for_update(&record, "update", (), ());
                    changeset.atomics = vec![(atom!("count"), expr!(count + 1))];
                    data_layer::update(counter, &changeset).unwrap();
                }
            })
        })
        .collect();
    threads.into_iter().for_each(|thread| thread.join().unwrap());
    assert_eq!(read(counter)[0]["count"], 200.into());
}

// ---------------------------------------------------------------------------------- Identities

#[test]
fn identities_are_enforced_by_writes() {
    let note = note_with_unique_name("Identity");
    let elixir = create(note, map! { name: "Elixir" }).unwrap();
    let rust = create(note, map! { name: "Rust" }).unwrap();
    for error in [
        create(note, map! { name: "elixir" }).unwrap_err(),
        update(&rust, map! { name: "ELIXIR" }).unwrap_err(),
    ] {
        assert_eq!(error.error.kind(), ErrorKind::InvalidChanges);
        assert_eq!(error.error.get_message(), Some("has already been taken"));
    }
    update(&elixir, map! { name: "ELIXIR" }).unwrap();
    // Without a value there is nothing to take
    create(note, map! {}).unwrap();
    create(note, map! {}).unwrap();

    let batch = |names: &[&str]| {
        let inputs = names.iter().map(|name| changeset(note, map! { name: *name })).collect();
        data_layer::bulk_create(note, inputs, &BulkCreateOptions::default())
    };
    assert!(batch(&["Go", "go"]).is_err());
    assert!(batch(&["Go", "rust"]).is_err());
    assert_eq!(read(note).len(), 4);
    batch(&["Go", "C"]).unwrap();
    assert_eq!(read(note).len(), 6);
}

#[test]
fn simultaneous_creates_of_one_value_keep_one_record() {
    let note = note_with_unique_name("Race");
    let barrier = Arc::new(Barrier::new(16));
    let threads: Vec<_> = (0..16)
        .map(|_| {
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                create(note, map! { name: "same" }).is_ok()
            })
        })
        .collect();
    let created = threads.into_iter().map(|t| t.join().unwrap());
    assert_eq!(created.filter(|created| *created).count(), 1);
    assert_eq!(read(note).len(), 1);
}

#[test]
fn a_destroyed_value_is_free_after_the_commit() {
    let note = note_with_unique_name("Freed");
    let record = create(note, map! { name: "elixir" }).unwrap();
    let holder = Actor::new(move |steps| {
        transact(note, || {
            destroy(&record)?;
            steps.pause();
            Ok(())
        })
    })
    .paused();
    let error = create(note, map! { name: "Elixir" }).unwrap_err().error;
    assert_eq!(error.get_message(), Some("has already been taken"));
    holder.go_on();
    holder.finish().unwrap();
    create(note, map! { name: "Elixir" }).unwrap();
}

#[test]
fn identities_with_conditions_and_tenants() {
    let seat = note_dsl("Seat", "seats")
        .add(public(Attribute::new("active", "boolean")))
        .add(Identity {
            where_: Some(expr!(active == true)),
            ..Identity::new("active_name", &["name"])
        })
        .build()
        .unwrap();
    for active in [false, true, false] {
        create(seat, map! { name: "a", active: active }).unwrap();
    }
    assert!(create(seat, map! { name: "a", active: true }).is_err());

    let member = note_dsl("Member", "seats")
        .add(public(Attribute::new("org", "string")))
        .tap(|dsl| {
            dsl.multitenancy = Some(Multitenancy {
                strategy: MultitenancyStrategy::Attribute,
                attribute: Some(atom!("org")),
                ..Default::default()
            })
        })
        .add(Identity::new("unique_name", &["name"]))
        .build()
        .unwrap();
    let create = |org: &str| {
        let params = map! { name: "a", org: org };
        let changeset = Changeset::for_create(member, "create", params, opts! { tenant: org });
        data_layer::create(member, &changeset)
    };
    create("one").unwrap();
    create("two").unwrap();
    assert!(create("one").is_err());
}

// ---------------------------------------------------------------------------------- Stopping

#[test]
fn a_stop_waits_for_the_transactions_that_hold_the_table() {
    let note = note("Stop");
    let holder = Actor::new(move |steps| {
        transact(note, || {
            create(note, map! { name: "old" })?;
            steps.pause();
            Ok(())
        })
    })
    .paused();
    let error = Ets::stop_tenant(note, None, Some(30)).unwrap_err().message_text();
    let expected = "the table of EtsLayer.Note.Stop was not stopped within 30ms: \
                    the transactions of [";
    assert!(error.starts_with(expected) && error.ends_with("] hold it"), "{error}");
    // It leaves nothing behind that others would have to wait for.
    let meanwhile = Actor::new(move |_| create(note, map! { name: "meanwhile" }).map(|_| ()));
    meanwhile.finish().unwrap();
    assert_eq!(names(note), strings(["meanwhile"]));

    let stopper = Actor::new(move |_| Ets::stop(note));
    assert!(stopper.is_blocked());
    let later = Actor::new(move |_| create(note, map! { name: "new" }).map(|_| ()));
    assert!(later.is_blocked());
    holder.go_on();
    holder.finish().unwrap();
    stopper.finish().unwrap();
    later.finish().unwrap();
    assert_eq!(names(note), strings(["new"]));
}

#[test]
fn a_transaction_that_stops_its_own_table_can_not_commit() {
    let note = note("StopOwn");
    let other = note_dsl("StopOwnOther", "StopOwn").build().unwrap();
    let error = transact(note, || {
        create(other, map! { name: "b" })?;
        create(note, map! { name: "a" })?;
        Ets::stop(note)
    })
    .unwrap_err();
    assert_eq!(
        error.message_text(),
        "a table written in the transaction was stopped before it committed"
    );
    assert_eq!((names(note), names(other)), (strings([]), strings([])));
}

#[test]
fn a_stop_that_would_wait_forever_fails() {
    a_stop_waits_for_itself("SameGroup", ["same_group"; 2]);
    a_stop_waits_for_itself("OtherGroup", ["group_left", "group_right"]);
}
fn a_stop_waits_for_itself(name: &str, groups: [&str; 2]) {
    let define =
        |side: &str, group: &str| note_dsl(&format!("Stop{name}{side}"), group).build().unwrap();
    let (left, right) = (define("Left", groups[0]), define("Right", groups[1]));
    let record = create(left, map! { name: "a" }).unwrap();
    let waiter = transact(left, || {
        update(&record, map! { name: "held" })?;
        let target = record.clone();
        let waiter = Actor::new(move |steps| {
            transact(right, || {
                create(right, map! { name: "b" })?;
                steps.reached.send(()).unwrap();
                update(&target, map! { name: "waited" })?;
                Ok(())
            })
        })
        .paused();
        assert!(waiter.is_blocked());
        assert_eq!(
            Ets::stop(right).unwrap_err().message_text(),
            format!(
                "the table of EtsLayer.Note.Stop{name}Right was not stopped: \
                 the transactions holding it wait for one the caller has open"
            )
        );
        Ok(waiter)
    })
    .unwrap();
    waiter.finish().unwrap();
    assert_eq!(names(left), strings(["waited"]));
    assert_eq!(names(right), strings(["b"]));
}

// ---------------------------------------------------------------------------------- Versions

static PRICE: LazyLock<Resource> = LazyLock::new(|| {
    define("EtsLayer.Price", private())
        .tap(|dsl| {
            dsl.temporal = Some(Temporal::default());
            dsl.attributes[0].type_ = "integer".into();
            dsl.attributes[0].default = None;
        })
        .add(public(Attribute::new("name", "string")))
        .build()
        .unwrap()
});
fn year(year: i32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0).unwrap()
}
fn years(lower: i32, upper: Option<i32>) -> Range {
    Range::new(year(lower), upper.map(year))
}
fn price(name: &str, as_of: impl Into<AsOf>) -> DlResult<Record> {
    let changeset =
        Changeset::for_create(*PRICE, "create", map! { id: 1, name: name }, ()).as_of(as_of);
    data_layer::create(*PRICE, &changeset)
}
fn reprice(record: &Record, name: &str, as_of: impl Into<AsOf>) -> DlResult<Record> {
    let changeset = Changeset::for_update(record, "update", map! { name: name }, ()).as_of(as_of);
    data_layer::update(*PRICE, &changeset)
}
fn withdraw(record: &Record, as_of: impl Into<AsOf>) -> DlResult<()> {
    let changeset = Changeset::for_destroy(record, "destroy", (), ()).as_of(as_of);
    data_layer::destroy(*PRICE, &changeset)
}
/// The names that are valid at the start of each year.
fn timeline(range: std::ops::RangeInclusive<i32>) -> Vec<Value> {
    range
        .map(|y| {
            let names = names(Query::from(*PRICE).as_of(year(y)));
            assert!(names.len() < 2, "{y}: {names:?}");
            names.into_iter().next().unwrap_or(Value::Nil)
        })
        .collect()
}

#[test]
fn an_update_starts_a_new_version() {
    let first = price("a", year(2020)).unwrap();
    assert_eq!(first["valid_at"], years(2020, None).into());
    let second = reprice(&first, "b", year(2022)).unwrap();
    assert_eq!(second["valid_at"], years(2022, None).into());
    assert_eq!(timeline(2019..=2023), list![(), "a", "a", "b", "b"].wrap_list());

    // The version that holds the instant is changed, not the one that was given.
    let third = reprice(&first, "c", year(2023)).unwrap();
    assert_eq!(timeline(2019..=2023), list![(), "a", "a", "b", "c"].wrap_list());
    // At the start of a version, it is replaced.
    reprice(&third, "d", year(2023)).unwrap();
    assert_eq!(timeline(2022..=2024), list!["b", "d", "d"].wrap_list());

    withdraw(&third, year(2024)).unwrap();
    assert_eq!(timeline(2023..=2025), list!["d", (), ()].wrap_list());
    let last = read(Query::from(*PRICE).as_of(year(2023))).remove(0);
    let error = reprice(&last, "x", year(2025)).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
    assert_eq!(error.get_field(), Some(atom!("valid_at")));
}

#[test]
fn versions_do_not_overlap() {
    price("a", years(2020, Some(2022))).unwrap();
    price("b", year(2022)).unwrap();
    let error = price("c", years(2021, Some(2023))).unwrap_err().error;
    assert_eq!(
        error.get_message(),
        Some("overlaps the period of an existing version of this record")
    );
    let mut empty = Changeset::for_create(*PRICE, "create", map! { id: 1 }, ());
    empty.attributes.insert(atom!("valid_at"), years(2010, Some(2010)).into());
    let error = data_layer::create(*PRICE, &empty).unwrap_err().error;
    assert!(error.get_message().unwrap().starts_with("is empty"), "{error:?}");
}

#[test]
fn writes_for_a_range() {
    let record = price("a", year(2020)).unwrap();
    let changed = reprice(&record, "b", years(2022, Some(2024))).unwrap();
    assert_eq!(changed["valid_at"], years(2022, Some(2024)).into());
    assert_eq!(timeline(2020..=2025), list!["a", "a", "b", "b", "a", "a"].wrap_list());

    withdraw(&record, years(2021, Some(2023))).unwrap();
    assert_eq!(timeline(2020..=2025), list!["a", (), (), "b", "a", "a"].wrap_list());
    let error = withdraw(&record, years(2021, Some(2023))).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
    withdraw(&record, Range::default()).unwrap();
    assert_eq!(read(*PRICE), vec![]);
}

// ---------------------------------------------------------------------------------- Combinations

#[test]
fn combinations() {
    use ash::query::{Combination, CombinationType};
    for (name, age) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
        user(name, age);
    }
    let combine = |type_, first: Expr, second: Expr| {
        let query = Query::from(*USER).sort("name").combination_of(vec![
            Combination::base().filter(first),
            Combination::new(type_).filter(second),
        ]);
        names(query)
    };
    let (low, high) = (expr!(age <= 3), expr!(age >= 2));
    let run = |type_| combine(type_, low.clone(), high.clone());
    assert_eq!(run(CombinationType::Union), strings(["a", "b", "c", "d"]));
    assert_eq!(run(CombinationType::UnionAll), strings(["a", "b", "b", "c", "c", "d"]));
    assert_eq!(run(CombinationType::Intersect), strings(["b", "c"]));
    assert_eq!(run(CombinationType::Except), strings(["a"]));
}
