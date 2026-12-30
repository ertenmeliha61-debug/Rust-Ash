//! What Ash itself promises, with other connections that really get in the way: nothing is written after
//! a timeout, writes are authorized for the record as it is when it is written, and filters over
//! relationships to another data layer mean the same as within one.

use crate::needs_database;
use crate::support::{assert_error, client, create_table, start_repo, values};
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::{BulkResult, ErrorClass, ErrorKind};
use ash_postgres::Postgres;
use std::thread;
use std::time::{Duration, Instant};

domain! {
    pub Core;
    authorization { authorize :by_default }
    resources { allow_unregistered? true }
}

fn updates(action: &'static str) -> impl Fn(&Record, Opts) -> Result<()> {
    move |record, opts| {
        ash::update_input(record, map! { text: "new" }, opts.action(action)).map(|_| ())
    }
}
fn destroys(action: &'static str) -> impl Fn(&Record, Opts) -> Result<()> {
    move |record, opts| ash::destroy(record, opts.action(action)).map(|_| ())
}
fn bulk(
    action: &'static str,
    strategy: BulkStrategy,
    transaction: BulkTransaction,
) -> impl Fn(&Record, Opts) -> Result<()> {
    move |record, opts| {
        let opts = opts.strategy(&[strategy]).transaction(transaction);
        let opts = opts.return_errors(true).return_records(true);
        let records = vec![record.clone()];
        let result: BulkResult = match action.contains("destroy") {
            true => ash::bulk_destroy(records, action, (), opts),
            false => ash::bulk_update(records, action, map! { text: "new" }, opts),
        };
        match (result.errors.unwrap_or_default().pop(), result.records.unwrap_or_default().len()) {
            (Some(error), _) => Err(error),
            (None, 0) => Err(AshError::new(ErrorKind::StaleRecord)),
            _ => Ok(()),
        }
    }
}
type Write<'a> = (&'a str, &'a (dyn Fn(&Record, Opts) -> Result<()> + Sync));

/// How many connections to the database of the tests wait for a lock on a table.
fn waiting(table: &str) -> i64 {
    let query = "SELECT count(*) FROM pg_locks JOIN pg_class ON pg_class.oid = relation \
                 JOIN pg_stat_activity USING (pid) \
                 WHERE relname = $1 AND wait_event_type = 'Lock'";
    client().query_one(query, &[&table]).unwrap().get(0)
}

resource! {
    pub Job, domain: Core, data_layer: Postgres;
    postgres { table "core_jobs" }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*]
        default_accept [:text]
        update :atomic
        update :atomic_outside { transaction? false }
        update :plain { require_atomic? false  atomic_upgrade? false }
        update :outside { require_atomic? false  atomic_upgrade? false  transaction? false }
        update :hooked {
            require_atomic? false
            change before_action(|changeset, _| changeset)
        }
        destroy :destroy_outside { transaction? false }
    }
}
/// Somebody else has locked the record for longer than the actions may take.
#[test]
fn nothing_is_written_after_a_timeout() {
    needs_database!();
    create_table(Job);
    let job = ash::create_input(Job, map! { text: "old" }, ()).unwrap();
    let (atomic, stream) = (BulkStrategy::AtomicBatches, BulkStrategy::Stream);
    let (batch, none) = (BulkTransaction::Batch, BulkTransaction::None);
    let writes: [Write<'_>; 11] = [
        ("atomic", &updates("atomic")),
        ("atomic outside", &updates("atomic_outside")),
        ("plain", &updates("plain")),
        ("outside", &updates("outside")),
        ("hooked", &updates("hooked")),
        ("destroy", &destroys("destroy")),
        ("destroy outside", &destroys("destroy_outside")),
        ("atomic batches", &bulk("atomic", atomic, batch)),
        ("stream", &bulk("atomic", stream, batch)),
        ("stream without transaction", &bulk("atomic", stream, none)),
        ("bulk destroy", &bulk("destroy", stream, none)),
    ];
    for (what, write) in writes {
        let mut other = client();
        let mut lock = other.transaction().unwrap();
        lock.batch_execute("SELECT * FROM core_jobs FOR UPDATE").unwrap();
        let started = Instant::now();
        let error = write(&job, opts! { timeout: 100 }).unwrap_err();
        assert!(error.has_kind(ErrorKind::Timeout), "{what}: {error}");
        let took = started.elapsed();
        assert!(took > Duration::from_millis(90) && took < Duration::from_secs(5), "{took:?}");
        assert_eq!(waiting("core_jobs"), 0, "{what}");
        lock.rollback().unwrap();
        thread::sleep(Duration::from_millis(50));
        assert_eq!(values(Job, "text"), ["old".into()], "{what}");
    }
    updates("plain")(&job, opts! { timeout: 10_000 }).unwrap();
    assert_eq!(values(Job, "text"), ["new".into()]);
}

resource! {
    pub Report, domain: Core, data_layer: Postgres;
    postgres { table "core_reports"  repo :core_small }
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    actions { defaults [:read, create: :*] }
}
#[test]
fn reads_that_time_out_give_their_connection_back() {
    needs_database!();
    start_repo("core_small", "", 2, Duration::from_millis(500));
    create_table(Report);
    ash::create_input(Report, map! { text: "a" }, ()).unwrap();
    let mut other = client();
    let mut lock = other.transaction().unwrap();
    lock.batch_execute("LOCK TABLE core_reports IN ACCESS EXCLUSIVE MODE").unwrap();
    let page = ash::page::PageOpts { limit: Some(1), count: Some(true), ..Default::default() };
    for _ in 0..5 {
        let sorted = Query::new(Report).sort("id");
        for result in [
            ash::read(Report, opts! { timeout: 50 }).map(|_| ()),
            ash::read(sorted, opts! { timeout: 50, page: page.clone() }).map(|_| ()),
        ] {
            let error = result.unwrap_err();
            assert!(error.has_kind(ErrorKind::Timeout), "{error}");
        }
    }
    thread::sleep(Duration::from_millis(50));
    assert_eq!(waiting("core_reports"), 0);
    lock.rollback().unwrap();
    assert_eq!(ash::read(Report, opts! { timeout: 5_000 }).unwrap().len(), 1);
}

macro_rules! notes {
    ($name:ident, $table:literal, { $($policy:tt)* }) => {
        resource! {
            pub $name, domain: Core, data_layer: Postgres, authorizers: [PolicyAuthorizer];
            postgres { table $table }
            attributes {
                uuid_primary_key :id
                attribute :text, :string, public?: true
                attribute :owner, :string, public?: true
            }
            actions {
                defaults [:read, :destroy, create: :*]
                default_accept [:text]
                update :atomic
                update :plain { require_atomic? false  atomic_upgrade? false }
                update :outside { require_atomic? false  atomic_upgrade? false  transaction? false }
                update :hooked {
                    require_atomic? false
                    change before_action(|changeset, _| changeset)
                }
                update :interrupted {
                    require_atomic? false
                    change before_action(|changeset, _| give_away_during(changeset))
                }
                destroy :hooked_destroy {
                    require_atomic? false
                    change before_action(|changeset, _| changeset)
                }
            }
            policies {
                policy action_type([:create, :read]) { authorize_if always() }
                policy action_type([:update, :destroy]) { $($policy)* }
            }
        }
    };
}
notes!(ByFilter, "core_by_filter", { authorize_if expr(owner == ^actor(:name)) });
notes!(ByRuntime, "core_by_runtime", {
    access_type :runtime
    authorize_if expr(owner == ^actor(:name))
});

fn ada() -> Opts {
    opts! { actor: map! { name: "ada" } }
}
fn note(resource: Resource) -> Record {
    client().batch_execute(&format!("DELETE FROM {}", Postgres::table(resource).unwrap())).unwrap();
    ash::create_input(resource, map! { text: "old", owner: "ada" }, ada()).unwrap()
}
/// Takes the note away from its owner while an action runs, and commits as soon as that waits.
fn while_given_away(resource: Resource, action: impl FnOnce() -> Result<()> + Send) -> Result<()> {
    let table = Postgres::table(resource).unwrap();
    let mut other = client();
    let mut transaction = other.transaction().unwrap();
    transaction.batch_execute(&format!("UPDATE {table} SET owner = 'bob'")).unwrap();
    thread::scope(|scope| {
        let action = scope.spawn(action);
        thread::sleep(Duration::from_millis(150));
        assert!(!action.is_finished(), "the action has to wait for the other transaction");
        transaction.commit().unwrap();
        action.join().unwrap()
    })
}
#[test]
fn writes_are_authorized_for_what_is_written() {
    needs_database!();
    create_table(ByFilter);
    create_table(ByRuntime);
    let (atomic, stream) = (BulkStrategy::AtomicBatches, BulkStrategy::Stream);
    let (batch, all) = (BulkTransaction::Batch, BulkTransaction::All);
    let none = BulkTransaction::None;
    let writes: [Write<'_>; 13] = [
        ("atomic", &updates("atomic")),
        ("plain", &updates("plain")),
        ("outside", &updates("outside")),
        ("hooked", &updates("hooked")),
        ("destroy", &destroys("destroy")),
        ("hooked destroy", &destroys("hooked_destroy")),
        ("atomic batches", &bulk("atomic", atomic, batch)),
        ("stream", &bulk("atomic", stream, batch)),
        ("stream in one transaction", &bulk("atomic", stream, all)),
        ("stream without transaction", &bulk("atomic", stream, none)),
        ("stream with hooks", &bulk("hooked", stream, batch)),
        ("bulk destroy", &bulk("destroy", stream, batch)),
        ("bulk destroy with hooks", &bulk("hooked_destroy", stream, batch)),
    ];
    for resource in [ByFilter::resource(), ByRuntime::resource()] {
        for (what, write) in &writes {
            if resource == ByRuntime::resource() && what.starts_with("atomic") {
                // Checks at runtime can not be a part of a statement.
                continue;
            }
            let own = note(resource);
            let result = while_given_away(resource, || write(&own, ada()));
            let error = result.expect_err(what);
            let is_stale = error.has_kind(ErrorKind::StaleRecord);
            assert!(is_stale || error.class() == ErrorClass::Forbidden, "{what}: {error}");
            assert_eq!(values(resource, "text"), ["old".into()], "{what}");
            // Without anybody else, it works.
            write(&note(resource), ada()).unwrap_or_else(|error| panic!("{what}: {error}"));
        }
    }
}
/// Tries to take the note away from another connection, in the middle of the action.
fn give_away_during(changeset: Changeset) -> Changeset {
    let table = Postgres::table(changeset.resource).unwrap();
    let mut other = client();
    other.batch_execute("SET lock_timeout = '50ms'").unwrap();
    let error = other.batch_execute(&format!("UPDATE {table} SET owner = 'bob'")).unwrap_err();
    assert_eq!(error.code().map(|code| code.code()), Some("55P03"), "the note is locked: {error}");
    changeset
}
#[test]
fn records_are_locked_from_the_authorization_on() {
    needs_database!();
    notes!(Locked, "core_locked", { authorize_if expr(owner == ^actor(:name)) });
    notes!(LockedAtRuntime, "core_locked_at_runtime", {
        access_type :runtime
        authorize_if expr(owner == ^actor(:name))
    });
    for resource in [Locked::resource(), LockedAtRuntime::resource()] {
        create_table(resource);
        updates("interrupted")(&note(resource), ada()).unwrap();
        assert_eq!(values(resource, "text"), ["new".into()]);
        let stream = bulk("interrupted", BulkStrategy::Stream, BulkTransaction::Batch);
        stream(&note(resource), ada()).unwrap();
        assert_eq!(values(resource, "text"), ["new".into()]);
    }
}

resource! {
    pub Team, domain: Core, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :secret, :boolean, public?: true
        attribute :label, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Member, domain: Core, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :document_id, :uuid, public?: true
        attribute :age, :integer, public?: true
        attribute :label, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Document, domain: Core, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "core_documents" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :archived, :boolean, public?: true
    }
    relationships {
        belongs_to :team, Team { public? true  attribute_public? true }
        has_many :members, Member { public? true }
    }
    actions { defaults [:read, create: :*, update: [:name]]  read :all }
    policies {
        policy action(:all) { authorize_if always() }
        policy action_type(:create) { authorize_if always() }
        policy action([:read, :update]) {
            forbid_if expr(team.secret == true)
            authorize_if always()
        }
    }
}
#[test]
fn filters_over_relationships_to_another_data_layer() {
    needs_database!();
    create_table(Document);
    let team = |secret: Option<bool>, label: &str| {
        ash::create_input(Team, map! { secret: secret, label: label }, ()).unwrap()["id"].clone()
    };
    let document = |name: &str, team: Value| {
        let input = map! { name: name, team_id: team };
        ash::create_input(Document, input, ()).unwrap()
    };
    let secret = document("secret", team(Some(true), "a"));
    let open = document("open", team(Some(false), "b"));
    let unclear = document("unclear", team(None, "c"));
    document("alone", Value::Nil);
    for (document, age, label) in
        [(&secret, 9, "m1"), (&secret, 1, "m2"), (&open, 1, "m1"), (&open, 9, "m2")]
    {
        let input = map! { document_id: document["id"].clone(), age: age, label: label };
        ash::create_input(Member, input, ()).unwrap();
    }
    let names = |filter: Expr| {
        let query = Query::new(Document).filter(filter).sort("name");
        let found = ash::read(query, opts! { action: "all" }).unwrap().into_records();
        found.iter().map(|record| record["name"].to_string()).collect::<Vec<_>>()
    };
    assert_eq!(names(expr!(team.secret == true)), ["secret"]);
    assert_eq!(names(expr!(not(team.secret == true))), ["open"]);
    assert_eq!(names(expr!(not(team.label == "a"))), ["open", "unclear"]);
    assert_eq!(names(expr!(is_nil(team.secret))), ["alone", "unclear"]);
    assert_eq!(names(expr!(not exists(team, secret == true))), ["alone", "open", "unclear"]);
    assert_eq!(names(expr!(members.age > 5 and members.label == "m1")), ["secret"]);
    assert_eq!(names(expr!(is_nil(members.age))), ["alone", "unclear"]);
    let mixed = expr!(not (team.secret == true and archived == true));
    assert_eq!(names(mixed), ["open"]);

    // What is not known to be allowed is not.
    let allowed = ash::read(Document, ()).unwrap().into_records();
    assert_eq!(allowed.iter().map(|r| r["name"].clone()).collect::<Vec<_>>(), ["open".into()]);
    for document in [&secret, &unclear] {
        let result = ash::update_input(document, map! { name: "stolen" }, ());
        assert_eq!(result.unwrap_err().class(), ErrorClass::Forbidden);
    }
    ash::update_input(&open, map! { name: "renamed" }, ()).unwrap();
    // A comparison between both data layers is not possible.
    let query = Query::new(Document).filter(expr!(members.label == name));
    assert_error(ash::read(query, opts! { action: "all" }), "");
}
