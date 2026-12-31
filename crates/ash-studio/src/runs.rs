//! What waits, runs and has run, for the page of the same name. Other than all the rest, it changes while the
//! backend runs.

use crate::known::action_id;
use ash::UtcDateTime;
use ash::describe;
use serde::Serialize;

/// `web/src/lib/runs.ts` is the contract with the page.
#[derive(Debug, Serialize)]
pub(crate) struct Report {
    /// `none`, `works` or `failed`.
    queue: &'static str,
    runs: Vec<Runs>,
}
#[derive(Debug, Serialize)]
struct Runs {
    action: String,
    trigger: Option<String>,
    next: Option<String>,
    last: Option<String>,
    worked: Option<bool>,
    error: Option<String>,
    waiting: usize,
    running: usize,
    failed: usize,
}

/// It can ask a database, so it blocks.
pub(crate) fn report() -> Report {
    match describe::runs() {
        None => Report { queue: "none", runs: vec![] },
        Some(Ok(all)) => Report { queue: "works", runs: all.into_iter().map(runs).collect() },
        // Why it does not work is for the log, and not for a page.
        Some(Err(_)) => Report { queue: "failed", runs: vec![] },
    }
}
fn runs(of: describe::Runs) -> Runs {
    let time = |time: UtcDateTime| time.to_string();
    Runs {
        action: action_id(of.resource, of.action),
        trigger: of.trigger.map(|name| name.to_string()),
        next: of.next.map(time),
        last: of.last.map(time),
        worked: of.worked,
        error: of.error,
        waiting: of.waiting,
        running: of.running,
        failed: of.failed,
    }
}
