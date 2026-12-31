//! The store, and what to do when it does not work.
//!
//! Nothing is ever removed when records change. Each resource has a generation, a random value that is a part of
//! the keys of everything that was read from it. A new generation makes all of these unreachable at once, and
//! they go away when their time is over.

use ash::config::{LogLevel, log};
use ash::{AshError, Result};
use ash_store::Store;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// Longer than anything that is kept with it. When it is over, there is just another one.
pub(crate) const GENERATION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// How long to do without a store that has failed. Waiting for it with every read would be slower than no cache.
const PAUSE: Duration = Duration::from_secs(5);
const LOG_AGAIN: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Trouble {
    /// Nobody uses the store until then, and then somebody tries it again.
    until: Option<Instant>,
    logged: Option<Instant>,
    /// The generations that have ended while the store did not work, each with a number that is only used once.
    ended: HashMap<String, u64>,
    count: u64,
    retries: bool,
}
static TROUBLE: LazyLock<Mutex<Trouble>> = LazyLock::new(Mutex::default);

/// The store, unless it has just failed. After a pause, only one thread tries whether it works again.
pub(crate) fn store() -> Option<Arc<dyn Store>> {
    let mut trouble = TROUBLE.lock();
    if let Some(until) = &mut trouble.until {
        let now = Instant::now();
        if *until > now {
            return None;
        }
        *until = now + PAUSE;
    }
    drop(trouble);
    Some(ash_store::get())
}
/// Notes whether the store works. When it does not, the caller goes on without it.
pub(crate) fn works<T>(result: Result<T>) -> Option<T> {
    match result {
        Ok(result) => {
            TROUBLE.lock().until = None;
            Some(result)
        }
        Err(error) => {
            failed(&error);
            None
        }
    }
}
fn failed(error: &AshError) {
    let now = Instant::now();
    let mut trouble = TROUBLE.lock();
    trouble.until = Some(now + PAUSE);
    if trouble.logged.is_none_or(|logged| now.duration_since(logged) > LOG_AGAIN) {
        trouble.logged = Some(now);
        drop(trouble);
        log(LogLevel::Error, &format!("goes on without the cache, which does not work: {error}"));
    }
}

/// The generations with these keys. `None` when nothing can be used that was kept with them.
pub(crate) fn generations(store: &dyn Store, keys: &[String]) -> Option<Vec<Vec<u8>>> {
    let names: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut found = works(store.get_many(&names))?;
    for (key, generation) in keys.iter().zip(&mut found) {
        if generation.is_none() {
            let new = new_generation();
            // Another server can be faster.
            *generation = match works(store.put_new(key, &new, GENERATION))? {
                true => Some(new),
                false => works(store.get(key))?,
            };
        }
    }
    let trouble = TROUBLE.lock();
    if keys.iter().any(|key| trouble.ended.contains_key(key)) {
        return None;
    }
    found.into_iter().collect()
}
fn new_generation() -> Vec<u8> {
    ash::uuid::generate().into_bytes()
}

/// Ends a generation. When the store does not work, that happens as soon as it does again, and nothing with this
/// generation is used until then.
pub(crate) fn end_generation(key: String) {
    let done = store().and_then(|store| works(store.put(&key, &new_generation(), GENERATION)));
    if done.is_some() {
        return;
    }
    let mut trouble = TROUBLE.lock();
    trouble.count += 1;
    let count = trouble.count;
    trouble.ended.insert(key, count);
    if !trouble.retries {
        let thread = std::thread::Builder::new().name("ash-cache".into()).spawn(retry);
        trouble.retries = thread.is_ok();
    }
}
fn retry() {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let Some(store) = store() else { continue };
        let ended = TROUBLE.lock().ended.clone();
        for (key, count) in ended {
            if works(store.put(&key, &new_generation(), GENERATION)).is_none() {
                break;
            }
            let mut trouble = TROUBLE.lock();
            // It may have ended again in the meantime.
            if trouble.ended.get(&key) == Some(&count) {
                trouble.ended.remove(&key);
            }
        }
        let mut trouble = TROUBLE.lock();
        if trouble.ended.is_empty() {
            trouble.retries = false;
            return;
        }
    }
}
