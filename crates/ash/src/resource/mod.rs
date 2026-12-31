//! Resources: definitions, their entities, and introspection.
//!
//! A resource is defined with [`resource!`](crate::resource!), or at runtime with
//! [`ResourceDsl`]. Building runs the *transformers*, which validate and complete the definition
//! (defaults, primary actions, `belongs_to` attributes and so on), and yields a [`Resource`]: a
//! copyable handle that lives forever, like an Elixir module.
//!
//! Resources refer to each other through [`ResourceRef`], which is resolved lazily. Transformers
//! must never resolve another resource, or cyclic definitions would not terminate. Checks that need
//! other resources are *verifiers*, which run on [`Resource::verify`].

pub mod action_impl;
pub mod calculation;
pub mod change;
mod def;
pub mod info;
pub mod manual;
pub(crate) mod options;
pub mod preparation;
mod record_ext;
mod sections;
pub mod transformers;
pub mod validation;
pub mod verifiers;

pub use def::*;
pub use info::{Field, UniqueKey, UniqueKeyType};
pub use record_ext::unload_value;
pub use sections::{EntitySpec, SectionSpec};

use crate::{Atom, Keyword, Value};
use indexmap::IndexMap;
use parking_lot::RwLock;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, LazyLock, OnceLock};

/// A handle to a resource definition, which is cheap to copy. Dereferences to [`ResourceDef`].
///
/// The types that [`resource!`](crate::resource!) defines can be used wherever a resource is
/// expected. `Post::resource()` gives the handle, whose methods tell everything about the definition:
///
/// ```
/// use ash::prelude::*;
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes {
/// #         uuid_primary_key :id
/// #         attribute :title, :string, public?: true, allow_nil?: false
/// #         attribute :score, :integer, public?: true, default: 0
/// #     }
/// #     relationships { has_many :comments, Comment, public?: true }
/// #     actions {
/// #         defaults [:read, :destroy, create: :*, update: :*]
/// #         read :search {
/// #             argument :text, :string
/// #             filter expr(contains(title, ^arg(:text)))
/// #         }
/// #         action :publish_all, :integer {
/// #             argument :limit, :integer, constraints: [min: 1]
/// #             run |input, _| Ok(input.get_argument("limit"))
/// #         }
/// #     }
/// # }
/// # resource! {
/// #     pub Comment, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
/// #     relationships { belongs_to :post, Post, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Blog; resources { resource Post  resource Comment } }
///
/// # fn main() {
/// let post = Post::resource();
/// assert_eq!(post.primary_key(), ["id"]);
/// assert!(!post.attribute("title").unwrap().allow_nil);
/// assert_eq!(post.relationship("comments").unwrap().destination(), Comment::resource());
/// let actions: Vec<_> = post.actions().iter().map(|action| action.name.to_string()).collect();
/// assert!(actions.contains(&"publish_all".to_string()));
/// # }
/// ```
#[derive(Clone, Copy)]
pub struct Resource(&'static dyn Definition);

/// Keeps the compiler from looking into definitions to find out whether a type is `Send`. They
/// contain nearly every other type, so that this would exceed the recursion limit.
trait Definition: Send + Sync {
    fn def(&'static self) -> &'static ResourceDef;
}
impl Definition for ResourceDef {
    fn def(&'static self) -> &'static ResourceDef {
        self
    }
}

static RESOURCES: LazyLock<RwLock<HashMap<Atom, Resource>>> = LazyLock::new(Default::default);
/// Counts definitions, to notice when there are new ones.
static GENERATION: AtomicUsize = AtomicUsize::new(0);

impl Resource {
    /// How many definitions were registered so far.
    pub(crate) fn generation() -> usize {
        GENERATION.load(AtomicOrdering::Relaxed)
    }
    /// Finds a resource that was built before, by its full name.
    pub fn lookup(name: impl Into<Atom>) -> Option<Resource> {
        RESOURCES.read().get(&name.into()).copied()
    }
    /// Every resource built so far, sorted by name.
    pub fn all() -> Vec<Resource> {
        let mut all: Vec<Resource> = RESOURCES.read().values().copied().collect();
        all.sort();
        all
    }
    /// A resource that can not be looked up by name.
    pub(crate) fn unregistered(def: ResourceDef) -> Resource {
        Resource(Box::leak(Box::new(def)))
    }
    pub(crate) fn register(def: ResourceDef) -> Resource {
        let resource = Resource::unregistered(def);
        GENERATION.fetch_add(1, AtomicOrdering::Relaxed);
        RESOURCES.write().insert(resource.name(), resource);
        resource
    }
    /// The full name, for example `MyApp.Blog.Post`.
    pub fn name(&self) -> Atom {
        self.def().dsl.name
    }
    /// The definition, with a `'static` lifetime.
    pub fn def(&self) -> &'static ResourceDef {
        self.0.def()
    }
}
impl std::ops::Deref for Resource {
    type Target = ResourceDef;
    fn deref(&self) -> &ResourceDef {
        self.def()
    }
}
impl PartialEq for Resource {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.def(), other.def()) || self.name() == other.name()
    }
}
impl Eq for Resource {}
impl PartialOrd for Resource {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Resource {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name().cmp(&other.name())
    }
}
impl Hash for Resource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name().hash(state)
    }
}
impl fmt::Debug for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Implemented by the marker types that [`resource!`](crate::resource!) defines.
pub trait ResourceModule {
    /// The definition, built on first use. Panics when the definition is invalid.
    fn resource() -> Resource;
    /// The definition, or the errors in it.
    fn try_resource() -> crate::Result<Resource> {
        Ok(Self::resource())
    }
    /// A query for all records.
    fn query() -> crate::Query {
        crate::Query::new(Self::resource())
    }
}

/// A lazy reference to a resource.
#[derive(Clone, Copy)]
pub enum ResourceRef {
    /// Usually `<Post as ResourceModule>::resource`.
    Lazy(fn() -> Resource),
    /// Resolved through the registry of built resources.
    Named(Atom),
    Resolved(Resource),
}
impl ResourceRef {
    pub fn of<T: ResourceModule>() -> Self {
        ResourceRef::Lazy(T::resource)
    }
    /// Resolves the reference. Panics when a named resource was not built yet.
    pub fn get(&self) -> Resource {
        match self {
            ResourceRef::Lazy(f) => f(),
            ResourceRef::Named(name) => Resource::lookup(*name)
                .unwrap_or_else(|| panic!("no resource named {name} has been built")),
            ResourceRef::Resolved(resource) => *resource,
        }
    }
    /// [`ResourceRef::get`], or `None` when a named resource was not built yet.
    pub fn try_get(&self) -> Option<Resource> {
        match self {
            ResourceRef::Named(name) => Resource::lookup(*name),
            _ => Some(self.get()),
        }
    }
}
impl From<Resource> for ResourceRef {
    fn from(value: Resource) -> Self {
        ResourceRef::Resolved(value)
    }
}
impl From<&str> for ResourceRef {
    fn from(value: &str) -> Self {
        ResourceRef::Named(Atom::new(value))
    }
}
impl From<fn() -> Resource> for ResourceRef {
    fn from(value: fn() -> Resource) -> Self {
        ResourceRef::Lazy(value)
    }
}
impl PartialEq for ResourceRef {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ResourceRef::Named(a), ResourceRef::Named(b)) => a == b,
            _ => self.get() == other.get(),
        }
    }
}
impl fmt::Debug for ResourceRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResourceRef::Lazy(get) => write!(f, "{:?}", get()),
            ResourceRef::Named(name) => f.write_str(name),
            ResourceRef::Resolved(resource) => write!(f, "{resource:?}"),
        }
    }
}

/// Anything that names a resource: a [`Resource`], a reference, or a query for it.
impl<T: ResourceModule> From<T> for Resource {
    fn from(_: T) -> Self {
        T::resource()
    }
}
impl From<ResourceRef> for Resource {
    fn from(value: ResourceRef) -> Self {
        value.get()
    }
}

/// The definition of a resource as written, before and while transformers run. This is what
/// `resource!` fills in; every field is public so that definitions can also be built by hand.
#[derive(Clone)]
pub struct ResourceDsl {
    pub name: Atom,
    /// The file that contains the definition, as given by `file!()`.
    pub source: Option<&'static str>,
    /// The line in it.
    pub line: Option<u32>,
    pub domain: Option<crate::DomainRef>,
    pub data_layer: Option<&'static dyn crate::data_layer::DataLayer>,
    pub authorizers: Vec<&'static dyn crate::authorizer::Authorizer>,
    pub notifiers: Vec<&'static dyn crate::notifier::Notifier>,
    pub simple_notifiers: Vec<&'static dyn crate::notifier::Notifier>,
    pub extensions: Vec<&'static dyn Extension>,
    /// Defined with `data_layer: :embedded`: can be used as a type.
    pub embedded: bool,
    /// Whether to check that the domain lists the resource.
    pub validate_domain_inclusion: bool,
    /// Whether to warn about arguments, filters and preparations of the primary read action.
    pub primary_read_warning: bool,
    /// Embedded resources only: whether fields with `nil` are part of the stored representation.
    pub embed_nil_values: bool,

    // The `resource` section
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: crate::Labels,
    pub base_filter: Option<crate::Expr>,
    pub default_context: crate::Map,
    pub trace_name: Option<String>,
    pub short_name: Option<Atom>,
    pub plural_name: Option<Atom>,
    pub inspect_private_fields: bool,
    pub hide_inspect_fields: Vec<Atom>,
    pub show_inspect_fields: Option<Vec<Atom>>,
    pub atomic_validation_default_target_attribute: Option<Atom>,
    pub require_primary_key: bool,

    pub attributes: Vec<Attribute>,
    pub relationships: Vec<Relationship>,
    pub calculations: Vec<CalculationDef>,
    pub aggregates: Vec<AggregateDef>,
    pub identities: Vec<Identity>,

    pub actions: Vec<Action>,
    /// `defaults [:read, :destroy, create: :*]`
    pub default_actions: Vec<DefaultAction>,
    /// `defaults []`: keeps an embedded resource from having all default actions.
    pub no_default_actions: bool,
    pub default_accept: Option<Accept>,
    /// Global changes, preparations and validations.
    pub changes: Vec<ChangeDef>,
    pub preparations: Vec<PreparationDef>,
    pub validations: Vec<ValidationDef>,
    pub pipelines: Vec<Pipeline>,

    pub interfaces: Vec<Interface>,
    pub calculation_interfaces: Vec<CalculationInterface>,
    /// `code_interface do domain .. end`
    pub code_interface_domain: Option<crate::DomainRef>,
    /// `code_interface do define? .. end`
    pub define_interface: bool,
    /// `code_interface do namespace .. end`: for interfaces that do not have their own.
    pub code_interface_namespace: Option<Atom>,

    pub multitenancy: Option<Multitenancy>,
    pub temporal: Option<Temporal>,

    pub policies: crate::policy::PoliciesDsl,
    pub pub_sub: Option<crate::notifier::pub_sub::PubSubDsl>,
    /// `signals_in`
    pub signal_listeners: Vec<SignalListener>,
    /// `signals_out`: actions whose emits are added.
    pub signals_out: Vec<(Atom, Emit)>,

    /// Options of data layer and extension sections, by section name, for example
    /// `ets { private? true }`.
    pub sections: IndexMap<Atom, DslSection>,
    /// Anything persisted by transformers of extensions.
    pub persisted: IndexMap<Atom, Value>,
}

/// A section of a data layer or an extension, as written. See [`SectionSpec`].
#[derive(Clone, Debug, Default)]
pub struct DslSection {
    pub options: Keyword,
    pub entities: Vec<DslEntity>,
    pub sections: IndexMap<Atom, DslSection>,
}
/// An entity in the section of an extension: `name arg1, arg2 { option value }`.
#[derive(Clone, Debug)]
pub struct DslEntity {
    pub name: Atom,
    /// Moved to the options when there is an [`EntitySpec`] that names them.
    pub args: Vec<Value>,
    pub options: Keyword,
    pub entities: Vec<DslEntity>,
}

/// Extends the definition of resources or domains.
#[allow(unused_variables)]
pub trait Extension: Send + Sync + 'static {
    fn name(&self) -> Atom;
    /// The sections of this extension. Sections that nobody knows are an error, and so is everything
    /// in a section that its description does not mention.
    fn section_specs(&self) -> Vec<SectionSpec> {
        vec![]
    }
    /// The names of sections that the extension checks itself.
    fn sections(&self) -> Vec<Atom> {
        vec![]
    }
    /// Run in order, after the built in transformers, except for the
    /// [early](transformers::Transformer::early) ones.
    fn transformers(&self) -> Vec<&'static dyn transformers::Transformer> {
        vec![]
    }
    fn verifiers(&self) -> Vec<&'static dyn verifiers::Verifier> {
        vec![]
    }
    /// Changes the definition of a domain that uses the extension. Must not resolve resources.
    fn transform_domain(&self, dsl: &mut crate::domain::DomainDsl) -> crate::Result<()> {
        Ok(())
    }
    fn verify_domain(&self, domain: crate::Domain) -> crate::Result<()> {
        Ok(())
    }
    fn authorizer(&self) -> Option<&'static dyn crate::authorizer::Authorizer> {
        None
    }
    fn notifier(&self) -> Option<&'static dyn crate::notifier::Notifier> {
        None
    }
    /// Answers reads of the resource in place of its data layer.
    fn read_cache(&self) -> Option<&'static dyn crate::data_layer::cache::ReadCache> {
        None
    }

    /// What the extension does when an action runs, for people. See [`describe`](crate::describe).
    fn describe_action(
        &self,
        resource: Resource,
        action: &Action,
    ) -> crate::describe::ActionDescription {
        Default::default()
    }
    /// What the extension does for a resource, for people.
    fn describe_resource(&self, resource: Resource) -> crate::describe::ResourceDescription {
        Default::default()
    }

    // Project tasks, see `ash::tasks`. All of them get the arguments of the command line.
    /// Whether the extension does something for a task. Return false for the ones that it does not
    /// implement, and they are not announced.
    fn has_task(&self, task: crate::tasks::ExtensionTask) -> bool {
        true
    }
    /// Generates code, such as migrations. The arguments contain `--name` when a name was given.
    /// With `--check`, return a `PendingCodegen` error when there is something to generate.
    fn codegen(&self, args: &[String]) -> crate::Result<()> {
        Ok(())
    }
    fn setup(&self, args: &[String]) -> crate::Result<()> {
        Ok(())
    }
    fn migrate(&self, args: &[String]) -> crate::Result<()> {
        Ok(())
    }
    fn rollback(&self, args: &[String]) -> crate::Result<()> {
        Ok(())
    }
    /// Not called by `cargo ash reset`, which runs `tear_down` and `setup`.
    fn reset(&self, args: &[String]) -> crate::Result<()> {
        Ok(())
    }
    fn tear_down(&self, args: &[String]) -> crate::Result<()> {
        Ok(())
    }
}

/// A finished resource definition, with lookup tables. Introspection methods live in
/// [`info`].
pub struct ResourceDef {
    pub dsl: ResourceDsl,
    pub(crate) attributes_by_name: HashMap<Atom, Arc<Attribute>>,
    pub(crate) relationships_by_name: HashMap<Atom, Arc<Relationship>>,
    pub(crate) calculations_by_name: HashMap<Atom, Arc<CalculationDef>>,
    pub(crate) aggregates_by_name: HashMap<Atom, Arc<AggregateDef>>,
    pub(crate) actions_by_name: HashMap<Atom, Arc<Action>>,
    pub(crate) actions: Vec<Arc<Action>>,
    pub(crate) primary_key: Vec<Atom>,
    pub(crate) unique_keys: Vec<info::UniqueKey>,
    pub(crate) attributes_to_require: Vec<Arc<Attribute>>,
    pub(crate) action_infos: HashMap<Atom, ActionInfo>,
    pub(crate) create_defaults: DefaultAttributes,
    pub(crate) update_defaults: DefaultAttributes,
    pub(crate) sensitive_fields: Vec<Atom>,
    /// What depends on other resources, and is therefore computed on first use.
    pub(crate) lazy: LazyDef,
}

/// Derived facts about an action.
#[derive(Default)]
pub(crate) struct ActionInfo {
    /// Arguments and accepted attributes.
    pub inputs: Vec<Atom>,
    pub attributes_to_require: Vec<Arc<Attribute>>,
    pub select: Option<Vec<Atom>>,
}

/// The attributes with a default, for creates or for updates.
#[derive(Default)]
pub(crate) struct DefaultAttributes {
    pub fixed: Vec<Arc<Attribute>>,
    /// Lazy defaults with `match_other_defaults? true`.
    pub matching: Vec<Arc<Attribute>>,
    /// Other lazy defaults.
    pub lazy: Vec<Arc<Attribute>>,
}

#[derive(Default)]
pub(crate) struct LazyDef {
    pub default_fields: OnceLock<IndexMap<Atom, Value>>,
    pub inspect_fields: OnceLock<Vec<Atom>>,
    /// Calculations of type `:auto`, with the type of their expression.
    pub auto_calculations: HashMap<Atom, OnceLock<Result<Arc<CalculationDef>, String>>>,
    /// All calculations, when there are any of type `:auto`.
    pub calculations: OnceLock<Vec<CalculationDef>>,
    /// Whether there are `get_by` arguments whose type depends on another resource.
    pub has_auto_arguments: bool,
    /// All actions, when there are such arguments.
    pub actions: OnceLock<Vec<Arc<Action>>>,
    pub stable_storage_fields: OnceLock<HashSet<Atom>>,
    pub verified: OnceLock<verifiers::Report>,
    /// Whether an action of the resource ran.
    pub used: AtomicBool,
}

impl ResourceDsl {
    /// An empty definition with the defaults of the DSL.
    pub fn new(name: impl Into<Atom>) -> Self {
        ResourceDsl {
            name: name.into(),
            source: None,
            line: None,
            domain: None,
            data_layer: None,
            authorizers: vec![],
            notifiers: vec![],
            simple_notifiers: vec![],
            extensions: vec![],
            embedded: false,
            validate_domain_inclusion: true,
            primary_read_warning: true,
            embed_nil_values: true,
            description: None,
            labels: Default::default(),
            base_filter: None,
            default_context: crate::Map::new(),
            trace_name: None,
            short_name: None,
            plural_name: None,
            inspect_private_fields: true,
            hide_inspect_fields: vec![],
            show_inspect_fields: None,
            atomic_validation_default_target_attribute: None,
            require_primary_key: true,
            attributes: vec![],
            relationships: vec![],
            calculations: vec![],
            aggregates: vec![],
            identities: vec![],
            actions: vec![],
            default_actions: vec![],
            no_default_actions: false,
            default_accept: None,
            changes: vec![],
            preparations: vec![],
            validations: vec![],
            pipelines: vec![],
            interfaces: vec![],
            calculation_interfaces: vec![],
            code_interface_domain: None,
            define_interface: true,
            code_interface_namespace: None,
            multitenancy: None,
            temporal: None,
            policies: Default::default(),
            pub_sub: None,
            signal_listeners: vec![],
            signals_out: vec![],
            sections: IndexMap::new(),
            persisted: IndexMap::new(),
        }
    }
    /// Adds an entity, for transformers.
    pub fn push(&mut self, entity: impl ResourceEntity) -> &mut Self {
        entity.add_to(self);
        self
    }
    /// Adds an entity, unless there is one with the same name in its section, for transformers.
    pub fn push_new(&mut self, entity: impl ResourceEntity) -> &mut Self {
        if entity.is_defined(self) { self } else { self.push(entity) }
    }
    /// Adds an entity. Builder style.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, entity: impl ResourceEntity) -> Self {
        self.push(entity);
        self
    }
    /// Adds an entity, unless there is one with the same name in its section. Builder style.
    pub fn add_new(mut self, entity: impl ResourceEntity) -> Self {
        self.push_new(entity);
        self
    }
    /// Adds `inserted_at` and `updated_at`. Builder style.
    pub fn timestamps(self) -> Self {
        self.add(Attribute::create_timestamp("inserted_at"))
            .add(Attribute::update_timestamp("updated_at"))
    }
    /// Applies any change to the definition. Builder style.
    pub fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
    /// Runs the transformers and registers the resource.
    pub fn build(self) -> crate::Result<Resource> {
        transformers::build(self)
    }
}

/// Entities that can be passed to [`ResourceDsl::add`].
pub trait ResourceEntity {
    fn add_to(self, dsl: &mut ResourceDsl);
    /// Whether the definition has an entity of this kind with the same name.
    fn is_defined(&self, _dsl: &ResourceDsl) -> bool {
        false
    }
}
macro_rules! entity {
    ($($t:ty => $field:ident $(by $name:ident)?),* $(,)?) => {$(
        impl ResourceEntity for $t {
            fn add_to(self, dsl: &mut ResourceDsl) { dsl.$field.push(self); }
            $(fn is_defined(&self, dsl: &ResourceDsl) -> bool {
                dsl.$field.iter().any(|entity| entity.$name == self.$name)
            })?
        }
    )*};
}
entity! {
    Attribute => attributes by name,
    Relationship => relationships by name,
    CalculationDef => calculations by name,
    AggregateDef => aggregates by name,
    Identity => identities by name,
    Action => actions by name,
    DefaultAction => default_actions by type_,
    ChangeDef => changes,
    PreparationDef => preparations,
    ValidationDef => validations,
    Pipeline => pipelines by name,
    Interface => interfaces by name,
    CalculationInterface => calculation_interfaces by name,
    SignalListener => signal_listeners by name,
}

/// Panics with a readable report when a definition is invalid. Used by the `resource!` macro.
#[doc(hidden)]
pub fn unwrap_definition<T>(name: &str, result: crate::Result<T>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("invalid definition of {name}: {error}"),
    }
}
