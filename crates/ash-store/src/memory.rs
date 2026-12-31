use crate::Store;
use ash::{AshError, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A store in the memory of the process.
pub struct Memory {
    kept: Mutex<HashMap<String, Kept>>,
    most: usize,
}
struct Kept {
    value: Vec<u8>,
    until: Instant,
}
impl Memory {
    /// When there are more values than this, those that end first have to go.
    pub fn new(most: usize) -> Memory {
        Memory { kept: Mutex::default(), most: most.max(1) }
    }
    fn change<T>(
        &self,
        key: &str,
        change: impl FnOnce(Option<&mut Kept>) -> (T, Option<Kept>),
    ) -> T {
        let now = Instant::now();
        let mut kept = self.kept.lock();
        let (result, new) = change(kept.get_mut(key).filter(|kept| kept.until > now));
        if let Some(new) = new {
            if kept.len() >= self.most && !kept.contains_key(key) {
                make_room(&mut kept, self.most, now);
            }
            kept.insert(key.to_owned(), new);
        }
        result
    }
}
/// Leaves room for a tenth, so that this does not happen for every new value.
fn make_room(kept: &mut HashMap<String, Kept>, most: usize, now: Instant) {
    kept.retain(|_, kept| kept.until > now);
    let least = most - (most / 10).max(1);
    if kept.len() > least {
        let mut ends: Vec<Instant> = kept.values().map(|kept| kept.until).collect();
        let too_many = ends.len() - least;
        let (_, last, _) = ends.select_nth_unstable(too_many - 1);
        let last = *last;
        kept.retain(|_, kept| kept.until > last);
    }
}
fn kept(value: &[u8], time: Duration) -> Option<Kept> {
    Some(Kept { value: value.to_vec(), until: Instant::now() + time })
}
impl Store for Memory {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.change(key, |old| (old.map(|old| old.value.clone()), None)))
    }
    fn put(&self, key: &str, value: &[u8], time: Duration) -> Result<()> {
        self.change(key, |_| ((), kept(value, time)));
        Ok(())
    }
    fn put_new(&self, key: &str, value: &[u8], time: Duration) -> Result<bool> {
        Ok(self.change(key, |old| match old {
            Some(_) => (false, None),
            None => (true, kept(value, time)),
        }))
    }
    fn renew(&self, key: &str, value: &[u8], time: Duration) -> Result<bool> {
        Ok(self.change(key, |old| match old {
            Some(old) if old.value == value => (true, kept(value, time)),
            _ => (false, None),
        }))
    }
    fn remove(&self, key: &str) -> Result<bool> {
        let removed = self.kept.lock().remove(key);
        Ok(removed.is_some_and(|kept| kept.until > Instant::now()))
    }
    fn remove_if(&self, key: &str, value: &[u8]) -> Result<bool> {
        let mut kept = self.kept.lock();
        let is_it = |kept: &Kept| kept.until > Instant::now() && kept.value == value;
        let has = kept.get(key).is_some_and(is_it);
        if has {
            kept.remove(key);
        }
        Ok(has)
    }
    fn add(&self, key: &str, amount: i64, time: Duration) -> Result<(i64, Duration)> {
        self.change(key, |old| {
            let (before, until) = match &old {
                Some(old) => {
                    let number =
                        std::str::from_utf8(&old.value).ok().and_then(|text| text.parse().ok());
                    let Some(number) = number else {
                        return (
                            Err(AshError::framework(format!("`{key}` is not a number"))),
                            None,
                        );
                    };
                    (number, old.until)
                }
                None => (0_i64, Instant::now() + time),
            };
            let number = before.saturating_add(amount);
            let left = until.saturating_duration_since(Instant::now());
            (Ok((number, left)), Some(Kept { value: number.to_string().into_bytes(), until }))
        })
    }
    fn remove_all(&self, prefix: &str) -> Result<()> {
        self.kept.lock().retain(|key, _| !key.starts_with(prefix));
        Ok(())
    }
    fn check(&self) -> Result<()> {
        Ok(())
    }
    fn name(&self) -> &'static str {
        "memory"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_what_a_store_does() {
        crate::check_store(&Memory::new(100));
    }
    #[test]
    fn the_ones_that_end_first_make_room() {
        let store = Memory::new(10);
        for number in 0..25_u64 {
            store.put(&number.to_string(), b"", Duration::from_secs(60 + number)).unwrap();
        }
        assert!(store.kept.lock().len() <= 10);
        assert!(store.get("24").unwrap().is_some() && store.get("0").unwrap().is_none());
    }
}
