//! Lets one thread do what several want at the same time.

use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// How long to wait for another thread, before doing the work as well.
const PATIENCE: Duration = Duration::from_secs(10);

pub(crate) struct Flights<T>(Mutex<HashMap<String, Arc<Flight<T>>>>);
struct Flight<T> {
    state: Mutex<State<T>>,
    done: Condvar,
}
struct State<T> {
    waiting: usize,
    is_done: bool,
    result: Option<T>,
}
pub(crate) enum Turn<'a, T: Clone> {
    /// This thread does the work.
    First(First<'a, T>),
    /// Another one has done it.
    Done(T),
    /// Another one has failed, or takes too long.
    Alone,
}
pub(crate) struct First<'a, T: Clone> {
    flights: &'a Flights<T>,
    key: String,
    flight: Arc<Flight<T>>,
}

impl<T: Clone> Flights<T> {
    pub fn new() -> Self {
        Flights(Mutex::default())
    }
    pub fn join(&self, key: &str) -> Turn<'_, T> {
        let mut flights = self.0.lock();
        let Some(flight) = flights.get(key).cloned() else {
            let state = State { waiting: 0, is_done: false, result: None };
            let flight = Arc::new(Flight { state: Mutex::new(state), done: Condvar::new() });
            flights.insert(key.to_owned(), flight.clone());
            return Turn::First(First { flights: self, key: key.to_owned(), flight });
        };
        let mut state = flight.state.lock();
        state.waiting += 1;
        drop(flights);
        flight.done.wait_while_for(&mut state, |state| !state.is_done, PATIENCE);
        state.result.clone().map_or(Turn::Alone, Turn::Done)
    }
}
impl<T: Clone> First<'_, T> {
    /// Gives the result to those who wait.
    pub fn finish(self, result: &T) {
        self.end(Some(result));
    }
    fn end(&self, result: Option<&T>) {
        self.flights.0.lock().remove(&self.key);
        // Nobody new can come any more.
        let mut state = self.flight.state.lock();
        if state.waiting > 0 && !state.is_done {
            state.result = result.cloned();
        }
        state.is_done = true;
        self.flight.done.notify_all();
    }
}
/// Also after an error or a panic, so that nobody waits in vain.
impl<T: Clone> Drop for First<'_, T> {
    fn drop(&mut self) {
        if !self.flight.state.lock().is_done {
            self.end(None);
        }
    }
}
