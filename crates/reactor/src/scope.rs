use crate::{Arguments, Name, Step, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// What the names mean that a step refers to, when it was made by another step.
///
/// A [`Map`](crate::Map) step adds its steps once for every item, under other names. The steps, and
/// the ones inside of them, still refer to each other with the names of the definition.
pub(crate) struct Scope<V> {
    parent: Option<Arc<Scope<V>>>,
    /// The names of steps next to each other, and the ones they have in the running reactor.
    names: HashMap<Name, Name>,
    /// The name of a map step, and its current item.
    element: Option<(Name, V)>,
}
impl<V> Scope<V> {
    pub(crate) fn new(
        parent: Option<Arc<Scope<V>>>,
        names: HashMap<Name, Name>,
        element: Option<(Name, V)>,
    ) -> Arc<Self> {
        Arc::new(Scope { parent, names, element })
    }
    /// The name of a step in the running reactor.
    pub(crate) fn resolve<'a>(scope: &'a Option<Arc<Scope<V>>>, name: &'a Name) -> &'a Name {
        let mut scope = scope.as_ref();
        while let Some(current) = scope {
            if let Some(name) = current.names.get(name) {
                return name;
            }
            scope = current.parent.as_ref();
        }
        name
    }
    pub(crate) fn element<'a>(scope: &'a Option<Arc<Scope<V>>>, map: &Name) -> Option<&'a V> {
        let mut scope = scope.as_ref();
        while let Some(current) = scope {
            if let Some((_, element)) = current.element.as_ref().filter(|(name, _)| name == map) {
                return Some(element);
            }
            scope = current.parent.as_ref();
        }
        None
    }
}

/// What a step can give to the steps inside of it.
pub(crate) struct Surroundings<V> {
    /// The inputs of the reactor that the step belongs to.
    pub(crate) inputs: Arguments<V>,
    /// The results that the steps inside refer to, by their names in the running reactor.
    pub(crate) results: Vec<(Name, V)>,
    pub(crate) step: Arc<Step<V>>,
}
impl<V: Value> Surroundings<V> {
    pub(crate) fn scope(&self) -> &Option<Arc<Scope<V>>> {
        &self.step.scope
    }
}
