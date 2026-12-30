//! Tracing of actions.

mod api;
pub mod simple;
pub mod telemetry;

pub use api::*;

use crate::{AshError, Atom, Map, Value};
use std::fmt;
use std::sync::Arc;

/// What a span covers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanType {
    Action,
    /// `run_checks`, `authorize_related`, `runtime_check`
    Authorization(Atom),
    BulkCreate,
    BulkUpdate,
    BulkDestroy,
    BulkBatch,
    Changeset,
    Query,
    Calculate,
    RequestStep,
    Change,
    Validation,
    Preparation,
    Notifier,
    BeforeTransaction,
    BeforeAction,
    AfterTransaction,
    AfterAction,
    Custom(Atom),
}

/// Receives spans. Add tracers with the `tracer` option, or globally in the configuration.
#[allow(unused_variables)]
pub trait Tracer: Send + Sync + 'static {
    fn start_span(&self, type_: &SpanType, name: &str);
    fn stop_span(&self);
    /// A handle for the current span, to continue it in another thread.
    fn get_span_context(&self) -> Value;
    fn set_span_context(&self, context: Value);
    fn set_error(&self, error: &AshError) {}
    /// Called for errors that are returned to the caller, not only crashes.
    fn set_handled_error(&self, error: &AshError) {}
    fn trace_type(&self, type_: &SpanType) -> bool {
        true
    }
    fn set_metadata(&self, type_: &SpanType, metadata: &Map) {}
    /// Identifies the type of the tracer. Tracers without fields are the same when their names are.
    fn name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
}

/// A shared tracer.
#[derive(Clone)]
pub struct TracerRef(pub Arc<dyn Tracer>);
impl TracerRef {
    pub fn new(tracer: impl Tracer) -> Self {
        TracerRef(Arc::new(tracer))
    }
}
/// Whether it is the same tracer: a span is only reported once to a tracer that is configured as well
/// as given in the options.
impl PartialEq for TracerRef {
    fn eq(&self, other: &Self) -> bool {
        let is_unit = |tracer: &TracerRef| size_of_val(&*tracer.0) == 0;
        Arc::ptr_eq(&self.0, &other.0)
            || is_unit(self) && is_unit(other) && self.0.name() == other.0.name()
    }
}
impl std::ops::Deref for TracerRef {
    type Target = dyn Tracer;
    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}
impl fmt::Debug for TracerRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("#Tracer<>")
    }
}
