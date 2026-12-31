//! Counting calls.

use ash::config::{LogLevel, log};
use ash::{AshError, Result};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Counts a call of whatever has this name. Fails with
/// [`AshError::too_many_requests`] when there were already `to` of them in the last `per`.
///
/// ```
/// use std::time::Duration;
///
/// # fn main() -> ash::Result<()> {
/// let minute = Duration::from_secs(60);
/// ash_limits::check("newsletter", 1, minute)?;
/// assert!(ash_limits::check("newsletter", 1, minute).is_err());
/// # Ok(())
/// # }
/// ```
///
/// Calls that are refused do not count. When the store does not work, nothing is refused, and the log says so. Put
/// a hash into the name in place of an address or another personal value, because names are in the store.
pub fn check(name: &str, to: u64, per: Duration) -> Result<()> {
    match count(name, to, per.max(Duration::from_millis(1))) {
        Ok(None) => Ok(()),
        Ok(Some(wait)) => Err(AshError::too_many_requests(seconds(wait))),
        Err(error) => {
            let message = format!("the limit `{name}` does not count, the store failed: {error}");
            log(LogLevel::Error, &message);
            Ok(())
        }
    }
}
/// Rounded up, because it is too early before.
fn seconds(wait: Duration) -> u64 {
    wait.as_millis().div_ceil(1000).max(1) as u64
}

/// How long to wait, when it is too often.
fn count(name: &str, to: u64, per: Duration) -> Result<Option<Duration>> {
    let store = ash_store::get();
    if to == 0 {
        return Ok(Some(per));
    }
    let key = format!("limits:count:{name}:{to}:{}", per.as_millis());
    if to == 1 {
        let (calls, left) = store.add(&key, 1, per)?;
        return Ok((calls > 1).then_some(left));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let window = now / per.as_millis();
    let passed = (now % per.as_millis()) as f64 / per.as_millis() as f64;
    let before = store.get(&format!("{key}:{}", window.saturating_sub(1)))?;
    let before = before.and_then(|calls| std::str::from_utf8(&calls).ok()?.parse().ok());
    let before = before.unwrap_or(0_i64).max(0) as f64;
    let current = format!("{key}:{window}");
    let (calls, _) = store.add(&current, 1, per * 2)?;
    match wait(before, calls.max(1) as f64, to as f64, passed) {
        None => Ok(None),
        Some(wait) => {
            store.add(&current, -1, per * 2)?;
            Ok(Some(per.mul_f64(wait)))
        }
    }
}

/// The calls of the last window count for as much of it as is still in the last `per`. Everything is in parts of a
/// window: how much of the current one has `passed`, and the result.
fn wait(before: f64, calls: f64, to: f64, passed: f64) -> Option<f64> {
    if before * (1.0 - passed) + calls <= to {
        return None;
    }
    if calls <= to {
        return Some((1.0 - (to - calls) / before - passed).max(0.0));
    }
    // Not in this window any more. In the next one, the calls of this one become fewer.
    Some(1.0 - passed + (1.0 - (to - 1.0) / (calls - 1.0)).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_window_counts_for_the_part_that_is_left() {
        assert_eq!(wait(0.0, 10.0, 10.0, 0.5), None);
        assert_eq!(wait(10.0, 5.0, 10.0, 0.5), None);
        // One call too many: a tenth of the window later there is room for it.
        assert!((wait(10.0, 6.0, 10.0, 0.5).unwrap() - 0.1).abs() < 1e-9);
        // The window is full, and a tenth of the next one has to pass as well.
        assert!((wait(0.0, 11.0, 10.0, 0.5).unwrap() - 0.6).abs() < 1e-9);
    }
}
