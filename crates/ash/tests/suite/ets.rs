//! Tests of actions on the ETS data layer.

use ash::config::{self, LogLevel};
use ash::data_layer::ets::Ets;
use ash::data_layer::{self, Feature};
use ash::prelude::*;
use ash::resource::{BulkStrategy, UpsertFields};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

domain! {
    pub EtsDomain;

    resources { allow_unregistered? true }
}

resource! {
    pub User, domain: EtsDomain, data_layer: Ets;

    ets { private? true }
    actions {
        defaults [:read, :destroy, create: :*]
        update :update { primary? true  accept :*  require_atomic? false }
    }
    identities { identity :unique_name, [:name], pre_check_with: EtsDomain }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :title, :string, public?: true
        attribute :roles, {:array, :atom}, public?: true
        create_timestamp :inserted_at
        update_timestamp :updated_at, writable?: true, public?: true
    }
}
resource! {
    pub KeylessEvent, domain: EtsDomain, data_layer: Ets;

    resource { require_primary_key? false }
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { attribute :name, :string, public?: true }
}
resource! {
    pub IntegerUser, domain: EtsDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :name, :string, public?: true
    }
}
resource! {
    pub Position, domain: EtsDomain, data_layer: Ets;

    ets { private? true }
    actions {
        defaults [:read]
        create :create, accept: [:pnl]
        update :add_pnl { change atomic_update(:pnl, expr(pnl + ^pnl())) }
    }
    attributes {
        uuid_primary_key :id
        attribute :pnl, :decimal, allow_nil?: false, public?: true
    }
}
resource! {
    pub TenantUser, domain: EtsDomain, data_layer: Ets;

    multitenancy { strategy :context }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}
resource! {
    pub SharedEvent, domain: EtsDomain, data_layer: Ets;

    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

/// What a position gains.
fn pnl() -> Value {
    Value::decimal("0.0816".parse::<bigdecimal::BigDecimal>().unwrap())
}
fn atoms(names: &[&str]) -> Vec<Atom> {
    names.iter().map(|name| Atom::new(name)).collect()
}
fn create_user(params: Map) -> Record {
    create_user_with(params, ())
}
fn create_user_with(params: Map, opts: impl Into<Opts>) -> Record {
    ash::create(Changeset::for_create(User, "create", params, ()), opts).unwrap()
}
fn read(query: impl Into<Query>) -> Vec<Record> {
    ash::read(query, ()).unwrap().into_records()
}
fn names(records: &[Record]) -> Vec<String> {
    records.iter().map(|record| record["name"].to_string()).collect()
}
fn seconds_ago(seconds: i64) -> DateTime<Utc> {
    ash::temporal::utc_now() - chrono::Duration::seconds(seconds)
}
fn updated_at(record: &Record) -> DateTime<Utc> {
    record.get_as("updated_at").unwrap()
}

#[test]
fn identities_need_a_pre_check() {
    resource! {
        pub Example, domain: EtsDomain, data_layer: Ets;

        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
        identities { identity :unique_name, [:name] }
    }
    let error = Example::resource().verify().unwrap_err().to_string();
    assert!(error.contains("pre_check_with"), "{error}");
}

#[test]
fn writes_are_logged_for_debugging() {
    let messages = Arc::new(Mutex::new(vec![]));
    let (logged, default) = (messages.clone(), config::get());
    config::update(|config| {
        config.log_level = LogLevel::Debug;
        config.logger = Arc::new(move |_, message| logged.lock().push(message.to_owned()));
    });
    let input = map! { pnl: Value::decimal(1) };
    let position = ash::create(Changeset::for_create(Position, "create", input, ()), ()).unwrap();
    ash::update(Changeset::for_update(&position, "add_pnl", (), ()), ()).unwrap();
    // Other tests change other settings meanwhile.
    config::update(|config| {
        config.log_level = default.log_level;
        config.logger = default.logger.clone();
    });
    let messages = messages.lock();
    let of_position = |start: &str, value: &str| {
        let parts = ["Position", "pnl", value];
        messages.iter().any(|m| m.starts_with(start) && parts.iter().all(|part| m.contains(part)))
    };
    assert!(of_position("Creating", "1"), "{messages:?}");
    assert!(of_position("ETS: Updating", "0.0816"), "{messages:?}");
}

#[test]
fn create() {
    let mike = create_user(map! { name: "Mike" });
    assert_eq!(mike["name"], "Mike".into());
    assert_eq!(read(User), vec![mike.clone()]);

    let duplicate = map! { id: mike["id"].clone(), name: "Joe" };
    let error = ash::create_input(User, duplicate, ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(error.to_string().contains("has already been taken"), "{error}");
    assert_eq!(names(&read(User)), ["Mike"]);
}

#[test]
fn keyless_resources_allow_duplicates() {
    for name in ["a", "b", "a"] {
        ash::create_input(KeylessEvent, map! { name: name }, ()).unwrap();
    }
    let mut names = names(&read(KeylessEvent));
    names.sort();
    assert_eq!(names, ["a", "a", "b"]);
}

#[test]
fn update_and_destroy() {
    let mike = create_user(map! { name: "Mike" });
    let joe = create_user(map! { name: "Joe" });
    ash::update(Changeset::for_update(&mike, "update", map! { name: "Moe" }, ()), ()).unwrap();
    let mut found = names(&read(User));
    found.sort();
    assert_eq!(found, ["Joe", "Moe"]);
    ash::destroy(Changeset::for_destroy(&mike, "destroy", (), ()), ()).unwrap();
    assert_eq!(read(User), vec![joe]);
}

mod upsert {
    use super::*;

    #[test]
    fn by_primary_key() {
        let mike = create_user_with(map! { name: "Mike" }, opts! { upsert: true });
        let id = mike["id"].clone();
        create_user_with(map! { name: "Joe", id: id }, opts! { upsert: true });
        assert_eq!(names(&read(User)), ["Joe"]);
    }

    #[test]
    fn with_a_nil_key() {
        let opts = || opts! { upsert: true, upsert_identity: "unique_name" };
        let first = create_user_with(map! { name: () }, opts());
        create_user_with(map! { name: (), age: 25 }, opts());
        let stored = read(User);
        assert_eq!(stored.len(), 1);
        assert_eq!((&stored[0]["id"], &stored[0]["age"]), (&first["id"], &25.into()));
    }

    #[test]
    fn update_defaults() {
        let past = seconds_ago(60);
        let explicit = seconds_ago(30);
        let upserted = |params: Map, opts: Opts| {
            Ets::stop(User::resource()).unwrap();
            let user = create_user(map! { name: "Mike", updated_at: past });
            let params = params.with("id", user["id"].clone()).with("name", "Zoe");
            let updated = create_user_with(params, opts.upsert(true));
            assert_eq!(updated["id"], user["id"]);
            (updated["name"].to_string(), updated_at(&updated))
        };
        let nothing = opts! { upsert_fields: UpsertFields::Fields(vec![]) };
        assert_eq!(upserted(map! {}, nothing), ("Mike".into(), past));
        let untouched = || opts! { touch_update_defaults: false };
        assert_eq!(upserted(map! {}, untouched()), ("Zoe".into(), past));
        assert_eq!(upserted(map! { updated_at: explicit }, untouched()), ("Zoe".into(), explicit));
        let (name, updated_at) = upserted(map! {}, opts! {});
        assert!(name == "Zoe" && updated_at > past);
    }

    #[test]
    fn update_defaults_in_bulk() {
        let past = seconds_ago(60);
        let explicit = seconds_ago(30);
        let upserted = |params: Map, fields: &[&str], opts: Opts| {
            Ets::stop(User::resource()).unwrap();
            let user = create_user(map! { name: "Mike", updated_at: past });
            let params = params.with("id", user["id"].clone()).with("name", "Zoe");
            let opts = opts
                .upsert(true)
                .upsert_fields(UpsertFields::Fields(atoms(fields)))
                .return_records(true)
                .return_errors(true);
            let result = ash::bulk_create([params], User, "create", opts);
            assert!(result.is_success(), "{:?}", result.errors);
            updated_at(&result.records.unwrap()[0])
        };
        let untouched = || opts! { touch_update_defaults: false };
        assert!(upserted(map! {}, &["name"], opts! {}) > past);
        assert_eq!(upserted(map! {}, &[], opts! {}), past);
        assert_eq!(upserted(map! {}, &["name"], untouched()), past);
        let given = map! { updated_at: explicit };
        assert_eq!(upserted(given, &["name", "updated_at"], untouched()), explicit);
    }
}

#[test]
fn stop_deletes_a_private_table() {
    create_user(map! { name: "Mike" });
    Ets::stop(User::resource()).unwrap();
    Ets::stop(User::resource()).unwrap();
    assert_eq!(read(User), vec![]);
    create_user(map! { name: "Joe" });
    assert_eq!(names(&read(User)), ["Joe"]);
}

#[test]
fn reading() {
    let users = ["Mike", "Joe", "Matthew", "Zachary"].map(|name| create_user(map! { name: name }));
    assert_eq!(ash::get(User, users[2]["id"].clone(), ()).unwrap(), users[2]);
    let sorted = || Query::new(User::resource()).sort("name");
    assert_eq!(names(&read(sorted())), ["Joe", "Matthew", "Mike", "Zachary"]);
    assert_eq!(names(&read(sorted().limit(2))), ["Joe", "Matthew"]);
    assert_eq!(names(&read(sorted().offset(1))), ["Matthew", "Mike", "Zachary"]);
}

#[test]
fn filters() {
    let atoms = |names: &[&str]| Value::list(super::ets::atoms(names));
    create_user(map! { name: "Mike", age: 37, title: "Dad", roles: atoms(&["user"]) });
    create_user(map! { name: "Joe", age: 11, roles: atoms(&["admin", "support"]) });
    create_user(map! { name: "Matthew", age: 9, roles: atoms(&["admin", "manager"]) });
    create_user(map! { name: "Zachary", age: 6, roles: atoms(&["admin", "manager"]) });
    let found =
        |filter: Expr| names(&read(Query::new(User::resource()).sort("name").filter(filter)));
    assert_eq!(found(expr!(name == "Zachary")), ["Zachary"]);
    assert_eq!(found(expr!(age == 9)), ["Matthew"]);
    assert_eq!(found(expr!(has(roles, :admin))), ["Joe", "Matthew", "Zachary"]);
    assert_eq!(found(expr!(has(roles, :unknown))), [""; 0]);
    let everyone_else = ["Joe", "Matthew", "Zachary"];
    assert_eq!(found(expr!(intersects(roles, [:manager, :support]))), everyone_else);
    assert_eq!(found(expr!(intersects(roles, [:unknown]))), [""; 0]);
    assert_eq!(found(expr!(true and age < 10)), ["Matthew", "Zachary"]);
    assert_eq!(found(expr!(name in ["Zachary", "Mike"] or age == 11)), ["Joe", "Mike", "Zachary"]);
    assert_eq!(found(expr!(name in ["Zachary", "Mike"] and age == 37)), ["Mike"]);
    assert_eq!(found(expr!(name in ["Zachary", "Mike"] and not (age == 37))), ["Zachary"]);
    assert_eq!(found(expr!(age > 10)), ["Joe", "Mike"]);
    assert_eq!(found(expr!(age < 10)), ["Matthew", "Zachary"]);
    assert_eq!(found(expr!(is_nil(title))), ["Joe", "Matthew", "Zachary"]);

    let found = |statement: Keyword| {
        names(&read(Query::new(User::resource()).sort("name").filter(statement)))
    };
    let name_in = || kw! { name: kw! { in: ["Zachary", "Mike"] } };
    assert_eq!(found(kw! { name: "Joe" }), ["Joe"]);
    assert_eq!(found(kw! { roles: kw! { has: atom!("admin") } }), everyone_else);
    let some = atoms(&["manager", "support"]);
    assert_eq!(found(kw! { roles: kw! { intersects: some } }), everyone_else);
    let either = kw! { or: [name_in(), kw! { age: kw! { eq: 11 } }] };
    assert_eq!(found(either), ["Joe", "Mike", "Zachary"]);
    assert_eq!(found(kw! { and: [name_in(), kw! { age: kw! { eq: 37 } }] }), ["Mike"]);
    assert_eq!(found(kw! { and: [name_in(), kw! { not: kw! { age: 37 } }] }), ["Zachary"]);
    let below_ten = kw! { age: kw! { lt: 10 } };
    assert_eq!(found(kw! { and: list![true, below_ten.clone()] }), ["Matthew", "Zachary"]);
    assert_eq!(found(below_ten), ["Matthew", "Zachary"]);
    assert_eq!(found(kw! { age: kw! { gt: 10 } }), ["Joe", "Mike"]);
    assert_eq!(found(kw! { title: kw! { is_nil: true } }), everyone_else);
}

#[test]
fn integer_primary_keys() {
    let user = ash::create_input(IntegerUser, map! { id: 1, name: "Mike" }, ()).unwrap();
    assert_eq!(user["id"], 1.into());
    let error = ash::create_input(IntegerUser, map! { name: "Mike" }, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidPrimaryKey), "{error}");

    let bulk = |inputs: Vec<Map>| {
        let opts = opts! { return_records: true, return_errors: true };
        ash::bulk_create(inputs, IntegerUser, "create", opts)
    };
    let created = bulk(vec![map! { id: 2, name: "Foo" }, map! { id: 3, name: "Bar" }]);
    let mut ids: Vec<Value> = created.records.unwrap().iter().map(|r| r["id"].clone()).collect();
    ids.sort();
    assert_eq!(ids, [2, 3].map(Value::from));
    let failed = bulk(vec![map! { name: "Foo" }, map! { name: "Bar" }]);
    assert!(failed.errors.unwrap()[0].has_kind(ErrorKind::InvalidPrimaryKey));
}

#[test]
fn unknown_tenants_allocate_nothing() {
    let read = |tenant: &str| ash::read(TenantUser, opts! { tenant: tenant }).unwrap();
    for n in 0..50 {
        let tenant = format!("unknown-tenant-{n}");
        assert!(read(&tenant).is_empty());
        assert_eq!(Ets::row_count(TenantUser::resource(), Some(&tenant.as_str().into())), None);
        assert_eq!(Atom::existing(&tenant), None);
    }
    let opts = |tenant: &str| opts! { tenant: tenant };
    let mike = ash::create_input(TenantUser, map! { name: "Mike" }, opts("written")).unwrap();
    assert_eq!(names(&read("written")), ["Mike"]);
    assert!(read("not-written").is_empty());
    let update = |tenant| {
        ash::update(Changeset::for_update(&mike, "update", map! { name: "Zach" }, opts(tenant)), ())
    };
    update("written").unwrap();
    assert_eq!(names(&read("written")), ["Zach"]);

    let error = update("never-written").unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    let destroy = Changeset::for_destroy(&mike, "destroy", (), opts("never-written"));
    ash::destroy(destroy, ()).unwrap();
}

#[test]
fn threads_that_create_a_shared_table_at_once() {
    let results = at_once(50, |n| ash::create_input(SharedEvent, map! { name: n.to_string() }, ()));
    assert!(results.iter().all(Result::is_ok));
    assert_eq!(read(SharedEvent).len(), 50);
}
/// Runs a function in many threads that start at the same time.
fn at_once<T: Send + 'static>(
    count: usize,
    f: impl Fn(usize) -> T + Send + Clone + 'static,
) -> Vec<T> {
    let barrier = Arc::new(Barrier::new(count));
    let threads: Vec<_> = (0..count)
        .map(|n| {
            let (f, barrier) = (f.clone(), barrier.clone());
            thread::spawn(move || {
                barrier.wait();
                f(n)
            })
        })
        .collect();
    threads.into_iter().map(|thread| thread.join().unwrap()).collect()
}

/// Every resource is only used by a single test, since these tables are shared by all threads.
mod transactions {
    use super::*;

    macro_rules! resource_in_group {
        ($name:ident, $group:ident) => {
            resource! {
                pub $name, domain: EtsDomain, data_layer: Ets;

                ets { transaction_group :$group }
                actions { defaults [:read, :destroy, create: :*, update: :*] }
                attributes {
                    uuid_primary_key :id, writable?: true, public?: true
                    attribute :name, :string, public?: true
                }
            }
        };
    }
    macro_rules! unique_in_group {
        ($name:ident, $group:ident) => {
            resource! {
                pub $name, domain: EtsDomain, data_layer: Ets;

                ets { transaction_group :$group }
                actions {
                    defaults [:read, :destroy, update: :*]
                    create :create { primary? true  accept [:email] }
                    create :create_then_fail {
                        accept [:email]
                        change after_action(|_changeset, _record, _context| -> Result<Record> {
                            Err(AshError::unknown("after the write"))
                        })
                    }
                    create :create_then_panic {
                        accept [:email]
                        change after_action(|_changeset, _record, _context| -> Result<Record> {
                            panic!("after the write")
                        })
                    }
                    create :create_slowly {
                        accept [:email]
                        change after_action(|_changeset, record, _context| {
                            thread::sleep(Duration::from_millis(50));
                            Ok(record)
                        })
                    }
                    create :create_then_read_late {
                        accept [:email]
                        change after_action(|_changeset, record, _context| {
                            thread::sleep(Duration::from_millis(100));
                            ash::read($name, ())?;
                            thread::sleep(Duration::from_millis(1_000));
                            Ok(record)
                        })
                    }
                    create :create_outside { accept [:id, :email]  transaction? false }
                }
                attributes {
                    uuid_primary_key :id, writable?: true, public?: true
                    attribute :email, :ci_string, public?: true
                }
                identities { identity :unique_email, [:email] }
            }
        };
    }
    fn email(email: &str) -> Map {
        map! { email: email }
    }
    fn action(name: &str) -> Opts {
        Opts::new().action(name)
    }

    /// Another thread that stops in the middle of its transaction until it is told to go on.
    struct Holder<T> {
        thread: thread::JoinHandle<T>,
        go_on: mpsc::Sender<()>,
    }
    impl<T: Send + 'static> Holder<T> {
        /// `f` gets a function that pauses.
        fn new(f: impl FnOnce(&dyn Fn()) -> T + Send + 'static) -> Self {
            let (paused, wait_until_paused) = mpsc::channel();
            let (go_on, wait) = mpsc::channel();
            let thread = thread::spawn(move || {
                f(&|| {
                    paused.send(()).unwrap();
                    wait.recv().unwrap();
                })
            });
            wait_until_paused.recv_timeout(Duration::from_secs(5)).expect("never paused");
            Holder { thread, go_on }
        }
        fn finish(self) -> T {
            self.go_on.send(()).unwrap();
            self.thread.join().unwrap()
        }
    }
    fn is_blocked<T>(thread: &thread::JoinHandle<T>) -> bool {
        thread::sleep(Duration::from_millis(80));
        !thread.is_finished()
    }

    resource_in_group!(Private, private);
    #[test]
    fn resources_that_name_a_group_have_them() {
        assert!(data_layer::can(Private::resource(), Feature::Transact));
        assert!(!data_layer::can(SharedEvent::resource(), Feature::Transact));
        assert_eq!(Private::resource().action("create").unwrap().transaction, Some(true));
    }

    unique_in_group!(Committed, committed);
    #[test]
    fn others_read_what_was_committed() {
        let writer = Holder::new(|pause| {
            ash::transact(&[Committed::resource()], || {
                ash::create_input(Committed, email("a"), ())?;
                assert_eq!(read(Committed).len(), 1);
                pause();
                Ok(())
            })
        });
        assert_eq!(read(Committed).len(), 0);
        ash::transact(&[Committed::resource()], || {
            assert_eq!(read(Committed).len(), 0);
            Ok(())
        })
        .unwrap();
        writer.finish().unwrap();
        assert_eq!(read(Committed).len(), 1);
    }

    resource_in_group!(Waiting, waiting);
    #[test]
    fn writes_to_one_record_wait_in_turn() {
        let note = ash::create_input(Waiting, map! { name: "first" }, ()).unwrap();
        let rename = |name: &'static str| {
            let note = note.clone();
            move || ash::update_input(&note, map! { name: name }, ())
        };
        let update = rename("second");
        let holder = Holder::new(move |pause| {
            ash::transact(&[Waiting::resource()], || {
                update()?;
                pause();
                Ok(())
            })
        });
        let update = rename("third");
        let waiter = thread::spawn(move || ash::transact(&[Waiting::resource()], &update));
        assert!(is_blocked(&waiter));
        let target = note.clone();
        let destroyer = thread::spawn(move || {
            ash::destroy(Changeset::for_destroy(&target, "destroy", (), ()), ())
        });
        assert!(is_blocked(&destroyer));
        ash::create_input(Waiting, map! { name: "other" }, ()).unwrap();

        holder.finish().unwrap();
        assert_eq!(waiter.join().unwrap().unwrap()["name"], "third".into());
        destroyer.join().unwrap().unwrap();
        assert_eq!(names(&read(Waiting)), ["other"]);
    }

    resource_in_group!(Deadlocked, deadlocked);
    #[test]
    fn a_deadlock_fails_one_of_the_transactions() {
        let ids: [Value; 2] = [(); 2].map(|()| ash::uuid::generate().into());
        let create_both = |first: usize, second: usize| {
            let ids = ids.clone();
            Holder::new(move |pause| {
                ash::transact(&[Deadlocked::resource()], || {
                    ash::create_input(Deadlocked, map! { id: ids[first].clone() }, ())?;
                    pause();
                    ash::create_input(Deadlocked, map! { id: ids[second].clone() }, ())?;
                    Ok(())
                })
            })
        };
        let first = create_both(0, 1);
        let second = create_both(1, 0);
        first.go_on.send(()).unwrap();
        assert!(is_blocked(&first.thread));
        let error = second.finish().unwrap_err();
        assert!(error.to_string().contains("deadlock detected"), "{error}");
        first.thread.join().unwrap().unwrap();
        assert_eq!(read(Deadlocked).len(), 2);
    }

    unique_in_group!(Account, accounts);
    #[test]
    fn bulk_creates_check_identities_within_the_batch() {
        let inputs = [email("same"), email("Same")];
        let result = ash::bulk_create(inputs, Account, "create", opts! { return_errors: true });
        assert!(!result.is_success());
        assert_eq!(read(Account).len(), 0);
    }

    unique_in_group!(Late, late);
    #[test]
    fn an_action_past_its_timeout_leaves_nothing() {
        let error =
            ash::create_input(Late, email("a"), action("create_slowly").timeout(10)).unwrap_err();
        assert!(error.has_kind(ErrorKind::Timeout), "{error}");
        assert_eq!(read(Late).len(), 0);

        let started = Instant::now();
        let opts = action("create_then_read_late").timeout(50);
        let error = ash::create_input(Late, email("a"), opts).unwrap_err();
        assert!(error.has_kind(ErrorKind::Timeout), "{error}");
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(read(Late).len(), 0);
    }

    unique_in_group!(Raced, raced);
    #[test]
    fn simultaneous_creates_of_one_value() {
        let results = at_once(20, |_| ash::create_input(Raced, email("same"), ()));
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let errors = results.iter().filter_map(|result| result.as_ref().err());
        assert!(errors.into_iter().all(|error| error.class() == ErrorClass::Invalid));
        assert_eq!(read(Raced).len(), 1);
    }

    unique_in_group!(Failing, failing);
    #[test]
    fn failures_after_the_write_leave_nothing() {
        ash::create_input(Failing, email("a"), action("create_then_fail")).unwrap_err();
        assert_eq!(read(Failing).len(), 0);
        let panic = std::panic::catch_unwind(|| {
            ash::create_input(Failing, email("a"), action("create_then_panic"))
        });
        assert!(panic.is_err());
        assert_eq!(read(Failing).len(), 0);
        ash::transact(&[Failing::resource()], || {
            ash::create_input(Failing, email("a"), ())?;
            Err::<(), _>(AshError::unknown("rolled back"))
        })
        .unwrap_err();
        assert_eq!(read(Failing).len(), 0);
        ash::create_input(Failing, email("a"), ()).unwrap();
        assert_eq!(read(Failing).len(), 1);
    }

    resource_in_group!(Left, sides);
    resource_in_group!(Right, sides);
    resource_in_group!(Elsewhere, elsewhere);
    #[test]
    fn groups_commit_together_and_others_on_their_own() {
        ash::transact(&[Left::resource(), Right::resource()], || {
            ash::create_input(Left, map! {}, ())?;
            ash::create_input(Right, map! {}, ())?;
            ash::create_input(Elsewhere, map! {}, ())?;
            Err::<(), _>(data_layer::rollback(Right::resource(), AshError::unknown("no")))
        })
        .unwrap_err();
        assert_eq!((read(Left).len(), read(Right).len()), (0, 0));
        assert_eq!(read(Elsewhere).len(), 1);
    }

    resource! {
        pub PrivateInGroup, domain: EtsDomain, data_layer: Ets;

        ets { private? true  transaction_group :private_group }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
    }
    resource! {
        pub Ungrouped, domain: EtsDomain, data_layer: Ets;

        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
    }
    #[test]
    fn a_rollback_only_undoes_writes_to_tables_with_transactions() {
        assert!(data_layer::can(PrivateInGroup::resource(), Feature::Transact));
        ash::transact(&[PrivateInGroup::resource()], || {
            ash::create_input(PrivateInGroup, map! {}, ())?;
            ash::create_input(Ungrouped, map! {}, ())?;
            assert_eq!(read(PrivateInGroup).len(), 1);
            Err::<(), _>(AshError::unknown("rolled back"))
        })
        .unwrap_err();
        assert_eq!((read(PrivateInGroup).len(), read(Ungrouped).len()), (0, 1));
    }

    resource! {
        pub Tag, domain: EtsDomain, data_layer: Ets;

        ets { transaction_group :tags }
        actions { defaults [:read, create: [:name]] }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
        identities { identity :unique_name, [:name], pre_check_with: EtsDomain }
    }
    #[test]
    fn a_value_can_be_taken_after_the_pre_check() {
        let tag = || Changeset::for_create(Tag, "create", map! { name: "elixir" }, ());
        let first = Holder::new(move |pause| {
            // `pause` can not be part of a hook, which has to be `'static`.
            let (checked, wait_until_checked) = mpsc::channel();
            let (insert, wait) = mpsc::channel::<()>();
            let wait = Mutex::new(wait);
            let creating = thread::spawn(move || {
                let changeset = tag().before_action(move |changeset| {
                    checked.send(()).unwrap();
                    wait.lock().recv().unwrap();
                    changeset
                });
                ash::transact(&[Tag::resource()], || ash::create(changeset.clone(), ()))
            });
            wait_until_checked.recv().unwrap();
            pause();
            insert.send(()).unwrap();
            creating.join().unwrap()
        });
        ash::create(tag(), ()).unwrap();
        let error = first.finish().unwrap_err();
        let message = error.find(ErrorKind::InvalidChanges).and_then(AshError::get_message);
        assert_eq!(message, Some("has already been taken"), "{error}");
        assert_eq!(read(Tag).len(), 1);
    }

    resource! {
        pub TenantAccount, domain: EtsDomain, data_layer: Ets;

        ets { transaction_group :tenant_accounts }
        multitenancy { strategy :context }
        actions { defaults [:read, create: [:email]] }
        attributes {
            uuid_primary_key :id
            attribute :email, :string, public?: true
        }
        identities { identity :unique_email, [:email] }
    }
    resource! {
        pub Organization, domain: EtsDomain, data_layer: Ets;

        ets { private? true }
        attributes { integer_primary_key :id, writable?: true }
    }
    #[test]
    fn records_are_converted_to_tenants() {
        ash::tenant::register_converter(Organization::resource(), |organization, _| {
            format!("org_{}", organization["id"]).into()
        });
        let organization = Record::build(Organization::resource(), map! { id: 1 });
        let tenant = organization.clone();
        let first = Holder::new(move |pause| {
            ash::transact(&[TenantAccount::resource()], || {
                ash::create_input(TenantAccount, email("same"), opts! { tenant: &tenant })?;
                pause();
                Ok(())
            })
        });
        let second = thread::spawn(|| {
            ash::create_input(TenantAccount, email("same"), opts! { tenant: "org_1" })
        });
        assert!(is_blocked(&second));
        first.finish().unwrap();
        assert_eq!(second.join().unwrap().unwrap_err().class(), ErrorClass::Invalid);
        assert_eq!(ash::read(TenantAccount, opts! { tenant: "org_1" }).unwrap().len(), 1);
        assert_eq!(ash::read(TenantAccount, opts! { tenant: &organization }).unwrap().len(), 1);
    }

    unique_in_group!(Outside, outside);
    #[test]
    fn a_write_outside_of_transactions_waits_too() {
        let id: Value = ash::uuid::generate().into();
        let input = map! { id: id, email: "a" };
        let inside = input.clone();
        let holder = Holder::new(move |pause| {
            ash::transact(&[Outside::resource()], || {
                ash::create_input(Outside, inside.clone(), action("create_outside"))?;
                pause();
                Ok(())
            })
        });
        let outside =
            thread::spawn(move || ash::create_input(Outside, input, action("create_outside")));
        assert!(is_blocked(&outside));
        holder.finish().unwrap();
        assert!(outside.join().unwrap().is_err());
        assert_eq!(read(Outside).len(), 1);
    }

    unique_in_group!(Handle, handles);
    #[test]
    fn identity_values_are_locked() {
        let holder = Holder::new(|pause| {
            ash::transact(&[Handle::resource()], || {
                let changeset = Changeset::for_create(Handle, "create", email("Elixir"), ());
                ash::create(changeset, ())?;
                pause();
                Ok(())
            })
        });
        ash::create_input(Handle, email("erlang"), ()).unwrap();
        let same = thread::spawn(|| ash::create_input(Handle, email("elixir"), ()));
        assert!(is_blocked(&same));
        holder.finish().unwrap();
        let error = same.join().unwrap().unwrap_err();
        let message = error.find(ErrorKind::InvalidChanges).and_then(AshError::get_message);
        assert_eq!(message, Some("has already been taken"));
        assert_eq!(read(Handle).len(), 2);
    }

    resource_in_group!(Closing, closing);
    #[test]
    fn a_bulk_update_leaves_out_what_stopped_matching() {
        let note = ash::create_input(Closing, map! { name: "open" }, ()).unwrap();
        let holder = Holder::new(move |pause| {
            ash::transact(&[Closing::resource()], || {
                ash::update_input(&note, map! { name: "closed" }, ())?;
                pause();
                Ok(())
            })
        });
        let updater = thread::spawn(|| {
            let query = Query::new(Closing::resource()).filter(expr!(name == "open"));
            let opts = opts! {
                strategy: &[BulkStrategy::Atomic],
                return_records: true,
                return_errors: true,
            };
            ash::bulk_update(query, "update", map! { name: "seen" }, opts)
        });
        assert!(is_blocked(&updater));
        holder.finish().unwrap();
        let result = updater.join().unwrap();
        assert!(result.is_success(), "{:?}", result.errors);
        assert_eq!(result.records, Some(vec![]));
        assert_eq!(names(&read(Closing)), ["closed"]);
    }
}
