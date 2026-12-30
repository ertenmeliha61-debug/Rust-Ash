//! Helpers for testing which signals are emitted, and for testing listeners (`Ash.Signals.Test`).
//!
//! ```
//! use ash::prelude::*;
//! use ash::signals::testing::{ReactOpts, assert_emits, react_to_signal};
//!
//! signals! {
//!     pub BlogSignals { signal :post_created { argument :post_id, :uuid  argument :title, :string } }
//! }
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
//! #     actions { defaults [create: :*] }
//! #     signals_out { emit :create, BlogSignals, :post_created, fields: [post_id: :id, title: :title] }
//! # }
//! # resource! {
//! #     pub FeedItem, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :post_id, :uuid, public?: true }
//! #     actions { defaults [:read, create: :*] }
//! #     signals_in { from BlogSignals { on :post_created, :create } }
//! # }
//! # domain! {
//! #     pub Blog;
//! #     resources {
//! #         resource Post { define :create_post, action: :create, args: [:title] }
//! #         resource FeedItem
//! #     }
//! # }
//!
//! # fn main() -> ash::Result<()> {
//! let (post, signal) = assert_emits(BlogSignals, "post_created", map! { title: "Hello" }, || {
//!     Blog::create_post("Hello", (), ()).unwrap()
//! });
//! assert_eq!(signal["post_id"], post["id"]);
//!
//! // Runs the listeners of a resource, without an action that emits the signal
//! let id = ash::uuid::generate();
//! react_to_signal(BlogSignals, "post_created", map! { post_id: id }, ReactOpts::new().only(FeedItem))?;
//! assert_eq!(ash::count(FeedItem, ())?, 2);
//! # Ok(())
//! # }
//! ```
//!
//! Only signals that are emitted by the thread of the test, or by helper threads of its actions, are
//! seen. Listeners still run as usual.

use super::{DeliveryContext, SignalsRef};
use crate::comparable::equal;
use crate::resource::SignalListener;
use crate::value::StructValue;
use crate::{Atom, Map, Opts, Resource, Result, Value};
use parking_lot::Mutex;
use std::sync::Arc;

/// A signal that was emitted while signals were captured.
#[derive(Clone, Debug)]
pub struct Emitted {
    pub signal_module: Atom,
    pub name: Atom,
    pub signal: StructValue,
    /// The metadata of the `ash.signal.emitted` telemetry event: also who emitted it.
    pub metadata: Map,
}
type Sink = Arc<Mutex<Vec<Emitted>>>;
/// Where signals are captured, for a thread and the threads that help it.
#[derive(Default)]
struct Sinks(Mutex<Vec<Sink>>);
fn sinks() -> Arc<Sinks> {
    crate::process::shared("signal_sinks")
}
pub(super) fn record(signal: &StructValue, context: &DeliveryContext) {
    let sinks = sinks();
    let sinks = sinks.0.lock();
    if sinks.is_empty() {
        return;
    }
    let emitted = Emitted {
        signal_module: context.signal_module.name(),
        name: context.signal.name,
        signal: signal.clone(),
        metadata: super::api::metadata(signal, context),
    };
    sinks.iter().for_each(|sink| sink.lock().push(emitted.clone()));
}

/// The signals that are emitted for as long as this value lives. Made by [`capture_signals`].
pub struct Captured(Sink);
/// Captures the signals that are emitted from now on.
pub fn capture_signals() -> Captured {
    let sink = Sink::default();
    sinks().0.lock().push(sink.clone());
    Captured(sink)
}
impl Drop for Captured {
    fn drop(&mut self) {
        sinks().0.lock().retain(|sink| !Arc::ptr_eq(sink, &self.0));
    }
}
impl Captured {
    /// Every signal so far.
    pub fn all(&self) -> Vec<Emitted> {
        self.0.lock().clone()
    }
    /// The signals with this name so far.
    pub fn named(&self, module: impl Into<SignalsRef>, name: impl Into<Atom>) -> Vec<StructValue> {
        let (module, name) = (module.into().name(), name.into());
        let matching = |emitted: &Emitted| emitted.signal_module == module && emitted.name == name;
        self.all().into_iter().filter(matching).map(|emitted| emitted.signal).collect()
    }
    /// Panics unless a matching signal was emitted so far, and returns the first one.
    #[track_caller]
    pub fn assert_emitted(
        &self,
        module: impl Into<SignalsRef>,
        name: impl Into<Atom>,
        pattern: impl Pattern,
    ) -> StructValue {
        let (module, name) = (module.into(), name.into());
        let signals = self.named(module, name);
        if let Some(signal) = signals.iter().find(|signal| pattern.matches(signal)) {
            return signal.clone();
        }
        let expected =
            format!("Expected signal {name:?} from {module:?} matching {} ", pattern.describe());
        if signals.is_empty() {
            panic!("{expected}to be emitted, but no {name:?} signals were emitted.");
        }
        let signals: Vec<String> = signals.iter().map(|signal| format!("    {signal:?}")).collect();
        panic!(
            "{expected}to be emitted, but none of the emitted {name:?} signals matched:\n\n{}",
            signals.join("\n")
        );
    }
    /// Panics when a matching signal was emitted so far.
    #[track_caller]
    pub fn refute_emitted(
        &self,
        module: impl Into<SignalsRef>,
        name: impl Into<Atom>,
        pattern: impl Pattern,
    ) {
        let (module, name) = (module.into(), name.into());
        if let Some(signal) = self.named(module, name).iter().find(|s| pattern.matches(s)) {
            panic!(
                "Expected signal {name:?} from {module:?} matching {} not to be emitted, but \
                 got:\n\n    {signal:?}",
                pattern.describe()
            );
        }
    }
}

/// Runs a function, and returns its result with the signals that it emitted.
pub fn capture<T>(f: impl FnOnce() -> T) -> (T, Vec<Emitted>) {
    let captured = capture_signals();
    let result = f();
    (result, captured.all())
}
/// Runs a function, and panics unless it emits a matching signal. Returns the result of the function
/// and the signal.
#[track_caller]
pub fn assert_emits<T>(
    module: impl Into<SignalsRef>,
    name: impl Into<Atom>,
    pattern: impl Pattern,
    f: impl FnOnce() -> T,
) -> (T, StructValue) {
    let captured = capture_signals();
    let result = f();
    let signal = captured.assert_emitted(module, name, pattern);
    (result, signal)
}
/// Runs a function, and panics when it emits a matching signal. Returns the result of the function.
#[track_caller]
pub fn refute_emits<T>(
    module: impl Into<SignalsRef>,
    name: impl Into<Atom>,
    pattern: impl Pattern,
    f: impl FnOnce() -> T,
) -> T {
    let captured = capture_signals();
    let result = f();
    captured.refute_emitted(module, name, pattern);
    result
}

/// What a signal has to look like: a map with the values of some of its fields, a function, or `()`
/// for any signal.
pub trait Pattern {
    fn matches(&self, signal: &StructValue) -> bool;
    fn describe(&self) -> String;
}
impl Pattern for () {
    fn matches(&self, _signal: &StructValue) -> bool {
        true
    }
    fn describe(&self) -> String {
        "_".into()
    }
}
impl Pattern for Map {
    fn matches(&self, signal: &StructValue) -> bool {
        let is_equal = |(name, value): (&Value, &Value)| {
            name.as_text()
                .and_then(|name| signal.get(name))
                .is_some_and(|v| v.loose_eq(value) || equal(v, value))
        };
        self.iter().all(is_equal)
    }
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}
impl<F: Fn(&StructValue) -> bool> Pattern for F {
    fn matches(&self, signal: &StructValue) -> bool {
        self(signal)
    }
    fn describe(&self) -> String {
        "a function".into()
    }
}

/// Selects listeners for [`react_to_signal`].
#[derive(Clone, PartialEq)]
pub enum Only {
    /// All listeners of a resource.
    Resource(Resource),
    /// A single listener of a resource, by its name.
    Listener(Resource, Atom),
}
impl std::fmt::Debug for Only {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Only::Resource(resource) => write!(f, "{resource:?}"),
            Only::Listener(resource, name) => write!(f, "{{{resource:?}, {name:?}}}"),
        }
    }
}
impl Only {
    pub(super) fn matches(&self, listener: &SignalListener) -> bool {
        match self {
            Only::Resource(resource) => resource.name() == listener.resource,
            Only::Listener(resource, name) => {
                resource.name() == listener.resource && *name == listener.name
            }
        }
    }
}
impl<T: Into<Resource>> From<T> for Only {
    fn from(resource: T) -> Self {
        Only::Resource(resource.into())
    }
}
/// Options for [`react_to_signal`].
#[derive(Clone, Default)]
pub struct ReactOpts {
    pub(super) only: Option<Vec<Only>>,
    pub(super) inline: bool,
    pub(super) opts: Opts,
}
impl ReactOpts {
    pub fn new() -> Self {
        ReactOpts::default()
    }
    /// Only delivers to the listeners of this resource. Can be used several times.
    pub fn only(mut self, only: impl Into<Only>) -> Self {
        self.only.get_or_insert_default().push(only.into());
        self
    }
    /// Runs every listener immediately, whatever its delivery.
    pub fn inline(mut self, inline: bool) -> Self {
        self.inline = inline;
        self
    }
    /// The actor, tenant, context and so on that listeners run with.
    pub fn opts(mut self, opts: impl Into<Opts>) -> Self {
        self.opts = opts.into();
        self
    }
}
impl From<()> for ReactOpts {
    fn from(_: ()) -> Self {
        ReactOpts::default()
    }
}
/// The payload of one signal, or of several that are emitted together.
pub struct Payloads(Vec<Map>);
impl From<Map> for Payloads {
    fn from(payload: Map) -> Self {
        Payloads(vec![payload])
    }
}
impl From<Vec<Map>> for Payloads {
    fn from(payloads: Vec<Map>) -> Self {
        Payloads(payloads)
    }
}
/// Delivers signals to their listeners as if they had been emitted, so that listeners can be tested
/// without the action that emits them. Fails when no listener matches the `only` option, and with
/// the error of the first delivery that fails.
///
/// Each listener receives the signals through its own delivery, so a listener that runs in a job
/// only enqueues it. Nothing is emitted, so the assertions of this module do not see the signal.
pub fn react_to_signal(
    module: impl Into<SignalsRef>,
    name: impl Into<Atom>,
    payloads: impl Into<Payloads>,
    opts: impl Into<ReactOpts>,
) -> Result<()> {
    super::api::react(module.into(), name.into(), payloads.into().0, &opts.into())
}
