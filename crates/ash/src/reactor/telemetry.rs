use super::{Arguments, Context, Event, Middleware, ReactorError, Step, StepError};
use crate::tracer::telemetry::execute;
use crate::{AshError, Atom, Map, Value, map};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Middleware that sends telemetry events (`Reactor.Middleware.Telemetry`): `start` and `stop` of
/// `reactor.run`, and of `reactor.step.run`, `reactor.step.guard`, `reactor.step.process`,
/// `reactor.step.compensate` and `reactor.step.undo`.
///
/// ```
/// use ash::prelude::*;
/// use ash::tracer::telemetry;
///
/// reactor! {
///     Greet;
///     middlewares { middleware ash::reactor::Telemetry }
///     input :name
///     step :greet { argument :name, input(:name)  run |arguments| Ok(arguments["name"].clone()) }
/// }
///
/// telemetry::attach("steps", &["reactor", "step", "run", "stop"], false, |_, measurements, metadata| {
///     println!("{} took {} ns", metadata["step"], measurements["duration"]);
/// });
/// # fn main() -> ash::Result<()> {
/// Greet::run(map! { name: "Ada" }, ())?;
/// # Ok(())
/// # }
/// ```
///
/// Times are nanoseconds: `system_time`, and the `duration` of `stop` events. The metadata has the
/// `run_id`, the name of the `step`, and its `arguments` when it starts. When something stops there
/// is the `status` with the `result`: `ok`, `error`, `halt` or `retry`. Errors are an [`AshError`] in a
/// [`Value::Opaque`]; the ones of the whole reactor are in `errors`. The entries of the
/// `telemetry_metadata` key of the context are added to all events.
#[derive(Clone, Copy, Debug, Default)]
pub struct Telemetry;

/// What all events of a run have in common.
struct Run {
    started: Instant,
    metadata: Map,
}
type Key = (u64, &'static str, String);
thread_local! {
    /// When the things started that this thread is doing.
    static STARTED: RefCell<HashMap<Key, Instant>> = RefCell::default();
}

fn system_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos() as u64)
}
fn stopped(started: Option<Instant>) -> Map {
    let duration = started.map_or(0, |started| started.elapsed().as_nanos() as u64);
    map! { system_time: system_time(), duration: duration }
}
fn opaque(error: &StepError) -> Value {
    Value::opaque(AshError::from(error.clone()))
}

impl Telemetry {
    fn stop_run(&self, context: &Context, status: &str, more: Map) {
        let Some(run) = context.data::<Run>() else { return };
        let metadata = run.metadata.clone().with("status", Atom::new(status)).merge(more);
        execute(&["reactor", "run", "stop"], stopped(Some(run.started)), metadata);
    }
}
impl Middleware<Value> for Telemetry {
    fn init(&self, context: Context) -> Result<Context, StepError> {
        let given = context.get("telemetry_metadata").and_then(Value::as_map).cloned();
        let metadata = given.unwrap_or_default().with("run_id", context.run_id);
        let measurements = map! { system_time: system_time() };
        execute(&["reactor", "run", "start"], measurements, metadata.clone());
        Ok(context.with_data(Run { started: Instant::now(), metadata }))
    }
    fn complete(&self, result: Value, context: &Context) -> Result<Value, StepError> {
        self.stop_run(context, "ok", map! { result: result.clone() });
        Ok(result)
    }
    fn halt(&self, context: Context) -> Result<Context, StepError> {
        self.stop_run(&context, "halt", Map::new());
        Ok(context)
    }
    fn error(&self, error: &ReactorError, context: &Context) -> Option<ReactorError> {
        let errors = Value::opaque(AshError::from(error.clone()));
        self.stop_run(context, "error", map! { errors: errors });
        None
    }
    fn event(&self, event: &Event<'_, Value>, step: &Step<Value>, context: &Context) {
        let Some(run) = context.data::<Run>() else { return };
        let metadata = || run.metadata.clone().with("step", step.name.inspect());
        let key = |kind| (context.run_id, kind, step.name.inspect());
        let start = |kind: &'static str, more: Map| {
            STARTED.with_borrow_mut(|started| started.insert(key(kind), Instant::now()));
            let measurements = map! { system_time: system_time() };
            execute(&["reactor", "step", kind, "start"], measurements, metadata().merge(more));
        };
        let stop = |kind: &'static str, more: Map| {
            // An undo that is tried again starts only once
            let started = STARTED.with_borrow_mut(|started| started.remove(&key(kind)));
            execute(&["reactor", "step", kind, "stop"], stopped(started), metadata().merge(more));
        };
        let done = |kind: &'static str, status: &str, result: Option<Value>| {
            stop(kind, map! { status: Atom::new(status), result: result.unwrap_or_default() });
        };
        let arguments = |arguments: &Arguments<Value>| map! { arguments: arguments.to_value() };
        match event {
            Event::ThreadStart => start("process", Map::new()),
            Event::ThreadStop => stop("process", Map::new()),
            Event::GuardStart { arguments: given } => start("guard", arguments(given)),
            Event::GuardPass => done("guard", "ok", None),
            Event::GuardFail { result } => {
                done("guard", "error", result.as_ref().err().map(|error| opaque(error)))
            }
            Event::RunStart { arguments: given } => start("run", arguments(given)),
            Event::RunComplete { value } => done("run", "ok", Some((*value).clone())),
            Event::RunError { error } => done("run", "error", Some(opaque(error))),
            Event::RunHalt { value } => done("run", "halt", value.cloned()),
            Event::RunRetry { reason } => done("run", "retry", reason.map(opaque)),
            Event::CompensateStart { reason } => {
                start("compensate", map! { result: opaque(reason) })
            }
            Event::CompensateComplete => done("compensate", "ok", None),
            Event::CompensateContinue { value } => done("compensate", "ok", Some((*value).clone())),
            Event::CompensateRetry { reason } => done("compensate", "retry", reason.map(opaque)),
            Event::CompensateError { error } => done("compensate", "error", Some(opaque(error))),
            Event::UndoStart { .. } => start("undo", Map::new()),
            Event::UndoComplete => done("undo", "ok", None),
            Event::UndoRetry { reason } => done("undo", "retry", reason.map(opaque)),
            Event::UndoError { error } => done("undo", "error", error.map(opaque)),
            _ => {}
        }
    }
}
