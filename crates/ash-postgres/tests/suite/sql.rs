//! Statements that an application writes itself, in the transaction of its action and outside of one.

use crate::needs_database;
use crate::support::*;
use ash::data_layer::{self, DataLayer, TransactionOutcome, TransactionReason};
use ash::prelude::*;
use ash::process;
use ash_postgres::Postgres;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

domain! { pub Books; resources { allow_unregistered? true } }

resource! {
    pub Entry, domain: Books, data_layer: Postgres;
    postgres { table "sql_entries" }
    attributes {
        integer_primary_key :id
        attribute :month, :string, public?: true
        attribute :amount, :integer, public?: true, allow_nil?: false
        attribute :closed, :boolean, public?: true, default: false
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Month, domain: Books, data_layer: Postgres;
    postgres { table "sql_months" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :total, :integer, public?: true
    }
    identities { identity :unique_name, [:name] }
    actions {
        defaults [:read, create: :*]
        action :close, :integer {
            argument :name, :string
            transaction? true
            run |input, _| {
                let name = input.get_argument("name").to_string();
                let sql = "SELECT coalesce(sum(amount), 0)::bigint FROM sql_entries WHERE month = $1";
                let total: i64 = Postgres::query(Month, sql, &[&name])?[0].get(0);
                ash::create_input(Month, map! { name: name.clone(), total: total }, ())?;
                let closed = close_entries(&name)?;
                if name.contains("fails") {
                    return Err(AshError::unknown("the report could not be sent"));
                }
                Ok(closed as i64)
            }
        }
    }
}
// The month does not have to exist before the end of a transaction.
resource! {
    pub Budget, domain: Books, data_layer: Postgres;
    postgres { table "sql_budgets" }
    attributes { integer_primary_key :id }
    relationships {
        belongs_to :month, Month, source_attribute: :month_name, destination_attribute: :name,
            attribute_type: :string, attribute_public?: true
    }
    actions { defaults [:read, create: :*] }
}

fn start() {
    static CREATED: std::sync::Once = std::sync::Once::new();
    CREATED.call_once(|| {
        create_table(Entry);
        create_table(Month);
        create_table(Budget);
        let sql =
            "ALTER TABLE sql_budgets ADD FOREIGN KEY (month_name) REFERENCES sql_months (name)
                   DEFERRABLE INITIALLY DEFERRED";
        Postgres::execute(Budget, sql, &[]).unwrap();
    });
}
/// Tests share the tables, and have months of their own.
fn add(month: &str, amount: i32) -> Record {
    ash::create_input(Entry, map! { month: month, amount: amount }, ()).unwrap()
}
fn close_entries(month: &str) -> Result<u64> {
    let sql = "UPDATE sql_entries SET closed = true WHERE month = $1 AND NOT closed";
    Postgres::execute(Entry, sql, &[&month])
}
fn close(month: &str) -> Result<Value> {
    ash::run_action(ActionInput::for_action(Month, "close", map! { name: month }, ()), ())
}
/// How many entries of a month there are, and how many of them are closed, for everybody.
fn entries(month: &str) -> (i64, i64) {
    let sql = "SELECT count(*), count(*) FILTER (WHERE closed) FROM sql_entries WHERE month = $1";
    let row = client().query_one(sql, &[&month]).unwrap();
    (row.get(0), row.get(1))
}
fn months(name: &str) -> usize {
    client().query("SELECT FROM sql_months WHERE name = $1", &[&name]).unwrap().len()
}

#[test]
fn statements_are_committed_with_their_action() {
    needs_database!();
    start();
    add("2026-01", 10);
    add("2026-01", 5);
    assert_eq!(close("2026-01").unwrap(), 2.into());
    assert_eq!((entries("2026-01"), months("2026-01")), ((2, 2), 1));
    let query = Query::new(Month).filter(expr!(name == "2026-01"));
    assert_eq!(ash::read(query, ()).unwrap().into_records()[0].value("total"), 15.into());
}

#[test]
fn statements_are_rolled_back_when_their_action_fails_later() {
    needs_database!();
    start();
    add("fails", 10);
    assert_error(close("fails"), "the report could not be sent");
    assert_eq!((entries("fails"), months("fails")), ((1, 0), 0));
}

#[test]
fn statements_see_what_was_written_before() {
    needs_database!();
    start();
    transact(Entry, || {
        add("seen", 1);
        assert_eq!(close_entries("seen")?, 1);
        // And the other way round.
        let query = Query::new(Entry).filter(expr!(month == "seen" and closed));
        assert_eq!(ash::read(query, ())?.into_records().len(), 1);
        // Threads of Ash use the same transaction.
        let sql = "SELECT FROM sql_entries WHERE month = 'seen'";
        let rows = process::spawn(&[], move || Postgres::query(Entry, sql, &[])).join()?;
        assert_eq!(rows.len(), 1);
        assert_eq!(entries("seen"), (0, 0));
        Ok(())
    })
    .unwrap();
    assert_eq!(entries("seen"), (1, 1));
}

#[test]
fn an_error_of_a_statement_rolls_back_the_transaction() {
    needs_database!();
    start();
    for sql in ["SELECT nothing FROM sql_entries", "INSERT INTO sql_entries (month) VALUES ('x')"] {
        let result = transact(Entry, || {
            add("error", 1);
            assert!(Postgres::query(Entry, sql, &[]).is_err());
            // Nothing can be done any more, and nobody has to pass the error on for that.
            assert!(close_entries("error").is_err());
            Ok(())
        });
        assert!(result.is_err(), "{sql}");
        assert_eq!(entries("error"), (0, 0));
    }
}

#[test]
fn a_savepoint_only_undoes_its_own_statements() {
    needs_database!();
    start();
    let nested = |body: &mut dyn FnMut() -> TransactionOutcome| {
        Postgres.transaction(Entry::resource(), body, None, &TransactionReason::custom())
    };
    let add = |amount: i64| {
        let sql = "INSERT INTO sql_entries (month, amount) VALUES ('savepoint', $1)";
        Postgres::execute(Entry, sql, &[&amount])
    };
    transact(Entry, || {
        add(1)?;
        let undone = nested(&mut || {
            add(10).unwrap();
            TransactionOutcome::Rollback(AshError::unknown("undone"))
        });
        assert_error(undone, "undone");
        let failed = nested(&mut || {
            add(100).unwrap();
            assert!(Postgres::query(Entry, "SELECT 1 / 0", &[]).is_err());
            TransactionOutcome::Commit
        });
        assert_error(failed, "division by zero");
        nested(&mut || {
            add(1000).unwrap();
            TransactionOutcome::Commit
        })
    })
    .unwrap();
    let sql = "SELECT sum(amount)::bigint FROM sql_entries WHERE month = 'savepoint'";
    assert_eq!(Postgres::query(Entry, sql, &[]).unwrap()[0].get::<_, i64>(0), 1001);
}

#[test]
fn a_statement_outside_of_a_transaction_is_atomic() {
    needs_database!();
    start();
    let sql = "INSERT INTO sql_entries (month, amount) VALUES ('alone', $1), ('alone', $2)";
    assert!(Postgres::execute(Entry, sql, &[&Some(1i64), &None::<i64>]).is_err());
    assert_eq!(entries("alone"), (0, 0));
    assert_eq!(Postgres::execute(Entry, sql, &[&1i64, &2i64]).unwrap(), 2);
    assert_eq!(entries("alone"), (2, 0));
}

#[test]
fn rows_and_their_number() {
    needs_database!();
    start();
    let sql = "INSERT INTO sql_entries (month, amount) SELECT $1, * FROM unnest($2::bigint[])
               RETURNING amount, closed";
    let rows = Postgres::query(Entry, sql, &[&"rows", &vec![1i64, 2, 3]]).unwrap();
    let amounts: Vec<i64> = rows.iter().map(|row| row.get("amount")).collect();
    assert_eq!(amounts, [1, 2, 3]);
    assert_eq!(rows[0].get::<_, Option<bool>>(1), None);

    let execute = |sql: &str| Postgres::execute(Entry, sql, &[&"rows"]).unwrap();
    assert_eq!(execute("UPDATE sql_entries SET amount = 0 WHERE month = $1 AND amount > 1"), 2);
    assert_eq!(execute("SELECT * FROM sql_entries WHERE month = $1"), 3);
    assert_eq!(execute("DELETE FROM sql_entries WHERE month = $1"), 3);
    assert_eq!(execute("DELETE FROM sql_entries WHERE month = $1"), 0);
}

/// Statements that would end or change the transaction, or the connection, and what the error calls
/// them.
const REFUSED: &[(&str, &str)] = &[
    ("BEGIN", "BEGIN"),
    ("begin work", "BEGIN"),
    ("START TRANSACTION READ ONLY", "START TRANSACTION"),
    ("COMMIT", "COMMIT"),
    ("Commit And Chain", "COMMIT"),
    ("END", "END"),
    ("ROLLBACK", "ROLLBACK"),
    ("ROLLBACK TO SAVEPOINT ash_1", "ROLLBACK"),
    ("ABORT", "ABORT"),
    ("SAVEPOINT mine", "SAVEPOINT"),
    ("RELEASE SAVEPOINT ash_1", "RELEASE"),
    ("PREPARE TRANSACTION 'secret'", "PREPARE TRANSACTION"),
    ("COMMIT PREPARED 'secret'", "COMMIT"),
    ("ROLLBACK PREPARED 'secret'", "ROLLBACK"),
    ("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE", "SET TRANSACTION"),
    ("SET LOCAL TRANSACTION READ ONLY", "SET"),
    ("SET search_path = secret", "SET"),
    ("SET SESSION work_mem = '1MB'", "SET"),
    ("SET TIME ZONE 'Asia/Taipei'", "SET"),
    ("SET ROLE secret", "SET"),
    ("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY", "SET"),
    // This is a setting with the name `local.secret`.
    ("SET local.secret = '1'", "SET"),
    ("RESET ALL", "RESET"),
    ("DISCARD ALL", "DISCARD"),
    ("DEALLOCATE ALL", "DEALLOCATE"),
    ("DEALLOCATE PREPARE ALL", "DEALLOCATE"),
    ("LISTEN secret", "LISTEN"),
    ("UNLISTEN *", "UNLISTEN"),
    // The word does not have to come first.
    ("\n\t commit;", "COMMIT"),
    (" ; ;; COMMIT", "COMMIT"),
    ("-- a note\nCOMMIT", "COMMIT"),
    ("-- a note\rCOMMIT", "COMMIT"),
    ("--\n/* a /* nested */ note **/ -- 한\n;COMMIT/**/", "COMMIT"),
    ("SET/* a */-- note\nSESSION work_mem = '1MB'", "SET"),
];
/// These only look like it.
const ALLOWED: &[&str] = &[
    "SELECT 'COMMIT', $$; ROLLBACK$$",
    "-- COMMIT\nSELECT 1",
    "/* BEGIN; /* COMMIT */ ROLLBACK */ SELECT 1 -- ; COMMIT",
    "SELECT 1 AS commit, 2 AS \"ROLLBACK\"",
    "WITH begin AS (SELECT 1 AS savepoint) SELECT savepoint FROM begin",
    "(SELECT 1)",
    "; SELECT 1;",
    "SET LOCAL work_mem = '1MB'",
    "set /* only here */ local role none",
    "SET LOCAL local.name = 'a'",
    "SET CONSTRAINTS ALL DEFERRED",
    "DO $$ BEGIN PERFORM 1; END $$",
    "PREPARE sql_mine AS SELECT 1",
    "DEALLOCATE sql_mine",
    "NOTIFY sql_test",
    "LOCK TABLE sql_entries IN ACCESS SHARE MODE",
    "",
];

#[test]
fn what_ash_has_to_know_about_is_refused() {
    needs_database!();
    start();
    let refuses = |sql: &str, name: &str| {
        let expected = format!("`{name}` can not be run as a statement of your own");
        for error in [
            Postgres::query(Entry, sql, &[]).map(|_| ()).unwrap_err(),
            Postgres::execute(Entry, sql, &[]).map(|_| ()).unwrap_err(),
        ] {
            let text = error.to_string();
            assert!(text.contains(&expected) && !text.contains("secret"), "{sql}: {text}");
        }
    };
    REFUSED.iter().for_each(|(sql, name)| refuses(sql, name));
    let result = transact(Entry, || {
        add("refused", 1);
        REFUSED.iter().for_each(|(sql, name)| refuses(sql, name));
        // Nothing was sent, so the transaction is still the same.
        close_entries("refused")?;
        Err::<(), _>(AshError::unknown("undone"))
    });
    assert_error(result, "undone");
    assert_eq!(entries("refused"), (0, 0));
}

#[test]
fn what_only_looks_like_it_is_allowed() {
    needs_database!();
    start();
    transact(Entry, || {
        for sql in ALLOWED {
            let result = Postgres::execute(Entry, sql, &[]);
            assert!(result.is_ok(), "{sql}: {result:?}");
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn several_statements_are_refused_by_the_server() {
    needs_database!();
    start();
    let run = || Postgres::query(Entry, "SELECT 1; COMMIT", &[]);
    let expected = "cannot insert multiple commands into a prepared statement";
    assert_error(run(), expected);
    let result = transact(Entry, || {
        add("several", 1);
        assert_error(run(), expected);
        Ok(())
    });
    assert_error(result, expected);
    assert_eq!(entries("several"), (0, 0));
}

#[test]
fn a_copy_through_the_client_is_an_error() {
    needs_database!();
    start();
    for sql in ["COPY sql_entries (month) FROM STDIN", "COPY sql_entries TO STDOUT"] {
        let run = || Postgres::execute(Entry, sql, &[]);
        // Nobody waits for data that does not come, and the connections still work.
        assert_error(run(), "could not run the statement: unexpected message");
        assert_error(transact(Entry, run), "could not run the statement: unexpected message");
        assert_eq!(Postgres::execute(Entry, "SELECT 1", &[]).unwrap(), 1);
    }
}

#[test]
fn a_procedure_can_only_commit_outside_of_a_transaction() {
    needs_database!();
    start();
    let procedure = "CREATE PROCEDURE sql_in_steps(month text) LANGUAGE plpgsql AS $$ BEGIN
                         INSERT INTO sql_entries (month, amount) VALUES (month, 1);
                         COMMIT;
                         INSERT INTO sql_entries (month, amount) VALUES (month, 2);
                         RAISE EXCEPTION 'the second step failed';
                     END $$";
    Postgres::execute(Entry, procedure, &[]).unwrap();
    let block = "DO $$ BEGIN
                     INSERT INTO sql_entries (month, amount) VALUES ('block', 1);
                     COMMIT;
                 END $$";
    for sql in ["CALL sql_in_steps('call')", block] {
        let result = transact(Entry, || {
            add("around", 1);
            Postgres::execute(Entry, sql, &[])
        });
        assert_error(result, "invalid transaction termination");
    }
    assert_eq!((entries("around"), entries("call"), entries("block")), ((0, 0), (0, 0), (0, 0)));

    // The first step stays.
    let result = Postgres::execute(Entry, "CALL sql_in_steps('call')", &[]);
    assert_error(result, "the second step failed");
    Postgres::execute(Entry, block, &[]).unwrap();
    assert_eq!((entries("call"), entries("block")), ((1, 0), (1, 0)));
}

#[test]
fn violations_are_errors_of_the_resource_of_the_table() {
    needs_database!();
    start();
    let add = |resource: Resource| {
        let sql = "INSERT INTO sql_months (id, name) VALUES (gen_random_uuid(), $1)";
        Postgres::execute(resource, sql, &[&"taken-name"])
    };
    add(Month::resource()).unwrap();
    assert_error(add(Month::resource()), "name: has already been taken");
    // The statement is not about the table of this one.
    let error = assert_error(add(Entry::resource()), "\"sql_months_unique_name_index\"");
    assert!(!error.to_string().contains("taken-name"), "{error}");
    let sql = "INSERT INTO sql_entries (month) VALUES ('a')";
    assert_error(Postgres::execute(Entry, sql, &[]), "attribute amount is required");
    // Only the `COMMIT` notices this.
    let result = transact(Budget, || {
        let sql = "INSERT INTO sql_budgets (month_name) VALUES ('unknown')";
        Postgres::execute(Budget, sql, &[])
    });
    assert_error(result, "month_name: does not exist");
}

#[test]
fn a_parameter_that_does_not_fit_is_not_quoted() {
    needs_database!();
    start();
    let sql = "SELECT $1::text::bigint, $2::bigint";
    let error = Postgres::query(Entry, sql, &[&"hunter2", &1i64]).unwrap_err();
    let error = assert_error(Err::<(), _>(error), "a value is not valid for its type");
    assert!(!error.to_string().contains("hunter2"), "{error}");
    let error = Postgres::query(Entry, sql, &[&"1", &"hunter2"]).unwrap_err().to_string();
    assert!(error.contains("could not run the statement") && error.contains("int8"), "{error}");
    assert!(!error.contains("hunter2") && !error.contains("connection"), "{error}");
    let error = Postgres::query(Entry, sql, &[]).unwrap_err().to_string();
    assert!(error.contains("expected 2 parameters but got 0"), "{error}");
}

#[test]
fn a_statement_can_not_switch_the_timeout_off() {
    needs_database!();
    start();
    let reason = TransactionReason::custom();
    let started = Instant::now();
    let result: Result<()> =
        data_layer::transaction(&[Entry::resource()], Some(300), &reason, || {
            Postgres::execute(Entry, "SET LOCAL statement_timeout = 0", &[])?;
            Postgres::execute(Entry, "SELECT pg_sleep(20)", &[])?;
            Ok(())
        });
    assert!(result.unwrap_err().has_kind(ErrorKind::Timeout));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_statement_in_async_code_panics() {
    needs_database!();
    start();
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let panic = runtime.block_on(async {
        catch_unwind(AssertUnwindSafe(|| close_entries("async").unwrap())).unwrap_err()
    });
    let message = panic.downcast_ref::<&str>().unwrap();
    assert!(message.starts_with("Ash was called from async code"), "{message}");
}
