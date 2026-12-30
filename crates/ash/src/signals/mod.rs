//! Signals: typed events that connect actions of different resources (`Ash.Signals`).

mod api;
pub(crate) mod emitter;
pub mod graph;
pub mod registry;
pub mod testing;

pub use api::*;
pub use registry::signal_modules;

use crate::resource::{Argument, SignalListener, SignalPhase};
use crate::tracer::TracerRef;
use crate::value::StructValue;
use crate::{Atom, Map, Resource, Result, TypeRef, Value};
use std::sync::Arc;

/// A signal declared in a signals module.
#[derive(Clone, Debug)]
pub struct Signal {
    pub name: Atom,
    pub phase: SignalPhase,
    pub description: Option<String>,
    pub arguments: Vec<Argument>,
    /// The typed struct of the payload. Set when the module is built.
    pub struct_: Option<TypeRef>,
}
impl Signal {
    pub fn new(name: impl Into<Atom>) -> Self {
        Signal {
            name: name.into(),
            phase: SignalPhase::AfterAction,
            description: None,
            arguments: vec![],
            struct_: None,
        }
    }
    /// Adds an argument. Builder style.
    pub fn argument(mut self, argument: Argument) -> Self {
        self.arguments.push(argument);
        self
    }
}
/// The definition of a signals module.
#[derive(Clone, Debug)]
pub struct SignalsDef {
    pub name: Atom,
    pub description: Option<String>,
    pub signals: Vec<Signal>,
}
impl SignalsDef {
    pub fn new(name: impl Into<Atom>) -> Self {
        SignalsDef { name: name.into(), description: None, signals: vec![] }
    }
    /// Adds a signal. Builder style.
    pub fn signal(mut self, signal: Signal) -> Self {
        self.signals.push(signal);
        self
    }
}
/// A lazy reference to a signals module, as made by [`signals!`](crate::signals!).
#[derive(Clone, Copy)]
pub struct SignalsRef(pub fn() -> &'static SignalsDef);
impl SignalsRef {
    pub fn get(&self) -> &'static SignalsDef {
        (self.0)()
    }
    pub fn name(&self) -> Atom {
        self.get().name
    }
    pub fn signal(&self, name: impl Into<Atom>) -> Option<&'static Signal> {
        let name = name.into();
        self.get().signals.iter().find(|s| s.name == name)
    }
    /// The type of the payload of a signal. Panics when there is no such signal.
    pub fn payload(&self, name: impl Into<Atom>) -> TypeRef {
        let name = name.into();
        let signal = self.signal(name);
        signal
            .and_then(|signal| signal.struct_.clone())
            .unwrap_or_else(|| panic!("{self:?} has no signal named `{name:?}`"))
    }
}
impl PartialEq for SignalsRef {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}
impl std::fmt::Debug for SignalsRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

/// One step of the chain of signals that led to a delivery, latest first. Listeners find it in the
/// `signal_path` key of their context.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalPathEntry {
    pub signal_module: Atom,
    pub signal: Atom,
    pub resource: Option<Resource>,
    pub action: Option<Atom>,
}
/// The context of a delivery.
#[derive(Clone, Debug)]
pub struct DeliveryContext {
    pub signal_module: SignalsRef,
    pub signal: Signal,
    /// The emitting resource and action.
    pub resource: Option<Resource>,
    pub action: Option<Atom>,
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    pub authorize: Option<bool>,
    pub tracer: Vec<TracerRef>,
    pub source_context: Map,
    pub signal_path: Vec<SignalPathEntry>,
}

/// How signals reach a listener.
#[allow(unused_variables)]
pub trait Delivery: Send + Sync + 'static {
    /// Identifies the delivery and its options. Listeners with equal keys are delivered together.
    fn key(&self) -> Value;
    fn deliver(
        &self,
        signals: &[StructValue],
        listeners: &[Arc<SignalListener>],
        context: &DeliveryContext,
    ) -> Result<()>;
    /// Checks a listener when the resource is verified.
    fn verify_listener(
        &self,
        listener: &SignalListener,
        signal: &Signal,
        resource: Resource,
    ) -> Result<(), String> {
        Ok(())
    }
}
/// Runs listeners immediately, in the phase of the signal.
#[derive(Clone, Copy, Debug)]
pub struct Inline;
