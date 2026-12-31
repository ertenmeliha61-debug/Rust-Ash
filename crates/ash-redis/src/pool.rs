//! The connections.

use crate::unavailable;
use ash::{AshError, Result};
use redis::{Client, Connection, ConnectionAddr, ConnectionLike, RedisError, RedisResult};
use rustls::crypto::{CryptoProvider, ring};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long to wait for a connection, and for an answer.
const PATIENCE: Duration = Duration::from_secs(3);
/// A connection that was not used for this long is checked first. The server may have closed it.
const CHECK_AFTER: Duration = Duration::from_secs(10);

pub(crate) type Pool = r2d2::Pool<Manager>;
pub(crate) struct Manager(Arc<Server>);
/// Where the server is.
pub(crate) struct Server {
    client: Client,
    /// Without user and password, for errors.
    pub name: String,
}
impl Server {
    pub fn new(url: &str) -> Result<Server> {
        // The error of the client could repeat the URL, and so the password.
        let client = Client::open(url).map_err(|_| {
            AshError::framework(
                "this is not the URL of a Redis server. It looks like \
                 `redis://user:password@host:6379/0`, or `rediss://` with TLS",
            )
        })?;
        let addr = client.get_connection_info().addr();
        if matches!(addr, ConnectionAddr::TcpTls { .. }) && CryptoProvider::get_default().is_none()
        {
            // The other provider has C code, and this one only lacks key exchanges for the time after quantum
            // computers. An application that needs them installs its own before it connects.
            #[allow(deprecated)]
            let provider = ring::default_provider();
            // An error says that somebody else was faster.
            let _ = provider.install_default();
        }
        let name = addr.to_string();
        Ok(Server { client, name })
    }
    pub fn open(&self) -> RedisResult<Connection> {
        let connection = self.client.get_connection_with_timeout(PATIENCE)?;
        connection.set_read_timeout(Some(PATIENCE))?;
        connection.set_write_timeout(Some(PATIENCE))?;
        Ok(connection)
    }
    pub fn failed(&self, error: RedisError) -> AshError {
        unavailable(&self.name, error)
    }
    /// There was no connection in time. The pool knows why, if there was an error.
    pub fn unreachable(&self, error: r2d2::Error) -> AshError {
        unavailable(&self.name, format!("no connection, {error}"))
    }
}

pub(crate) struct Pooled {
    connection: Connection,
    last_used: Instant,
}
impl Pooled {
    pub fn used(&mut self) -> &mut Connection {
        self.last_used = Instant::now();
        &mut self.connection
    }
}
impl r2d2::ManageConnection for Manager {
    type Connection = Pooled;
    type Error = RedisError;
    fn connect(&self) -> RedisResult<Pooled> {
        Ok(Pooled { connection: self.0.open()?, last_used: Instant::now() })
    }
    fn is_valid(&self, pooled: &mut Pooled) -> RedisResult<()> {
        match pooled.last_used.elapsed() > CHECK_AFTER {
            true => redis::cmd("PING").query(pooled.used()),
            false => Ok(()),
        }
    }
    fn has_broken(&self, pooled: &mut Pooled) -> bool {
        !pooled.connection.is_open()
    }
}
/// Whoever waits for a connection is told by their error that there is none.
#[derive(Debug)]
struct Quiet;
impl r2d2::HandleError<RedisError> for Quiet {
    fn handle_error(&self, _: RedisError) {}
}
pub(crate) fn build(server: Arc<Server>, connections: u32) -> Pool {
    r2d2::Pool::builder()
        .max_size(connections)
        .min_idle(Some(0))
        .connection_timeout(PATIENCE)
        .error_handler(Box::new(Quiet))
        .build_unchecked(Manager(server))
}
