//! A tracer that collects spans in memory (`Ash.Tracer.Simple`).
//!
//! ```
//! use ash::tracer::{self, SpanType, TracerRef, simple::{Simple, gather_spans}};
//!
//! let tracers = [TracerRef::new(Simple)];
//! let name = || "import".to_string();
//! tracer::span(&tracers, SpanType::Custom("custom".into()), name, ash::Map::new, || ());
//! assert_eq!(gather_spans()[0].name, "import");
//! ```

use super::{SpanType, Tracer};
use crate::{AshError, Map, Value};
use parking_lot::Mutex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A span collected by [`Simple`].
#[derive(Clone, Debug)]
pub struct Span {
    pub type_: SpanType,
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub start: Instant,
    pub duration: Duration,
    pub metadata: Map,
    /// The error the span crashed with.
    pub error: Option<AshError>,
    /// An error that was returned to the caller.
    pub handled_error: Option<AshError>,
    /// The nested spans.
    pub spans: Vec<Span>,
}

type Collector = Arc<Mutex<Vec<Span>>>;

/// Where the spans of a thread go.
#[derive(Clone)]
struct SpanContext {
    collector: Collector,
    parent_id: Option<String>,
}

thread_local! {
    static COLLECTOR: Collector = Collector::default();
    static ACTIVE: RefCell<Vec<Span>> = const { RefCell::new(vec![]) };
    static CONTEXT: RefCell<Option<SpanContext>> = const { RefCell::new(None) };
}

/// Collects the spans of an action for the thread that runs it. Get them with [`gather_spans`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Simple;

impl Simple {
    fn context() -> SpanContext {
        CONTEXT.with_borrow(|context| {
            context.clone().unwrap_or_else(|| SpanContext {
                collector: COLLECTOR.with(Clone::clone),
                parent_id: None,
            })
        })
    }
    fn with_active(f: impl FnOnce(&mut Span)) {
        ACTIVE.with_borrow_mut(|active| active.last_mut().map(f));
    }
}
impl Tracer for Simple {
    fn start_span(&self, type_: &SpanType, name: &str) {
        let context = Simple::context();
        let id = crate::uuid::generate();
        let parent_id = ACTIVE
            .with_borrow(|active| active.last().map(|span| span.id.clone()))
            .or_else(|| context.parent_id.clone());
        if context.parent_id.is_none() {
            let context = SpanContext { parent_id: Some(id.clone()), ..context };
            CONTEXT.set(Some(context));
        }
        let span = Span {
            type_: type_.clone(),
            id,
            parent_id,
            name: name.to_owned(),
            start: Instant::now(),
            duration: Duration::ZERO,
            metadata: Map::new(),
            error: None,
            handled_error: None,
            spans: vec![],
        };
        ACTIVE.with_borrow_mut(|active| active.push(span));
    }
    fn stop_span(&self) {
        let Some(mut span) = ACTIVE.with_borrow_mut(Vec::pop) else {
            return;
        };
        span.duration = span.start.elapsed();
        let context = Simple::context();
        if context.parent_id.as_ref() == Some(&span.id) {
            CONTEXT.set(Some(SpanContext { parent_id: None, ..context.clone() }));
        }
        context.collector.lock().push(span);
    }
    fn get_span_context(&self) -> Value {
        Value::opaque(Simple::context())
    }
    fn set_span_context(&self, context: Value) {
        if let Value::Opaque(opaque) = &context
            && let Some(context) = opaque.downcast_ref::<SpanContext>()
        {
            CONTEXT.set(Some(context.clone()));
        }
    }
    fn set_error(&self, error: &AshError) {
        Simple::with_active(|span| span.error = Some(error.clone()));
    }
    fn set_handled_error(&self, error: &AshError) {
        Simple::with_active(|span| span.handled_error = Some(error.clone()));
    }
    fn set_metadata(&self, _type: &SpanType, metadata: &Map) {
        Simple::with_active(|span| {
            span.metadata = std::mem::take(&mut span.metadata).merge(metadata.clone())
        });
    }
}

/// Takes the finished spans that were started by this thread, or by threads that continue its
/// spans. Nested spans are found in their parent; spans with an unknown parent come last.
pub fn gather_spans() -> Vec<Span> {
    let spans = COLLECTOR.with(|collector| std::mem::take(&mut *collector.lock()));
    nest(spans)
}

/// Spans finish after their children, so the spans arrive children first.
fn nest(spans: Vec<Span>) -> Vec<Span> {
    let known: std::collections::HashSet<String> = spans.iter().map(|s| s.id.clone()).collect();
    let mut children: HashMap<String, Vec<Span>> = HashMap::new();
    let (mut roots, mut unparented) = (vec![], vec![]);
    for span in spans {
        match &span.parent_id {
            None => roots.push(span),
            Some(parent) if known.contains(parent) => {
                children.entry(parent.clone()).or_default().push(span)
            }
            Some(_) => unparented.push(span),
        }
    }
    fn attach(mut span: Span, children: &mut HashMap<String, Vec<Span>>) -> Span {
        let own = children.remove(&span.id).unwrap_or_default();
        span.spans = own.into_iter().map(|child| attach(child, children)).collect();
        span
    }
    roots.into_iter().chain(unparented).map(|span| attach(span, &mut children)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracer::{TracerRef, span, try_span};

    fn traced<T>(name: &str, f: impl FnOnce() -> T) -> T {
        let type_ = SpanType::Custom(crate::Atom::new("custom"));
        span(&[TracerRef::new(Simple)], type_, || name.into(), || Map::new().with("n", name), f)
    }

    #[test]
    fn nests_spans_across_threads() {
        traced("outer", || {
            traced("first", || ());
            let tracer = Simple;
            // Values with an opaque context are `Send`, like they are for `process::capture`.
            let context = tracer.get_span_context();
            std::thread::spawn(move || {
                tracer.set_span_context(context);
                traced("second", || traced("deep", || ()));
            })
            .join()
            .unwrap();
        });
        traced("last", || ());
        let spans = gather_spans();
        let names: Vec<&str> = spans.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["outer", "last"]);
        let nested: Vec<&str> = spans[0].spans.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(nested, ["first", "second"]);
        assert_eq!(spans[0].spans[1].spans[0].name, "deep");
        assert_eq!(spans[0].metadata, Map::new().with("n", "outer"));
        assert!(gather_spans().is_empty());
    }

    #[test]
    fn records_errors() {
        let failing = || traced("panics", || -> () { panic!("oh no") });
        assert!(std::panic::catch_unwind(failing).is_err());
        let tracers = [TracerRef::new(Simple)];
        let type_ = SpanType::Action;
        let result: crate::Result<()> =
            try_span(&tracers, type_, || "fails".into(), Map::new, || Err("bad".into()));
        assert!(result.is_err());
        let spans = gather_spans();
        assert_eq!(spans[0].error.as_ref().unwrap().get_message(), Some("oh no"));
        assert_eq!(spans[1].handled_error.as_ref().unwrap().get_message(), Some("bad"));
    }
}
