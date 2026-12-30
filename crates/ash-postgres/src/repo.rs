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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::Duration;
use tokio::runtime::{Builder, Handle, Runtime};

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
pub struct Manager<T> {
    config: Config,
    tls: T,
    /// Whether the last connection that was asked did not answer.
    is_silent: AtomicBool,
}
impl<T> Manager<T> {
    pub fn new(config: Config, tls: T) -> Self {
        Manager { config: notice_broken_networks(config), tls, is_silent: AtomicBool::new(false) }
    }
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
}
impl Connection {
    pub(crate) fn client(&mut self) -> &mut Client {
        self.client.as_mut().expect("a connection that is in use has a client")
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
fn check_can_wait() {
    static RUNTIME: LazyLock<Option<Runtime>> =
        LazyLock::new(|| Builder::new_current_thread().build().ok());
    // The threads of `spawn_blocking` have a handle as well, but they can wait.
    if Handle::try_current().is_ok()
        && let Some(runtime) = &*RUNTIME
    {
        runtime.block_on(async {});
    }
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
        self.is_silent.store(false, Ordering::Relaxed);
        Ok(Connection { client: Some(client), in_transaction: false })
    }
    fn is_valid(&self, connection: &mut Connection) -> Result<(), ConnectionError> {
        let timeout = match self.is_silent.load(Ordering::Relaxed) {
            true => NEXT_ANSWER_TIMEOUT,
            false => ANSWER_TIMEOUT,
        };
        let result = connection.client().is_valid(timeout);
        let is_silent = result.is_err() && !connection.client().is_closed();
        self.is_silent.store(is_silent, Ordering::Relaxed);
        if is_silent {
            connection.close_in_background();
        }
        result.map_err(ConnectionError)
    }
    fn has_broken(&self, connection: &mut Connection) -> bool {
        connection.in_transaction || connection.client.as_ref().is_none_or(Client::is_closed)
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
        let remaining = limit.remaining()?.map_or(timeout, |remaining| remaining.min(timeout));
        self.pool.get(remaining).map_err(|error| match limit.remaining() {
            Ok(_) => could_not_connect(&error).source(error),
            Err(timeout) => timeout.source(error),
        })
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
