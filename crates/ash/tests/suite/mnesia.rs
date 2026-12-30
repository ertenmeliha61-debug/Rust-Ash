//! Tests of actions on the Mnesia data layer.

use ash::data_layer::mnesia::Mnesia;
use ash::prelude::*;
use ash::resource::UpsertFields;
use chrono::{DateTime, Utc};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;

domain! {
    pub MnesiaDomain;

    resources { allow_unregistered? true }
}

/// Every test has resources of its own, since there is one store for all threads.
macro_rules! user {
    ($name:ident) => {
        resource! {
            pub $name, domain: MnesiaDomain, data_layer: Mnesia;

            actions {
                defaults [:read, :destroy, create: :*]
                update :update { primary? true  accept :*  require_atomic? false }
            }
            identities { identity :unique_name, [:name], pre_check_with: MnesiaDomain }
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
    };
}
/// Keeps the store running while a test uses it. See `mnesia_data_layer`.
fn start(resources: &[Resource]) -> impl Drop + use<> {
    let guard = super::mnesia_data_layer::STORE.read();
    Mnesia::start(None, resources).unwrap();
    guard
}
fn read(query: impl Into<Query>) -> Vec<Record> {
    ash::read(query, ()).unwrap().into_records()
}
fn names(records: &[Record]) -> Vec<String> {
    let mut names: Vec<String> = records.iter().map(|r| r["name"].to_string()).collect();
    names.sort();
    names
}
fn john() -> Map {
    map! { name: "John", age: 30, title: "Developer", roles: list![atom!("admin"), atom!("user")] }
}
fn seconds_ago(seconds: i64) -> DateTime<Utc> {
    ash::temporal::utc_now() - chrono::Duration::seconds(seconds)
}
fn updated_at(record: &Record) -> DateTime<Utc> {
    record.get_as("updated_at").unwrap()
}

user!(Created);
#[test]
fn create() {
    let _store = start(&[Created::resource()]);
    let created = ash::create_input(Created, john(), ()).unwrap();
    for (name, value) in john().iter() {
        assert_eq!(&created[name.as_text().unwrap()], value);
    }
    let duplicate = map! { id: created["id"].clone(), name: "Jane" };
    let error = ash::create_input(Created, duplicate, ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(error.to_string().contains("has already been taken"), "{error}");
    let found = ash::get(Created, created["id"].clone(), ()).unwrap();
    assert_eq!(found["name"], "John".into());
}

user!(Counted);
#[test]
fn aggregates() {
    let _store = start(&[Counted::resource()]);
    assert_eq!(ash::count(Counted, ()).unwrap(), 0);
    assert!(!ash::exists(Counted, ()).unwrap());
    ash::create_input(Counted, john(), ()).unwrap();
    assert_eq!(ash::count(Counted, ()).unwrap(), 1);
    assert!(ash::exists(Counted, ()).unwrap());
}

user!(Upserted);
#[test]
fn update_defaults_of_upserts() {
    let _store = start(&[Upserted::resource()]);
    let past = seconds_ago(120);
    let explicit = seconds_ago(30);
    let fields =
        |names: &[&str]| UpsertFields::Fields(names.iter().map(|name| Atom::new(name)).collect());
    let run = |params: Map, opts: Opts, bulk: bool| {
        let name = format!("John {}", ash::uuid::generate());
        let input = john().with("updated_at", past).with("name", name.as_str());
        let user = ash::create_input(Upserted, input, ()).unwrap();
        assert_eq!(updated_at(&user), past);
        let params = params.with("id", user["id"].clone()).with("name", format!("{name}ny"));
        let opts = opts.upsert(true);
        let updated = if bulk {
            let opts = opts.return_records(true).return_errors(true);
            let result = ash::bulk_create([params], Upserted, "create", opts);
            assert!(result.is_success(), "{:?}", result.errors);
            result.records.unwrap().remove(0)
        } else {
            ash::create(Changeset::for_create(Upserted, "create", params, ()), opts).unwrap()
        };
        assert_eq!((&updated["id"], &updated["age"]), (&user["id"], &30.into()));
        (updated["name"] != user["name"], updated_at(&updated))
    };
    let untouched = || opts! { touch_update_defaults: false };
    let given = || map! { updated_at: explicit };
    assert_eq!(run(map! {}, opts! { upsert_fields: fields(&[]) }, false), (false, past));
    assert_eq!(run(map! {}, untouched(), false), (true, past));
    assert_eq!(run(given(), untouched(), false), (true, explicit));

    let (renamed, updated_at) = run(map! {}, opts! { upsert_fields: fields(&["name"]) }, true);
    assert!(renamed && updated_at > past);
    assert_eq!(run(map! {}, opts! { upsert_fields: fields(&[]) }, true), (false, past));
    assert_eq!(run(map! {}, untouched().upsert_fields(fields(&["name"])), true), (true, past));
    let both = untouched().upsert_fields(fields(&["name", "updated_at"]));
    assert_eq!(run(given(), both, true), (true, explicit));
}

resource! {
    pub Ticket, domain: MnesiaDomain, data_layer: Mnesia;

    multitenancy { strategy :attribute  attribute :org_id }
    actions {
        defaults [:read, :destroy, create: [:subject], update: [:subject]]
        create :save { accept [:id, :subject]  upsert? true  upsert_fields [:subject] }
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :org_id, :string, allow_nil?: false, public?: true
        attribute :subject, :string, public?: true
    }
}
#[test]
fn an_upsert_stays_in_its_tenant() {
    let _store = start(&[Ticket::resource()]);
    let opts = |tenant: &str| opts! { tenant: tenant };
    let theirs = ash::create_input(Ticket, map! { subject: "theirs" }, opts("org2")).unwrap();
    let input = || map! { id: theirs["id"].clone(), subject: "hello" };
    let save = |tenant| opts(tenant).action("save");
    for opts in [save("org1"), save("org1").return_skipped_upsert(true)] {
        let error = ash::create_input(Ticket, input(), opts).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    }
    let stored = || ash::get(Ticket, theirs["id"].clone(), opts("org2")).unwrap();
    assert_eq!(stored()["subject"], "theirs".into());
    ash::create_input(Ticket, input(), save("org2")).unwrap();
    assert_eq!(stored()["subject"], "hello".into());
}

user!(Filtered);
#[test]
fn a_record_that_does_not_match_the_filter_is_stale() {
    let _store = start(&[Filtered::resource()]);
    let user = ash::create_input(Filtered, john(), ()).unwrap();
    let update = |filter: Expr| {
        let input = map! { name: "Jane" };
        ash::update(Changeset::for_update(&user, "update", input, ()).filter(filter), ())
    };
    let destroy = |filter: Expr| {
        ash::destroy(Changeset::for_destroy(&user, "destroy", (), ()).filter(filter), ())
    };
    assert!(update(expr!(name == "Bob")).unwrap_err().has_kind(ErrorKind::StaleRecord));
    assert!(destroy(expr!(name == "Bob")).unwrap_err().has_kind(ErrorKind::StaleRecord));
    assert_eq!(update(expr!(name == "John")).unwrap()["name"], "Jane".into());
    destroy(expr!(name == "Jane")).unwrap();
    assert_eq!(read(Filtered), vec![]);
}

user!(Bulk);
#[test]
fn bulk_create() {
    let _store = start(&[Bulk::resource()]);
    let inputs = |names: [&str; 3]| names.map(|name| john().with("name", name));
    let result = ash::bulk_create(inputs(["John", "Jane", "Bob"]), Bulk, "create", ());
    assert!(result.is_success() && result.records.is_none() && result.error_count == 0);
    let opts = opts! { return_records: true, sorted: true };
    let result = ash::bulk_create(inputs(["John 2", "Jane 2", "Bob 2"]), Bulk, "create", opts);
    let records = result.records.unwrap();
    let created: Vec<Value> = records.iter().map(|r| r["name"].clone()).collect();
    assert_eq!(created, ["John 2", "Jane 2", "Bob 2"].map(Value::from));
    assert_eq!(read(Bulk).len(), 6);

    // Some of them are updated, and others are new.
    let id = &records[0]["id"];
    let inputs = [
        map! { id: id, name: "Johnny", age: 31 },
        map! { name: "Jane 3", age: 25, title: "Designer" },
    ];
    let opts = opts! { return_records: true, sorted: true, upsert: true };
    let opts = opts.upsert_fields(UpsertFields::Fields(vec![atom!("name")]));
    let result = ash::bulk_create(inputs, Bulk, "create", opts);
    assert!(result.is_success(), "{:?}", result.errors);
    let fields =
        |record: &Record| Value::list(["name", "age", "title"].map(|name| record[name].clone()));
    let upserted: Vec<Value> = result.records.unwrap().iter().map(fields).collect();
    assert_eq!(upserted, [list!["Johnny", 30, "Developer"], list!["Jane 3", 25, "Designer"]]);
    assert_eq!(read(Bulk).len(), 7);
}

user!(TouchedUser);
resource! {
    pub Failing, domain: MnesiaDomain;

    actions {
        action :create_user_then_fail {
            transaction? true
            touches_resources [TouchedUser]
            run |_input, _context| -> Result<Value> {
                ash::create_input(TouchedUser, map! { name: "rolled back" }, ())?;
                Err(AshError::unknown("failed after writing"))
            }
        }
    }
}
#[test]
fn a_generic_action_rolls_back_what_it_wrote() {
    let _store = start(&[TouchedUser::resource()]);
    let run =
        || ash::run_action(ActionInput::for_action(Failing, "create_user_then_fail", (), ()), ());
    let error = run().unwrap_err();
    assert!(error.to_string().contains("failed after writing"), "{error}");
    assert_eq!(read(TouchedUser), vec![]);

    // It also rolls back a transaction that it joined.
    let error = ash::transact(&[TouchedUser::resource()], || {
        ash::create_input(TouchedUser, map! { name: "before" }, ())?;
        run()
    })
    .unwrap_err();
    assert!(error.to_string().contains("failed after writing"), "{error}");
    assert_eq!(read(TouchedUser), vec![]);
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

user!(Contended);
#[test]
fn simultaneous_creates_that_check_an_identity() {
    let _store = start(&[Contended::resource()]);
    let results =
        at_once(20, |n| ash::create_input(Contended, map! { name: format!("user {n}") }, ()));
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    assert_eq!(read(Contended).len(), 20);
}

/// Resources whose actions write to each other, with a counter of how often their hooks ran.
macro_rules! post_and_note {
    ($runs:ident, $post:ident, $note:ident) => {
        static $runs: AtomicUsize = AtomicUsize::new(0);
        resource! {
            pub $note, domain: MnesiaDomain, data_layer: Mnesia;

            actions {
                defaults [:read, create: :*]
                create :create_touching_posts {
                    accept [:name]
                    touches_resources [$post]
                    change |changeset, _context| changeset.before_action(|changeset| {
                        $runs.fetch_add(1, Ordering::SeqCst);
                        changeset
                    })
                }
            }
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
            }
        }
        resource! {
            pub $post, domain: MnesiaDomain, data_layer: Mnesia;

            actions {
                defaults [:read]
                create :create { primary? true  accept [:name] }
                create :create_with_note {
                    accept [:name]
                    change after_action(|_changeset, post, _context| {
                        ash::create_input($note, map! { name: post["name"].clone() }, ())?;
                        Ok(post)
                    })
                }
                create :create_with_declared_note {
                    accept [:name]
                    touches_resources [$note]
                    change after_action(|_changeset, post, _context| {
                        ash::create_input($note, map! { name: post["name"].clone() }, ())?;
                        Ok(post)
                    })
                }
            }
            changes {
                change |changeset, _context| changeset.before_action(|changeset| {
                    $runs.fetch_add(1, Ordering::SeqCst);
                    changeset
                })
            }
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
            }
            identities { identity :unique_name, [:name], pre_check_with: MnesiaDomain }
        }
    };
}
/// Keeps the table of a resource locked until the returned function is called.
fn hold(resource: Resource) -> impl FnOnce() {
    let (locked, wait_until_locked) = mpsc::channel();
    let (release, wait) = mpsc::channel::<()>();
    let holder = thread::spawn(move || {
        ash::transact(&[resource], || {
            locked.send(()).unwrap();
            wait.recv().unwrap();
            Ok(())
        })
    });
    wait_until_locked.recv().unwrap();
    move || {
        release.send(()).unwrap();
        holder.join().unwrap().unwrap();
    }
}

post_and_note!(RUNS, Post, Note);
#[test]
fn hooks_run_once_when_an_action_waits() {
    let _store = start(&[Post::resource(), Note::resource()]);
    let results = at_once(20, |n| ash::create_input(Post, map! { name: format!("{n}") }, ()));
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    assert_eq!(RUNS.load(Ordering::SeqCst), 20);

    for round in 0..10 {
        let results = at_once(2, move |n| {
            let input = map! { name: format!("round {round}") };
            if n == 0 {
                ash::create_input(Post, input, opts! { action: "create_with_declared_note" })
            } else {
                ash::create_input(Note, input, opts! { action: "create_touching_posts" })
            }
        });
        assert!(results.iter().all(Result::is_ok), "{results:?}");
    }
    assert_eq!(RUNS.load(Ordering::SeqCst), 40);
}

post_and_note!(LOCKED_RUNS, LockedPost, LockedNote);
#[test]
fn locks_on_other_resources() {
    let _store = start(&[LockedPost::resource(), LockedNote::resource()]);
    let release = hold(LockedNote::resource());
    let input = || map! { name: "post" };
    let undeclared = opts! { action: "create_with_note" };
    ash::create_input(LockedPost, input(), undeclared).unwrap_err();
    assert_eq!(LOCKED_RUNS.load(Ordering::SeqCst), 1);

    let declared = thread::spawn(move || {
        ash::create_input(LockedPost, input(), opts! { action: "create_with_declared_note" })
    });
    thread::sleep(std::time::Duration::from_millis(80));
    assert!(!declared.is_finished());
    assert_eq!(LOCKED_RUNS.load(Ordering::SeqCst), 1);
    release();
    declared.join().unwrap().unwrap();
    assert_eq!(LOCKED_RUNS.load(Ordering::SeqCst), 2);
    assert_eq!(names(&read(LockedPost)), ["post"]);
    assert_eq!(names(&read(LockedNote)), ["post"]);
}
