//! Where connections come from.

use crate::error;
use crate::transaction::Limit;
use ash::error::Result;
use ash::{AshError, Atom};
use parking_lot::RwLock;
use postgres::error::SqlState;
use postgres::tls::{MakeTlsConnect, TlsConnect};
use postgres::{Client, Config, NoTls, Socket};
use std::collections::HashMap;
use std::fmt;
use std::ops::DerefMut;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::coop::poll_proceed;

/// How long a connection can have been unused before it has to answer, see [`Manager::check_after`].
///
/// An answer is no guarantee either: the server can close the connection before the statement gets
/// there. With a distant server, that gap is about as long as this. And who uses a connection less
/// often than a hundred times per second does not suffer from one more round trip.
const CHECK_AFTER: Duration = Duration::from_millis(10);
/// How long a connection that comes out of the pool can take to answer, before it is replaced. When
/// one did not answer, there is less time for the others, so that this does not add up.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
const NEXT_ANSWER_TIMEOUT: Duration = Duration::from_millis(100);
/// How long [`Repo::connect`] tries to reach the server before it leaves that to the pool.
const FIRST_ATTEMPT: Duration = Duration::from_secs(5);
/// After this time without an answer, the server is asked whether it is still there.
const KEEPALIVE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const KEEPALIVE_RETRIES: u32 = 3;
/// What the crate `postgres` has when nothing is given.
const DEFAULT_KEEPALIVE: Duration = Duration::from_secs(2 * 60 * 60);
/// See [`Repo::nested_transaction_timeout`].
const NESTED_TRANSACTION_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Opens connections for a [pool](r2d2::Pool), encrypted with any TLS implementation for the crate
/// `postgres`, or not at all with [`postgres::NoTls`].
///
/// ```no_run
/// use ash_postgres::{Manager, Repo};
///
/// let config = "host=localhost user=app dbname=app connect_timeout=5".parse()?;
/// // With the crate `postgres-native-tls`, this is `MakeTlsConnector::new(TlsConnector::new()?)`.
/// let tls = postgres::NoTls;
/// let pool = r2d2::Pool::builder().max_size(20).build(Manager::new(config, tls))?;
/// Repo::new(pool).start();
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A statement would wait for its result for hours when the network breaks. So the connections ask
/// the server after a minute without an answer (`keepalives_idle`, `keepalives_interval`,
/// `keepalives_retries`), and give up when it has not received something for a minute
/// (`tcp_user_timeout`, on Linux), unless the configuration has other values.
///
/// A connection that comes out of the pool has to answer within two seconds, or it is replaced. This
/// costs a round trip, so it is left out for a connection that was used [a moment
/// ago](Manager::check_after). When such a connection broke in the meantime, the next statement fails:
/// at once when the server has closed it, and after the time above when the network broke. It is not
/// repeated, since it may have run. The connection does not go back into the pool, and all others
/// have to answer before they are used again. A transaction with a timeout always asks first, because
/// nothing else could end its wait for a server that is silent.
pub struct Manager<T> {
    config: Config,
    tls: T,
    check_after: Duration,
    health: Arc<Health>,
}
impl<T> Manager<T> {
    pub fn new(config: Config, tls: T) -> Self {
        Manager {
            config: notice_broken_networks(config),
            tls,
            check_after: CHECK_AFTER,
            health: Arc::default(),
        }
    }
    /// How long a connection can have been unused before it has to answer when it comes out of the
    /// pool. This is 10 milliseconds by default. With [`Duration::ZERO`], it always has to.
    ///
    /// A longer time saves more round trips, and makes it more likely that a statement fails because
    /// the server has closed the connection. It has to be shorter than the `idle_session_timeout` of
    /// the server.
    pub fn check_after(mut self, unused: Duration) -> Self {
        self.check_after = unused;
        self
    }
}
/// What the connections of a pool know about each other.
#[derive(Default)]
struct Health {
    /// Whether the last connection that was asked did not answer.
    is_silent: AtomicBool,
    /// How many connections turned out to be broken. What broke one of them, such as a restart of the
    /// server, may have broken all that were not used since.
    broken: AtomicUsize,
}
fn notice_broken_networks(mut config: Config) -> Config {
    if config.get_keepalives_idle() == DEFAULT_KEEPALIVE {
        config.keepalives_idle(KEEPALIVE);
    }
    if config.get_keepalives_interval().is_none() {
        config.keepalives_interval(KEEPALIVE_INTERVAL);
    }
    if config.get_keepalives_retries().is_none() {
        config.keepalives_retries(KEEPALIVE_RETRIES);
    }
    if config.get_tcp_user_timeout().is_none() {
        config.tcp_user_timeout(KEEPALIVE);
    }
    config
}

/// A connection of a pool.
pub struct Connection {
    /// `None` once it is closed in the background.
    client: Option<Client>,
    /// Whether a transaction was started and not ended. Such a connection is never used again.
    pub(crate) in_transaction: bool,
    health: Arc<Health>,
    /// When it was used for the last time, and how many others had turned out to be broken by then.
    last_used: Instant,
    known_broken: usize,
    /// Whether the last statement outside of a transaction failed.
    has_failed: bool,
    /// Whether it came out of the pool without having to answer.
    is_unchecked: bool,
}
impl Connection {
    pub(crate) fn client(&mut self) -> &mut Client {
        self.client.as_mut().expect("a connection that is in use has a client")
    }
    /// Runs a statement outside of a transaction. When it fails, the connection has to answer before
    /// it is used again: a server that ends a session first says so, and the client only learns
    /// later that the connection is closed.
    pub(crate) fn run<T>(
        &mut self,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
    ) -> Result<T, postgres::Error> {
        // This stays when `f` panics.
        self.has_failed = true;
        let result = f(self.client());
        self.has_failed = result.is_err();
        result
    }
    /// Whether the last use was so short ago that it does not have to answer.
    ///
    /// There is no cheap way to see that the server has closed it in the meantime. The crate
    /// `postgres` only learns what has arrived while it waits: `Notifications::iter` does not wait and
    /// finds nothing, and `timeout_iter` takes up to a millisecond, which can be more than an answer.
    fn is_trusted(&self, check_after: Duration) -> bool {
        !self.has_failed
            && self.known_broken == self.health.broken.load(Ordering::Relaxed)
            && self.last_used.elapsed() < check_after
    }
    /// Waits for an answer of the server, which is a round trip.
    fn check(&mut self) -> Result<(), ConnectionError> {
        let health = self.health.clone();
        let timeout = match health.is_silent.load(Ordering::Relaxed) {
            true => NEXT_ANSWER_TIMEOUT,
            false => ANSWER_TIMEOUT,
        };
        let result = self.client().is_valid(timeout);
        let is_silent = result.is_err() && !self.client().is_closed();
        health.is_silent.store(is_silent, Ordering::Relaxed);
        if result.is_err() {
            health.broken.fetch_add(1, Ordering::Relaxed);
        }
        if is_silent {
            self.close_in_background();
        }
        self.has_failed = result.is_err();
        self.is_unchecked = false;
        result.map_err(ConnectionError)
    }
    /// Closing a connection waits for the server, which may not answer any more.
    fn close_in_background(&mut self) {
        let client = self.client.take();
        let _ = thread::Builder::new().spawn(move || drop(client));
    }
}
impl Drop for Connection {
    /// Async code can not wait for the end of a connection. The client would panic, and when that
    /// happens because of another panic, it ends the process.
    fn drop(&mut self) {
        if self.client.is_some() && Handle::try_current().is_ok() {
            self.close_in_background();
        }
    }
}
/// Panics in async code, where the client can not wait for the server. Otherwise it would do that
/// itself once a connection has left the pool, which never gets this connection back then.
#[track_caller]
pub(crate) fn check_can_wait() {
    static RUNTIME: LazyLock<Option<Runtime>> =
        LazyLock::new(|| Builder::new_current_thread().build().ok());
    if Handle::try_current().is_err() {
        return;
    }
    // Tokio itself only tells who tries to wait, with a panic that says nothing about Ash. That is for
    // what `is_in_async_code` does not notice.
    let can_not_wait =
        |runtime: &Runtime| catch_unwind(AssertUnwindSafe(|| runtime.block_on(async {}))).is_err();
    if is_in_async_code() || RUNTIME.as_ref().is_some_and(can_not_wait) {
        panic!(
            "Ash was called from async code. Its calls block the thread, which async code can not do. \
             Run them in a thread that can wait: `tokio::task::spawn_blocking(|| ...).await`. See \
             `docs/async.md`, or \"Async programs\" in the documentation of the crate `ash_postgres`"
        );
    }
}
/// Whether tokio is running async code in this thread. The threads of `spawn_blocking` have a handle to
/// the runtime as well, but only async code has a budget: it can do a number of things before it has to
/// let others run. This takes from it until nothing is left, and puts everything back.
///
/// `tokio::task::unconstrained` has no budget, and is not noticed.
pub(crate) fn is_in_async_code() -> bool {
    /// The budget is 128 now.
    const MORE_THAN_THE_BUDGET: usize = 512;
    if Handle::try_current().is_err() {
        return false;
    }
    let mut context = Context::from_waker(Waker::noop());
    // When this is dropped, the budget is what it was before.
    let Poll::Ready(_before) = poll_proceed(&mut context) else { return true };
    (0..MORE_THAN_THE_BUDGET).any(|_| match poll_proceed(&mut context) {
        Poll::Ready(taken) => {
            taken.made_progress();
            false
        }
        Poll::Pending => true,
    })
}
/// Why a connection could not be opened, or is not usable any more.
#[derive(Debug)]
pub struct ConnectionError(postgres::Error);
impl fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&error::describe(&self.0))
    }
}
impl std::error::Error for ConnectionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

impl<T> r2d2::ManageConnection for Manager<T>
where
    T: MakeTlsConnect<Socket> + Clone + Send + Sync + 'static,
    T::TlsConnect: Send,
    T::Stream: Send,
    <T::TlsConnect as TlsConnect<Socket>>::Future: Send,
{
    type Connection = Connection;
    /// The pool only keeps the text of an error.
    type Error = ConnectionError;

    fn connect(&self) -> Result<Connection, ConnectionError> {
        let mut client = self.config.connect(self.tls.clone()).map_err(ConnectionError)?;
        // Timestamps without a timezone are in UTC. This makes columns with a timezone work as well.
        client.batch_execute("SET TIME ZONE 'UTC'").map_err(ConnectionError)?;
        self.health.is_silent.store(false, Ordering::Relaxed);
        Ok(Connection {
            client: Some(client),
            in_transaction: false,
            health: self.health.clone(),
            last_used: Instant::now(),
            known_broken: self.health.broken.load(Ordering::Relaxed),
            has_failed: false,
            is_unchecked: false,
        })
    }
    fn is_valid(&self, connection: &mut Connection) -> Result<(), ConnectionError> {
        connection.is_unchecked = connection.is_trusted(self.check_after);
        if connection.is_unchecked { Ok(()) } else { connection.check() }
    }
    /// Called when a connection is put back into the pool.
    fn has_broken(&self, connection: &mut Connection) -> bool {
        let is_closed = connection.client.as_ref().is_none_or(Client::is_closed);
        if is_closed {
            self.health.broken.fetch_add(1, Ordering::Relaxed);
        }
        connection.last_used = Instant::now();
        connection.known_broken = self.health.broken.load(Ordering::Relaxed);
        connection.in_transaction || is_closed
    }
}

pub(crate) type Pooled = Box<dyn DerefMut<Target = Connection> + Send>;
trait Pool: Send + Sync {
    fn get(&self, timeout: Duration) -> Result<Pooled, r2d2::Error>;
    fn timeout(&self) -> Duration;
}
impl<M: r2d2::ManageConnection<Connection = Connection>> Pool for r2d2::Pool<M> {
    fn get(&self, timeout: Duration) -> Result<Pooled, r2d2::Error> {
        Ok(Box::new(self.get_timeout(timeout)?))
    }
    fn timeout(&self) -> Duration {
        self.connection_timeout()
    }
}

static REPOS: LazyLock<RwLock<HashMap<Atom, Repo>>> = LazyLock::new(Default::default);
pub(crate) const DEFAULT: &str = "default";

/// A database. Start it before the first action of a resource that uses it.
#[derive(Clone)]
pub struct Repo {
    pool: Arc<dyn Pool>,
    nested_transaction_timeout: Duration,
}
impl Repo {
    /// A database that is reached through a pool with a [`Manager`].
    pub fn new<M: r2d2::ManageConnection<Connection = Connection>>(pool: r2d2::Pool<M>) -> Self {
        let nested_transaction_timeout = NESTED_TRANSACTION_TIMEOUT;
        Repo { pool: Arc::new(pool), nested_transaction_timeout }
    }
    /// Threads that share a transaction wait for each other's nested transactions. When nothing
    /// happens in a nested one for this long, the others stop waiting with an error. They could wait
    /// forever, if the nested one waits for them. The default is five minutes.
    pub fn nested_transaction_timeout(mut self, timeout: Duration) -> Self {
        self.nested_transaction_timeout = timeout;
        self
    }
    /// Connects without encryption, and with the default settings of the pool. The configuration is
    /// a [URL or list of settings](postgres::Config). For local databases: use [`Repo::new`] for
    /// everything else.
    ///
    /// Waits for a server that can not be reached yet as long as the pool does, which is 30 seconds.
    /// A wrong password, user or database is an error at once.
    ///
    /// # Panics
    ///
    /// In async code, like all calls that need the database. See [Async programs](crate#async-programs).
    #[track_caller]
    pub fn connect(config: &str) -> Result<Self> {
        check_can_wait();
        let config: Config = config.parse().map_err(AshError::from_std)?;
        let mut first = config.clone();
        if first.get_connect_timeout().is_none() {
            first.connect_timeout(FIRST_ATTEMPT);
        }
        if let Err(error) = r2d2::ManageConnection::connect(&Manager::new(first, NoTls))
            && is_refused(&error.0)
        {
            return Err(could_not_connect(&error).source(error.0));
        }
        let pool = r2d2::Pool::new(Manager::new(config, NoTls));
        pool.map(Repo::new).map_err(|error| could_not_connect(&error).source(error))
    }
    /// Uses this database for the resources without a `repo` option, instead of the one before.
    pub fn start(self) {
        self.start_as(DEFAULT)
    }
    /// Uses this database for the resources whose `repo` option has this name.
    pub fn start_as(self, name: impl Into<Atom>) {
        REPOS.write().insert(name.into(), self);
    }
    pub(crate) fn find(name: Atom) -> Result<Repo> {
        REPOS.read().get(&name).cloned().ok_or_else(|| {
            AshError::framework(format!(
                "the PostgreSQL database `{name}` was not started, see `ash_postgres::Repo`"
            ))
        })
    }
    /// Waits for a connection, but not longer than the limit allows.
    pub(crate) fn get(&self, limit: &Limit) -> Result<Pooled> {
        check_can_wait();
        let timeout = self.pool.timeout();
        loop {
            let remaining = limit.remaining()?;
            let patience = remaining.map_or(timeout, |remaining| remaining.min(timeout));
            let mut connection =
                self.pool.get(patience).map_err(|error| match limit.remaining() {
                    Ok(_) => could_not_connect(&error).source(error),
                    Err(timeout) => timeout.source(error),
                })?;
            // Nothing but this check notices in time that the server is silent.
            let has_to_answer = remaining.is_some() && connection.is_unchecked;
            if !has_to_answer || connection.check().is_ok() {
                return Ok(connection);
            }
        }
    }
    pub(crate) fn patience(&self) -> Duration {
        self.nested_transaction_timeout
    }
}
fn could_not_connect(error: &impl fmt::Display) -> AshError {
    AshError::unknown(format!("could not get a connection to PostgreSQL: {error}"))
}
/// Whether the server says that the user, the password or the database is wrong, so that it makes no
/// sense to try again.
fn is_refused(error: &postgres::Error) -> bool {
    let is_wrong =
        |code: &SqlState| code.code().starts_with("28") || *code == SqlState::INVALID_CATALOG_NAME;
    error.code().is_some_and(is_wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_network_is_noticed_unless_the_configuration_says_otherwise() {
        let config = |text: &str| notice_broken_networks(text.parse().unwrap());
        let given = config("host=localhost");
        assert_eq!(given.get_keepalives_idle(), KEEPALIVE);
        assert_eq!(given.get_keepalives_retries(), Some(KEEPALIVE_RETRIES));
        assert_eq!(given.get_tcp_user_timeout(), Some(&KEEPALIVE));
        let given = config("host=localhost keepalives_idle=5 tcp_user_timeout=7000 keepalives=0");
        assert_eq!(given.get_keepalives_idle(), Duration::from_secs(5));
        assert_eq!(given.get_keepalives_interval(), Some(KEEPALIVE_INTERVAL));
        assert_eq!(given.get_tcp_user_timeout(), Some(&Duration::from_secs(7)));
        assert!(!given.get_keepalives());
    }
}
