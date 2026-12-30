//! What the pool asks the server, and what happens to connections that break.

use crate::needs_database;
use crate::support::*;
use ash::data_layer::{self, TransactionReason};
use ash::prelude::*;
use ash_postgres::{Manager, Postgres, Repo};
use postgres::config::Host;
use postgres::{Config, NoTls};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

domain! { pub Pools; resources { allow_unregistered? true } }

/// A table that only one test uses, with a pool of its own.
macro_rules! own_table {
    ($name:ident, $table:literal, :$repo:ident) => {
        resource! {
            pub $name, domain: Pools, data_layer: Postgres;
            postgres { table $table  repo :$repo }
            attributes { uuid_primary_key :id  attribute :value, :integer, public?: true }
            actions { defaults [:read, create: :*] }
        }
    };
}

/// So long that no connection has to answer because of the time.
const LONG: Duration = Duration::from_secs(3600);

/// The connections of a pool, as the server sees them.
struct Sessions(String);
impl Sessions {
    /// Starts a pool for the resources that have this `repo`.
    fn start(repo: &str, size: u32, manager: impl FnOnce(Config) -> Manager<NoTls>) -> Self {
        let name = format!("{repo}_{}", std::process::id());
        let mut config = client_config();
        config.application_name(&name);
        let pool = r2d2::Pool::builder().max_size(size).min_idle(Some(0));
        Repo::new(pool.build(manager(config)).unwrap()).start_as(repo);
        Sessions(name)
    }
    /// Their process IDs, and what they are doing.
    fn list(&self) -> Vec<(i32, String)> {
        let query = "SELECT pid, state FROM pg_stat_activity WHERE application_name = $1";
        let rows = client().query(query, &[&self.0]).unwrap();
        rows.iter().map(|row| (row.get(0), row.get(1))).collect()
    }
    /// Ends them on the server, and waits until they are gone. Returns how many there were.
    fn terminate(&self) -> usize {
        let query = "SELECT pg_terminate_backend(pid, 10000) FROM pg_stat_activity
                     WHERE application_name = $1";
        let rows = client().query(query, &[&self.0]).unwrap();
        assert!(rows.iter().all(|row| row.get(0)));
        rows.len()
    }
}

/// Passes everything on to the database, and counts how often the server says that it is ready for
/// the next statement. This is the end of every round trip. Returns the port.
fn start_counting_proxy(database: String, round_trips: Arc<AtomicUsize>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let server = TcpStream::connect(&database).unwrap();
            let (mut from_client, mut to_server) =
                (client.try_clone().unwrap(), server.try_clone().unwrap());
            thread::spawn(move || {
                let _ = std::io::copy(&mut from_client, &mut to_server);
                let _ = to_server.shutdown(Shutdown::Both);
            });
            let round_trips = round_trips.clone();
            thread::spawn(move || {
                let _ = pass_on_messages(&server, &client, &round_trips);
                let _ = client.shutdown(Shutdown::Both);
            });
        }
    });
    port
}
/// Every message of the server is a letter, the length of the rest, and the rest.
fn pass_on_messages(
    mut server: &TcpStream,
    mut client: &TcpStream,
    round_trips: &AtomicUsize,
) -> std::io::Result<()> {
    loop {
        let mut message = vec![0; 5];
        server.read_exact(&mut message)?;
        let length = u32::from_be_bytes(message[1..5].try_into().unwrap());
        message.resize(length as usize + 1, 0);
        server.read_exact(&mut message[5..])?;
        if message[0] == b'Z' {
            round_trips.fetch_add(1, Ordering::SeqCst);
        }
        client.write_all(&message)?;
    }
}

#[test]
fn a_read_takes_one_round_trip() {
    needs_database!();
    own_table!(Counted, "pool_counted", :pool_counted);
    let direct = client_config();
    let Host::Tcp(host) = &direct.get_hosts()[0] else { return };
    let port = direct.get_ports().first().copied().unwrap_or(5432);
    let round_trips = Arc::new(AtomicUsize::new(0));
    let port = start_counting_proxy(format!("{host}:{port}"), round_trips.clone());
    // In a copy, the host would be added to the one that is there.
    let mut config = Config::new();
    config.host("127.0.0.1").port(port).options(direct.get_options().unwrap_or_default());
    config.user(direct.get_user().unwrap_or_default());
    config.password(direct.get_password().unwrap_or_default());
    config.dbname(direct.get_dbname().unwrap_or_default());
    let start = |check_after| {
        let manager = Manager::new(config.clone(), NoTls).check_after(check_after);
        let pool = r2d2::Pool::builder().max_size(1).build(manager).unwrap();
        Repo::new(pool).start_as("pool_counted");
    };
    let count = |f: &dyn Fn()| {
        let before = round_trips.load(Ordering::SeqCst);
        f();
        round_trips.load(Ordering::SeqCst) - before
    };
    start(LONG);
    create_table(Counted);
    let created = ash::create_input(Counted, map! { value: 1 }, ()).unwrap();
    let read = || drop(ash::get(Counted, created["id"].clone(), ()).unwrap());
    let create = || drop(ash::create_input(Counted, map! { value: 2 }, ()).unwrap());
    assert_eq!(count(&|| (0..10).for_each(|_| read())), 10);
    // The others are `BEGIN` and `COMMIT`.
    assert_eq!(count(&create), 3);

    // Every connection has to answer first.
    start(Duration::ZERO);
    assert_eq!(count(&|| (0..10).for_each(|_| read())), 20);
    assert_eq!(count(&create), 4);
}

#[test]
fn a_connection_that_the_server_has_closed_is_replaced() {
    needs_database!();
    own_table!(Closed, "pool_closed", :pool_closed);
    let sessions = Sessions::start("pool_closed", 1, |config| Manager::new(config, NoTls));
    create_table(Closed);
    let create = || ash::create_input(Closed, map! { value: 1 }, ()).map(|_| ());
    let read = || ash::read(Closed, ()).map(|_| ());
    let transaction = || transact(Closed, create);
    let statements: [&dyn Fn() -> Result<()>; 3] = [&create, &read, &transaction];
    for statement in statements {
        assert_eq!(sessions.terminate(), 1);
        // Longer than a connection can be unused without having to answer.
        thread::sleep(Duration::from_millis(20));
        statement().unwrap();
    }
    assert_eq!(values(Closed, "value"), [1.into(), 1.into()]);
}

#[test]
fn a_connection_that_fails_is_not_used_again() {
    needs_database!();
    own_table!(Failing, "pool_failing", :pool_failing);
    let trust = |config| Manager::new(config, NoTls).check_after(LONG);
    let sessions = Sessions::start("pool_failing", 1, trust);
    create_table(Failing);
    let create = |value: i32| ash::create_input(Failing, map! { value: value }, ());
    create(1).unwrap();
    // Nobody asked whether the connection still works. The statement is not repeated.
    assert_eq!(sessions.terminate(), 1);
    create(2).unwrap_err();
    create(3).unwrap();
    assert_eq!(sessions.terminate(), 1);
    ash::read(Failing, ()).unwrap_err();
    assert_eq!(values(Failing, "value"), [1.into(), 3.into()]);
}

#[test]
fn one_broken_connection_makes_the_others_answer() {
    needs_database!();
    own_table!(Restarted, "pool_restarted", :pool_restarted);
    let trust = |config| Manager::new(config, NoTls).check_after(LONG);
    let sessions = Sessions::start("pool_restarted", 4, trust);
    create_table(Restarted);
    let barrier = Barrier::new(4);
    let connect = || transact(Restarted, || Ok(barrier.wait())).map(|_| ()).unwrap();
    thread::scope(|scope| (0..4).for_each(|_| drop(scope.spawn(connect))));
    // As a restart of the server does.
    assert_eq!(sessions.terminate(), 4);
    ash::read(Restarted, ()).unwrap_err();
    // The pool still has three of them.
    (0..4).for_each(|_| drop(ash::read(Restarted, ()).unwrap()));
}

#[test]
fn a_session_that_ends_during_a_statement_is_not_used_again() {
    needs_database!();
    own_table!(Ended, "pool_ended", :pool_ended);
    let trust = |config| Manager::new(config, NoTls).check_after(LONG);
    let sessions = Sessions::start("pool_ended", 1, trust);
    create_table(Ended);
    // The server says why it ends the session before it closes the connection, so that the client
    // can still take it for open. That depends on the time.
    for _ in 0..5 {
        let mut other = client();
        let mut blocking = other.transaction().unwrap();
        blocking.batch_execute("LOCK TABLE pool_ended").unwrap();
        let read = thread::spawn(|| ash::read(Ended, ()).map(|_| ()));
        let started = Instant::now();
        while !sessions.list().iter().any(|(_, state)| state == "active") {
            assert!(started.elapsed() < Duration::from_secs(20), "the read does not start");
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(sessions.terminate(), 1);
        read.join().unwrap().unwrap_err();
        blocking.rollback().unwrap();
        ash::read(Ended, ()).unwrap();
    }
}

#[test]
fn a_transaction_with_a_timeout_asks_first() {
    needs_database!();
    own_table!(Hurried, "pool_hurried", :pool_hurried);
    let trust = |config| Manager::new(config, NoTls).check_after(LONG);
    let sessions = Sessions::start("pool_hurried", 1, trust);
    create_table(Hurried);
    assert_eq!(sessions.terminate(), 1);
    let resources = [Hurried::resource()];
    let reason = TransactionReason::custom();
    data_layer::transaction(&resources, Some(20_000), &reason, || {
        ash::create_input(Hurried, map! { value: 1 }, ())
    })
    .unwrap();
    assert_eq!(values(Hurried, "value"), [1.into()]);
}

#[test]
fn nobody_gets_a_connection_with_an_open_transaction() {
    needs_database!();
    own_table!(Abandoned, "pool_abandoned", :pool_abandoned);
    let trust = |config| Manager::new(config, NoTls).check_after(LONG);
    let sessions = Sessions::start("pool_abandoned", 1, trust);
    create_table(Abandoned);
    let before = sessions.list();
    let abandon = |leave: &dyn Fn() -> AshError| {
        let result = catch_unwind(AssertUnwindSafe(|| {
            transact::<()>(Abandoned, || {
                ash::create_input(Abandoned, map! { value: 1 }, ())?;
                assert_eq!(sessions.list()[0].1, "idle in transaction");
                Err(leave())
            })
        }));
        assert!(!matches!(result, Ok(Ok(()))));
        // It is the same connection, and the next statement is on its own.
        assert_eq!(sessions.list(), before);
        assert!(values(Abandoned, "value").is_empty());
    };
    abandon(&|| AshError::unknown("on purpose"));
    abandon(&|| resume_unwind(Box::new("on purpose")));
}
