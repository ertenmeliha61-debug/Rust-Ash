use crate::executor::Limiter;
use crate::scope::Surroundings;
use crate::{Middleware, Name, Value};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Data that every step of a reactor can use, and information about the step that is running.
///
/// It holds values by name, and data of any Rust type by its type:
///
/// ```
/// use reactor::{AnyValue, Context};
///
/// struct Currency(&'static str);
/// let context = Context::<AnyValue>::new().with("rate", AnyValue::new(1.1)).with_data(Currency("EUR"));
/// assert_eq!(context.data::<Currency>().unwrap().0, "EUR");
/// ```
#[derive(Clone)]
pub struct Context<V> {
    values: Arc<HashMap<Name, V>>,
    data: Arc<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    /// The step that is running.
    pub current_step: Option<Name>,
    /// Starts at 0, and counts the retries of the step.
    pub current_try: usize,
    /// `None` when there is no limit.
    pub retries_remaining: Option<usize>,
    /// Identifies the run of the outermost reactor.
    pub run_id: u64,
    /// Set for a step that returned [`Outcome::Pause`](crate::Outcome::Pause) before.
    pub(crate) paused: Option<Arc<dyn Any + Send + Sync>>,
    /// Shared by reactors that run inside of a step.
    pub(crate) limiter: Option<Limiter>,
    /// The middleware of the surrounding reactors, which prepares threads of nested ones as well.
    pub(crate) outer_middleware: Vec<Arc<dyn Middleware<V>>>,
    pub(crate) surroundings: Option<Arc<Surroundings<V>>>,
}
impl<V: Value> Context<V> {
    pub fn new() -> Self {
        Context {
            values: Arc::default(),
            data: Arc::default(),
            current_step: None,
            current_try: 0,
            retries_remaining: None,
            run_id: 0,
            paused: None,
            limiter: None,
            outer_middleware: vec![],
            surroundings: None,
        }
    }
    pub fn get(&self, name: &str) -> Option<&V> {
        self.values.get(name)
    }
    pub fn insert(&mut self, name: impl Into<Name>, value: V) -> Option<V> {
        Arc::make_mut(&mut self.values).insert(name.into(), value)
    }
    /// Builder style [`Context::insert`].
    pub fn with(mut self, name: impl Into<Name>, value: V) -> Self {
        self.insert(name, value);
        self
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &V)> {
        self.values.iter()
    }
    /// Data of a type.
    pub fn data<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.data.get(&TypeId::of::<T>()).and_then(|data| data.downcast_ref())
    }
    /// Sets the data of a type.
    pub fn insert_data<T: Any + Send + Sync>(&mut self, data: T) {
        Arc::make_mut(&mut self.data).insert(TypeId::of::<T>(), Arc::new(data));
    }
    pub fn remove_data<T: Any + Send + Sync>(&mut self) {
        Arc::make_mut(&mut self.data).remove(&TypeId::of::<T>());
    }
    /// Builder style [`Context::insert_data`].
    pub fn with_data<T: Any + Send + Sync>(mut self, data: T) -> Self {
        self.insert_data(data);
        self
    }
    /// The state that a paused step left behind, when it runs again after the reactor was resumed.
    pub fn paused_state<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.paused.clone().and_then(|state| state.downcast().ok())
    }

    pub(crate) fn start_run(&mut self) {
        static RUNS: AtomicU64 = AtomicU64::new(1);
        if self.run_id == 0 {
            self.run_id = RUNS.fetch_add(1, Ordering::Relaxed);
        }
    }
    /// The context for a reactor that runs inside of the current step.
    pub(crate) fn nested(&self) -> Self {
        Context {
            current_step: None,
            current_try: 0,
            retries_remaining: None,
            paused: None,
            surroundings: None,
            ..self.clone()
        }
    }
    /// Takes over the limits of the run that a nested execution is resumed in.
    pub(crate) fn inherit(&mut self, outer: &Context<V>) {
        self.limiter = outer.limiter.clone();
        self.outer_middleware = outer.outer_middleware.clone();
    }
}
impl<V: Value> Default for Context<V> {
    fn default() -> Self {
        Context::new()
    }
}
impl<V: Value> From<()> for Context<V> {
    fn from(_: ()) -> Self {
        Context::new()
    }
}
