//! One job in the queue.

use ash::{Atom, UtcDateTime};
use serde_json::Value as Json;
use std::fmt;

/// How far a job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It runs at [`Entry::run_at`]. When it has an error, it was tried before.
    Waiting,
    Running,
    Done,
    /// It has failed as often as it may. See [`retry`](crate::retry).
    Dead,
    Cancelled,
}
impl State {
    pub(crate) const ALL: [State; 5] =
        [State::Waiting, State::Running, State::Done, State::Dead, State::Cancelled];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Running => "running",
            State::Done => "done",
            State::Dead => "dead",
            State::Cancelled => "cancelled",
        }
    }
    #[cfg_attr(not(feature = "postgres"), allow(dead_code))]
    pub(crate) fn parse(name: &str) -> Option<State> {
        State::ALL.into_iter().find(|state| state.as_str() == name)
    }
}

/// How long nobody else can add a job with the same key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyUntil {
    Start,
    End,
    /// Until it is deleted.
    Deletion,
}
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
impl KeyUntil {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            KeyUntil::Start => "start",
            KeyUntil::End => "end",
            KeyUntil::Deletion => "deletion",
        }
    }
    pub(crate) fn parse(name: &str) -> Option<KeyUntil> {
        [KeyUntil::Start, KeyUntil::End, KeyUntil::Deletion]
            .into_iter()
            .find(|until| until.as_str() == name)
    }
}

/// What a job was given, as JSON. It can contain anything, so it is not shown.
#[derive(Clone)]
pub(crate) struct Call(pub Json);
impl fmt::Debug for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(..)")
    }
}

/// One job in the queue.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    /// The name of the resource, such as `Shop.Order`.
    pub resource: Atom,
    pub action: Atom,
    /// The name of the schedule or trigger that has added it.
    pub trigger: Option<Atom>,
    pub state: State,
    /// More urgent ones have higher numbers.
    pub priority: i32,
    pub run_at: UtcDateTime,
    /// How often it was started.
    pub attempts: u32,
    pub max_attempts: u32,
    /// What was wrong the last time.
    pub error: Option<String>,
    pub inserted_at: UtcDateTime,
    pub started_at: Option<UtcDateTime>,
    pub finished_at: Option<UtcDateTime>,
    pub(crate) call: Call,
    pub(crate) unique_key: Option<String>,
    pub(crate) key_until: KeyUntil,
    pub(crate) worker: Option<String>,
    /// When others may take it over, because its worker has died.
    pub(crate) lease_until: Option<UtcDateTime>,
}
impl Entry {
    pub(crate) fn new(resource: Atom, action: Atom, call: Json) -> Entry {
        let now = now();
        Entry {
            id: uuid::Uuid::now_v7().to_string(),
            resource,
            action,
            trigger: None,
            state: State::Waiting,
            priority: 0,
            run_at: now,
            attempts: 0,
            max_attempts: DEFAULT_ATTEMPTS,
            error: None,
            inserted_at: now,
            started_at: None,
            finished_at: None,
            call: Call(call),
            unique_key: None,
            key_until: KeyUntil::Start,
            worker: None,
            lease_until: None,
        }
    }
}
/// How often a job is tried when nothing else is said.
pub const DEFAULT_ATTEMPTS: u32 = 5;

/// Databases do not store more than microseconds.
pub(crate) fn now() -> UtcDateTime {
    UtcDateTime::now().truncate_to_microseconds()
}
