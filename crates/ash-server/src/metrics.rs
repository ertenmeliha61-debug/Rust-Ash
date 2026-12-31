//! Numbers about requests, actions and jobs, as Prometheus reads them.

use crate::{Shared, refuse};
use ash::config::{LogLevel, log};
use ash::tracer::{SpanType, Tracer, TracerRef};
use ash::{AshError, Map, Value};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

/// Upper ends in seconds.
const BUCKETS: [f64; 12] = [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0];

#[derive(Clone, Default)]
struct Histogram {
    /// One for each bucket, without the ones that are in smaller buckets.
    counts: [u64; BUCKETS.len()],
    count: u64,
    sum: f64,
}
impl Histogram {
    fn add(&mut self, time: Duration) {
        let seconds = time.as_secs_f64();
        if let Some(bucket) = BUCKETS.iter().position(|end| seconds <= *end) {
            self.counts[bucket] += 1;
        }
        self.count += 1;
        self.sum += seconds;
    }
    fn write(&self, text: &mut String, name: &str, labels: &str) {
        let mut below = 0;
        for (end, count) in BUCKETS.iter().zip(self.counts) {
            below += count;
            let _ = writeln!(text, "{name}_bucket{{{labels},le=\"{end}\"}} {below}");
        }
        let _ = writeln!(text, "{name}_bucket{{{labels},le=\"+Inf\"}} {}", self.count);
        let _ = writeln!(text, "{name}_sum{{{labels}}} {}", self.sum);
        let _ = writeln!(text, "{name}_count{{{labels}}} {}", self.count);
    }
}

pub(crate) struct Metrics {
    /// By the labels of method, route and status.
    requests: Mutex<BTreeMap<String, u64>>,
    times: Mutex<BTreeMap<String, Histogram>>,
}
/// By the labels of resource, action and ok. Of the process, because actions do not know which server they are for.
static ACTIONS: Mutex<BTreeMap<String, Histogram>> = Mutex::new(BTreeMap::new());

impl Metrics {
    pub fn new() -> Metrics {
        static WATCH: Once = Once::new();
        WATCH.call_once(|| {
            ash::config::update(|config| config.tracer.push(TracerRef::new(Actions)));
        });
        Metrics { requests: Mutex::default(), times: Mutex::default() }
    }
    /// Paths without a route are counted together. Otherwise anybody could make up any number of them.
    pub fn add(&self, method: &Method, route: Option<&str>, status: StatusCode, time: Duration) {
        const METHODS: [Method; 7] = [
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ];
        let method = if METHODS.contains(method) { method.as_str() } else { "other" };
        let place = labels(&[("method", method), ("route", route.unwrap_or("unknown"))]);
        *self
            .requests
            .lock()
            .entry(format!("{place},status=\"{}\"", status.as_u16()))
            .or_default() += 1;
        self.times.lock().entry(place).or_default().add(time);
    }
    fn write(&self) -> String {
        let mut text = String::new();
        begin(&mut text, "http_requests_total", "counter", "Answered requests");
        for (labels, count) in &*self.requests.lock() {
            let _ = writeln!(text, "http_requests_total{{{labels}}} {count}");
        }
        let help = "Seconds until the answer began";
        write_histograms(&mut text, "http_request_duration_seconds", help, &self.times);
        write_histograms(
            &mut text,
            "ash_action_duration_seconds",
            "Seconds of an action",
            &ACTIONS,
        );
        text
    }
}
fn begin(text: &mut String, name: &str, kind: &str, help: &str) {
    let _ = writeln!(text, "# HELP {name} {help}\n# TYPE {name} {kind}");
}
fn write_histograms(
    text: &mut String,
    name: &str,
    help: &str,
    histograms: &Mutex<BTreeMap<String, Histogram>>,
) {
    begin(text, name, "histogram", help);
    for (labels, histogram) in &*histograms.lock() {
        histogram.write(text, name, labels);
    }
}
fn labels(labels: &[(&str, &str)]) -> String {
    let escape =
        |value: &str| value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    let labels = labels.iter().map(|(name, value)| format!("{name}=\"{}\"", escape(value)));
    labels.collect::<Vec<_>>().join(",")
}

/// The jobs of each action. Asks a database, so it blocks.
fn write_jobs(text: &mut String) {
    let runs = match ash::describe::runs() {
        None => return,
        Some(Ok(runs)) => runs,
        Some(Err(error)) => {
            log(LogLevel::Error, &format!("the metrics are without jobs: {error}"));
            return;
        }
    };
    begin(text, "ash_jobs", "gauge", "Jobs by their state");
    for run in runs {
        let resource = run.resource.name().to_string();
        let trigger = run.trigger.map(|trigger| trigger.to_string()).unwrap_or_default();
        let states = [("waiting", run.waiting), ("running", run.running), ("failed", run.failed)];
        for (state, count) in states {
            let labels = labels(&[
                ("resource", &resource),
                ("action", run.action.as_str()),
                ("trigger", &trigger),
                ("state", state),
            ]);
            let _ = writeln!(text, "ash_jobs{{{labels}}} {count}");
        }
    }
}

pub(crate) fn route(shared: Arc<Shared>) -> MethodRouter {
    get(move |headers| show(shared, headers))
}
async fn show(shared: Arc<Shared>, headers: HeaderMap) -> Response {
    let hash = |text: &[u8]| Sha256::digest(text);
    if let Some(token) = &shared.options.metrics_token {
        let given = headers.get(AUTHORIZATION).map(|value| value.as_bytes()).unwrap_or_default();
        // The time that this takes says nothing about the token.
        if hash(given) != hash(format!("Bearer {token}").as_bytes()) {
            return refuse(StatusCode::UNAUTHORIZED, "unauthenticated", "sign in first");
        }
    }
    let mut text = shared.metrics.as_ref().map(Metrics::write).unwrap_or_default();
    let jobs = tokio::task::spawn_blocking(|| {
        let mut text = String::new();
        write_jobs(&mut text);
        text
    });
    text.push_str(&jobs.await.unwrap_or_default());
    ([(CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], text).into_response()
}

/// Measures all actions of the process.
struct Actions;
struct Open {
    begin: Instant,
    /// Its labels.
    action: String,
    ok: bool,
}
thread_local! {
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(vec![]) };
}
fn fail() {
    OPEN.with_borrow_mut(|open| {
        if let Some(open) = open.last_mut() {
            open.ok = false;
        }
    });
}
impl Tracer for Actions {
    fn start_span(&self, _: &SpanType, _: &str) {
        let open = Open { begin: Instant::now(), action: String::new(), ok: true };
        OPEN.with_borrow_mut(|all| all.push(open));
    }
    fn set_metadata(&self, _: &SpanType, metadata: &Map) {
        let text = |name: &str| match metadata.get_name(name) {
            Some(Value::Nil) | None => String::new(),
            Some(value) => match value.as_resource() {
                Some(resource) => resource.name().to_string(),
                None => value.to_string(),
            },
        };
        let labels = labels(&[("resource", &text("resource")), ("action", &text("action"))]);
        OPEN.with_borrow_mut(|open| {
            if let Some(open) = open.last_mut() {
                open.action = labels;
            }
        });
    }
    fn stop_span(&self) {
        let closed = OPEN.with_borrow_mut(|all| {
            let closed = all.pop()?;
            // A single update can run as one of many, with a span of its own.
            let is_same = all.last().is_some_and(|around| around.action == closed.action);
            (!is_same).then_some(closed)
        });
        if let Some(Open { begin, action, ok }) = closed {
            let labels = format!("{action},ok=\"{ok}\"");
            ACTIONS.lock().entry(labels).or_default().add(begin.elapsed());
        }
    }
    fn get_span_context(&self) -> Value {
        Value::Nil
    }
    fn set_span_context(&self, _: Value) {}
    fn set_error(&self, _: &AshError) {
        fail();
    }
    fn set_handled_error(&self, _: &AshError) {
        fail();
    }
    fn trace_type(&self, type_: &SpanType) -> bool {
        use SpanType::*;
        matches!(type_, Action | BulkCreate | BulkUpdate | BulkDestroy)
    }
}
