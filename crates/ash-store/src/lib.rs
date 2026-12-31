//! Values that are only there for some time: caches, limits, locks, sessions and the like.
//!
//! All of them need the same few things from the place where they are kept, which is a [`Store`]. [`Memory`] is
//! for a single process, for development and for tests. The crate `ash-redis` has one for several servers.
//!
//! ```
//! use ash_store::{Memory, Store};
//! use std::time::Duration;
//!
//! # fn main() -> ash::Result<()> {
//! ash_store::set(Memory::new(10_000));
//! let store = ash_store::get();
//! store.put("greeting", b"hello", Duration::from_secs(60))?;
//! assert_eq!(store.get("greeting")?.as_deref(), Some(b"hello".as_slice()));
//! # Ok(())
//! # }
//! ```

mod memory;

pub use memory::Memory;

use ash::Result;
use parking_lot::RwLock;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// Keeps bytes under a key until their time is over. All calls block, and each is atomic.
///
/// An error is about the store itself, such as a connection that is broken. What to do then is up to the caller:
/// a cache goes on without it, and a lock must not.
pub trait Store: Send + Sync + 'static {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    /// The values of several keys, in their order.
    fn get_many(&self, keys: &[&str]) -> Result<Vec<Option<Vec<u8>>>> {
        keys.iter().map(|key| self.get(key)).collect()
    }
    /// Replaces what is there.
    fn put(&self, key: &str, value: &[u8], time: Duration) -> Result<()>;
    /// Only when there is nothing. Returns whether it was put there.
    fn put_new(&self, key: &str, value: &[u8], time: Duration) -> Result<bool>;
    /// Gives it more time, when it still has this value. Returns whether it has.
    fn renew(&self, key: &str, value: &[u8], time: Duration) -> Result<bool>;
    /// Returns whether something was there.
    fn remove(&self, key: &str) -> Result<bool>;
    /// Only when it still has this value. Returns whether it had.
    fn remove_if(&self, key: &str, value: &[u8]) -> Result<bool>;
    /// Adds to a number, which begins at 0. The time only counts when it is new. Returns the new number, and how long
    /// it still exists.
    fn add(&self, key: &str, amount: i64, time: Duration) -> Result<(i64, Duration)>;
    /// Removes everything whose key begins like this, and never anything else.
    fn remove_all(&self, prefix: &str) -> Result<()>;
    /// Whether the store can be reached.
    fn check(&self) -> Result<()>;
    /// What it is called, for people: `memory`, `Redis`.
    fn name(&self) -> &'static str;
}

static STORE: LazyLock<RwLock<Arc<dyn Store>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Memory::new(100_000))));

/// Replaces the store of this process. Without it, there is one in memory with 100 000 values.
pub fn set(store: impl Store) {
    *STORE.write() = Arc::new(store);
}
pub fn get() -> Arc<dyn Store> {
    STORE.read().clone()
}

/// What every [`Store`] has to do. For the tests of others.
#[doc(hidden)]
pub fn check_store(store: &dyn Store) {
    let (long, short) = (Duration::from_secs(60), Duration::from_millis(40));
    store.remove_all("check:").unwrap();
    assert_eq!(store.get("check:a").unwrap(), None);
    store.put("check:a", b"1", long).unwrap();
    assert!(!store.put_new("check:a", b"2", long).unwrap());
    assert!(store.put_new("check:b", b"\0\xff", short).unwrap());
    let both = store.get_many(&["check:a", "check:c", "check:b"]).unwrap();
    assert_eq!(both, [Some(b"1".to_vec()), None, Some(b"\0\xff".to_vec())]);
    std::thread::sleep(short * 2);
    assert_eq!(store.get("check:b").unwrap(), None);
    assert!(store.put_new("check:b", b"3", short).unwrap());
    assert!(
        !store.renew("check:b", b"other", long).unwrap()
            && store.renew("check:b", b"3", long).unwrap()
    );
    std::thread::sleep(short * 2);
    assert!(
        !store.remove_if("check:b", b"other").unwrap() && store.remove_if("check:b", b"3").unwrap()
    );
    assert!(store.remove("check:a").unwrap() && !store.remove("check:a").unwrap());

    assert_eq!(store.add("check:n", 2, short).unwrap().0, 2);
    let (number, left) = store.add("check:n", 3, long).unwrap();
    assert!(number == 5 && left <= short, "{number} {left:?}");
    std::thread::sleep(short * 2);
    assert_eq!(store.add("check:n", 1, long).unwrap().0, 1);

    // What looks like a pattern is none.
    store.put("check:*:x", b"1", long).unwrap();
    store.put("check:y:x", b"1", long).unwrap();
    store.remove_all("check:*").unwrap();
    assert!(store.get("check:*:x").unwrap().is_none() && store.get("check:y:x").unwrap().is_some());
    store.remove_all("check:").unwrap();
    assert!(store.get("check:y:x").unwrap().is_none());
    store.check().unwrap();
}
