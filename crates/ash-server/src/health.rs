//! Whether the server works, for load balancers and the like.

use ash::Result;
use ash::config::{LogLevel, log};
use axum::Json;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::task::spawn_blocking;
use tokio::time::timeout_at;

type CheckFn = Arc<dyn Fn() -> Result<()> + Send + Sync>;
#[derive(Clone)]
pub(crate) struct Check {
    name: String,
    run: CheckFn,
    /// One that hangs is not started again.
    is_running: Arc<AtomicBool>,
}
impl Check {
    pub fn new(
        name: impl Into<String>,
        run: impl Fn() -> Result<()> + Send + Sync + 'static,
    ) -> Check {
        Check { name: name.into(), run: Arc::new(run), is_running: Arc::default() }
    }
    fn run(&self) -> Result<()> {
        struct Running<'a>(&'a AtomicBool);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _running = Running(&self.is_running);
        (self.run)()
    }
}
/// How long all checks have together.
const TIME: Duration = Duration::from_secs(5);

/// The checks that work, or do not, and when they were asked.
type Results = (Instant, Vec<(String, bool)>);
pub(crate) struct Health {
    checks: Vec<Check>,
    keep: Duration,
    last: tokio::sync::Mutex<Option<Results>>,
    is_stopping: AtomicBool,
}
impl Health {
    pub fn new(checks: Vec<Check>, keep: Duration) -> Health {
        Health { checks, keep, last: Default::default(), is_stopping: AtomicBool::new(false) }
    }
    pub fn stop(&self) {
        self.is_stopping.store(true, Ordering::Release);
    }
    pub fn live() -> Response {
        answer(StatusCode::OK, json!({"status": "ok"}))
    }
    pub async fn ready(&self) -> Response {
        if self.is_stopping.load(Ordering::Acquire) {
            return answer(StatusCode::SERVICE_UNAVAILABLE, json!({"status": "stopping"}));
        }
        let results = self.results().await;
        let word = |works: bool| if works { "ok" } else { "failed" };
        let works = results.iter().all(|(_, works)| *works);
        let checks: Map<String, Value> =
            results.into_iter().map(|(name, works)| (name, word(works).into())).collect();
        let status = if works { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
        answer(status, json!({"status": word(works), "checks": checks}))
    }
    /// Everybody who asks in the meantime waits for the same results.
    async fn results(&self) -> Vec<(String, bool)> {
        let mut last = self.last.lock().await;
        if let Some((asked, results)) = &*last
            && asked.elapsed() < self.keep
        {
            return results.clone();
        }
        let until = tokio::time::Instant::now() + TIME;
        let running: Vec<_> = self.checks.iter().map(start).collect();
        let mut results = vec![];
        for (check, running) in self.checks.iter().zip(running) {
            let problem = match running {
                None => Some("it still runs since the last time".to_owned()),
                Some(running) => match timeout_at(until, running).await {
                    Ok(Ok(Ok(()))) => None,
                    Ok(Ok(Err(error))) => Some(error.to_string()),
                    Ok(Err(_)) => Some("it panicked".to_owned()),
                    Err(_) => Some(format!("it takes longer than {TIME:?}")),
                },
            };
            if let Some(problem) = &problem {
                log(LogLevel::Error, &format!("the check `{}` failed: {problem}", check.name));
            }
            results.push((check.name.clone(), problem.is_none()));
        }
        *last = Some((Instant::now(), results.clone()));
        results
    }
}
fn start(check: &Check) -> Option<tokio::task::JoinHandle<Result<()>>> {
    if check.is_running.swap(true, Ordering::AcqRel) {
        return None;
    }
    let check = check.clone();
    Some(spawn_blocking(move || check.run()))
}
fn answer(status: StatusCode, body: Value) -> Response {
    (status, [(CACHE_CONTROL, "no-store")], Json(body)).into_response()
}
