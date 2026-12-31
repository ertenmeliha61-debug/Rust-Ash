//! What a recording says that actions have written. PostgreSQL itself knows it, however the statement was made.
//!
//! These tests are a program of their own, since a recording counts what everything in the process writes.

#[macro_use]
#[path = "../suite/support.rs"]
#[allow(dead_code)]
mod support;

use ash::prelude::*;
use ash::writes::{Recorder, Write};
use ash_postgres::Postgres;
use support::*;

domain! { pub Bank; resources { allow_unregistered? true } }
resource! {
    pub Wallet, domain: Bank, data_layer: Postgres;
    postgres { table "writes_wallets" }
    attributes {
        integer_primary_key :id
        attribute :energy, :integer, public?: true, default: 5
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        action :take, :integer { run |_, _| Ok(execute(&put_together("writes_wallets"))? as i64) }
        action :take_in_transaction, :integer {
            transaction? true
            run |_, _| {
                // The second one is only a read.
                let taken = execute(&put_together("writes_wallets"))?;
                execute("SELECT * FROM writes_shops")?;
                Ok(taken as i64)
            }
        }
        action :take_with_function, :integer { run |_, _| Ok(execute("SELECT writes_take()")? as i64) }
        action :take_with_other, :integer { run |_, _| Bank::take_from_all(()) }
        action :take_much, :integer { run |_, _| Ok(execute("UPDATE writes_wallets SET energy = 'x'")? as i64) }
        action :empty, :integer { run |_, _| Ok(execute("TRUNCATE writes_shops, \"writes_months\"")? as i64) }
        action :count, :integer { run |_, _| Ok(execute("SELECT count(*) FROM writes_wallets")? as i64) }
        action :sell, :integer {
            run |_, _| Ok(execute("INSERT INTO writes_sales (month, name) VALUES (1, 'a'), (2, 'b')")? as i64)
        }
        action :sell_now, :integer {
            run |_, _| Ok(execute("INSERT INTO writes_sales_1 (month, name) VALUES (1, 'c')")? as i64)
        }
    }
}
impl Bank {
    fn take_from_all(opts: impl Into<Opts>) -> Result<Value> {
        ash::run_action(ActionInput::for_action(Wallet, "take", (), ()), opts)
    }
}
fn execute(sql: &str) -> Result<u64> {
    Postgres::execute(Wallet, sql, &[])
}
/// Nobody finds the name of the table in the code of this function.
fn put_together(table: &str) -> String {
    ["UPDATE ", table, " SET energy = energy - 1"].concat()
}
fn start() {
    static CREATED: std::sync::Once = std::sync::Once::new();
    CREATED.call_once(|| {
        create_table(Wallet);
        for sql in [
            "CREATE TABLE writes_shops (name text)",
            "CREATE TABLE writes_months (name text)",
            "CREATE TABLE writes_log (wallet_id int)",
            "CREATE TABLE writes_cards (wallet_id int REFERENCES writes_wallets ON DELETE CASCADE)",
            "CREATE TABLE writes_sales (month int, name text) PARTITION BY LIST (month)",
            "CREATE TABLE writes_sales_1 PARTITION OF writes_sales FOR VALUES IN (1)",
            "CREATE TABLE writes_sales_2 PARTITION OF writes_sales FOR VALUES IN (2)",
            "CREATE FUNCTION writes_note() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN INSERT INTO writes_log VALUES (NEW.id); RETURN NEW; END $$",
            "CREATE TRIGGER note AFTER INSERT ON writes_wallets FOR EACH ROW EXECUTE FUNCTION writes_note()",
            "CREATE FUNCTION writes_take() RETURNS void LANGUAGE sql AS \
             $$ UPDATE writes_wallets SET energy = 0 $$",
        ] {
            execute(sql).unwrap();
        }
    });
}
/// What was written while `f` ran in the action with this name, and in those that it has started: the actions
/// inside of it, the table, and whether the database did it by itself.
fn written(action: &str, f: impl FnOnce()) -> Vec<(Vec<String>, String, bool)> {
    let recorder = Recorder::start();
    f();
    let recorded = recorder.recorded();
    let name = format!("writes::Wallet.{action}");
    assert!(recorded.ran.contains(&name), "{:?}", recorded.ran);
    let short = |name: &String| name.rsplit('.').next().unwrap().to_owned();
    let of_action = |write: Write| {
        let inside = write.actions.strip_prefix(std::slice::from_ref(&name))?;
        // Ash itself also says what it writes, for data layers that can not.
        let statement = write.statement.filter(|_| write.resource.is_none())?;
        assert!(!statement.contains('5'), "values are not recorded");
        Some((inside.iter().map(short).collect(), write.table, write.by_database))
    };
    let mut writes: Vec<_> = recorded.writes.into_iter().filter_map(of_action).collect();
    writes.sort();
    writes
}
fn run(action: &str) -> Vec<(Vec<String>, String, bool)> {
    written(action, || {
        _ = ash::run_action(ActionInput::for_action(Wallet, action, (), ()), ());
    })
}
fn own(table: &str) -> (Vec<String>, String, bool) {
    (vec![], table.to_owned(), false)
}
fn by_database(table: &str) -> (Vec<String>, String, bool) {
    (vec![], table.to_owned(), true)
}

/// One after the other, because they would record each other.
#[test]
fn postgres_says_what_was_written() {
    needs_database!();
    start();
    let mut wallet = None;
    let create = || wallet = Some(ash::create_input(Wallet, map! { energy: 5 }, ()).unwrap());
    // A trigger keeps a log.
    let created = written("create", create);
    assert_eq!(created, [own("writes_wallets"), by_database("writes_log")].sorted());
    let wallet = wallet.unwrap();

    assert_eq!(run("take"), [own("writes_wallets")]);
    assert_eq!(run("take_in_transaction"), [own("writes_wallets")]);
    assert_eq!(run("take_with_function"), [by_database("writes_wallets")]);
    assert_eq!(run("take_with_other"), [(vec!["take".into()], "writes_wallets".into(), false)]);
    assert_eq!(run("count"), []);
    // Nothing is written by a statement that fails.
    assert_eq!(run("take_much"), []);
    assert_eq!(run("empty"), [own("writes_months"), own("writes_shops")]);
    // Whoever writes into a partition by its name finds it with that name.
    assert_eq!(run("sell"), [own("writes_sales")]);
    assert_eq!(run("sell_now"), [own("writes_sales_1")]);

    execute("INSERT INTO writes_cards SELECT id FROM writes_wallets").unwrap();
    let destroyed = written("destroy", || _ = ash::destroy(&wallet, ()).unwrap());
    assert_eq!(destroyed, [own("writes_wallets"), by_database("writes_cards")].sorted());
    // Nothing is changed without a recording.
    assert_eq!(execute("SELECT * FROM writes_cards").unwrap(), 0);
}
trait Sorted {
    fn sorted(self) -> Self;
}
impl<T: Ord, const N: usize> Sorted for [T; N] {
    fn sorted(mut self) -> Self {
        self.sort();
        self
    }
}
