//! Finds signals modules and the listeners of signals (`Ash.Signals.Registry`).

use super::{Signal, SignalsDef, SignalsRef};
use crate::resource::SignalListener;
use crate::types::{TypedStructDef, TypedStructField};
use crate::{Atom, Domain, Resource, atom};
use parking_lot::RwLock;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock};

static MODULES: RwLock<BTreeMap<Atom, &'static SignalsDef>> = RwLock::new(BTreeMap::new());

impl SignalsDef {
    /// Defines the payload structs, and registers the module. Panics when the definition is
    /// invalid.
    pub fn build(mut self) -> &'static SignalsDef {
        for index in 0..self.signals.len() {
            let signal = &self.signals[index];
            if self.signals[..index].iter().any(|other| other.name == signal.name) {
                panic!("{} has several signals named `{:?}`", self.name, signal.name);
            }
            if signal.arguments.iter().any(|argument| argument.name == "signal_id") {
                panic!(
                    "invalid signal `{:?}` in {}: `signal_id` is reserved: every signal has a \
                     `signal_id`, generated when it is emitted.",
                    signal.name, self.name
                );
            }
            let payload = payload_struct(self.name, signal);
            self.signals[index].struct_ = Some(payload.into_type());
        }
        let def: &'static SignalsDef = Box::leak(Box::new(self));
        MODULES.write().insert(def.name, def);
        def
    }
}
/// The struct with the arguments of a signal, named after the signal: `:post_created` of
/// `MyApp.Signals` is `MyApp.Signals.PostCreated`.
fn payload_struct(module: Atom, signal: &Signal) -> TypedStructDef {
    let separator = if module.contains("::") { "::" } else { "." };
    let name = format!("{module}{separator}{}", crate::domain::diagram::camelize(&signal.name));
    let id = TypedStructField {
        allow_nil: false,
        description: Some("Identifies the signal. Generated when the signal is emitted.".into()),
        ..TypedStructField::new(atom!("signal_id"), "uuid_v7")
    };
    let field = |argument: &crate::resource::Argument| TypedStructField {
        constraints: argument.constraints.clone(),
        allow_nil: argument.allow_nil,
        default: argument.default.clone(),
        description: argument.description.clone(),
        ..TypedStructField::new(argument.name, argument.type_.clone())
    };
    let fields = std::iter::once(id).chain(signal.arguments.iter().map(field)).collect();
    TypedStructDef::new(name, fields)
}

/// Every signals module built so far, sorted by name.
pub fn signal_modules() -> Vec<&'static SignalsDef> {
    MODULES.read().values().copied().collect()
}
/// Finds a signals module that was built before, by its full name.
pub fn lookup(name: impl Into<Atom>) -> Option<&'static SignalsDef> {
    MODULES.read().get(&name.into()).copied()
}

type Listeners = HashMap<(Atom, Atom), Vec<Arc<SignalListener>>>;
/// The listeners by signal, and how many resources and domains there were when they were found.
struct Found {
    known: (usize, usize),
    listeners: Listeners,
}
static LISTENERS: LazyLock<RwLock<Found>> =
    LazyLock::new(|| RwLock::new(Found { known: (0, 0), listeners: HashMap::new() }));

/// The listeners of a signal, sorted by resource, in the order of their declaration.
pub fn listeners(signal_module: SignalsRef, signal: impl Into<Atom>) -> Vec<Arc<SignalListener>> {
    let key = (signal_module.name(), signal.into());
    let find = |found: &Found| {
        (found.known == generation())
            .then(|| found.listeners.get(&key).cloned().unwrap_or_default())
    };
    if let Some(listeners) = find(&LISTENERS.read()) {
        return listeners;
    }
    refresh();
    LISTENERS.read().listeners.get(&key).cloned().unwrap_or_default()
}
/// How many definitions were built so far.
fn generation() -> (usize, usize) {
    (Resource::generation(), Domain::generation())
}
fn refresh() {
    // Finding listeners can build resources that belong to a domain but were never used.
    let all = discover_all();
    let known = generation();
    let mut listeners = Listeners::new();
    for listener in all {
        let key = (listener.signal_module.name(), listener.signal);
        listeners.entry(key).or_default().push(listener);
    }
    *LISTENERS.write() = Found { known, listeners };
}

/// Every resource that was built, or that belongs to a known domain.
pub(super) fn known_resources() -> Vec<Resource> {
    let configured = crate::config::get().domains.clone();
    let configured = configured.iter().map(|domain| domain.get());
    for domain in Domain::all().into_iter().chain(configured) {
        domain.resources();
    }
    Resource::all()
}
/// All listeners of all signals modules.
pub fn discover_all() -> Vec<Arc<SignalListener>> {
    let resources = known_resources();
    resources.iter().flat_map(|r| r.signal_listeners()).cloned().map(Arc::new).collect()
}
