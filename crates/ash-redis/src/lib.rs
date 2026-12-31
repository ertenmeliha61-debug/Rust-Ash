//! Redis for the caches, limits, locks and changes of Ash applications.
//!
//! With one server, all of these can be kept in the memory of the process. Several servers need a place that they
//! share, which is a [`Redis`]:
//!
//! ```no_run
//! use ash_redis::Redis;
//!
//! # fn main() -> ash::Result<()> {
//! let redis = Redis::connect("redis://127.0.0.1:6379")?.prefix("shop:");
//! // Clients of `ash-realtime` hear of the changes of all servers.
//! redis.relay_changes()?;
//! ash_store::set(redis);
//! # Ok(())
//! # }
//! ```
//!
//! It needs Redis 6 or later. `docs/redis.md` describes the options, and what is guaranteed.

mod pool;
mod relay;

use ash::{AshError, Result};
use ash_store::Store;
use pool::{Pool, Server};
use redis::{Commands, Connection, RedisResult, Script};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// Redis through a pool of connections. Cheap to clone.
#[derive(Clone)]
pub struct Redis {
    pool: Pool,
    server: Arc<Server>,
    prefix: String,
}
/// Does not show the password.
impl std::fmt::Debug for Redis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("Redis");
        shown.field("server", &self.server.name).field("prefix", &self.prefix).finish()
    }
}

impl Redis {
    /// `redis://user:password@host:6379/0`, or `rediss://` for a connection with TLS. Up to 16 connections are
    /// open at the same time.
    ///
    /// This is only an error when the URL is wrong. It does not wait for the server, so that an application can
    /// start before it: [`Store::check`] says whether it can be reached.
    pub fn connect(url: &str) -> Result<Redis> {
        Redis::connect_with(url, 16)
    }
    /// [`Redis::connect`] with another number of connections.
    pub fn connect_with(url: &str, connections: u32) -> Result<Redis> {
        let server = Arc::new(Server::new(url)?);
        let pool = pool::build(server.clone(), connections.max(1));
        Ok(Redis { pool, server, prefix: String::new() })
    }
    /// What all keys begin with, so that several applications can use the same server: `shop:`.
    pub fn prefix(mut self, prefix: impl Into<String>) -> Redis {
        self.prefix = prefix.into();
        self
    }
    /// Carries the changes of records to the other servers, and theirs to this one, so that the clients of
    /// `ash-realtime` hear of all of them. Can be called once, and also works when the server is reached later.
    ///
    /// All servers need the same [prefix](Redis::prefix). When the connection was lost, clients are told that they
    /// may have missed something, see [`ash_api::missed`].
    pub fn relay_changes(&self) -> Result<()> {
        relay::start(self)
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }
    fn run<T>(&self, command: impl FnOnce(&mut Connection) -> RedisResult<T>) -> Result<T> {
        let mut connection = self.pool.get().map_err(|error| self.server.unreachable(error))?;
        command(connection.used()).map_err(|error| self.server.failed(error))
    }
    /// For commands that do not mind to run twice: once more when the connection was gone.
    fn run_again<T>(&self, command: impl Fn(&mut Connection) -> RedisResult<T>) -> Result<T> {
        let mut connection = self.pool.get().map_err(|error| self.server.unreachable(error))?;
        match command(connection.used()) {
            Err(error) if error.is_connection_dropped() => {
                drop(connection);
                self.run(command)
            }
            result => result.map_err(|error| self.server.failed(error)),
        }
    }
}

/// Redis has no time of 0, and none of millions of years.
fn millis(time: Duration) -> u64 {
    const TEN_YEARS: u64 = 10 * 365 * 24 * 60 * 60 * 1000;
    u64::try_from(time.as_millis()).unwrap_or(TEN_YEARS).clamp(1, TEN_YEARS)
}
/// A pattern for everything that begins like this.
fn pattern(prefix: &str) -> String {
    let mut pattern = String::with_capacity(prefix.len() + 1);
    for char in prefix.chars() {
        if matches!(char, '*' | '?' | '[' | ']' | '\\') {
            pattern.push('\\');
        }
        pattern.push(char);
    }
    pattern + "*"
}

static RENEW: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        "if redis.call('GET', KEYS[1]) ~= ARGV[1] then return 0 end
         return redis.call('PEXPIRE', KEYS[1], ARGV[2])",
    )
});
static REMOVE_IF: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        "if redis.call('GET', KEYS[1]) ~= ARGV[1] then return 0 end
         return redis.call('DEL', KEYS[1])",
    )
});
/// The number comes back as a text, since the numbers of Lua are only exact up to 2^53.
static ADD: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        "redis.call('INCRBY', KEYS[1], ARGV[1])
         if redis.call('PTTL', KEYS[1]) < 0 then redis.call('PEXPIRE', KEYS[1], ARGV[2]) end
         return {redis.call('GET', KEYS[1]), redis.call('PTTL', KEYS[1])}",
    )
});

impl Store for Redis {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let key = self.key(key);
        self.run_again(|redis| redis.get(&key))
    }
    fn get_many(&self, keys: &[&str]) -> Result<Vec<Option<Vec<u8>>>> {
        if keys.is_empty() {
            return Ok(vec![]);
        }
        let keys: Vec<String> = keys.iter().map(|key| self.key(key)).collect();
        self.run_again(|redis| redis.mget(&keys))
    }
    fn put(&self, key: &str, value: &[u8], time: Duration) -> Result<()> {
        let key = self.key(key);
        self.run_again(|redis| redis.pset_ex(&key, value, millis(time)))
    }
    fn put_new(&self, key: &str, value: &[u8], time: Duration) -> Result<bool> {
        let mut set = redis::cmd("SET");
        set.arg(self.key(key)).arg(value).arg("PX").arg(millis(time)).arg("NX");
        let done: Option<String> = self.run(|redis| set.query(redis))?;
        Ok(done.is_some())
    }
    fn renew(&self, key: &str, value: &[u8], time: Duration) -> Result<bool> {
        let key = self.key(key);
        self.run_again(|redis| RENEW.key(&key).arg(value).arg(millis(time)).invoke(redis))
    }
    fn remove(&self, key: &str) -> Result<bool> {
        self.run(|redis| redis.del(self.key(key)))
    }
    fn remove_if(&self, key: &str, value: &[u8]) -> Result<bool> {
        self.run(|redis| REMOVE_IF.key(self.key(key)).arg(value).invoke(redis))
    }
    fn add(&self, key: &str, amount: i64, time: Duration) -> Result<(i64, Duration)> {
        let (number, left): (i64, u64) =
            self.run(|redis| ADD.key(self.key(key)).arg(amount).arg(millis(time)).invoke(redis))?;
        Ok((number, Duration::from_millis(left)))
    }
    fn remove_all(&self, prefix: &str) -> Result<()> {
        let pattern = pattern(&self.key(prefix));
        let mut cursor = 0_u64;
        loop {
            let (next, keys): (u64, Vec<Vec<u8>>) = self.run_again(|redis| {
                let mut scan = redis::cmd("SCAN");
                scan.arg(cursor).arg("MATCH").arg(&pattern).arg("COUNT").arg(1000).query(redis)
            })?;
            if !keys.is_empty() {
                self.run_again(|redis| redis.unlink::<_, ()>(&keys))?;
            }
            if next == 0 {
                return Ok(());
            }
            cursor = next;
        }
    }
    fn check(&self) -> Result<()> {
        self.run_again(|redis| redis.ping())
    }
    fn name(&self) -> &'static str {
        "Redis"
    }
}

/// The error for everything that is wrong with the server.
fn unavailable(server: &str, reason: impl std::fmt::Display) -> AshError {
    AshError::unavailable(format!("Redis at {server}: {reason}"))
}

/// The code in the guide has to work.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/redis.md")]
struct Guide;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_errors_nor_debug_show_the_password() {
        let redis = Redis::connect("redis://shop:hunter2@127.0.0.1:1/0").unwrap();
        let error = redis.check().unwrap_err();
        let shown = format!("{redis:?} {error:?} {error}");
        assert!(shown.contains("127.0.0.1:1") && !shown.contains("hunter2"), "{shown}");
        let error = Redis::connect("http://shop:hunter2@127.0.0.1").unwrap_err();
        assert!(!format!("{error:?}").contains("hunter2"), "{error:?}");
    }
    #[test]
    fn tls_needs_no_preparation() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        // It speaks no TLS. Without a provider for it, this would be a panic and not an error.
        std::thread::spawn(move || drop(listener.accept()));
        let server = Server::new(&format!("rediss://{address}")).unwrap();
        assert!(server.open().is_err());
    }
    #[test]
    fn prefixes_are_no_patterns() {
        assert_eq!(pattern("a*[b]?\\"), "a\\*\\[b\\]\\?\\\\*");
    }
}
