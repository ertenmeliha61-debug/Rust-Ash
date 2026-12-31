//! Running only once at a time.

use ash::config::{LogLevel, log};
use ash::{AshError, Result};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// Runs something while no other thread and server runs something with the same name.
///
/// Fails at once when somebody else does, with [`AshError::too_many_requests`], and with [`AshError::unavailable`]
/// when the store does not work. Use [`Lock::take`] to wait for it. The lock is renewed for as long as the function
/// runs. `time` is how long it stays when the process dies.
///
/// ```
/// use std::time::Duration;
///
/// # fn main() -> ash::Result<()> {
/// let time = Duration::from_secs(60);
/// let sum = ash_limits::with_lock("report", time, || {
///     assert!(ash_limits::with_lock("report", time, || Ok(())).is_err());
///     Ok(1 + 1)
/// })?;
/// assert_eq!(sum, 2);
/// # Ok(())
/// # }
/// ```
pub fn with_lock<T>(name: &str, time: Duration, run: impl FnOnce() -> Result<T>) -> Result<T> {
    let _lock = Lock::take(name, time, Duration::ZERO)?;
    run()
}

/// Nobody else has a lock with this name until it is dropped, also when that happens because of a panic.
#[must_use = "the lock is released when it is dropped"]
pub struct Lock {
    held: Held,
    /// Ends the thread that renews it when it is dropped.
    renewing: Option<Sender<()>>,
}
#[derive(Clone)]
struct Held {
    name: String,
    key: String,
    /// Different for each holder, so that nobody releases the lock of somebody else.
    value: String,
    time: Duration,
}
/// When to try again. Nobody knows how long the holder takes.
const RETRY_AFTER: u64 = 5;

impl Lock {
    /// Waits for at most `wait` until nobody else has it. See [`with_lock`].
    pub fn take(name: &str, time: Duration, wait: Duration) -> Result<Lock> {
        let held = Held {
            name: name.to_owned(),
            key: format!("limits:lock:{name}"),
            value: uuid::Uuid::new_v4().to_string(),
            time: time.max(Duration::from_millis(30)),
        };
        let until = Instant::now() + wait;
        let mut pause = Duration::from_millis(20);
        while !held.take()? {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(AshError::too_many_requests(RETRY_AFTER));
            }
            thread::sleep(pause.min(left));
            pause = (pause * 2).min(Duration::from_millis(250));
        }
        let (renewing, ended) = channel();
        let mut lock = Lock { held: held.clone(), renewing: Some(renewing) };
        let renewer = thread::Builder::new().name("ash-lock".to_owned());
        if let Err(error) = renewer.spawn(move || held.renew_until(&ended)) {
            lock.renewing = None;
            let name = &lock.held.name;
            return Err(AshError::unavailable(format!("the lock `{name}` has no thread: {error}")));
        }
        Ok(lock)
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        self.renewing = None;
        self.held.release();
    }
}

impl Held {
    fn take(&self) -> Result<bool> {
        let taken = ash_store::get().put_new(&self.key, self.value.as_bytes(), self.time);
        taken.map_err(|error| {
            AshError::unavailable(format!("the lock `{}` can not be taken: {error}", self.name))
        })
    }
    fn release(&self) {
        if let Err(error) = ash_store::get().remove_if(&self.key, self.value.as_bytes()) {
            let (name, time) = (&self.name, self.time);
            let message =
                format!("the lock `{name}` stays for up to {time:?}, the store failed: {error}");
            log(LogLevel::Warn, &message);
        }
    }
    fn renew_until(&self, ended: &Receiver<()>) {
        while ended.recv_timeout(self.time / 3) == Err(RecvTimeoutError::Timeout) {
            let problem = match ash_store::get().renew(&self.key, self.value.as_bytes(), self.time)
            {
                Ok(true) => continue,
                // It was released in the meantime.
                Ok(false) if ended.try_recv() == Err(TryRecvError::Disconnected) => return,
                Ok(false) => "it is gone, somebody else can have it now".to_owned(),
                Err(error) => format!("the store failed: {error}"),
            };
            log(LogLevel::Error, &format!("the lock `{}` was not renewed: {problem}", self.name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::ErrorKind;
    use ash_store::Store;

    /// A server that can not be reached.
    struct Broken;
    impl Store for Broken {
        fn get(&self, _: &str) -> Result<Option<Vec<u8>>> {
            self.check().map(|()| None)
        }
        fn put(&self, _: &str, _: &[u8], _: Duration) -> Result<()> {
            self.check()
        }
        fn put_new(&self, _: &str, _: &[u8], _: Duration) -> Result<bool> {
            self.check().map(|()| true)
        }
        fn renew(&self, _: &str, _: &[u8], _: Duration) -> Result<bool> {
            self.check().map(|()| true)
        }
        fn remove(&self, _: &str) -> Result<bool> {
            self.check().map(|()| true)
        }
        fn remove_if(&self, _: &str, _: &[u8]) -> Result<bool> {
            self.check().map(|()| true)
        }
        fn add(&self, _: &str, _: i64, time: Duration) -> Result<(i64, Duration)> {
            self.check().map(|()| (1, time))
        }
        fn remove_all(&self, _: &str) -> Result<()> {
            self.check()
        }
        fn check(&self) -> Result<()> {
            Err(AshError::unavailable("no connection"))
        }
        fn name(&self) -> &'static str {
            "broken"
        }
    }

    #[test]
    fn without_a_store_limits_let_through_and_locks_do_not() {
        ash_store::set(Broken);
        let time = Duration::from_secs(1);
        crate::check("any", 1, time).unwrap();
        crate::check("any", 5, time).unwrap();
        let error = with_lock("any", time, || -> Result<()> { panic!("it must not run") });
        assert_eq!(error.unwrap_err().kind(), ErrorKind::UNAVAILABLE);
    }
}
