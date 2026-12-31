//! Results of functions.

use crate::bytes::{Reason, value_from_bytes, value_to_bytes};
use crate::flight::{Flights, Turn};
use crate::kept;
use ash::config::{LogLevel, log_with};
use ash::{AshError, Resource, Result, Value, process};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::LazyLock;
use std::time::Duration;

static FLIGHTS: LazyLock<Flights<Vec<u8>>> = LazyLock::new(Flights::new);

/// The result of a function from the last `ttl` seconds, or a new one.
///
/// ```
/// # fn main() -> ash::Result<()> {
/// let rate = |currency: &str| -> ash::Result<f64> { Ok(1350.5) }; // Asks another server.
/// let won: f64 = ash_cache::fetch("rate:USD", 600, || rate("USD"))?;
/// assert_eq!(won, 1350.5);
/// ash_cache::forget("rate:USD");
/// # Ok(())
/// # }
/// ```
///
/// The key has to say everything that the result depends on, such as the user when it is not the same for all of
/// them. The result is kept as JSON: use [`fetch_value`] for a [`Value`], which would come back as another type.
///
/// Errors are not kept. When several threads want the same, only one runs the function. When the store does not
/// work, the function just runs, and so it does in a transaction, because nobody else can see yet what was written
/// in there.
pub fn fetch<T: Serialize + DeserializeOwned>(
    key: &str,
    ttl: u64,
    run: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let to_bytes = |value: &T| {
        serde_json::to_vec(value).map_err(|error| Reason::from(format!("it is no JSON: {error}")))
    };
    fetch_bytes(&format!("json:{key}"), ttl, run, to_bytes, |bytes| {
        serde_json::from_slice(bytes).ok()
    })
}
/// [`fetch`] for the values of Ash, which come back exactly as they were: also atoms, decimals and records.
pub fn fetch_value(key: &str, ttl: u64, run: impl FnOnce() -> Result<Value>) -> Result<Value> {
    fetch_bytes(&format!("value:{key}"), ttl, run, value_to_bytes, value_from_bytes)
}
/// Makes the next [`fetch`] or [`fetch_value`] with this key run its function. One that runs already does not count
/// any more. After a write in a transaction, call this when the transaction is done.
pub fn forget(key: &str) {
    for kind in ["json", "value"] {
        kept::end_generation(generation_key(&format!("{kind}:{key}")));
    }
}
/// Ends everything that was read from a resource, for example after a write with SQL. In a transaction, this happens
/// when it is committed. The writes of Ash do this themselves.
pub fn forget_resource(resource: impl Into<Resource>) {
    ash::data_layer::cache::wrote(resource.into());
}

fn generation_key(key: &str) -> String {
    format!("cache:generation:{key}")
}
fn fetch_bytes<T>(
    key: &str,
    ttl: u64,
    run: impl FnOnce() -> Result<T>,
    to_bytes: impl FnOnce(&T) -> std::result::Result<Vec<u8>, Reason>,
    from_bytes: impl Fn(&[u8]) -> Option<T>,
) -> Result<T> {
    if ttl == 0 {
        return Err(AshError::framework(format!(
            "the `ttl` of `{key}` has to be at least 1 second"
        )));
    }
    if process::in_transaction() {
        return run();
    }
    let Some(store) = kept::store() else { return run() };
    let Some(generations) = kept::generations(&*store, &[generation_key(key)]) else {
        return run();
    };
    let kept_key = format!("cache:{key}:{}", String::from_utf8_lossy(&generations[0]));
    let turn = match FLIGHTS.join(&kept_key) {
        Turn::First(turn) => turn,
        Turn::Done(bytes) => return from_bytes(&bytes).map_or_else(run, Ok),
        Turn::Alone => return run(),
    };
    if let Some(bytes) = kept::works(store.get(&kept_key)).flatten()
        && let Some(value) = from_bytes(&bytes)
    {
        turn.finish(&bytes);
        return Ok(value);
    }
    let value = run()?;
    match to_bytes(&value) {
        Ok(bytes) => {
            let time = Duration::from_secs(ttl).min(kept::GENERATION);
            kept::store().and_then(|store| kept::works(store.put(&kept_key, &bytes, time)));
            turn.finish(&bytes);
        }
        Err(reason) => log_with(LogLevel::Warn, || format!("`{key}` is not cached: {reason}")),
    }
    Ok(value)
}
