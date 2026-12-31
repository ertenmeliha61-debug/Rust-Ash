use ash::{AshError, Result};
use parking_lot::Mutex;
use std::time::{Duration, Instant};

/// Stops the calls for a while when the other system does not work.
#[derive(Default)]
pub(crate) struct Breaker(Mutex<State>);
#[derive(Default)]
struct State {
    failures: u32,
    closed_until: Option<Instant>,
}
impl Breaker {
    /// After the pause only one call goes through. The others wait for another pause, or until that one has worked.
    pub fn enter(&self, name: &str, pause: Duration) -> Result<()> {
        let mut state = self.0.lock();
        let Some(until) = state.closed_until else {
            return Ok(());
        };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            state.closed_until = Some(Instant::now() + pause);
            return Ok(());
        }
        let seconds = left.as_secs() + 1;
        Err(AshError::unavailable(format!(
            "`{name}` has failed several times in a row, so it is not asked for another {seconds} seconds"
        )))
    }
    pub fn report(&self, works: bool, most: u32, pause: Duration) {
        let mut state = self.0.lock();
        if works {
            *state = State::default();
            return;
        }
        state.failures = state.failures.saturating_add(1);
        if most > 0 && state.failures >= most {
            state.closed_until = Some(Instant::now() + pause);
        }
    }
}
