//! The entities that resource definitions are made of.
//!
//! Constructors set the defaults of the DSL. Names of options follow the Elixir DSL without the
//! question mark: `allow_nil? false` is `allow_nil: false`.

use super::ResourceRef;
use super::calculation::Calculation;
use super::change::Change;
use super::manual::{ManualCreate, ManualDestroy, ManualRead, ManualRelationship, ManualUpdate};
use super::preparation::Preparation;
use super::validation::Validation;
use crate::resource::action_impl::ActionImpl;
use crate::{Atom, Expr, Keyword, Labels, Location, Map, TypeRef, Value};
use std::fmt;
use std::sync::Arc;

/// A default: a value, or a function that produces one.
#[derive(Clone, PartialEq, Debug)]
pub enum DefaultValue {
    Value(Value),
    Lazy(crate::value::LazyFn),
}
impl DefaultValue {
    pub fn resolve(&self) -> Value {
        match self {
            DefaultValue::Value(value) => value.clone(),
            DefaultValue::Lazy(f) => f.call(),
        }
    }
    pub fn lazy<V: Into<Value>>(name: &str, f: impl Fn() -> V + Send + Sync + 'static) -> Self {
        DefaultValue::Lazy(crate::value::LazyFn::new(name, f))
    }
    /// `&DateTime.utc_now/0`
    pub fn utc_now() -> Self {
        DefaultValue::lazy("DateTime.utc_now", Value::now)
    }
    /// `&Ash.UUID.generate/0`
    pub fn uuid() -> Self {
        DefaultValue::lazy("Ash.UUID.generate", crate::uuid::generate)
    }
    /// `&Ash.UUIDv7.generate/0`
    pub fn uuid_v7() -> Self {
        DefaultValue::lazy("Ash.UUIDv7.generate", crate::uuid::generate_v7)
    }
    pub fn is_utc_now(&self) -> bool {
        matches!(self, DefaultValue::Lazy(f) if &*f.name == "DateTime.utc_now")
    }
}
impl<T: Into<Value>> From<T> for DefaultValue {
    fn from(value: T) -> Self {
        DefaultValue::Value(value.into())
    }
}
impl From<crate::value::LazyFn> for DefaultValue {
    fn from(value: crate::value::LazyFn) -> Self {
        DefaultValue::Lazy(value)
    }
}

/// How a field may be used in filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filterable {
    Yes,
    No,
    /// Only `==` and `in`.
    SimpleEquality,
}
impl Filterable {
    pub fn is_filterable(&self) -> bool {
        *self != Filterable::No
    }
}
impl From<bool> for Filterable {
    fn from(value: bool) -> Self {
        if value { Filterable::Yes } else { Filterable::No }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Keyword,
    pub allow_nil: bool,
    pub generated: bool,
    pub primary_key: bool,
    pub public: bool,
    pub writable: bool,
    pub always_select: bool,
    pub select_by_default: bool,
    pub default: Option<DefaultValue>,
    pub update_default: Option<DefaultValue>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    /// The name in the data layer. Defaults to the name.
    pub source: Atom,
    pub match_other_defaults: bool,
    pub sensitive: bool,
    pub filterable: Filterable,
    pub sortable: bool,
}
impl Attribute {
    /// `attribute :name, :type`
    pub fn new(name: impl Into<Atom>, type_: impl Into<TypeRef>) -> Self {
        let name = name.into();
        Attribute {
            name,
            type_: type_.into(),
            constraints: Keyword::new(),
            allow_nil: true,
            generated: false,
            primary_key: false,
            public: false,
            writable: true,
            always_select: false,
            select_by_default: true,
            default: None,
            update_default: None,
            description: None,
            labels: Labels::default(),
            source: name,
            match_other_defaults: false,
            sensitive: false,
            filterable: Filterable::Yes,
            sortable: true,
        }
    }
    /// `create_timestamp :name`
    pub fn create_timestamp(name: impl Into<Atom>) -> Self {
        Attribute {
            writable: false,
            default: Some(DefaultValue::utc_now()),
            match_other_defaults: true,
            allow_nil: false,
            ..Attribute::new(name, "utc_datetime_usec")
        }
    }
    /// `update_timestamp :name`
    pub fn update_timestamp(name: impl Into<Atom>) -> Self {
        Attribute {
            update_default: Some(DefaultValue::utc_now()),
            ..Attribute::create_timestamp(name)
        }
    }
    fn primary_key_of(name: impl Into<Atom>, type_: &str) -> Self {
        Attribute {
            public: true,
            writable: false,
            primary_key: true,
            allow_nil: false,
            ..Attribute::new(name, type_)
        }
    }
    /// `uuid_primary_key :name`
    pub fn uuid_primary_key(name: impl Into<Atom>) -> Self {
        Attribute { default: Some(DefaultValue::uuid()), ..Attribute::primary_key_of(name, "uuid") }
    }
    /// `uuid_v7_primary_key :name`
    pub fn uuid_v7_primary_key(name: impl Into<Atom>) -> Self {
        Attribute {
            default: Some(DefaultValue::uuid_v7()),
            ..Attribute::primary_key_of(name, "uuid_v7")
        }
    }
    /// `integer_primary_key :name`
    pub fn integer_primary_key(name: impl Into<Atom>) -> Self {
        Attribute { generated: true, ..Attribute::primary_key_of(name, "integer") }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelationshipType {
    HasOne,
    HasMany,
    BelongsTo,
    ManyToMany,
}
impl RelationshipType {
    pub fn as_str(&self) -> &'static str {
        match self {
            RelationshipType::HasOne => "has_one",
            RelationshipType::HasMany => "has_many",
            RelationshipType::BelongsTo => "belongs_to",
            RelationshipType::ManyToMany => "many_to_many",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cardinality {
    One,
    Many,
}
/// How to react when an authorization filter excludes records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuthorizeWith {
    Filter,
    Error,
}

/// Any kind of relationship. Options that only apply to one kind are documented as such.
#[derive(Clone)]
pub struct Relationship {
    pub name: Atom,
    pub type_: RelationshipType,
    /// Set by a transformer.
    pub source: Atom,
    pub destination: Option<ResourceRef>,
    /// Defaults per kind; for `has_many` and `has_one` to `<short name of the source>_id`.
    pub destination_attribute: Option<Atom>,
    /// Defaults to `:id`, and to `<name>_id` for `belongs_to`.
    pub source_attribute: Option<Atom>,
    pub validate_destination_attribute: bool,
    pub public: bool,
    pub writable: bool,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    /// `relationship_context`
    pub context: Map,
    pub not_found_message: Option<String>,
    pub violation_message: Option<String>,
    pub read_action: Option<Atom>,
    pub read_action_arguments: Map,
    pub domain: Option<crate::DomainRef>,
    pub filterable: bool,
    pub sortable: bool,
    /// All `filter` entities, combined with `and`.
    pub filter: Option<Expr>,
    pub sort: Option<crate::sort::SortInput>,
    pub default_sort: Option<crate::sort::SortInput>,
    pub could_be_related_at_creation: bool,
    pub authorize_read_with: AuthorizeWith,
    pub allow_forbidden_field: bool,
    pub temporal_keys: Option<(Option<Atom>, Option<Atom>)>,
    /// has_one, has_many
    pub no_attributes: bool,
    /// has_one, has_many
    pub manual: Option<Arc<dyn ManualRelationship>>,
    /// has_one, has_many: a path of relationships to traverse.
    pub through_path: Option<Vec<Atom>>,
    /// has_many
    pub limit: Option<usize>,
    /// has_one, has_many
    pub offset: Option<usize>,
    /// has_one: pick one out of many matching records.
    pub from_many: bool,
    /// has_one: `Some(false)` when the related record is expected to always exist.
    pub allow_nil: bool,
    /// The many to many relationship that this has_many was generated for.
    pub autogenerated_join_relationship_of: Option<Atom>,
    /// belongs_to
    pub primary_key: bool,
    /// belongs_to
    pub define_attribute: bool,
    /// belongs_to
    pub attribute_type: TypeRef,
    /// belongs_to, defaults to `writable`
    pub attribute_writable: Option<bool>,
    /// belongs_to, defaults to `public`
    pub attribute_public: Option<bool>,
    /// belongs_to
    pub attribute_always_select: bool,
    /// many_to_many: the join resource.
    pub through: Option<ResourceRef>,
    /// many_to_many
    pub join_relationship: Option<Atom>,
    /// many_to_many
    pub source_attribute_on_join_resource: Option<Atom>,
    /// many_to_many
    pub destination_attribute_on_join_resource: Option<Atom>,
}
impl Relationship {
    pub fn new(
        type_: RelationshipType,
        name: impl Into<Atom>,
        destination: Option<ResourceRef>,
    ) -> Self {
        let name = name.into();
        Relationship {
            name,
            type_,
            source: Atom::new(""),
            destination,
            destination_attribute: None,
            source_attribute: None,
            validate_destination_attribute: true,
            public: false,
            writable: true,
            description: None,
            labels: Labels::default(),
            context: Map::new(),
            not_found_message: None,
            violation_message: None,
            read_action: None,
            read_action_arguments: Map::new(),
            domain: None,
            filterable: true,
            sortable: true,
            filter: None,
            sort: None,
            default_sort: None,
            could_be_related_at_creation: false,
            authorize_read_with: AuthorizeWith::Filter,
            allow_forbidden_field: crate::config::get()
                .allow_forbidden_field_for_relationships_by_default,
            temporal_keys: None,
            no_attributes: false,
            manual: None,
            through_path: None,
            limit: None,
            offset: None,
            from_many: false,
            allow_nil: true,
            autogenerated_join_relationship_of: None,
            primary_key: false,
            define_attribute: true,
            attribute_type: crate::config::get().default_belongs_to_type.clone(),
            attribute_writable: None,
            attribute_public: None,
            attribute_always_select: false,
            through: None,
            join_relationship: None,
            source_attribute_on_join_resource: None,
            destination_attribute_on_join_resource: None,
        }
    }
    pub fn belongs_to(name: impl Into<Atom>, destination: impl Into<ResourceRef>) -> Self {
        Relationship::new(RelationshipType::BelongsTo, name, Some(destination.into()))
    }
    pub fn has_one(name: impl Into<Atom>, destination: impl Into<ResourceRef>) -> Self {
        Relationship::new(RelationshipType::HasOne, name, Some(destination.into()))
    }
    pub fn has_many(name: impl Into<Atom>, destination: impl Into<ResourceRef>) -> Self {
        Relationship::new(RelationshipType::HasMany, name, Some(destination.into()))
    }
    pub fn many_to_many(name: impl Into<Atom>, destination: impl Into<ResourceRef>) -> Self {
        Relationship::new(RelationshipType::ManyToMany, name, Some(destination.into()))
    }
    pub fn cardinality(&self) -> Cardinality {
        match self.type_ {
            RelationshipType::HasMany | RelationshipType::ManyToMany => Cardinality::Many,
            _ => Cardinality::One,
        }
    }
    pub fn is_many(&self) -> bool {
        self.cardinality() == Cardinality::Many
    }
    /// The destination resource. For `through` paths without one, it is where the path leads to.
    /// Panics when the path is not valid, which verifiers report.
    pub fn destination(&self) -> super::Resource {
        match &self.destination {
            Some(destination) => destination.get(),
            None => super::info::through_destination(self).unwrap_or_else(|| {
                panic!("{self:?} has neither a destination nor a valid `through` path")
            }),
        }
    }
    /// [`Relationship::destination`], or `None` where that panics.
    pub fn try_destination(&self) -> Option<super::Resource> {
        match &self.destination {
            Some(destination) => destination.try_get(),
            None => super::info::through_destination(self),
        }
    }
    /// The source attribute. Only valid after the resource was built.
    pub fn source_attribute(&self) -> Atom {
        self.source_attribute.unwrap_or_else(|| Atom::new("id"))
    }
    /// The destination attribute. Only valid after the resource was built.
    pub fn destination_attribute(&self) -> Atom {
        self.destination_attribute.unwrap_or_else(|| Atom::new("id"))
    }
    /// The attribute of the join resource that refers to the source of a many to many relationship.
    /// Only valid after the resource was built.
    pub fn source_attribute_on_join_resource(&self) -> Atom {
        self.source_attribute_on_join_resource
            .expect("many_to_many relationships have a source attribute on the join resource")
    }
    /// The attribute of the join resource that refers to the destination of a many to many
    /// relationship. Defaults to `<short name of the destination>_id`.
    pub fn destination_attribute_on_join_resource(&self) -> Atom {
        self.destination_attribute_on_join_resource.unwrap_or_else(|| {
            let name = super::info::default_short_name(self.destination().name());
            Atom::new(&format!("{name}_id"))
        })
    }
    /// The join resource of a many to many relationship.
    pub fn through(&self) -> super::Resource {
        self.through.expect("many_to_many relationships have a join resource").get()
    }
    pub fn source(&self) -> super::Resource {
        super::Resource::lookup(self.source).expect("the source resource is built")
    }
}
impl PartialEq for Relationship {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.source == other.source
    }
}
impl fmt::Debug for Relationship {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Relationship<{} {}.{}>", self.type_.as_str(), self.source, self.name)
    }
}

/// How an action or calculation treats tenants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MultitenancyMode {
    /// A tenant is required.
    #[default]
    Enforce,
    /// Works with or without a tenant.
    AllowGlobal,
    /// Ignores the tenant.
    Bypass,
    /// Ignores the tenant, also for everything related.
    BypassAll,
}

/// A list of names, or all of them (`:*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Accept {
    All,
    Names(Vec<Atom>),
}
impl From<&[&str]> for Accept {
    fn from(value: &[&str]) -> Self {
        Accept::Names(value.iter().map(|n| Atom::new(n)).collect())
    }
}
impl<const N: usize> From<[&str; N]> for Accept {
    fn from(value: [&str; N]) -> Self {
        Accept::from(&value[..])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActionType {
    Create,
    Read,
    Update,
    Destroy,
    /// A generic action.
    Action,
}
impl ActionType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ActionType::Create => "create",
            ActionType::Read => "read",
            ActionType::Update => "update",
            ActionType::Destroy => "destroy",
            ActionType::Action => "action",
        }
    }
    pub fn as_atom(&self) -> Atom {
        Atom::new(self.as_str())
    }
}

/// An entry of `defaults [...]`.
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultAction {
    pub type_: ActionType,
    pub accept: Option<Accept>,
}
impl DefaultAction {
    pub fn new(type_: ActionType) -> Self {
        DefaultAction { type_, accept: None }
    }
    /// `create: :*` or `update: [:title]`
    pub fn accepting(type_: ActionType, accept: impl Into<Accept>) -> Self {
        DefaultAction { type_, accept: Some(accept.into()) }
    }
}

/// An argument of an action, calculation or signal.
#[derive(Clone, Debug, PartialEq)]
pub struct Argument {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Keyword,
    pub allow_nil: bool,
    pub public: bool,
    pub sensitive: bool,
    pub default: Option<DefaultValue>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    /// Calculation arguments only: whether an expression can be given for the argument.
    pub allow_expr: bool,
}
impl Argument {
    pub fn new(name: impl Into<Atom>, type_: impl Into<TypeRef>) -> Self {
        Argument {
            name: name.into(),
            type_: type_.into(),
            constraints: Keyword::new(),
            allow_nil: true,
            public: true,
            sensitive: false,
            default: None,
            description: None,
            labels: Labels::default(),
            allow_expr: false,
        }
    }
}

/// Metadata returned by an action.
#[derive(Clone, Debug, PartialEq)]
pub struct Metadata {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Keyword,
    pub allow_nil: bool,
    pub default: Option<DefaultValue>,
    pub description: Option<String>,
}
impl Metadata {
    pub fn new(name: impl Into<Atom>, type_: impl Into<TypeRef>) -> Self {
        Metadata {
            name: name.into(),
            type_: type_.into(),
            constraints: Keyword::new(),
            allow_nil: true,
            default: None,
            description: None,
        }
    }
}

/// A `change` in an action, pipeline, or the global `changes` section.
#[derive(Clone)]
pub struct ChangeDef {
    pub change: Arc<dyn Change>,
    /// Global changes only. Defaults to create and update.
    pub on: Vec<ActionType>,
    pub only_when_valid: bool,
    pub description: Option<String>,
    pub always_atomic: bool,
    pub where_: Vec<Arc<dyn Validation>>,
    /// Where it was written.
    pub location: Option<Location>,
}
impl ChangeDef {
    pub fn new(change: impl super::change::IntoChange) -> Self {
        ChangeDef {
            change: change.into_change(),
            on: vec![ActionType::Create, ActionType::Update],
            only_when_valid: false,
            description: None,
            always_atomic: false,
            where_: vec![],
            location: None,
        }
    }
}

/// A `validate` in an action, pipeline, or the global `validations` section.
#[derive(Clone)]
pub struct ValidationDef {
    pub validation: Arc<dyn Validation>,
    /// Global validations only. Defaults to create and update.
    pub on: Vec<ActionType>,
    pub only_when_valid: bool,
    pub description: Option<String>,
    pub message: Option<String>,
    pub before_action: bool,
    pub always_atomic: bool,
    pub where_: Vec<Arc<dyn Validation>>,
    /// Where it was written.
    pub location: Option<Location>,
}
impl ValidationDef {
    pub fn new(validation: impl super::validation::IntoValidation) -> Self {
        ValidationDef {
            validation: validation.into_validation(),
            on: vec![ActionType::Create, ActionType::Update],
            only_when_valid: false,
            description: None,
            message: None,
            before_action: false,
            always_atomic: false,
            where_: vec![],
            location: None,
        }
    }
}

/// A `prepare` in an action, pipeline, or the global `preparations` section.
#[derive(Clone)]
pub struct PreparationDef {
    pub preparation: Arc<dyn Preparation>,
    /// Read or generic actions. Defaults to read.
    pub on: Vec<ActionType>,
    pub only_when_valid: bool,
    pub where_: Vec<Arc<dyn Validation>>,
    /// Where it was written.
    pub location: Option<Location>,
}
impl PreparationDef {
    pub fn new(preparation: impl super::preparation::IntoPreparation) -> Self {
        PreparationDef {
            preparation: preparation.into_preparation(),
            on: vec![ActionType::Read],
            only_when_valid: false,
            where_: vec![],
            location: None,
        }
    }
}

/// `pipe_through [:a, :b], where: ..`
#[derive(Clone)]
pub struct PipeThrough {
    pub names: Vec<Atom>,
    pub where_: Vec<Arc<dyn Validation>>,
}

/// One step of an action, in declaration order.
#[derive(Clone)]
pub enum ActionStep {
    Change(ChangeDef),
    Validation(ValidationDef),
    Preparation(PreparationDef),
    /// Replaced by the entities of the pipelines by a transformer.
    PipeThrough(PipeThrough),
    /// Replaced by a change or preparation that emits the signal by a transformer, which also adds
    /// it to [`Action::emits`].
    Emit(Emit),
}

/// A reusable set of changes, validations and preparations.
#[derive(Clone)]
pub struct Pipeline {
    pub name: Atom,
    pub description: Option<String>,
    pub steps: Vec<ActionStep>,
}

/// Which fields an upsert overwrites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpsertFields {
    Fields(Vec<Atom>),
    ReplaceAll,
    Replace(Vec<Atom>),
    ReplaceAllExcept(Vec<Atom>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BulkStrategy {
    /// One statement for all records.
    Atomic,
    /// One statement per batch of records.
    AtomicBatches,
    /// Load the records and update them one batch at a time.
    Stream,
}

/// Whether a page includes the total count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Countable {
    Yes,
    No,
    ByDefault,
}

#[derive(Clone, Debug)]
pub struct Pagination {
    pub keyset: bool,
    pub offset: bool,
    /// `None` lets the data layer decide.
    pub via_data_layer: Option<bool>,
    pub default_limit: Option<usize>,
    pub countable: Countable,
    pub max_page_size: Option<usize>,
    pub stable_sort: Option<crate::sort::SortInput>,
    pub required: bool,
    pub paginate_by_default: bool,
}
impl Default for Pagination {
    fn default() -> Self {
        Pagination {
            keyset: false,
            offset: false,
            via_data_layer: None,
            default_limit: None,
            countable: Countable::Yes,
            max_page_size: Some(250),
            stable_sort: None,
            required: true,
            paginate_by_default: false,
        }
    }
}

/// The manual implementation of an action.
#[derive(Clone)]
pub enum Manual {
    Create(Arc<dyn ManualCreate>),
    Read(Arc<dyn ManualRead>),
    Update(Arc<dyn ManualUpdate>),
    Destroy(Arc<dyn ManualDestroy>),
}

/// Transforms errors of an action. Returns the replacement errors; an empty list ignores the error.
pub type ErrorHandler =
    Arc<dyn Fn(&crate::Subject, crate::AshError) -> Vec<crate::AshError> + Send + Sync>;
/// Changes the data layer query right before it runs.
pub type ModifyQuery = Arc<
    dyn Fn(&crate::Query, crate::data_layer::DlQuery) -> crate::Result<crate::data_layer::DlQuery>
        + Send
        + Sync,
>;

/// An action of any type. Options that only apply to some types are documented as such.
#[derive(Clone)]
pub struct Action {
    pub name: Atom,
    pub type_: ActionType,
    pub primary: bool,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    /// Defaults to true for create, update and destroy when the data layer supports it.
    pub transaction: Option<bool>,
    pub touches_resources: Vec<ResourceRef>,
    /// Input names to ignore; [`Accept::All`] ignores every unknown input.
    pub skip_unknown_inputs: Accept,
    pub public: bool,
    pub arguments: Vec<Argument>,
    pub metadata: Vec<Metadata>,
    /// Changes and validations of create, update and destroy actions; preparations and validations
    /// of read and generic actions; in order.
    pub steps: Vec<ActionStep>,
    /// The signals the action emits. Declare them with [`ActionStep::Emit`]; ones that are only
    /// listed here are emitted after all other steps.
    pub emits: Vec<Emit>,
    pub error_handler: Option<ErrorHandler>,
    pub skip_global_validations: bool,
    /// All types but generic actions.
    pub multitenancy: MultitenancyMode,
    pub manual: Option<Manual>,

    // Create, update and destroy
    /// `None` means the `default_accept`, or nothing.
    pub accept: Option<Accept>,
    pub action_select: Option<Vec<Atom>>,
    pub require_attributes: Vec<Atom>,
    pub allow_nil_input: Vec<Atom>,
    pub delay_global_validations: bool,
    pub notifiers: Vec<&'static dyn crate::notifier::Notifier>,

    // Create
    pub upsert: bool,
    pub upsert_identity: Option<Atom>,
    pub upsert_fields: Option<UpsertFields>,
    pub upsert_condition: Option<Expr>,
    pub return_skipped_upsert: bool,
    pub allow_post_action_authorization: bool,

    // Update and destroy
    pub require_atomic: bool,
    pub atomic_upgrade: bool,
    pub atomic_upgrade_with: Option<Atom>,
    pub minimum_bulk_strategy: Option<BulkStrategy>,

    // Destroy
    pub soft: bool,

    // Read
    pub get: bool,
    pub get_by: Vec<Atom>,
    /// All `filter` entities, combined with `and`.
    pub filter: Option<Expr>,
    pub pagination: Option<Pagination>,
    /// Milliseconds
    pub timeout: Option<u64>,
    pub modify_query: Option<ModifyQuery>,

    // Generic
    pub returns: Option<TypeRef>,
    pub constraints: Keyword,
    pub allow_nil: bool,
    pub run: Option<Arc<dyn ActionImpl>>,
    /// Where it was written.
    pub location: Option<Location>,
    /// Where its `run` or `manual` was written.
    pub run_location: Option<Location>,
}
impl Action {
    pub fn new(type_: ActionType, name: impl Into<Atom>) -> Self {
        Action {
            name: name.into(),
            type_,
            primary: false,
            description: None,
            labels: Labels::default(),
            transaction: None,
            touches_resources: vec![],
            skip_unknown_inputs: Accept::Names(vec![]),
            public: true,
            arguments: vec![],
            metadata: vec![],
            steps: vec![],
            emits: vec![],
            error_handler: None,
            skip_global_validations: false,
            multitenancy: MultitenancyMode::Enforce,
            manual: None,
            accept: None,
            action_select: None,
            require_attributes: vec![],
            allow_nil_input: vec![],
            delay_global_validations: false,
            notifiers: vec![],
            upsert: false,
            upsert_identity: None,
            upsert_fields: None,
            upsert_condition: None,
            return_skipped_upsert: false,
            allow_post_action_authorization: false,
            require_atomic: crate::config::get().require_atomic_by_default,
            atomic_upgrade: false,
            atomic_upgrade_with: None,
            minimum_bulk_strategy: None,
            soft: false,
            get: false,
            get_by: vec![],
            filter: None,
            pagination: None,
            timeout: None,
            modify_query: None,
            returns: None,
            constraints: Keyword::new(),
            allow_nil: false,
            run: None,
            location: None,
            run_location: None,
        }
    }
    pub fn create(name: impl Into<Atom>) -> Self {
        Action::new(ActionType::Create, name)
    }
    pub fn read(name: impl Into<Atom>) -> Self {
        Action::new(ActionType::Read, name)
    }
    pub fn update(name: impl Into<Atom>) -> Self {
        Action::new(ActionType::Update, name)
    }
    pub fn destroy(name: impl Into<Atom>) -> Self {
        Action::new(ActionType::Destroy, name)
    }
    /// A generic action.
    pub fn generic(name: impl Into<Atom>) -> Self {
        Action::new(ActionType::Action, name)
    }
    /// Applies any change to the definition. Builder style.
    pub fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
    pub fn argument(&self, name: impl Into<Atom>) -> Option<&Argument> {
        let name = name.into();
        self.arguments.iter().find(|a| a.name == name)
    }
    /// The accepted attributes. Only valid after the resource was built.
    pub fn accepted(&self) -> &[Atom] {
        match &self.accept {
            Some(Accept::Names(names)) => names,
            _ => &[],
        }
    }
    pub fn is_manual(&self) -> bool {
        self.manual.is_some()
    }
    /// Whether the action runs in a transaction. Only valid after the resource was built.
    pub fn is_transactional(&self) -> bool {
        self.transaction.unwrap_or(false)
    }
    /// The changes of a create, update or destroy action.
    pub fn changes(&self) -> impl Iterator<Item = &ChangeDef> {
        self.steps.iter().filter_map(|step| match step {
            ActionStep::Change(change) => Some(change),
            _ => None,
        })
    }
    pub fn validations(&self) -> impl Iterator<Item = &ValidationDef> {
        self.steps.iter().filter_map(|step| match step {
            ActionStep::Validation(validation) => Some(validation),
            _ => None,
        })
    }
    /// The preparations of a read or generic action.
    pub fn preparations(&self) -> impl Iterator<Item = &PreparationDef> {
        self.steps.iter().filter_map(|step| match step {
            ActionStep::Preparation(preparation) => Some(preparation),
            _ => None,
        })
    }
    /// Update actions, and soft destroys.
    pub fn is_update_like(&self) -> bool {
        self.type_ == ActionType::Update || (self.type_ == ActionType::Destroy && self.soft)
    }
}
impl PartialEq for Action {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.type_ == other.type_
    }
}
impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Action<{} {:?}>", self.type_.as_str(), self.name)
    }
}

/// A named calculation on a resource.
#[derive(Clone)]
pub struct CalculationDef {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Keyword,
    pub calculation: Arc<dyn Calculation>,
    pub arguments: Vec<Argument>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub allow_nil: bool,
    /// Whether the value is stored in a field of the record.
    pub field: bool,
    pub filterable: Filterable,
    pub sortable: bool,
    pub sensitive: bool,
    pub authorize: bool,
    pub multitenancy: Option<MultitenancyMode>,
    pub load: crate::load::LoadStatement,
    pub public: bool,
    pub async_: bool,
    /// Where it was written.
    pub location: Option<Location>,
}
impl CalculationDef {
    pub fn new(
        name: impl Into<Atom>,
        type_: impl Into<TypeRef>,
        calculation: impl super::calculation::IntoCalculation,
    ) -> Self {
        CalculationDef {
            name: name.into(),
            type_: type_.into(),
            constraints: Keyword::new(),
            calculation: calculation.into_calculation(),
            arguments: vec![],
            description: None,
            labels: Labels::default(),
            allow_nil: true,
            field: true,
            filterable: Filterable::Yes,
            sortable: true,
            sensitive: false,
            authorize: false,
            multitenancy: None,
            load: Default::default(),
            public: false,
            async_: false,
            location: None,
        }
    }
}
impl PartialEq for CalculationDef {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.type_ == other.type_
    }
}
impl fmt::Debug for CalculationDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Calculation<{:?}, {:?}>", self.name, self.type_)
    }
}

/// The kinds of aggregates.
#[derive(Clone, Debug, PartialEq)]
pub enum AggregateKind {
    Count,
    First,
    Sum,
    List,
    Avg,
    Max,
    Min,
    Exists,
    /// A custom aggregate of the given type, implemented by the data layer through
    /// [`CustomAggregate`].
    Custom(TypeRef),
}
impl AggregateKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AggregateKind::Count => "count",
            AggregateKind::First => "first",
            AggregateKind::Sum => "sum",
            AggregateKind::List => "list",
            AggregateKind::Avg => "avg",
            AggregateKind::Max => "max",
            AggregateKind::Min => "min",
            AggregateKind::Exists => "exists",
            AggregateKind::Custom(_) => "custom",
        }
    }
}
/// The implementation of a custom aggregate.
pub trait CustomAggregate: Send + Sync + 'static {
    fn describe(&self) -> String;
    /// Computes the aggregate in memory over the field values of the related records.
    fn aggregate(&self, _values: &[Value]) -> crate::Result<Value> {
        Err(crate::AshError::framework(format!(
            "{} can not be computed in memory",
            self.describe()
        )))
    }
    /// How stable the stored form of an aggregated field has to be.
    fn min_storage_stability(&self) -> crate::types::StorageStability {
        crate::types::StorageStability::Stable
    }
    /// For downcasting to data layer specific aggregates.
    fn as_any(&self) -> &dyn std::any::Any;
}

/// What an aggregate runs over.
#[derive(Clone, Debug, PartialEq)]
pub enum AggregateTarget {
    Relationship(Vec<Atom>),
    /// An unrelated resource.
    Resource(ResourceRef),
}

/// A named aggregate on a resource.
#[derive(Clone)]
pub struct AggregateDef {
    pub name: Atom,
    pub kind: AggregateKind,
    pub target: AggregateTarget,
    pub field: Option<Atom>,
    pub filter: Option<Expr>,
    pub sort: Option<crate::sort::SortInput>,
    pub read_action: Option<Atom>,
    pub default: Option<DefaultValue>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub public: bool,
    pub uniq: bool,
    pub include_nil: bool,
    pub implementation: Option<Arc<dyn CustomAggregate>>,
    pub constraints: Keyword,
    pub join_filters: Vec<(Vec<Atom>, Expr)>,
    pub authorize: bool,
    pub filterable: Filterable,
    pub sortable: bool,
    pub sensitive: bool,
    pub multitenancy: Option<MultitenancyMode>,
}
impl AggregateDef {
    pub fn new(name: impl Into<Atom>, kind: AggregateKind, target: AggregateTarget) -> Self {
        AggregateDef {
            name: name.into(),
            kind,
            target,
            field: None,
            filter: None,
            sort: None,
            read_action: None,
            default: None,
            description: None,
            labels: Labels::default(),
            public: false,
            uniq: false,
            include_nil: false,
            implementation: None,
            constraints: Keyword::new(),
            join_filters: vec![],
            authorize: true,
            filterable: Filterable::Yes,
            sortable: true,
            sensitive: false,
            multitenancy: None,
        }
    }
    /// The relationship path, empty for unrelated aggregates.
    pub fn relationship_path(&self) -> &[Atom] {
        match &self.target {
            AggregateTarget::Relationship(path) => path,
            AggregateTarget::Resource(_) => &[],
        }
    }
    pub fn related(&self) -> bool {
        matches!(self.target, AggregateTarget::Relationship(_))
    }
}
impl PartialEq for AggregateDef {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.kind == other.kind && self.target == other.target
    }
}
impl fmt::Debug for AggregateDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Aggregate<{:?}, {} {:?}>", self.name, self.kind.as_str(), self.target)
    }
}

/// A set of attributes that uniquely identifies a record.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub name: Atom,
    pub keys: Vec<Atom>,
    pub description: Option<String>,
    pub field_names: Option<Vec<Atom>>,
    pub message: Option<String>,
    pub eager_check: bool,
    pub eager_check_with: Option<crate::DomainRef>,
    pub where_: Option<Expr>,
    pub pre_check: bool,
    pub pre_check_with: Option<crate::DomainRef>,
    pub nils_distinct: bool,
    pub all_tenants: bool,
}
impl Identity {
    pub fn new(name: impl Into<Atom>, keys: &[&str]) -> Self {
        Identity {
            name: name.into(),
            keys: keys.iter().map(|k| Atom::new(k)).collect(),
            description: None,
            field_names: None,
            message: None,
            eager_check: false,
            eager_check_with: None,
            where_: None,
            pre_check: false,
            pre_check_with: None,
            nils_distinct: true,
            all_tenants: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultitenancyStrategy {
    /// The data layer separates tenants.
    Context,
    /// An attribute holds the tenant, and is filtered on.
    Attribute,
}
pub type TenantFn = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

#[derive(Clone)]
pub struct Multitenancy {
    pub strategy: MultitenancyStrategy,
    pub attribute: Option<Atom>,
    pub global: bool,
    /// Converts a tenant to the attribute value.
    pub parse_attribute: Option<TenantFn>,
    /// Converts an attribute value to the tenant.
    pub tenant_from_attribute: Option<TenantFn>,
}
impl Default for Multitenancy {
    fn default() -> Self {
        Multitenancy {
            strategy: MultitenancyStrategy::Context,
            attribute: None,
            global: false,
            parse_attribute: None,
            tenant_from_attribute: None,
        }
    }
}

/// The `temporal` section. Only the context strategy exists.
#[derive(Clone, Debug, PartialEq)]
pub struct Temporal {
    /// The period attribute, `valid_at` by default.
    pub attribute: Atom,
    pub recorded_at: Option<Atom>,
}
impl Default for Temporal {
    fn default() -> Self {
        Temporal { attribute: Atom::new("valid_at"), recorded_at: None }
    }
}

/// The functions generated for a code interface definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceFunction {
    /// `input_to_*`, `query_to_*`, `changeset_to_*`
    Subject,
    Can,
    CanQuestion,
    Action,
    ActionBang,
}

/// A positional argument of a code interface function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceArg {
    Required(Atom),
    Optional(Atom),
}
impl InterfaceArg {
    pub fn name(&self) -> Atom {
        match self {
            InterfaceArg::Required(name) | InterfaceArg::Optional(name) => *name,
        }
    }
}

/// `define :name, action: ..`
#[derive(Clone)]
pub struct Interface {
    pub name: Atom,
    /// Defaults to the name.
    pub action: Atom,
    pub get: bool,
    pub get_by: Vec<Atom>,
    pub get_by_identity: Option<Atom>,
    pub not_found_error: bool,
    pub args: Vec<InterfaceArg>,
    pub custom_inputs: Vec<CustomInput>,
    pub exclude_inputs: Vec<Atom>,
    pub default_options: Option<Arc<dyn Fn() -> crate::Opts + Send + Sync>>,
    pub functions: Vec<InterfaceFunction>,
    pub require_reference: bool,
    pub namespace: Option<Atom>,
}
impl Interface {
    pub fn new(name: impl Into<Atom>) -> Self {
        let name = name.into();
        Interface {
            name,
            action: name,
            get: false,
            get_by: vec![],
            get_by_identity: None,
            not_found_error: true,
            args: vec![],
            custom_inputs: vec![],
            exclude_inputs: vec![],
            default_options: None,
            functions: vec![
                InterfaceFunction::Subject,
                InterfaceFunction::Can,
                InterfaceFunction::CanQuestion,
                InterfaceFunction::Action,
                InterfaceFunction::ActionBang,
            ],
            require_reference: true,
            namespace: None,
        }
    }
}

/// An additional input of a code interface function.
#[derive(Clone)]
pub struct CustomInput {
    pub argument: Argument,
    /// Set another input to this value.
    pub transform_to: Option<Atom>,
    pub transform_using: Option<Arc<dyn Fn(Value) -> crate::Result<Value> + Send + Sync>>,
}

/// An argument of a calculation interface: a value for an argument or a ref of the calculation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalculationInterfaceArg {
    /// `:name`: sets the argument and the ref.
    Name(Atom),
    Arg(Atom),
    Ref(Atom),
    /// `:_record`
    Record,
    /// Uses the default of the argument or attribute when it is not given.
    Optional(Box<CalculationInterfaceArg>),
    OptionalWithDefault(Box<CalculationInterfaceArg>, Value),
}

/// `define_calculation :name, calculation: .., args: [..]`
#[derive(Clone)]
pub struct CalculationInterface {
    pub name: Atom,
    /// Defaults to the name.
    pub calculation: Atom,
    pub args: Vec<CalculationInterfaceArg>,
    pub exclude_inputs: Vec<Atom>,
    pub custom_inputs: Vec<CustomInput>,
    pub namespace: Option<Atom>,
}
impl CalculationInterface {
    pub fn new(name: impl Into<Atom>) -> Self {
        let name = name.into();
        CalculationInterface {
            name,
            calculation: name,
            args: vec![],
            exclude_inputs: vec![],
            custom_inputs: vec![],
            namespace: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignalPhase {
    BeforeAction,
    AfterAction,
    AfterTransaction,
}
impl SignalPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalPhase::BeforeAction => "before_action",
            SignalPhase::AfterAction => "after_action",
            SignalPhase::AfterTransaction => "after_transaction",
        }
    }
}

/// `emit SignalModule, :signal`
#[derive(Clone)]
pub struct Emit {
    pub signal_module: crate::signals::SignalsRef,
    pub signal: Atom,
    pub phase: SignalPhase,
    /// `(signal field, record field)`
    pub fields: Vec<(Atom, Atom)>,
    /// `(signal field, value or template)`
    pub values: Vec<(Atom, Expr)>,
    pub where_: Vec<Arc<dyn Validation>>,
    pub dynamic: bool,
    pub description: Option<String>,
    /// Where it was written.
    pub location: Option<Location>,
}
impl Emit {
    pub fn new(signal_module: crate::signals::SignalsRef, signal: impl Into<Atom>) -> Self {
        Emit {
            signal_module,
            signal: signal.into(),
            phase: SignalPhase::AfterAction,
            fields: vec![],
            values: vec![],
            where_: vec![],
            dynamic: false,
            description: None,
            location: None,
        }
    }
}

/// `on :signal, :name` inside of `signals_in { from Module { .. } }`
#[derive(Clone)]
pub struct SignalListener {
    pub name: Atom,
    pub signal_module: crate::signals::SignalsRef,
    pub signal: Atom,
    /// Defaults to the name.
    pub action: Atom,
    pub action_type: Option<ActionType>,
    /// Set by a transformer.
    pub resource: Atom,
    pub description: Option<String>,
    pub argument: Option<Atom>,
    pub inputs: Option<Vec<(Atom, Atom)>>,
    pub read_action: Option<Atom>,
    pub delivery: Arc<dyn crate::signals::Delivery>,
    pub args: Vec<(Atom, Atom)>,
    pub get_by: Vec<(Atom, Atom)>,
    pub batch: bool,
}
impl SignalListener {
    pub fn new(
        signal_module: crate::signals::SignalsRef,
        signal: impl Into<Atom>,
        name: impl Into<Atom>,
    ) -> Self {
        let name = name.into();
        SignalListener {
            name,
            signal_module,
            signal: signal.into(),
            action: name,
            action_type: None,
            resource: Atom::new(""),
            description: None,
            argument: None,
            inputs: None,
            read_action: None,
            delivery: Arc::new(crate::signals::Inline),
            args: vec![],
            get_by: vec![],
            batch: false,
        }
    }
}
impl fmt::Debug for SignalListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#SignalListener<{}.{} on {:?}>", self.resource, self.name, self.signal)
    }
}
