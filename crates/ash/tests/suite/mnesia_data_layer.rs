//! Tests of the Mnesia data layer on its own, without running actions.

use ash::data_layer::mnesia::{DiskOptions, Mnesia};
use ash::data_layer::{
    self, BulkCreateOptions, DataLayer, DlResult, Feature, TransactionBody, TransactionOutcome,
    TransactionReason, Upserted,
};
use ash::domain::DomainDsl;
use ash::prelude::*;
use ash::resource::*;
use parking_lot::{RwLock, RwLockReadGuard};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// There is one store for the whole program, so a test that restarts it has to run alone.
pub static STORE: RwLock<()> = RwLock::new(());

static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    DomainDsl::new("MnesiaLayer").tap(|dsl| dsl.allow_unregistered = true).build().unwrap()
});
fn define(name: &str) -> ResourceDsl {
    ResourceDsl::new(format!("MnesiaLayer.{name}"))
        .tap(|dsl| {
            dsl.domain = Some((*DOMAIN).into());
            dsl.data_layer = Some(&Mnesia);
            let options = kw! { table: Atom::new(&format!("mnesia_layer_{name}")) };
            dsl.sections.insert(atom!("mnesia"), DslSection { options, ..Default::default() });
        })
        .add(Attribute { writable: true, ..Attribute::uuid_primary_key("id") })
        .add(Attribute { public: true, ..Attribute::new("name", "string") })
        .add(Attribute { public: true, ..Attribute::new("age", "integer") })
        .add(DefaultAction { type_: ActionType::Read, accept: None })
        .add(DefaultAction { type_: ActionType::Create, accept: Some(Accept::All) })
        .add(DefaultAction { type_: ActionType::Update, accept: Some(Accept::All) })
        .add(DefaultAction { type_: ActionType::Destroy, accept: None })
}
/// A resource with a new table.
fn user(name: &str) -> (Resource, RwLockReadGuard<'static, ()>) {
    let guard = STORE.read();
    let resource = define(name).build().unwrap();
    assert!(Mnesia::create_table(resource).unwrap());
    (resource, guard)
}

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
    data_layer::update(record.resource, &changeset)
}
fn destroy(record: &Record) -> DlResult<()> {
    let changeset = Changeset::for_destroy(record, "destroy", (), ());
    data_layer::destroy(record.resource, &changeset)
}
fn names(query: impl Into<Query>) -> Vec<Value> {
    let query = query.into();
    let query = if query.sort.is_empty() { query.sort("name") } else { query };
    let records = data_layer::run_query(query.data_layer_query().unwrap(), query.resource).unwrap();
    records.iter().map(|record| record.value("name")).collect()
}
fn strings<const N: usize>(values: [&str; N]) -> Vec<Value> {
    values.map(Value::from).to_vec()
}
fn transact<T>(resource: Resource, f: impl FnMut() -> Result<T>) -> Result<T> {
    data_layer::transaction(&[resource], None, &TransactionReason::custom(), f)
}

#[test]
fn creating_updating_and_destroying() {
    let (user, _guard) = user("Crud");
    assert!(data_layer::can(user, Feature::Transact) && data_layer::can(user, Feature::BulkCreate));
    assert!(!data_layer::can(user, Feature::UpdateQuery));
    let john = create(user, map! { name: "John", age: 30 }).unwrap();
    let error = create(user, map! { id: john["id"].clone() }).unwrap_err().error;
    assert_eq!(error.get_message(), Some("has already been taken"));

    let jane = update(&john, map! { name: "Jane" }).unwrap();
    assert_eq!((&jane["name"], &jane["age"]), (&"Jane".into(), &30.into()));
    let mut older = Changeset::for_update(&jane, "update", (), ());
    older.atomics = vec![(atom!("age"), expr!(age + 1))];
    assert_eq!(data_layer::update(user, &older).unwrap()["age"], 31.into());

    let filtered = |filter| {
        let changeset = Changeset::for_destroy(&jane, "destroy", (), ()).filter(filter);
        data_layer::destroy(user, &changeset)
    };
    let error = filtered(expr!(age == 30)).unwrap_err().error;
    assert_eq!(error.kind(), ErrorKind::StaleRecord);
    filtered(expr!(age == 31)).unwrap();
    assert_eq!(names(user), strings([]));
    destroy(&jane).unwrap();
    let error = update(&jane, map! { name: "x" }).unwrap_err().error;
    assert!(error.message_text().starts_with("Record not found matching: ["), "{error}");
}

#[test]
fn queries() {
    let (user, _guard) = user("Queries");
    for (name, age) in [("a", 1), ("b", 2), ("c", 3)] {
        create(user, map! { name: name, age: age }).unwrap();
    }
    let query = || Query::from(user);
    assert_eq!(names(query().sort("-age").limit(2)), strings(["c", "b"]));
    assert_eq!(names(query().sort("age").offset(1)), strings(["b", "c"]));
    assert_eq!(names(query().filter(expr!(age > 1)).sort("age")), strings(["b", "c"]));
}

#[test]
fn a_table_has_to_be_created() {
    let _guard = STORE.read();
    let resource = define("Missing").build().unwrap();
    let error = create(resource, map! {}).unwrap_err().error;
    assert_eq!(
        error.message_text(),
        "the table :mnesia_layer_Missing does not exist, create it with `Mnesia::start`"
    );
    Mnesia::start(None, &[resource]).unwrap();
    create(resource, map! { name: "a" }).unwrap();
    // Starting again keeps what is there.
    Mnesia::start(None, &[resource]).unwrap();
    assert_eq!(names(resource), strings(["a"]));
    assert!(Mnesia::delete_table(resource).unwrap());
    assert!(!Mnesia::delete_table(resource).unwrap());
}

#[test]
fn records_without_a_primary_key() {
    let _guard = STORE.read();
    let event = define("Event")
        .tap(|dsl| {
            dsl.attributes.remove(0);
            dsl.default_actions.truncate(2);
            dsl.require_primary_key = false;
        })
        .build()
        .unwrap();
    Mnesia::create_table(event).unwrap();
    for name in ["a", "b", "a"] {
        create(event, map! { name: name }).unwrap();
    }
    assert_eq!(names(event), strings(["a", "a", "b"]));
}

#[test]
fn bulk_creates_write_everything_or_nothing() {
    let (user, _guard) = user("Bulk");
    let create = |ids: &[&Value], upsert: bool| {
        let inputs = ids.iter().map(|id| changeset(user, map! { id: *id, name: "x" })).collect();
        let options = BulkCreateOptions { return_records: true, upsert, ..Default::default() };
        data_layer::bulk_create(user, inputs, &options)
    };
    let ids: Vec<Value> = (0..2).map(|_| ash::uuid::generate().into()).collect();
    assert_eq!(create(&[&ids[0]], false).unwrap().records.unwrap().len(), 1);
    assert!(create(&[&ids[1], &ids[0]], false).is_err());
    assert_eq!(names(user).len(), 1);
    assert_eq!(create(&[&ids[1], &ids[0]], true).unwrap().records.unwrap().len(), 2);
    assert_eq!(names(user).len(), 2);
}

#[test]
fn upserts() {
    let (user, _guard) = user("Upsert");
    let id: Value = ash::uuid::generate().into();
    let upsert = |name: &str, filter: Option<Expr>| {
        let mut changeset = changeset(user, map! { id: id.clone(), name: name });
        changeset.filter = filter.map(|filter| Filter::parse(user, filter).unwrap());
        data_layer::upsert(user, &changeset, &[atom!("id")], None).unwrap()
    };
    for name in ["a", "b"] {
        assert!(
            matches!(upsert(name, None), Upserted::Record(record) if record["name"] == name.into())
        );
    }
    assert!(matches!(upsert("c", Some(expr!(name == "a"))), Upserted::Skipped(_)));
    assert_eq!(names(user), strings(["b"]));
}

#[test]
fn transactions_roll_back() {
    let (user, _guard) = user("Rollback");
    let john = create(user, map! { name: "John" }).unwrap();
    let error = transact(user, || {
        assert!(data_layer::in_transaction(user));
        update(&john, map! { name: "Jane" })?;
        create(user, map! { name: "Bob" })?;
        assert_eq!(names(user), strings(["Bob", "Jane"]));
        Err::<(), _>(AshError::unknown("no"))
    })
    .unwrap_err();
    assert_eq!(error.message_text(), "no");
    assert!(!data_layer::in_transaction(user));
    assert_eq!(names(user), strings(["John"]));

    let error = transact(user, || {
        create(user, map! { name: "Bob" })?;
        let _ignored = data_layer::rollback(user, AshError::unknown("stop"));
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.message_text(), "stop");
    let result = catch_unwind(AssertUnwindSafe(|| {
        transact(user, || -> Result<()> {
            create(user, map! { name: "Bob" })?;
            panic!("in a transaction")
        })
    }));
    assert!(result.is_err());
    assert_eq!(names(user), strings(["John"]));
}

#[test]
fn nested_transactions_roll_back_on_their_own() {
    let (user, _guard) = user("Nested");
    let nested = |name: &str, commit: bool| {
        let mut body = || {
            create(user, map! { name: name }).unwrap();
            if commit {
                TransactionOutcome::Commit
            } else {
                TransactionOutcome::Rollback(AshError::unknown("no"))
            }
        };
        let body: TransactionBody<'_> = &mut body;
        Mnesia.transaction(user, body, None, &TransactionReason::custom())
    };
    transact(user, || {
        create(user, map! { name: "outer" })?;
        nested("kept", true)?;
        assert!(nested("dropped", false).is_err());
        assert_eq!(names(user), strings(["kept", "outer"]));
        Ok(())
    })
    .unwrap();
    assert_eq!(names(user), strings(["kept", "outer"]));
}

/// Holds a transaction open in another thread, after `f`.
fn hold(resource: Resource, f: impl FnOnce() + Send + 'static) -> impl FnOnce() {
    let (started, wait_for_start) = mpsc::channel();
    let (release, wait_for_release) = mpsc::channel::<()>();
    let mut f = Some(f);
    let holder = thread::spawn(move || {
        transact(resource, || {
            f.take().unwrap()();
            started.send(()).unwrap();
            wait_for_release.recv().unwrap();
            Ok(())
        })
        .unwrap()
    });
    wait_for_start.recv().unwrap();
    move || {
        release.send(()).unwrap();
        holder.join().unwrap();
    }
}

#[test]
fn others_wait_for_a_transaction() {
    let (user, _guard) = user("Waiting");
    let release = hold(user, move || {
        create(user, map! { name: "a" }).unwrap();
    });
    let reader = thread::spawn(move || names(user));
    let writer =
        thread::spawn(move || transact(user, || Ok(create(user, map! { name: "b" })?)).map(|_| ()));
    thread::sleep(Duration::from_millis(60));
    assert!(!reader.is_finished() && !writer.is_finished());
    release();
    assert!(reader.join().unwrap().contains(&"a".into()));
    writer.join().unwrap().unwrap();
    assert_eq!(names(user), strings(["a", "b"]));
}

#[test]
fn an_undeclared_table_that_is_locked_fails_the_transaction() {
    let (post, _guard) = user("LockedPost");
    let note = define("LockedNote").build().unwrap();
    Mnesia::create_table(note).unwrap();
    let release = hold(note, || {});
    let error = transact(post, || {
        create(post, map! { name: "a" })?;
        let _ignored = create(note, map! { name: "b" });
        Ok(())
    })
    .unwrap_err();
    assert!(error.message_text().contains("touches_resources"), "{error}");
    release();
    assert_eq!(names(post), strings([]));
    assert_eq!(names(note), strings([]));
}

#[test]
fn declared_tables_are_locked_first() {
    let (left, _guard) = user("Left");
    let right = define("Right").build().unwrap();
    Mnesia::create_table(right).unwrap();
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let mut order = [left, right];
            if n % 2 == 0 {
                order.reverse();
            }
            thread::spawn(move || {
                for _ in 0..10 {
                    data_layer::transaction(&order[..1], None, &touching(order), || {
                        create(order[0], map! { name: "x" })?;
                        create(order[1], map! { name: "y" })?;
                        Ok::<_, AshError>(())
                    })
                    .unwrap();
                }
            })
        })
        .collect();
    threads.into_iter().for_each(|thread| thread.join().unwrap());
    assert_eq!((names(left).len(), names(right).len()), (80, 80));
}
/// The reason for a transaction of an action of the first resource that touches the second one.
fn touching([first, second]: [Resource; 2]) -> TransactionReason {
    let name = format!("MnesiaLayer.Touching.{}", first.name());
    let action = Resource::lookup(name.as_str()).unwrap_or_else(|| {
        ResourceDsl::new(name.as_str())
            .tap(|dsl| dsl.domain = Some((*DOMAIN).into()))
            .add(Attribute::uuid_primary_key("id"))
            .add(Action { touches_resources: vec![second.into()], ..Action::create("create") })
            .build()
            .unwrap()
    });
    let mut reason = TransactionReason::custom();
    reason.metadata.put("resource", action).put("action", atom!("create"));
    reason
}

#[test]
fn increments_are_not_lost() {
    let (counter, _guard) = user("Counter");
    let record = create(counter, map! { age: 0 }).unwrap();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let record = record.clone();
            thread::spawn(move || {
                for _ in 0..25 {
                    let mut changeset = Changeset::for_update(&record, "update", (), ());
                    changeset.atomics = vec![(atom!("age"), expr!(age + 1))];
                    data_layer::update(counter, &changeset).unwrap();
                }
            })
        })
        .collect();
    threads.into_iter().for_each(|thread| thread.join().unwrap());
    let query = Query::from(counter).data_layer_query().unwrap();
    assert_eq!(data_layer::run_query(query, counter).unwrap()[0]["age"], 200.into());
}

#[test]
fn what_is_on_disk_survives_a_restart() {
    let _alone = STORE.write();
    let directory = std::env::temp_dir().join(format!("ash-mnesia-{}", ash::uuid::generate()));
    let user = define("Disk").build().unwrap();
    let start = || {
        let options = DiskOptions { max_log_size: 2_000, ..DiskOptions::new(&directory) };
        Mnesia::start_on_disk(options, Some(*DOMAIN), &[user]).unwrap();
    };
    Mnesia::stop().unwrap();
    start();
    assert!(Mnesia::start_on_disk(DiskOptions::new(&directory), None, &[]).is_err());
    let john = create(user, map! { name: "John", age: 30 }).unwrap();
    let _ = transact(user, || {
        create(user, map! { name: "Bob" })?;
        Err::<(), _>(AshError::unknown("no"))
    });
    Mnesia::stop().unwrap();

    start();
    assert_eq!(names(user), strings(["John"]));
    update(&john, map! { name: "Jane" }).unwrap();
    // Enough for a few snapshots
    let mut records = vec![];
    for n in 0..100 {
        records.push(create(user, map! { name: format!("{n:02}") }).unwrap());
    }
    records.iter().skip(1).for_each(|record| destroy(record).unwrap());
    Mnesia::stop().unwrap();
    let error = create(user, map! {}).unwrap_err().error;
    assert!(error.message_text().contains("does not exist"));

    start();
    assert_eq!(names(user), strings(["00", "Jane"]));
    Mnesia::write_snapshot().unwrap();
    Mnesia::delete_table(user).unwrap();
    Mnesia::stop().unwrap();
    start();
    assert_eq!(names(user), strings([]));
    Mnesia::stop().unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}
