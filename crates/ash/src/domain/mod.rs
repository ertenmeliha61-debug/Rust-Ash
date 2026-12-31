//! Domains: groups of resources, and the entry point for their actions.

pub mod diagram;
pub mod info;
pub mod livebook;
mod verifiers;

pub(crate) use verifiers::verify_on_first_use;

use crate::resource::{CalculationInterface, DslSection, Extension, Interface, ResourceRef};
use crate::{AshError, Atom, Resource, Result, Value};
use indexmap::IndexMap;
use parking_lot::RwLock;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, LazyLock, OnceLock};

/// When to run authorization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthorizeWhen {
    /// Always. `authorize: false` is an error.
    Always,
    /// Unless `authorize: false` is given.
    #[default]
    ByDefault,
    /// Only when an actor or `authorize: true` is given.
    WhenRequested,
}

/// A resource in a domain, with code interfaces that are defined on the domain.
#[derive(Clone)]
pub struct ResourceReference {
    pub resource: ResourceRef,
    pub interfaces: Vec<Interface>,
    pub calculation_interfaces: Vec<CalculationInterface>,
    pub namespace: Option<Atom>,
}
impl ResourceReference {
    pub fn new(resource: impl Into<ResourceRef>) -> Self {
        ResourceReference {
            resource: resource.into(),
            interfaces: vec![],
            calculation_interfaces: vec![],
            namespace: None,
        }
    }
}

/// The definition of a domain. This is what `domain!` fills in.
#[derive(Clone)]
pub struct DomainDsl {
    pub name: Atom,
    /// The file that contains the definition, as given by `file!()`.
    pub source: Option<&'static str>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: crate::Labels,
    pub resources: Vec<ResourceReference>,
    /// Allows resources that are not listed.
    pub allow: Option<Arc<dyn Fn(Resource) -> bool + Send + Sync>>,
    pub allow_unregistered: bool,
    /// Milliseconds after which reads fail, unless they have a timeout of their own. Like upstream,
    /// other actions only have the timeout that they are given.
    pub timeout: Option<u64>,
    pub trace_name: Option<String>,
    pub require_actor: bool,
    pub authorize: AuthorizeWhen,
    pub short_name: Option<Atom>,
    pub extensions: Vec<&'static dyn Extension>,
    pub sections: IndexMap<Atom, DslSection>,
    pub persisted: IndexMap<Atom, Value>,
    /// Domain wide policies.
    pub policies: crate::policy::PoliciesDsl,
    pub authorizers: Vec<&'static dyn crate::authorizer::Authorizer>,
    pub validate_config_inclusion: bool,
}
impl DomainDsl {
    pub fn new(name: impl Into<Atom>) -> Self {
        DomainDsl {
            name: name.into(),
            source: None,
            description: None,
            labels: Default::default(),
            resources: vec![],
            allow: None,
            allow_unregistered: false,
            timeout: None,
            trace_name: None,
            require_actor: false,
            authorize: AuthorizeWhen::ByDefault,
            short_name: None,
            extensions: vec![],
            sections: IndexMap::new(),
            persisted: IndexMap::new(),
            policies: Default::default(),
            authorizers: vec![],
            validate_config_inclusion: true,
        }
    }
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, resource: impl Into<ResourceRef>) -> Self {
        self.resources.push(ResourceReference::new(resource));
        self
    }
    pub fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
    /// Validates and registers the domain. The resources are not touched.
    pub fn build(self) -> Result<Domain> {
        crate::resource::transformers::build_domain(self)
    }
}

/// A finished domain definition.
pub struct DomainDef {
    pub dsl: DomainDsl,
    pub(crate) resources: OnceLock<Vec<Resource>>,
    pub(crate) references: OnceLock<Vec<ResourceReference>>,
    pub(crate) verified: OnceLock<crate::resource::verifiers::Report>,
    /// Whether an action ran through this domain.
    pub(crate) used: AtomicBool,
}

/// A handle to a domain definition. Dereferences to [`DomainDef`].
#[derive(Clone, Copy)]
pub struct Domain(&'static dyn Definition);

/// Hides definitions from the compiler, like the one of [`Resource`] does.
trait Definition: Send + Sync {
    fn def(&'static self) -> &'static DomainDef;
}
impl Definition for DomainDef {
    fn def(&'static self) -> &'static DomainDef {
        self
    }
}

static DOMAINS: LazyLock<RwLock<HashMap<Atom, Domain>>> = LazyLock::new(Default::default);
/// Counts definitions, to notice when there are new ones.
static GENERATION: AtomicUsize = AtomicUsize::new(0);

impl Domain {
    /// How many definitions were registered so far.
    pub(crate) fn generation() -> usize {
        GENERATION.load(AtomicOrdering::Relaxed)
    }
    /// The domain with a name, if it was used before.
    pub fn lookup(name: impl Into<Atom>) -> Option<Domain> {
        DOMAINS.read().get(&name.into()).copied()
    }
    /// Every domain built so far, sorted by name.
    pub fn all() -> Vec<Domain> {
        let mut all: Vec<Domain> = DOMAINS.read().values().copied().collect();
        all.sort();
        all
    }
    pub(crate) fn register(dsl: DomainDsl) -> Domain {
        let def = DomainDef {
            dsl,
            resources: OnceLock::new(),
            references: OnceLock::new(),
            verified: OnceLock::new(),
            used: AtomicBool::new(false),
        };
        let domain = Domain(Box::leak(Box::new(def)));
        GENERATION.fetch_add(1, AtomicOrdering::Relaxed);
        DOMAINS.write().insert(domain.name(), domain);
        domain
    }
    pub fn name(&self) -> Atom {
        self.def().dsl.name
    }
    /// The definition.
    pub fn def(&self) -> &'static DomainDef {
        self.0.def()
    }
}
impl std::ops::Deref for Domain {
    type Target = DomainDef;
    fn deref(&self) -> &DomainDef {
        self.def()
    }
}
impl PartialEq for Domain {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}
impl Eq for Domain {}
impl PartialOrd for Domain {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Domain {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name().cmp(&other.name())
    }
}
impl Hash for Domain {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name().hash(state)
    }
}
impl fmt::Debug for Domain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Implemented by the marker types that [`domain!`](crate::domain!) defines.
pub trait DomainModule {
    /// The domain. Panics when its definition is invalid, see `try_domain`.
    fn domain() -> Domain;
    fn try_domain() -> Result<Domain> {
        Ok(Self::domain())
    }
}

/// A lazy reference to a domain.
#[derive(Clone, Copy)]
pub enum DomainRef {
    Lazy(fn() -> Domain),
    Named(Atom),
    Resolved(Domain),
}
impl DomainRef {
    pub fn of<T: DomainModule>() -> Self {
        DomainRef::Lazy(T::domain)
    }
    pub fn get(&self) -> Domain {
        match self {
            DomainRef::Lazy(f) => f(),
            DomainRef::Named(name) => Domain::lookup(*name)
                .unwrap_or_else(|| panic!("no domain named {name} has been built")),
            DomainRef::Resolved(domain) => *domain,
        }
    }
    /// [`DomainRef::get`], or `None` when a named domain was not built yet.
    pub fn try_get(&self) -> Option<Domain> {
        match self {
            DomainRef::Named(name) => Domain::lookup(*name),
            _ => Some(self.get()),
        }
    }
}
impl From<Domain> for DomainRef {
    fn from(value: Domain) -> Self {
        DomainRef::Resolved(value)
    }
}
impl From<&str> for DomainRef {
    fn from(value: &str) -> Self {
        DomainRef::Named(Atom::new(value))
    }
}
impl PartialEq for DomainRef {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}
impl fmt::Debug for DomainRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.get())
    }
}
