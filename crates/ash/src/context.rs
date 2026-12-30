//! The context given to user code: changes, validations, preparations, calculations and actions.

use crate::changeset::PrivateContext;
use crate::resource::MultitenancyMode;
use crate::temporal::AsOf;
use crate::tracer::TracerRef;
use crate::{Domain, Keyword, Map, Opts, Resource, TypeRef, Value, atom, map};
use std::sync::Arc;

/// Who is running an action, and how. Turn it into options for nested calls with
/// [`Context::to_opts`] so that the actor, tenant and shared context are passed along.
#[derive(Clone, Default, Debug)]
pub struct Context {
    /// `None` when no actor was given; an explicit `nil` actor is `Some(Value::Nil)`.
    pub actor: Option<Value>,
    /// The tenant of the action.
    pub tenant: Option<Value>,
    /// The time that the action works at.
    pub as_of: Option<crate::temporal::AsOf>,
    /// Whether the action is authorized.
    pub authorize: Option<bool>,
    /// Who receives spans. Use it for spans of your own, see [`crate::tracer::span`].
    pub tracer: Vec<TracerRef>,
    pub domain: Option<Domain>,
    /// The context of the query, changeset or action input that this belongs to.
    pub source_context: Map,
    /// Whether this runs as part of a bulk action.
    pub bulk: bool,
    /// Validations only: the overridden error message.
    pub message: Option<String>,
}
impl Context {
    /// The actor, with a missing actor as `nil`.
    pub fn actor(&self) -> Value {
        self.actor.clone().unwrap_or(Value::Nil)
    }
    /// The tenant, or `nil`.
    pub fn tenant(&self) -> Value {
        self.tenant.clone().unwrap_or(Value::Nil)
    }
    /// Options for a nested call. Only the `shared` key of the context is passed on.
    pub fn to_opts(&self) -> Opts {
        let mut opts = Opts::new();
        opts.actor = self.actor.clone();
        opts.tenant = self.tenant.clone();
        opts.authorize = self.authorize;
        opts.tracer = self.tracer.clone();
        opts.as_of = self.as_of.clone();
        if let Some(shared) = self.source_context.get_atom("shared") {
            opts.context = Some(Map::new().with("shared", shared.clone()));
        }
        opts
    }
}

/// The context of a calculation.
#[derive(Clone, Debug)]
pub struct CalculationContext {
    pub base: Context,
    pub resource: Option<Resource>,
    pub type_: Option<TypeRef>,
    pub constraints: Keyword,
    pub arguments: Map,
}
impl CalculationContext {
    /// The value of an argument, `nil` when it was not given.
    pub fn arg(&self, name: impl Into<crate::Atom>) -> Value {
        self.arguments.get_name(name).cloned().unwrap_or(Value::Nil)
    }
}
impl std::ops::Deref for CalculationContext {
    type Target = Context;
    fn deref(&self) -> &Context {
        &self.base
    }
}

/// An object that carries an actor, tenant and more, and can be given as the `scope` option
/// (`Ash.Scope.ToOpts`). Return `None` for anything the scope does not define.
pub trait Scope: Send + Sync {
    fn actor(&self) -> Option<Value> {
        None
    }
    fn tenant(&self) -> Option<Value> {
        None
    }
    fn context(&self) -> Option<Map> {
        None
    }
    fn tracer(&self) -> Option<Vec<TracerRef>> {
        None
    }
    /// The instant or period for temporal resources.
    fn as_of(&self) -> Option<AsOf> {
        None
    }
    fn authorize(&self) -> Option<bool> {
        None
    }
}
impl Scope for Context {
    fn actor(&self) -> Option<Value> {
        self.actor.clone()
    }
    fn tenant(&self) -> Option<Value> {
        self.tenant.clone()
    }
    fn context(&self) -> Option<Map> {
        self.source_context.get_atom("shared").map(|s| Map::new().with("shared", s.clone()))
    }
    fn tracer(&self) -> Option<Vec<TracerRef>> {
        Some(self.tracer.clone())
    }
    fn authorize(&self) -> Option<bool> {
        self.authorize
    }
}
/// Uses the keys `actor`, `tenant`, `authorize?` and `tracer` (a [`Value::opaque`] of a [`TracerRef`],
/// or a list of them), and what is shared, either as `shared` or as `shared` inside of `context`.
impl Scope for Map {
    fn actor(&self) -> Option<Value> {
        self.get_name("actor").cloned()
    }
    fn tenant(&self) -> Option<Value> {
        self.get_name("tenant").cloned()
    }
    fn context(&self) -> Option<Map> {
        let context = self.get_name("context");
        let nested = context.and_then(Value::as_map).and_then(|c| c.get_name("shared")).cloned();
        let shared = match (self.get_name("shared").cloned(), nested) {
            (Some(Value::Map(shared)), Some(Value::Map(nested))) => {
                let mut merged = Arc::unwrap_or_clone(nested);
                merged.0.extend(Arc::unwrap_or_clone(shared).0);
                Value::map(merged)
            }
            (Some(shared), _) | (None, Some(shared)) => shared,
            (None, None) => return context.map(|_| Map::new()),
        };
        Some(Map::new().with("shared", shared))
    }
    fn authorize(&self) -> Option<bool> {
        self.get_name("authorize?").and_then(Value::as_bool)
    }
    fn tracer(&self) -> Option<Vec<TracerRef>> {
        let tracer = self.get_name("tracer")?;
        let tracers = tracer.as_list().unwrap_or(std::slice::from_ref(tracer)).iter();
        let tracer = |value: &Value| match value {
            Value::Opaque(tracer) => tracer.downcast_ref::<TracerRef>().cloned(),
            _ => None,
        };
        Some(tracers.filter_map(tracer).collect())
    }
}

/// Adds `new` to the context of a subject (`Ash.Query.set_context/2`): nested maps are merged,
/// what is under `shared` also becomes available at the top level, and what is under `private` is
/// moved into `private`. Returns the `as_of` that the shared context carries, if any.
pub(crate) fn merge_context(
    context: &mut Map,
    private: &mut PrivateContext,
    new: Map,
) -> Option<AsOf> {
    let shared = new.get_atom("shared").and_then(Value::as_map).cloned();
    let mut merged = std::mem::take(context).deep_merge(new);
    if let Some(shared) = shared {
        merged = merged.deep_merge(shared);
    }
    if let Some(Value::Map(given)) = merged.remove(&Value::Atom(atom!("private"))) {
        private.absorb(Arc::unwrap_or_clone(given));
    }
    *context = merged;
    context.get_atom("as_of").cloned().and_then(|as_of| AsOf::from(as_of).into_option())
}

impl PrivateContext {
    /// The value of a key that upstream sets in the context of subjects, for `^context(..)` and
    /// `context_equals(..)`: `accessing_from`, `bulk_create`, `bulk_update` and `bulk_destroy`.
    pub(crate) fn context_value(&self, key: &str) -> Option<Value> {
        let position = match key {
            "accessing_from" => {
                let (source, name) = self.accessing_from?;
                let mut context = map! { source: source, name: name };
                if self.unrelating {
                    context.put("unrelating?", true);
                }
                return Some(context.into());
            }
            "bulk_create" => self.bulk_create,
            "bulk_update" => self.bulk_update,
            "bulk_destroy" => self.bulk_destroy,
            _ => None,
        };
        position.map(|position| map! { index: position.index }.into())
    }
    /// Whether the subject is one of a bulk action.
    pub(crate) fn is_in_batch(&self) -> bool {
        [self.bulk_create, self.bulk_update, self.bulk_destroy].iter().any(Option::is_some)
    }
    /// Sets the fields that are named by the keys of a map; other keys go to `extra`.
    pub(crate) fn absorb(&mut self, given: Map) {
        for (key, value) in given {
            match key.as_text() {
                Some("actor") => self.actor = Some(value),
                Some("authorize?") => self.authorize = value.as_bool(),
                Some("internal?") => self.internal = value.is_truthy(),
                Some("as_of") => self.as_of = value.into_option().map(AsOf::from),
                Some("pre_flight_authorization?") => {
                    self.pre_flight_authorization = value.is_truthy();
                }
                Some("require_actor?") => self.skip_requiring_actor = !value.is_truthy(),
                Some("temporal_now") => {
                    self.temporal_now = AsOf::from(value).read_instant().ok();
                }
                Some("multitenancy") => {
                    self.multitenancy = value.as_atom().and_then(|a| MultitenancyMode::parse(&a))
                }
                _ => {
                    let entry = Map(std::iter::once((key, value)).collect());
                    self.extra = std::mem::take(&mut self.extra).deep_merge(entry);
                }
            }
        }
    }
}
impl MultitenancyMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MultitenancyMode::Enforce => "enforce",
            MultitenancyMode::AllowGlobal => "allow_global",
            MultitenancyMode::Bypass => "bypass",
            MultitenancyMode::BypassAll => "bypass_all",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        [
            MultitenancyMode::Enforce,
            MultitenancyMode::AllowGlobal,
            MultitenancyMode::Bypass,
            MultitenancyMode::BypassAll,
        ]
        .into_iter()
        .find(|mode| mode.as_str() == text)
    }
}
