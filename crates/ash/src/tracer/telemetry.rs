//! Telemetry events (`:telemetry`): named events with measurements and metadata.

use crate::Map;
use crate::config::{LogLevel, log};
use parking_lot::RwLock;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

type HandlerFn = Arc<dyn Fn(&[String], &Map, &Map) + Send + Sync>;

struct Handler {
    id: String,
    event: Vec<String>,
    prefix: bool,
    run: HandlerFn,
}
impl Handler {
    /// Whether the handler wants the event made of the segments of `event` and then `suffix`.
    fn handles(&self, event: &[&str], suffix: &str) -> bool {
        let length = event.len() + usize::from(!suffix.is_empty());
        let length_matches =
            if self.prefix { self.event.len() <= length } else { self.event.len() == length };
        length_matches
            && event
                .iter()
                .copied()
                .chain(std::iter::once(suffix))
                .zip(&self.event)
                .all(|(given, wanted)| given == wanted)
    }
}

static HANDLERS: RwLock<Vec<Handler>> = RwLock::new(Vec::new());
/// Lets events without any handler return without taking the lock.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Attaches a handler to an event, such as `["ash", "blog", "create", "stop"]`, or to every event
/// that starts with a prefix when `prefix` is set. Returns whether `id` was free.
///
/// A handler that panics is detached.
pub fn attach(
    id: &str,
    event: &[&str],
    prefix: bool,
    handler: impl Fn(&[String], &Map, &Map) + Send + Sync + 'static,
) -> bool {
    let mut handlers = HANDLERS.write();
    if handlers.iter().any(|h| h.id == id) {
        return false;
    }
    handlers.push(Handler {
        id: id.to_owned(),
        event: event.iter().map(|s| s.to_string()).collect(),
        prefix,
        run: Arc::new(handler),
    });
    COUNT.store(handlers.len(), Ordering::Release);
    true
}
pub fn detach(id: &str) {
    let mut handlers = HANDLERS.write();
    handlers.retain(|h| h.id != id);
    COUNT.store(handlers.len(), Ordering::Release);
}

fn handlers_for(event: &[&str], suffix: &str) -> Vec<(String, HandlerFn)> {
    if COUNT.load(Ordering::Acquire) == 0 {
        return vec![];
    }
    let handlers = HANDLERS.read();
    let wanted = handlers.iter().filter(|h| h.handles(event, suffix));
    wanted.map(|h| (h.id.clone(), h.run.clone())).collect()
}

/// Calls the handlers of an event with its measurements and metadata.
pub fn execute(event: &[&str], measurements: Map, metadata: Map) {
    let handlers = handlers_for(event, "");
    if !handlers.is_empty() {
        let event: Vec<String> = event.iter().map(|s| s.to_string()).collect();
        run_handlers(handlers, &event, &measurements, &metadata);
    }
}
fn run_handlers(
    handlers: Vec<(String, HandlerFn)>,
    event: &[String],
    measurements: &Map,
    metadata: &Map,
) {
    for (id, run) in handlers {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| run(event, measurements, metadata))) {
            detach(&id);
            log(
                LogLevel::Error,
                &format!(
                    "Handler {id:?} has failed and has been detached. {}",
                    super::panic_message(&*panic)
                ),
            );
        }
    }
}

fn system_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// Emits `start` and `stop` events around a function, with the duration in nanoseconds
/// (`Ash.Tracer.telemetry_span/3`). The metadata is only computed when there is a handler.
pub fn span<T>(event: &[&str], metadata: impl FnOnce() -> Map, f: impl FnOnce() -> T) -> T {
    let start_handlers = handlers_for(event, "start");
    if start_handlers.is_empty() && handlers_for(event, "stop").is_empty() {
        return f();
    }
    let metadata = metadata();
    let start = Instant::now();
    let name: Vec<String> = event.iter().chain(&["start"]).map(|s| s.to_string()).collect();
    run_handlers(start_handlers, &name, &Map::new().with("system_time", system_time()), &metadata);
    let result = catch_unwind(AssertUnwindSafe(f));
    let measurements = Map::new()
        .with("system_time", system_time())
        .with("duration", start.elapsed().as_nanos() as u64);
    execute(&[event, &["stop"]].concat(), measurements, metadata);
    result.unwrap_or_else(|panic| resume_unwind(panic))
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    fn recorder() -> (Arc<Mutex<Vec<(String, Map, Map)>>>, HandlerFn) {
        let events: Arc<Mutex<Vec<(String, Map, Map)>>> = Arc::default();
        let sink = events.clone();
        let handler: HandlerFn = Arc::new(move |event, measurements, metadata| {
            sink.lock().push((event.join("."), measurements.clone(), metadata.clone()))
        });
        (events, handler)
    }

    #[test]
    fn spans_emit_start_and_stop() {
        let (events, handler) = recorder();
        assert!(attach("telemetry_spans", &["telemetry_test", "a"], true, move |e, m, d| handler(
            e, m, d
        )));
        assert!(!attach("telemetry_spans", &["telemetry_test"], true, |_, _, _| {}));
        let result = span(&["telemetry_test", "a"], || Map::new().with("n", 1), || 5);
        assert_eq!(result, 5);
        execute(&["telemetry_test", "b"], Map::new(), Map::new());
        detach("telemetry_spans");
        execute(&["telemetry_test", "a"], Map::new(), Map::new());

        let events = events.lock();
        let names: Vec<&str> = events.iter().map(|(name, _, _)| name.as_str()).collect();
        assert_eq!(names, ["telemetry_test.a.start", "telemetry_test.a.stop"]);
        assert!(events[0].1.has_name("system_time") && !events[0].1.has_name("duration"));
        assert!(events[1].1.has_name("duration"));
        assert_eq!(events[1].2, Map::new().with("n", 1));
    }

    #[test]
    fn exact_handlers_ignore_longer_events() {
        let (events, handler) = recorder();
        attach("telemetry_exact", &["telemetry_exact", "stop"], false, move |e, m, d| {
            handler(e, m, d)
        });
        span(&["telemetry_exact"], Map::new, || ());
        execute(&["telemetry_exact", "stop", "more"], Map::new(), Map::new());
        detach("telemetry_exact");
        assert_eq!(events.lock().len(), 1);
    }

    #[test]
    fn stop_is_emitted_for_panics_and_failing_handlers_are_detached() {
        let (events, handler) = recorder();
        attach("telemetry_panic", &["telemetry_panic", "stop"], false, move |e, m, d| {
            handler(e, m, d);
            panic!("handler failed");
        });
        let run = || span(&["telemetry_panic"], Map::new, || panic!("oh no"));
        assert!(catch_unwind(run).is_err());
        assert_eq!(events.lock().len(), 1);
        span(&["telemetry_panic"], Map::new, || ());
        assert_eq!(events.lock().len(), 1);
    }
}
