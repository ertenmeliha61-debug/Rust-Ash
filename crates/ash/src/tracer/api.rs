//! Emitting of spans (`Ash.Tracer`).

use super::*;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

/// Runs a function inside of a span of every tracer that accepts the type. The name and metadata
/// are only computed when there is one. A panic is reported with [`Tracer::set_error`].
pub fn span<T>(
    tracers: &[TracerRef],
    type_: SpanType,
    name: impl FnOnce() -> String,
    metadata: impl FnOnce() -> Map,
    f: impl FnOnce() -> T,
) -> T {
    let accepting: Vec<&TracerRef> = tracers.iter().filter(|t| t.trace_type(&type_)).collect();
    if accepting.is_empty() {
        return f();
    }
    let name = name();
    let metadata = metadata();
    accepting.iter().for_each(|tracer| tracer.start_span(&type_, &name));
    accepting.iter().for_each(|tracer| tracer.set_metadata(&type_, &metadata));
    let result = catch_unwind(AssertUnwindSafe(f));
    if let Err(panic) = &result {
        let error = AshError::unknown(panic_message(&**panic));
        accepting.iter().for_each(|tracer| tracer.set_error(&error));
    }
    accepting.iter().for_each(|tracer| tracer.stop_span());
    result.unwrap_or_else(|panic| resume_unwind(panic))
}

/// [`span`] for fallible functions: an error is reported with [`Tracer::set_handled_error`].
pub fn try_span<T>(
    tracers: &[TracerRef],
    type_: SpanType,
    name: impl FnOnce() -> String,
    metadata: impl FnOnce() -> Map,
    f: impl FnOnce() -> crate::Result<T>,
) -> crate::Result<T> {
    let reported = type_.clone();
    span(tracers, type_, name, metadata, || {
        let result = f();
        if let Err(error) = &result {
            tracers
                .iter()
                .filter(|tracer| tracer.trace_type(&reported))
                .for_each(|tracer| tracer.set_handled_error(error));
        }
        result
    })
}

/// Starts a span on every tracer, whatever types they accept. Prefer [`span`], which also stops it.
pub fn start_span(tracers: &[TracerRef], type_: &SpanType, name: &str) {
    tracers.iter().for_each(|tracer| tracer.start_span(type_, name));
}
/// Finishes the active span of every tracer.
pub fn stop_span(tracers: &[TracerRef]) {
    tracers.iter().for_each(|tracer| tracer.stop_span());
}
/// Adds metadata to the active span of the tracers that accept the type. The metadata is only
/// computed when there is one.
pub fn set_metadata(tracers: &[TracerRef], type_: &SpanType, metadata: impl FnOnce() -> Map) {
    let mut accepting = tracers.iter().filter(|t| t.trace_type(type_)).peekable();
    if accepting.peek().is_some() {
        let metadata = metadata();
        accepting.for_each(|tracer| tracer.set_metadata(type_, &metadata));
    }
}
/// Reports a crash to the active span of every tracer.
pub fn set_error(tracers: &[TracerRef], error: &AshError) {
    tracers.iter().for_each(|tracer| tracer.set_error(error));
}
/// Reports an error that is returned to the caller to every tracer.
pub fn set_handled_error(tracers: &[TracerRef], error: &AshError) {
    tracers.iter().for_each(|tracer| tracer.set_handled_error(error));
}

/// The tracers given in options combined with the configured ones.
pub fn all_tracers(given: &[TracerRef]) -> Vec<TracerRef> {
    let mut tracers = given.to_vec();
    for tracer in &crate::config::get().tracer {
        if !tracers.contains(tracer) {
            tracers.push(tracer.clone());
        }
    }
    tracers
}

/// The message a thread panicked with.
pub(crate) fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panicked".into())
}
