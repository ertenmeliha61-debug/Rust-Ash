//! Transactions, locks and what happens at the same time.

use crate::needs_database;
use crate::support::*;
use ash::data_layer::{self, DataLayer, LockType, TransactionOutcome, TransactionReason};
use ash::error::TypeError;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::process::Task;
use ash::resource::BulkStrategy;
use ash::types::{AsType, StorageType, Type, TypeRef, TypeResult};
use ash_postgres::{Manager, Postgres, Repo};
use postgres::config::Host;
use postgres::{Config, NoTls};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, Once, mpsc};
use std::thread;
use std::time::{Duration, Instant};

domain! { pub Bank; resources { allow_unregistered? true } }

resource! {
    pub Account, domain: Bank, data_layer: Postgres;
    postgres { table "transactions_accounts" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :balance, :integer, public?: true, default: 0, allow_nil?: false
        attribute :version, :integer, default: 1, allow_nil?: false
    }
    identities { identity :unique_name, [:name] }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :versioned { accept [:balance]  require_atomic? false  change optimistic_lock(:version) }
        update :alone { accept []  require_atomic? false  atomic_upgrade? false }
        update :deposit {
            argument :amount, :integer
            accept []
            change atomic_update(:balance, expr(balance + ^arg(:amount)))
        }
        update :transfer {
            accept []
            argument :to, :struct, constraints: [instance_of: Account]
            argument :fails, :boolean
            require_atomic? false
            change |changeset, _| changeset.after_action(|changeset, record| {
                deposit(&changeset.get_argument("to").into_record().unwrap(), 10)?;
                if changeset.get_argument("fails").is_truthy() {
                    return Err(AshError::unknown("the transfer failed"));
                }
                deposit(&record, -10)
            })
        }
    }
}
/// A table that only one test uses, and maybe a pool of its own.
macro_rules! own_table {
    ($name:ident, $table:literal $(, :$repo:ident)?) => {
        resource! {
            pub $name, domain: Bank, data_layer: Postgres;
            postgres { table $table  $(repo :$repo)? }
            attributes { uuid_primary_key :id  attribute :value, :integer, public?: true }
            actions { defaults [:read, create: :*] }
        }
    };
}
resource! {
    pub Unknown, domain: Bank, data_layer: Postgres;
    postgres { table "nowhere"  repo :nowhere }
    attributes { uuid_primary_key :id }
    actions { defaults [:read] }
}

fn account(name: &str) -> Record {
    static CREATED: Once = Once::new();
    CREATED.call_once(|| create_table(Account));
    ash::create_input(Account, map! { name: name }, ()).unwrap()
}
fn deposit(account: &Record, amount: i32) -> Result<Record> {
    ash::update(Changeset::for_update(account, "deposit", map! { amount: amount }, ()), ())
}
fn balance(account: &Record) -> Value {
    let query = Query::new(Account).filter(expr!(id == ^(account["id"].clone())));
    ash::read(query, ()).unwrap().into_records().pop().map_or(Value::Nil, |a| a.value("balance"))
}
/// The backends whose transactions use a table.
const HOLDERS: &str = "SELECT l.pid FROM pg_locks AS l JOIN pg_class AS c ON c.oid = l.relation
                       WHERE c.relname = $1 AND l.pid <> pg_backend_pid()";

#[test]
fn a_transaction_is_committed_or_rolled_back() {
    needs_database!();
    let first = account("commit");
    transact(Account, || {
        deposit(&first, 1)?;
        // Only the transaction sees it.
        assert_eq!(balance(&first), 1.into());
        let outside = thread::scope(|scope| scope.spawn(|| balance(&first)).join().unwrap());
        assert_eq!(outside, 0.into());
        assert!(data_layer::in_transaction(Account::resource()));
        Ok(())
    })
    .unwrap();
    assert_eq!(balance(&first), 1.into());

    let error = transact(Account, || -> Result<()> {
        deposit(&first, 1)?;
        Err(AshError::unknown("changed my mind"))
    });
    assert_error(error, "changed my mind");
    assert_eq!(balance(&first), 1.into());
    assert!(!data_layer::in_transaction(Account::resource()));
}

#[test]
fn hooks_run_in_the_transaction_of_their_action() {
    needs_database!();
    let (from, to) = (account("from"), account("to"));
    let transfer = |fails: bool| {
        let input = map! { to: to.clone(), fails: fails };
        ash::update(Changeset::for_update(&from, "transfer", input, ()), ())
    };
    assert_error(transfer(true), "the transfer failed");
    assert_eq!((balance(&from), balance(&to)), (0.into(), 0.into()));
    transfer(false).unwrap();
    assert_eq!((balance(&from), balance(&to)), ((-10).into(), 10.into()));
}

#[test]
fn a_panic_rolls_back_and_the_connection_can_be_used_again() {
    needs_database!();
    own_table!(Panicked, "transactions_panicked");
    create_table(Panicked);
    // More often than there are connections.
    for _ in 0..20 {
        let panics = catch_unwind(AssertUnwindSafe(|| {
            let _ = transact(Panicked, || -> Result<()> {
                ash::create_input(Panicked, map! { value: 1 }, ())?;
                panic!("on purpose");
            });
        }));
        assert!(panics.is_err());
        assert!(!data_layer::in_transaction(Panicked::resource()));
    }
    assert!(client().query(HOLDERS, &[&"transactions_panicked"]).unwrap().is_empty());
    assert!(values(Panicked, "value").is_empty());
}

/// Actions join the transaction that is open, and an error of an action gives up on all of it. Only
/// the data layer itself nests transactions.
fn nested(body: &mut dyn FnMut() -> TransactionOutcome) -> Result<()> {
    Postgres.transaction(Account::resource(), body, None, &TransactionReason::custom())
}

#[test]
fn nested_transactions_are_savepoints() {
    needs_database!();
    let account = account("nested");
    transact(Account, || {
        deposit(&account, 1)?;
        let error = nested(&mut || {
            deposit(&account, 10).unwrap();
            assert_eq!(balance(&account), 11.into());
            TransactionOutcome::Rollback(AshError::unknown("undone"))
        });
        assert_error(error, "undone");
        assert_eq!(balance(&account), 1.into());
        // An error of the database, and a panic, only end the innermost one.
        let taken = nested(&mut || {
            let created = data_layer::create(
                Account::resource(),
                &Changeset::for_create(Account, "create", map! { name: "nested" }, ()),
            );
            assert!(created.is_err());
            // Nothing can be done any more, whatever the body returns.
            assert!(Postgres.transaction_failure(Account::resource()).is_some());
            let query = Query::new(Account).data_layer_query().unwrap();
            assert!(data_layer::run_query(query, Account::resource()).is_err());
            TransactionOutcome::Commit
        });
        assert_error(taken, "name: has already been taken");
        let panics = catch_unwind(AssertUnwindSafe(|| {
            nested(&mut || {
                deposit(&account, 10).unwrap();
                panic!("on purpose");
            })
        }));
        assert!(panics.is_err());
        nested(&mut || {
            deposit(&account, 100).unwrap();
            TransactionOutcome::Commit
        })
    })
    .unwrap();
    assert_eq!(balance(&account), 101.into());
}

#[test]
fn an_error_of_a_write_gives_up_the_transaction() {
    needs_database!();
    let first = account("give up");
    let result = transact(Account, || {
        deposit(&first, 1)?;
        let error = ash::create_input(Account, map! { name: "give up" }, ()).unwrap_err();
        assert!(ash::process::is_rolled_back());
        assert_error(ash::read(Account, ()), "has already been taken");
        // The error can not be ignored.
        let _ = error;
        Ok(())
    });
    assert_error(result, "has already been taken");
    assert_eq!(balance(&first), 0.into());

    let result = transact(Account, || {
        deposit(&first, 1)?;
        Ok(data_layer::rollback(Account::resource(), AshError::unknown("given up")))
    });
    assert_error(result, "given up");
    assert_eq!(balance(&first), 0.into());
}

#[test]
fn a_read_that_fails_does_not_end_the_transaction() {
    needs_database!();
    let first = account("read error");
    transact(Account, || {
        deposit(&first, 1)?;
        let query = Query::new(Account).filter(expr!(10 / (balance - balance) > 1));
        assert_error(ash::read(query, ()), "division by zero");
        deposit(&first, 1)
    })
    .unwrap();
    assert_eq!(balance(&first), 2.into());
}

#[test]
fn a_timeout_ends_the_transaction() {
    needs_database!();
    let account = account("timeout");
    let run = |body: &dyn Fn() -> Result<()>| {
        let started = Instant::now();
        let reason = TransactionReason::custom();
        let result = data_layer::transaction::<_, AshError>(
            &[Account::resource()],
            Some(300),
            &reason,
            body,
        );
        let error = result.unwrap_err();
        let error = error.find(ErrorKind::Timeout).expect("it is a timeout");
        assert_eq!(error.get("timeout"), Some(&300.into()));
        assert!(started.elapsed() < Duration::from_secs(5));
    };
    // The time runs out in between of the statements.
    run(&|| {
        deposit(&account, 1)?;
        thread::sleep(Duration::from_millis(350));
        deposit(&account, 1).map(|_| ())
    });
    run(&|| {
        deposit(&account, 1)?;
        thread::sleep(Duration::from_millis(350));
        Ok(())
    });
    // Or while a statement waits for a lock.
    let mut other = client();
    let mut blocking = other.transaction().unwrap();
    blocking.batch_execute("LOCK TABLE transactions_accounts IN SHARE MODE").unwrap();
    run(&|| deposit(&account, 1).map(|_| ()));
    blocking.rollback().unwrap();
    assert_eq!(balance(&account), 0.into());
}

#[test]
fn concurrent_atomic_updates_all_count() {
    needs_database!();
    let account = account("concurrent");
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| (0..25).for_each(|_| drop(deposit(&account, 1).unwrap())));
        }
    });
    assert_eq!(balance(&account), 200.into());

    // The same for what is evaluated in memory, because there is no translation.
    let next = || expr!(balance + 1 + string_position(name, name));
    let alone = || {
        let changeset = Changeset::for_update(&account, "alone", (), ());
        ash::update(changeset.atomic_update("balance", next()), ()).unwrap();
    };
    let in_bulk = || {
        let query = Query::new(Account).filter(expr!(id == ^(account["id"].clone())));
        let mut options = opts! { strategy: &[BulkStrategy::Atomic], return_errors: true };
        options.atomic_update = Some(vec![(atom!("balance"), next())]);
        let updated = ash::bulk_update(query, "update", (), options);
        assert_eq!(updated.error_count, 0, "{:?}", updated.errors);
    };
    for (update, expected) in [(&alone as &(dyn Fn() + Sync), 280), (&in_bulk, 360)] {
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| (0..10).for_each(|_| update()));
            }
        });
        assert_eq!(balance(&account), expected.into());
    }
}

#[test]
fn a_stale_record_is_not_updated() {
    needs_database!();
    let account = account("stale");
    let update = |balance: i32| {
        let input = map! { balance: balance };
        ash::update(Changeset::for_update(&account, "versioned", input, ()), ())
    };
    let barrier = Barrier::new(4);
    let results: Vec<Result<Record>> = thread::scope(|scope| {
        let update = |balance| {
            barrier.wait();
            update(balance)
        };
        let threads: Vec<_> = (1..5).map(|balance| scope.spawn(move || update(balance))).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    let (updated, stale): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    assert_eq!((updated.len(), stale.len()), (1, 3));
    for error in stale {
        assert!(error.unwrap_err().has_kind(ErrorKind::StaleRecord));
    }
    assert_eq!(balance(&account), updated[0].as_ref().unwrap()["balance"]);
}

#[test]
fn concurrent_upserts_create_one_record() {
    needs_database!();
    account("other");
    let upsert = |in_memory: bool| {
        let mut opts = Opts::new().upsert(true).upsert_identity("unique_name");
        opts.upsert_fields = Some(ash::resource::UpsertFields::Fields(vec![]));
        let name = if in_memory { "upserted in memory" } else { "upserted" };
        let one = if in_memory { expr!(1 + string_position(name, name)) } else { expr!(1) };
        let changeset = Changeset::for_create(Account, "create", map! { name: name }, opts);
        ash::create(changeset.atomic_update("balance", expr!(balance + ^one)), ()).unwrap()
    };
    for in_memory in [false, true] {
        let ids: Vec<Value> = thread::scope(|scope| {
            let run = || (0..5).map(|_| upsert(in_memory).value("id")).collect::<Vec<_>>();
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(run)).collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
        });
        assert!(ids.iter().all(|id| *id == ids[0]));
        // The first one creates the record.
        assert_eq!(balance(&upsert(in_memory)), 40.into());
    }
}

#[test]
fn a_lock_makes_others_wait() {
    needs_database!();
    let account = account("locked");
    let query = |lock: &str| {
        let query = Query::new(Account).filter(expr!(id == ^(account["id"].clone())));
        query.lock(LockType::from(lock))
    };
    let (locked, is_locked) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            transact(Account, || {
                let current = ash::read(query("for_update"), ())?.into_records().remove(0);
                locked.send(()).unwrap();
                thread::sleep(Duration::from_millis(200));
                let next = current.value("balance").as_int().unwrap() + 1;
                ash::update_input(&current, map! { balance: next }, ())
            })
            .unwrap();
        });
        is_locked.recv().unwrap();
        let skipped = ash::read(query("FOR UPDATE SKIP LOCKED"), ()).unwrap();
        assert!(skipped.into_records().is_empty());
        assert_error(ash::read(query("FOR UPDATE NOWAIT"), ()), "could not obtain lock");
        deposit(&account, 10).unwrap();
    });
    assert_eq!(balance(&account), 11.into());
    // Not every text is a lock.
    let error = ash::read(query("FOR UPDATE; DROP TABLE transactions_accounts"), ());
    assert_error(error, "does not support");
}

resource! {
    pub Topic, domain: Bank, data_layer: Postgres;
    postgres { table "transactions_topics"  repo :references }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :name, :string, public?: true
        attribute :code, :string, public?: true
        attribute :replies, :integer, public?: true, default: 0
    }
    identities { identity :unique_name, [:name]  identity :unique_code, [:code] }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :alone { accept []  require_atomic? false  atomic_upgrade? false }
    }
}
resource! {
    pub Reply, domain: Bank, data_layer: Postgres;
    postgres { table "transactions_replies"  repo :references }
    attributes { integer_primary_key :id  attribute :topic_id, :integer, public?: true }
    actions { defaults [:read, create: :*] }
}

#[test]
fn updates_do_not_wait_for_references_to_their_record() {
    needs_database!();
    // Nothing waits forever for the locks of this test.
    start_repo("references", "-c lock_timeout=5s", 2, Duration::from_secs(20));
    create_table(Topic);
    create_table(Reply);
    client()
        .batch_execute(
            "ALTER TABLE transactions_replies ADD FOREIGN KEY (topic_id)
             REFERENCES transactions_topics",
        )
        .unwrap();
    let topic = ash::create_input(Topic, map! { name: "a", code: "x" }, ()).unwrap();
    let reply = || ash::create_input(Reply, map! { topic_id: topic["id"].clone() }, ());
    // This one has no translation.
    let next = || expr!(replies + 1 + string_position(name, name));
    let query = |lock: &str| {
        let query = Query::new(Topic).limit(1);
        if lock.is_empty() { query } else { query.lock(LockType::from(lock)) }
    };
    let in_bulk = |query: Query, input: Map, atomic: Option<Expr>| -> Result<()> {
        let mut options = opts! { strategy: &[BulkStrategy::Atomic], return_errors: true };
        options.atomic_update = atomic.map(|expr| vec![(atom!("replies"), expr)]);
        let updated = ash::bulk_update(query, "update", input, options);
        updated.errors.unwrap_or_default().pop().map_or(Ok(()), Err)
    };
    let upsert = || {
        let mut options = Opts::new().upsert(true).upsert_identity("unique_name");
        options.upsert_fields = Some(ash::resource::UpsertFields::Fields(vec![]));
        let changeset = Changeset::for_create(Topic, "create", map! { name: "a" }, options);
        ash::create(changeset.atomic_update("replies", next()), ()).map(|_| ())
    };
    let alone = || {
        let changeset = Changeset::for_update(&topic, "alone", (), ());
        ash::update(changeset.atomic_update("replies", next()), ()).map(|_| ())
    };
    let updates: [&(dyn Fn() -> Result<()> + Sync); 5] = [
        &|| in_bulk(query(""), Map::new(), Some(expr!(replies + 1))),
        &|| in_bulk(query(""), Map::new(), Some(next())),
        &|| in_bulk(query("FOR SHARE"), Map::new(), Some(expr!(replies + 1))),
        &alone,
        &upsert,
    ];
    for update in updates {
        // Both refer to the record, and then change it. None of them has to give up.
        let barrier = Barrier::new(2);
        let run = || {
            transact(Topic, || {
                reply()?;
                barrier.wait();
                update()
            })
        };
        let (one, other) = thread::scope(|scope| {
            let one = scope.spawn(run);
            (run(), one.join().unwrap())
        });
        one.unwrap();
        other.unwrap();
    }
    assert_eq!(values(Topic, "replies"), [10.into()]);

    // A key can only change, and a record can only be destroyed, once nobody refers to it any more.
    // Without the right lock from the beginning, two of them would wait for each other.
    let mut other = client();
    let mut referring = other.transaction().unwrap();
    referring
        .execute(
            "INSERT INTO transactions_replies (topic_id) SELECT id FROM transactions_topics",
            &[],
        )
        .unwrap();
    in_bulk(query("FOR NO KEY UPDATE NOWAIT"), map! { replies: 0 }, None).unwrap();
    for (lock, input) in [
        ("FOR NO KEY UPDATE NOWAIT", map! { id: 7 }),
        ("FOR SHARE NOWAIT", map! { code: "y" }),
        // What the query asks for counts.
        ("FOR UPDATE NOWAIT", map! { replies: 1 }),
    ] {
        assert_error(in_bulk(query(lock), input, None), "could not obtain lock");
    }
    let options = opts! { strategy: &[BulkStrategy::Atomic], return_errors: true };
    let destroyed = ash::bulk_destroy(query("FOR KEY SHARE NOWAIT"), "destroy", (), options);
    assert!(destroyed.errors.unwrap()[0].to_string().contains("could not obtain lock"));
}

resource! {
    pub Guarded, domain: Bank, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "transactions_guarded"  repo :guarded }
    attributes {
        integer_primary_key :id
        attribute :owner, :string, public?: true
        attribute :remarks, :integer, public?: true, default: 0
    }
    actions {
        defaults [:read, create: :*]
        update :count {
            accept []
            require_atomic? false
            change before_action(|changeset, _| changeset)
            change atomic_update(:remarks, expr(remarks + 1))
        }
    }
    policies {
        policy action_type([:create, :read]) { authorize_if always() }
        policy action_type(:update) { authorize_if expr(owner == ^actor(:name)) }
    }
}

/// The record is locked before the hooks run. Whoever has just referred to it does not matter for that.
/// If it did, two transactions that refer to a record, and then update it, would wait for each other.
#[test]
fn authorized_updates_do_not_wait_for_references_to_their_record() {
    needs_database!();
    start_repo("guarded", "-c lock_timeout=1s", 2, Duration::from_secs(20));
    create_table(Guarded);
    let mut other = client();
    other
        .batch_execute(
            "CREATE TABLE transactions_remarks (guarded_id bigint REFERENCES transactions_guarded)",
        )
        .unwrap();
    let ada = || opts! { actor: map! { name: "ada" }, authorize: true };
    let guarded = ash::create_input(Guarded, map! { owner: "ada" }, ada()).unwrap();
    let mut referring = other.transaction().unwrap();
    let remark = "INSERT INTO transactions_remarks SELECT id FROM transactions_guarded";
    assert_eq!(referring.execute(remark, &[]).unwrap(), 1);
    let counted = ash::update_input(&guarded, (), ada().action("count")).unwrap();
    assert_eq!(counted["remarks"], 1.into());
}

#[test]
fn a_deadlock_is_an_error_of_one_of_them() {
    needs_database!();
    let (first, second) = (account("deadlock 1"), account("deadlock 2"));
    let barrier = Barrier::new(2);
    let run = |a: &Record, b: &Record| {
        transact(Account, || {
            deposit(a, 1)?;
            barrier.wait();
            deposit(b, 1)
        })
    };
    let (one, other) = thread::scope(|scope| {
        let one = scope.spawn(|| run(&first, &second));
        (run(&second, &first), one.join().unwrap())
    });
    let failed = if one.is_err() { one } else { other };
    let error = assert_error(failed, "deadlock detected");
    assert_eq!(error.class(), ErrorClass::Unknown);
    // The other one was committed.
    assert_eq!((balance(&first), balance(&second)), (1.into(), 1.into()));
}

#[test]
fn helper_threads_share_the_transaction() {
    needs_database!();
    let account = account("helpers");
    transact(Account, || {
        deposit(&account, 1)?;
        let record = account.clone();
        let task =
            ash::process::spawn(&[], move || (balance(&record), deposit(&record, 1).is_ok()));
        assert_eq!(task.join(), (1.into(), true));
        assert_eq!(balance(&account), 2.into());
        Ok(())
    })
    .unwrap();
    // A thread that goes on for too long can not write any more.
    let mut task = None;
    transact(Account, || {
        let record = account.clone();
        task = Some(ash::process::spawn(&[], move || {
            thread::sleep(Duration::from_millis(100));
            deposit(&record, 1)
        }));
        Ok(())
    })
    .unwrap();
    assert_error(task.unwrap().join(), "the transaction has already ended");
    assert_eq!(balance(&account), 2.into());
}

#[test]
fn connections_that_break_are_replaced() {
    needs_database!();
    own_table!(Broken, "transactions_broken");
    create_table(Broken);
    let result = transact(Broken, || {
        ash::create_input(Broken, map! { value: 1 }, ())?;
        let mut client = client();
        let holders = client.query(HOLDERS, &[&"transactions_broken"]).unwrap();
        assert!(!holders.is_empty());
        let pid: i32 = holders[0].get(0);
        client.execute("SELECT pg_terminate_backend($1)", &[&pid]).unwrap();
        ash::create_input(Broken, map! { value: 2 }, ())
    });
    let error = result.unwrap_err().to_string();
    assert!(error.contains("PostgreSQL"), "{error}");
    assert!(values(Broken, "value").is_empty());
    ash::create_input(Broken, map! { value: 3 }, ()).unwrap();
}

#[test]
fn a_database_has_to_be_started() {
    needs_database!();
    assert_error(ash::read(Unknown, ()), "the PostgreSQL database `nowhere` was not started");
    assert!(!data_layer::in_transaction(Unknown::resource()));
}

// ---------------------------------------------------------------------------------- Helper threads

#[test]
fn going_back_to_a_savepoint_only_undoes_what_belongs_to_it() {
    needs_database!();
    let (first, second) = (account("undone"), account("kept"));
    transact(Account, || {
        let (written, is_written) = mpsc::channel();
        let (record, other) = (first.clone(), second.clone());
        let failing = ash::process::spawn(&[], move || {
            nested(&mut || {
                deposit(&record, 1).unwrap();
                written.send(()).unwrap();
                // Enough time for the other thread, which has to wait.
                thread::sleep(Duration::from_millis(200));
                TransactionOutcome::Rollback(AshError::unknown("undone"))
            })
        });
        let working = ash::process::spawn(&[], move || {
            is_written.recv().unwrap();
            deposit(&other, 1)
        });
        assert_error(failing.join(), "undone");
        working.join()
    })
    .unwrap();
    assert_eq!((balance(&first), balance(&second)), (0.into(), 1.into()));
}

#[test]
fn a_transaction_waits_for_the_savepoints_of_helper_threads() {
    needs_database!();
    // Neither the transaction nor a savepoint in it ends while a helper is in the middle of one.
    for in_savepoint in [false, true] {
        let account = account(&format!("half {in_savepoint}"));
        let changeset = Changeset::for_update(&account, "deposit", map! { amount: 1 }, ());
        // Not as an action, which would give up on all of the transaction after an error.
        let write = move || {
            let written = data_layer::update(Account::resource(), &changeset);
            written.map_err(AshError::from)
        };
        let (sender, tasks) = mpsc::channel();
        let mut body = || {
            let (done, is_done) = mpsc::channel();
            let other = write.clone();
            let mut refused = Some(ash::process::spawn(&[], move || {
                is_done.recv().unwrap();
                thread::sleep(Duration::from_millis(100));
                other()
            }));
            let (written, is_written) = mpsc::channel();
            let write = write.clone();
            sender
                .send(ash::process::spawn(&[], move || {
                    let both = nested(&mut || {
                        write().unwrap();
                        written.send(()).unwrap();
                        // The body around this is done by now, so that nothing else can begin in
                        // it. If the other thread waited for its turn, it would wait for this one.
                        let refused = refused.take().unwrap().join();
                        assert_error(refused, "the transaction has already ended");
                        write().unwrap();
                        TransactionOutcome::Commit
                    });
                    (both, write())
                }))
                .unwrap();
            is_written.recv().unwrap();
            done.send(()).unwrap();
            TransactionOutcome::Commit
        };
        let mut results = None;
        nested(&mut || {
            if !in_savepoint {
                return body();
            }
            nested(&mut body).unwrap();
            results = Some(tasks.recv().unwrap().join());
            TransactionOutcome::Commit
        })
        .unwrap();
        let (both, late) = results.unwrap_or_else(|| tasks.recv().unwrap().join());
        both.unwrap();
        // What this was a part of has ended.
        assert_error(late, "the transaction has already ended");
        assert_eq!(balance(&account), 2.into());
    }
}

#[test]
fn a_parent_can_wait_in_a_savepoint_for_its_helpers() {
    needs_database!();
    let accounts: Vec<Record> = (0..6).map(|index| account(&format!("family {index}"))).collect();
    let deposit_twice = |account: &Record| {
        nested(&mut || {
            deposit(account, 1).unwrap();
            deposit(account, 1).unwrap();
            TransactionOutcome::Commit
        })
    };
    let run = |outcome: TransactionOutcome| {
        nested(&mut || {
            let result = nested(&mut || {
                let jobs = accounts.iter().map(|account| {
                    Box::new(|| deposit_twice(account)) as Box<dyn FnOnce() -> Result<()> + Send>
                });
                // One of the jobs runs in this thread.
                let results = ash::process::run_all(jobs.collect(), Some(4), &[]);
                assert!(results.iter().all(Result::is_ok), "{results:?}");
                outcome.clone()
            });
            assert_eq!(result.is_ok(), matches!(outcome, TransactionOutcome::Commit));
            TransactionOutcome::Commit
        })
        .unwrap();
        accounts.iter().map(balance).collect::<Vec<_>>()
    };
    // The savepoint around the helpers also counts for what they did.
    let undone = TransactionOutcome::Rollback(AshError::unknown("undone"));
    assert_eq!(run(undone), vec![Value::from(0); 6]);
    assert_eq!(run(TransactionOutcome::Commit), vec![Value::from(2); 6]);
}

/// A text that can not be read. The threads that wait hear of the attempt a while before it fails.
struct Unreadable;
static READS: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);
impl Type for Unreadable {
    fn name(&self) -> Atom {
        atom!("Unreadable")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, _: Value, _: &Keyword) -> TypeResult {
        if let Some(reads) = READS.lock().unwrap().take() {
            reads.send(()).unwrap();
            thread::sleep(Duration::from_millis(200));
        }
        Err(TypeError::Invalid)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}
impl AsType for Unreadable {
    fn type_ref() -> TypeRef {
        TypeRef::new(&Unreadable)
    }
}

#[test]
fn a_transaction_is_not_committed_before_its_writes_are_read() {
    needs_database!();
    resource! {
        pub Unread, domain: Bank, data_layer: Postgres;
        postgres { table "transactions_unread" }
        attributes { uuid_primary_key :id  attribute :text, Unreadable, public?: true }
        actions { defaults [:read, create: :*] }
    }
    create_table(Unread);
    let count = || -> i64 {
        client().query_one("SELECT count(*) FROM transactions_unread", &[]).unwrap().get(0)
    };
    for in_savepoint in [false, true] {
        let (sender, is_read) = mpsc::channel();
        *READS.lock().unwrap() = Some(sender);
        let mut late = None;
        let mut body = || {
            // Nobody waits for this thread, which will report an error.
            late = Some(ash::process::spawn(&[], || {
                let changeset = Changeset::for_create(Unread, "create", map! { text: "x" }, ());
                data_layer::create(Unread::resource(), &changeset).map_err(AshError::from)
            }));
            is_read.recv().unwrap();
            TransactionOutcome::Commit
        };
        let mut result = Ok(());
        let outer = nested(&mut || {
            if !in_savepoint {
                return body();
            }
            result = nested(&mut body);
            TransactionOutcome::Commit
        });
        let result = if in_savepoint { outer.and(result) } else { outer };
        assert!(result.unwrap_err().has_kind(ErrorKind::InvalidStoredData));
        assert!(late.unwrap().join().is_err());
        assert_eq!(count(), 0);
    }
}

#[test]
fn threads_that_wait_for_each_other_get_an_error() {
    needs_database!();
    own_table!(Stuck, "transactions_stuck", :stuck);
    let repo = another_repo("", 1, Duration::from_secs(20));
    repo.nested_transaction_timeout(Duration::from_millis(300)).start_as("stuck");
    create_table(Stuck);
    let started = Instant::now();
    let run = |body: &mut dyn FnMut() -> TransactionOutcome| {
        Postgres.transaction(Stuck::resource(), body, None, &TransactionReason::custom())
    };
    let result = run(&mut || {
        let (go, can_go) = mpsc::channel();
        let mut helper = Some(ash::process::spawn(&[], move || {
            can_go.recv().unwrap();
            ash::create_input(Stuck, map! { value: 1 }, ())
        }));
        // The helper is not a part of this savepoint, so it waits for its end.
        let _ = run(&mut || {
            go.send(()).unwrap();
            assert_error(helper.take().unwrap().join(), "nothing has happened for 300ms");
            TransactionOutcome::Commit
        });
        TransactionOutcome::Commit
    });
    assert_error(result, "nothing has happened for 300ms");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(values(Stuck, "value").is_empty());
}

#[test]
fn a_nested_transaction_can_take_longer_than_the_pool_waits() {
    needs_database!();
    own_table!(Patient, "transactions_patient", :patient);
    start_repo("patient", "", 1, Duration::from_millis(300));
    create_table(Patient);
    transact(Patient, || {
        let (begun, has_begun) = mpsc::channel();
        let slow = ash::process::spawn(&[], move || {
            let mut body = || {
                ash::create_input(Patient, map! { value: 1 }, ()).unwrap();
                begun.send(()).unwrap();
                // Asks another service, for example.
                thread::sleep(Duration::from_millis(700));
                TransactionOutcome::Commit
            };
            let reason = TransactionReason::custom();
            Postgres.transaction(Patient::resource(), &mut body, None, &reason)
        });
        has_begun.recv().unwrap();
        ash::create_input(Patient, map! { value: 2 }, ())?;
        slow.join()
    })
    .unwrap();
    assert_eq!(values(Patient, "value"), [1.into(), 2.into()]);
}

own_table!(Event, "transactions_events");

/// What a transaction or savepoint of the stress test has written, by its own account.
#[derive(Default)]
struct Level {
    written: Mutex<Vec<usize>>,
    inner: Mutex<Vec<Arc<Level>>>,
    is_committed: AtomicBool,
}
impl Level {
    /// What has to be in the table: everything that was reported as done, in a level that was
    /// reported as committed.
    fn expected(&self) -> Vec<usize> {
        if !self.is_committed.load(Ordering::SeqCst) {
            return vec![];
        }
        let mut expected = self.written.lock().unwrap().clone();
        expected.extend(self.inner.lock().unwrap().iter().flat_map(|level| level.expected()));
        expected
    }
}
/// Transactions with threads that write, and that open savepoints which are committed, rolled back,
/// left by an error of a statement or by a panic, all at the same time.
#[derive(Default)]
struct Stress {
    last: AtomicUsize,
    /// Helpers that nobody waits for before the transaction ends.
    late: Mutex<Vec<Task<()>>>,
}
impl Stress {
    fn write(&self, level: &Level, number: usize) -> bool {
        let changeset = Changeset::for_create(Event, "create", map! { value: number }, ());
        // Not as an action, which would give up on all of the transaction after an error.
        let is_written = data_layer::create(Event::resource(), &changeset).is_ok();
        if is_written {
            level.written.lock().unwrap().push(number);
        }
        is_written
    }
    fn next(&self) -> usize {
        self.last.fetch_add(1, Ordering::SeqCst) + 1
    }
    fn work(self: &Arc<Self>, seed: u64, depth: usize, level: &Arc<Level>) {
        let mut random = StdRng::seed_from_u64(seed);
        let mut helpers = vec![];
        for _ in 0..4 {
            let seed = random.random();
            match random.random_range(0..10) {
                0..4 => drop(self.write(level, self.next())),
                4..7 if depth < 3 => self.nest(seed, depth + 1, level),
                7..9 if depth < 3 => {
                    let (stress, level) = (self.clone(), level.clone());
                    let work = move || stress.work(seed, depth + 1, &level);
                    let helper = ash::process::spawn(&[], work);
                    match random.random_ratio(2, 3) {
                        true => helpers.push(helper),
                        false => self.late.lock().unwrap().push(helper),
                    }
                }
                _ => thread::sleep(Duration::from_micros(random.random_range(0..500))),
            }
        }
        helpers.into_iter().for_each(Task::join);
    }
    fn nest(self: &Arc<Self>, seed: u64, depth: usize, around: &Level) {
        let level = Arc::new(Level::default());
        around.inner.lock().unwrap().push(level.clone());
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.transaction(&mut || {
                self.work(seed, depth, &level);
                match seed % 6 {
                    0 => resume_unwind(Box::new("on purpose")),
                    1 => return TransactionOutcome::Rollback(AshError::unknown("undone")),
                    // This number exists, so that the statement fails.
                    2 => assert!(!self.write(&level, 0)),
                    _ => {}
                }
                TransactionOutcome::Commit
            })
        }));
        level.is_committed.store(matches!(result, Ok(Ok(()))), Ordering::SeqCst);
    }
    fn transaction(&self, body: &mut dyn FnMut() -> TransactionOutcome) -> Result<()> {
        Postgres.transaction(Event::resource(), body, None, &TransactionReason::custom())
    }
}

#[test]
fn what_is_reported_as_written_is_there_and_nothing_else() {
    needs_database!();
    create_table(Event);
    client().batch_execute("CREATE UNIQUE INDEX ON transactions_events (value)").unwrap();
    ash::create_input(Event, map! { value: 0 }, ()).unwrap();
    let stress = Arc::new(Stress::default());
    let mut expected = vec![0];
    let mut committed = 0;
    for seed in 0..60 {
        let level = Arc::new(Level::default());
        let result = stress.transaction(&mut || {
            stress.work(seed, 0, &level);
            TransactionOutcome::Commit
        });
        // They can start others.
        while let Some(helper) = { stress.late.lock().unwrap().pop() } {
            helper.join();
        }
        committed += usize::from(result.is_ok());
        level.is_committed.store(result.is_ok(), Ordering::SeqCst);
        expected.extend(level.expected());
    }
    // Only errors of statements outside of the savepoints would end a transaction.
    assert_eq!(committed, 60);
    expected.sort();
    let expected: Vec<Value> = expected.into_iter().map(Value::from).collect();
    assert!(expected.len() > 200, "{}", expected.len());
    assert_eq!(values(Event, "value"), expected);
}

// ---------------------------------------------------------------------------------- Limits

#[test]
fn a_timeout_includes_the_time_until_there_is_a_connection() {
    needs_database!();
    own_table!(Single, "transactions_single", :single);
    start_repo("single", "", 1, Duration::from_secs(20));
    create_table(Single);
    let (taken, is_taken) = mpsc::channel();
    let (done, is_done) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            transact(Single, || {
                taken.send(()).unwrap();
                let _ = is_done.recv_timeout(Duration::from_secs(10));
                Ok(())
            })
        });
        is_taken.recv().unwrap();
        let started = Instant::now();
        let reason = TransactionReason::custom();
        let resources = [Single::resource()];
        let result =
            data_layer::transaction::<(), AshError>(&resources, Some(200), &reason, || {
                panic!("there is no connection")
            });
        let elapsed = started.elapsed();
        done.send(()).unwrap();
        let error = result.unwrap_err();
        let error = error.find(ErrorKind::Timeout).expect("it is a timeout");
        assert_eq!(error.get("timeout"), Some(&200.into()));
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    });
}

#[test]
fn a_stricter_limit_of_the_server_stays() {
    needs_database!();
    own_table!(Limited, "transactions_limited", :limited);
    start_repo("limited", "-c statement_timeout=300ms", 1, Duration::from_secs(20));
    create_table(Limited);
    let mut other = client();
    let mut blocking = other.transaction().unwrap();
    blocking.batch_execute("LOCK TABLE transactions_limited IN SHARE MODE").unwrap();
    let started = Instant::now();
    let reason = TransactionReason::custom();
    let resources = [Limited::resource()];
    let result = data_layer::transaction(&resources, Some(8_000), &reason, || {
        ash::create_input(Limited, map! { value: 1 }, ())
    });
    let error = assert_error(result, "canceling statement due to statement timeout");
    assert!(started.elapsed() < Duration::from_secs(5));
    // This is not the timeout of the transaction.
    assert!(error.find(ErrorKind::Timeout).is_none());
}

/// Passes everything on to the database, until it is frozen: then, it neither answers nor closes a
/// connection.
struct Proxy {
    is_frozen: AtomicBool,
    /// How often a client has sent something. It waits for an answer each time.
    messages: AtomicUsize,
}
impl Proxy {
    const fn new() -> Self {
        Proxy { is_frozen: AtomicBool::new(false), messages: AtomicUsize::new(0) }
    }
    /// The configuration of the tests, with the proxy in between. `None` without a network.
    fn start(&'static self) -> Option<Config> {
        let direct = client_config();
        let Host::Tcp(host) = &direct.get_hosts()[0] else { return None };
        let port = direct.get_ports().first().copied().unwrap_or(5432);
        let port = start_proxy(format!("{host}:{port}"), self);
        // In a copy, the host would be added to the one that is there.
        let mut config = Config::new();
        config.host("127.0.0.1").port(port).options(direct.get_options().unwrap_or_default());
        config.user(direct.get_user().unwrap_or_default());
        config.password(direct.get_password().unwrap_or_default());
        config.dbname(direct.get_dbname().unwrap_or_default());
        Some(config)
    }
    fn messages_of(&self, f: impl FnOnce()) -> usize {
        let before = self.messages.load(Ordering::SeqCst);
        f();
        self.messages.load(Ordering::SeqCst) - before
    }
}
fn start_proxy(database: String, proxy: &'static Proxy) -> u16 {
    let copy = |mut from: TcpStream, mut to: TcpStream, is_client: bool| {
        let mut buffer = [0; 1 << 16];
        while let Ok(count @ 1..) = from.read(&mut buffer) {
            proxy.messages.fetch_add(is_client.into(), Ordering::SeqCst);
            while proxy.is_frozen.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(10));
            }
            if to.write_all(&buffer[..count]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Both);
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let server = TcpStream::connect(&database).unwrap();
            let (to_client, to_server) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            thread::spawn(move || copy(client, to_server, true));
            thread::spawn(move || copy(server, to_client, false));
        }
    });
    port
}

#[test]
fn a_server_that_does_not_answer_can_not_stop_a_timeout() {
    needs_database!();
    own_table!(Frozen, "transactions_frozen", :frozen);
    static PROXY: Proxy = Proxy::new();
    let Some(config) = PROXY.start() else { return };
    let pool = r2d2::Pool::builder().max_size(4).min_idle(Some(0));
    Repo::new(pool.build(Manager::new(config, NoTls)).unwrap()).start_as("frozen");
    create_table(Frozen);
    // Several connections are open, and none of them answers.
    let barrier = Barrier::new(4);
    let connect = || transact(Frozen, || Ok(barrier.wait())).map(|_| ()).unwrap();
    thread::scope(|scope| (0..4).for_each(|_| drop(scope.spawn(connect))));
    PROXY.is_frozen.store(true, Ordering::SeqCst);
    let started = Instant::now();
    let reason = TransactionReason::custom();
    let result = data_layer::transaction(&[Frozen::resource()], Some(300), &reason, || {
        ash::create_input(Frozen, map! { value: 1 }, ())
    });
    let elapsed = started.elapsed();
    PROXY.is_frozen.store(false, Ordering::SeqCst);
    assert!(result.unwrap_err().find(ErrorKind::Timeout).is_some());
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    // The connection is replaced.
    ash::create_input(Frozen, map! { value: 2 }, ()).unwrap();
    assert_eq!(values(Frozen, "value"), [2.into()]);
}

#[test]
fn a_statement_is_sent_alone_when_that_is_enough() {
    needs_database!();
    resource! {
        pub Simple, domain: Bank, data_layer: Postgres;
        postgres { table "transactions_simple"  repo :counted }
        attributes {
            integer_primary_key :id
            attribute :name, :string, public?: true
            attribute :count, :integer, public?: true, default: 0
        }
        identities { identity :unique_name, [:name] }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    resource! {
        pub Timed, domain: Bank, data_layer: Postgres;
        postgres { table "transactions_timed"  repo :counted }
        attributes {
            integer_primary_key :id
            attribute :name, :string, public?: true
            attribute :count, :integer, public?: true, default: 0
            timestamps()
        }
        identities { identity :unique_name, [:name] }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    static PROXY: Proxy = Proxy::new();
    let Some(config) = PROXY.start() else { return };
    // The question whether a connection still works is a message as well.
    let pool = r2d2::Pool::builder().max_size(1).test_on_check_out(false);
    Repo::new(pool.build(Manager::new(config, NoTls)).unwrap()).start_as("counted");
    for (resource, alone) in [(Simple::resource(), true), (Timed::resource(), false)] {
        create_table(resource);
        let record = ash::create_input(resource, map! { name: "a" }, ()).unwrap();
        // A timestamp can be infinite, so that the result has to be read before the `COMMIT`.
        let expected = if alone { 1 } else { 3 };
        let bulk = |returns: bool| {
            let options = opts! { strategy: &[BulkStrategy::Atomic], return_errors: true };
            let options = options.return_records(returns);
            let updated = ash::bulk_update(resource, "update", map! { count: 2 }, options);
            assert_eq!(updated.error_count, 0);
        };
        let upsert = || {
            let mut options = Opts::new().upsert(true).upsert_identity("unique_name");
            options.upsert_fields =
                Some(ash::resource::UpsertFields::Replace(vec![atom!("count")]));
            drop(ash::create_input(resource, map! { name: "a", count: 3 }, options).unwrap());
        };
        let update = || drop(ash::update_input(&record, map! { count: 1 }, ()).unwrap());
        assert_eq!(PROXY.messages_of(update), expected);
        assert_eq!(PROXY.messages_of(upsert), expected);
        assert_eq!(PROXY.messages_of(|| bulk(true)), expected);
        assert_eq!(PROXY.messages_of(|| bulk(false)), 1);
        // The limit comes with the `BEGIN`, and is good enough for what follows right after it.
        let with_timeout = || {
            let options = opts! { timeout: 5_000 };
            drop(ash::update_input(&record, map! { count: 1 }, options).unwrap());
        };
        let least = (0..20).map(|_| PROXY.messages_of(with_timeout)).min();
        assert_eq!(least, Some(3));
    }
    // An infinite one is an error, and nothing was written.
    client().batch_execute("UPDATE transactions_timed SET inserted_at = 'infinity'").unwrap();
    let options = opts! { strategy: &[BulkStrategy::Atomic], return_records: true };
    let updated = ash::bulk_update(Timed, "update", map! { count: 9 }, options);
    assert_eq!(updated.error_count, 1);
    let row = client().query_one("SELECT count FROM transactions_timed", &[]).unwrap();
    assert_ne!(row.get::<_, i64>(0), 9);
}

#[test]
fn a_limit_is_sent_again_after_a_savepoint() {
    needs_database!();
    own_table!(Rewound, "transactions_rewound");
    create_table(Rewound);
    let mut other = client();
    let mut blocking = other.transaction().unwrap();
    blocking.batch_execute("LOCK TABLE transactions_rewound").unwrap();
    // Everything has to follow quickly on the savepoint, so this is not an action.
    let changeset = Changeset::for_create(Rewound, "create", map! { value: 1 }, ());
    let started = Instant::now();
    let reason = TransactionReason::custom();
    let resources = [Rewound::resource()];
    let result = data_layer::transaction::<(), AshError>(&resources, Some(1_500), &reason, || {
        thread::sleep(Duration::from_millis(300));
        let undone = nested(&mut || {
            thread::sleep(Duration::from_millis(700));
            // This sends the time that is left by now, which is forgotten with the savepoint.
            nested(&mut || TransactionOutcome::Commit).unwrap();
            TransactionOutcome::Rollback(AshError::unknown("undone"))
        });
        assert!(undone.is_err());
        data_layer::create(Rewound::resource(), &changeset).map(|_| ()).map_err(AshError::from)
    });
    assert!(result.unwrap_err().find(ErrorKind::Timeout).is_some());
    // The limit from before the savepoint would end after about 2.2 seconds.
    assert!(started.elapsed() < Duration::from_millis(1_950), "{:?}", started.elapsed());
}

/// Runs a test in a process of its own, which can be ended by an error. `None` inside of it.
fn in_another_process(test: &str) -> Option<std::process::ExitStatus> {
    const CHILD: &str = "ASH_POSTGRES_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return None;
    }
    let program = std::env::current_exe().unwrap();
    let mut command = std::process::Command::new(program);
    command.args(["--exact", test, "--nocapture"]).env(CHILD, "1");
    Some(command.output().unwrap().status)
}

#[test]
fn a_call_from_async_code_only_panics() {
    needs_database!();
    let test = "transactions::a_call_from_async_code_only_panics";
    if let Some(status) = in_another_process(test) {
        assert!(status.success(), "{status}");
        return;
    }
    own_table!(Async, "transactions_async", :async_calls);
    let repo = || another_repo("", 2, Duration::from_secs(5));
    repo().start_as("async_calls");
    create_table(Async);
    let panics = |f: &dyn Fn()| {
        let panic = catch_unwind(AssertUnwindSafe(f)).unwrap_err();
        let message = panic.downcast_ref::<&str>().unwrap();
        assert!(message.starts_with("Ash was called from async code"), "{message}");
        assert!(message.contains("`tokio::task::spawn_blocking(|| ...).await`"), "{message}");
    };
    let read = || drop(ash::read(Async, ()).unwrap());
    // Ash would do these in threads of its own.
    let limited = || drop(ash::read(Async, opts! { timeout: 5_000 }).unwrap());
    let counted = || {
        let page = PageOpts { limit: Some(1), count: Some(true), ..Default::default() };
        drop(ash::read(Async, opts! { page: page }).unwrap());
    };
    // Nothing else is printed, such as the message of tokio.
    let printed = Arc::new(Mutex::new(vec![]));
    let printer = printed.clone();
    std::panic::set_hook(Box::new(move |panic| {
        let text = panic.payload().downcast_ref::<&str>().map(|text| (*text).to_owned());
        printer.lock().unwrap().push(text.unwrap_or_else(|| panic.to_string()));
    }));
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(async {
        panics(&limited);
        panics(&counted);
        // More often than there are connections, which are not lost.
        for _ in 0..5 {
            panics(&read);
            panics(&|| drop(ash::create_input(Async, map! { value: 1 }, ())));
            panics(&|| transact(Async, || Ok(())).unwrap());
        }
        panics(&|| drop(Repo::connect("host=127.0.0.1 port=1")));
        // This closes the connections of the one before.
        repo().start_as("async_calls");
        // The task can still do what it could do before.
        assert!(tokio::task::coop::has_budget_remaining());
    });
    // Without a budget, it is still noticed.
    runtime.block_on(tokio::task::unconstrained(async { panics(&read) }));
    let printed: Vec<String> = std::mem::take(&mut printed.lock().unwrap());
    let of_tokio = printed.iter().filter(|text| text.starts_with("Cannot start a runtime"));
    assert_eq!((printed.len(), of_tokio.count()), (20, 1), "{printed:?}");
    // In the middle of a transaction.
    let result = transact(Async, || {
        ash::create_input(Async, map! { value: 1 }, ())?;
        runtime.block_on(async { panics(&read) });
        ash::create_input(Async, map! { value: 2 }, ())?;
        Err::<(), _>(AshError::unknown("undone"))
    });
    assert_error(result, "undone");
    // Threads for blocking code can wait.
    for call in [read as fn(), limited, counted] {
        runtime.block_on(async { tokio::task::spawn_blocking(call).await.unwrap() });
    }
    assert!(values(Async, "value").is_empty());
}

#[test]
fn errors_say_why_there_is_no_connection() {
    needs_database!();
    let config = client_config();
    let host = match &config.get_hosts()[0] {
        Host::Tcp(host) => host.clone(),
        Host::Unix(path) => path.display().to_string(),
    };
    let password = String::from_utf8_lossy(config.get_password().unwrap_or_default());
    let user = config.get_user().unwrap_or_default();
    let port = config.get_ports().first().copied().unwrap_or(5432);
    let settings =
        format!("host={host} port={port} user={user} password='{password}' dbname=ash_nowhere");
    let started = Instant::now();
    let error = Repo::connect(&settings).map(|_| "connected").unwrap_err();
    // Nobody creates the database in the meantime, so it makes no sense to try again.
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(error.to_string().contains("\"ash_nowhere\" does not exist"), "{error}");
    assert!(error.find_source::<postgres::Error>().is_some());

    own_table!(Unreachable, "transactions_unreachable", :unreachable);
    let nobody = "host=127.0.0.1 port=1 user=ash".parse().unwrap();
    let pool = r2d2::Pool::builder()
        .connection_timeout(Duration::from_millis(500))
        .build_unchecked(Manager::new(nobody, NoTls));
    Repo::new(pool).start_as("unreachable");
    assert_error(ash::read(Unreachable, ()), "error connecting to server: Connection refused");
}
