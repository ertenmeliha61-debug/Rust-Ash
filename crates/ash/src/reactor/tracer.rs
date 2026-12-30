use super::{Context, Middleware};
use crate::Value;
use crate::tracer::all_tracers;

/// Carries the state of a thread, including the current spans of tracers, into the threads that run
/// steps (`Ash.Reactor.Tracer`). Reactors made with [`super::builder`] have this middleware.
#[derive(Clone, Copy, Debug, Default)]
pub struct TraceThreads;
impl Middleware<Value> for TraceThreads {
    fn thread_context(&self, context: &Context) -> Option<Box<dyn FnOnce() + Send>> {
        let given = context.data::<crate::Context>().map(|context| context.tracer.as_slice());
        Some(Box::new(crate::process::capture(&all_tracers(given.unwrap_or_default()))))
    }
}
