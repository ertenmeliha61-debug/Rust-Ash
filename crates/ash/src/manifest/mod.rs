//! A description of everything that clients can use (`Ash.Info.Manifest`).
//!
//! [`Manifest::generate`] starts at the actions of an application, follows the types of their inputs
//! and results, and describes every resource and type that it finds on the way. Generators of API
//! clients and documentation work with the result, or with its JSON representation
//! ([`Manifest::to_json`]), which is the same as the one of Ash for Elixir.
//!
//! ```
//! use ash::manifest::{Manifest, ManifestOpts};
//! use ash::prelude::*;
//!
//! resource! {
//!     pub Todo, domain: Todos, data_layer: Ets;
//!     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
//!     actions { defaults [:read] }
//! }
//! # domain! { pub Todos; resources { resource Todo } }
//!
//! # fn main() {
//! let manifest = Manifest::generate(&ManifestOpts::new().action_entrypoints([(Todo, "read")]));
//! let mut fields = vec![];
//! for resource in &manifest.resources {
//!     for field in resource.all_fields() {
//!         fields.push(format!("{}: {}", field.name, field.type_.name));
//!     }
//! }
//! assert_eq!(fields, ["id: UUID", "title: String"]);
//! # }
//! ```
//!
//! Every struct has a `custom` map that Ash leaves alone, for the data of extensions.

mod action;
mod capabilities;
pub mod generator;
mod json;
mod resource;
mod types;

pub use action::{Action, Argument, Entrypoint, Metadata, Pagination};
pub use capabilities::{
    Applicable, ArgSpec, ArgumentSignature, CustomExpression, FilterCapabilities, Function,
    FunctionSignatures, Operator, Rhs, SortCapabilities,
};
pub use resource::{Field, FieldKind, Multitenancy, Relationship, Resource};
pub use types::{Member, Type, TypeField, TypeKind};

use crate::{AshError, Atom, Domain, Map, Result, TypeRef};
use std::collections::HashMap;
use std::ops::Deref;

/// The version of the JSON representation. It changes when tools have to react to a difference.
pub const SCHEMA_VERSION: &str = "1.0.0";

/// The resources, types and actions that clients can use, and how fields can be filtered and
/// sorted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    /// Resources that belong to a domain, sorted by name.
    pub resources: Vec<Resource>,
    /// The definitions of types with a name (enums and new types), and then of embedded resources,
    /// both sorted by name. Fields only [refer](TypeKind::TypeRef) to them.
    pub types: Vec<Type>,
    /// The actions, sorted by the names of the resource and of the action.
    pub entrypoints: Vec<Entrypoint>,
    pub filter_capabilities: Option<FilterCapabilities>,
    pub sort_capabilities: Option<SortCapabilities>,
    pub custom: Map,
}

/// Something private that a manifest should describe as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    pub private_attributes: bool,
    pub private_calculations: bool,
    pub private_aggregates: bool,
    pub private_relationships: bool,
    pub private_arguments: bool,
    /// Without it, private actions are left out even when they are listed as entrypoints.
    pub private_actions: bool,
}
impl Visibility {
    /// Everything, no matter whether it is public.
    pub const ALL: Visibility = Visibility {
        private_attributes: true,
        private_calculations: true,
        private_aggregates: true,
        private_relationships: true,
        private_arguments: true,
        private_actions: true,
    };
}

/// An action that clients can call.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionEntrypoint {
    pub resource: crate::Resource,
    pub action: Atom,
    /// Passed on to [`Entrypoint::config`].
    pub config: Map,
}
impl ActionEntrypoint {
    pub fn new(resource: impl Into<crate::Resource>, action: impl Into<Atom>) -> Self {
        ActionEntrypoint { resource: resource.into(), action: action.into(), config: Map::new() }
    }
    pub fn config(mut self, config: impl Into<Map>) -> Self {
        self.config = config.into();
        self
    }
}
impl<R: Into<crate::Resource>, A: Into<Atom>> From<(R, A)> for ActionEntrypoint {
    fn from((resource, action): (R, A)) -> Self {
        ActionEntrypoint::new(resource, action)
    }
}

/// What a manifest describes.
#[derive(Clone, Debug, Default)]
pub struct ManifestOpts {
    /// Defaults to the [configured domains](crate::config::Config::domains).
    pub domains: Option<Vec<Domain>>,
    /// The actions that clients can call, from any resource. An action can be listed several times
    /// with different configurations. Defaults to all actions of the domains.
    pub action_entrypoints: Option<Vec<ActionEntrypoint>>,
    /// Resources to describe even if nothing refers to them, with everything they refer to.
    pub always_resources: Vec<crate::Resource>,
    /// Types to describe even if nothing refers to them.
    pub always_types: Vec<TypeRef>,
    /// Only what is public is described by default.
    pub visibility: Visibility,
}
impl ManifestOpts {
    pub fn new() -> Self {
        ManifestOpts::default()
    }
    pub fn domains(mut self, domains: impl IntoIterator<Item = Domain>) -> Self {
        self.domains = Some(domains.into_iter().collect());
        self
    }
    pub fn action_entrypoints<E: Into<ActionEntrypoint>>(
        mut self,
        entrypoints: impl IntoIterator<Item = E>,
    ) -> Self {
        self.action_entrypoints = Some(entrypoints.into_iter().map(Into::into).collect());
        self
    }
    pub fn always_resource(mut self, resource: impl Into<crate::Resource>) -> Self {
        self.always_resources.push(resource.into());
        self
    }
    pub fn always_type(mut self, type_: impl Into<TypeRef>) -> Self {
        self.always_types.push(type_.into());
        self
    }
    pub fn visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }
}

impl Manifest {
    pub fn generate(opts: &ManifestOpts) -> Manifest {
        generator::generate(opts)
    }

    /// The resources by the resource that they describe.
    pub fn resource_lookup(&self) -> ResourceLookup<'_> {
        ResourceLookup(self.resources.iter().map(|r| (r.module, r)).collect())
    }
    /// The actions by resource and name.
    pub fn action_lookup(&self) -> HashMap<(crate::Resource, Atom), &Action> {
        self.entrypoints.iter().map(|e| ((e.resource, e.action.name), &e.action)).collect()
    }
    /// The definitions of named types and embedded resources.
    pub fn type_lookup(&self) -> TypeLookup<'_> {
        TypeLookup(self.types.iter().filter_map(|t| Some((t.module.clone()?, t))).collect())
    }
    /// The operators by symbol.
    pub fn operator_lookup(&self) -> HashMap<Atom, &Operator> {
        let operators = self.filter_capabilities.iter().flat_map(|c| &c.operators);
        operators.map(|o| (o.name, o)).collect()
    }
    /// The functions by name.
    pub fn function_lookup(&self) -> HashMap<Atom, &Function> {
        let functions = self.filter_capabilities.iter().flat_map(|c| &c.functions);
        functions.map(|f| (f.name, f)).collect()
    }
    /// The custom expressions by name.
    pub fn custom_expression_lookup(&self) -> HashMap<Atom, &CustomExpression> {
        let expressions = self.filter_capabilities.iter().flat_map(|c| &c.custom_expressions);
        expressions.map(|e| (e.name, e)).collect()
    }

    /// The operators that a field can be filtered with, none when it is not filterable. Fails when
    /// there is no such field.
    pub fn applicable_filter_operators(
        &self,
        resource: impl Into<crate::Resource>,
        field: impl Into<Atom>,
    ) -> Result<&[Applicable]> {
        let field = self.require_field(resource.into(), field.into())?;
        Ok(field.filter_operators.as_deref().unwrap_or_default())
    }
    /// [`Manifest::applicable_filter_operators`] for functions.
    pub fn applicable_filter_functions(
        &self,
        resource: impl Into<crate::Resource>,
        field: impl Into<Atom>,
    ) -> Result<&[Applicable]> {
        let field = self.require_field(resource.into(), field.into())?;
        Ok(field.filter_functions.as_deref().unwrap_or_default())
    }
    /// [`Manifest::applicable_filter_operators`] for custom expressions.
    pub fn applicable_filter_custom_expressions(
        &self,
        resource: impl Into<crate::Resource>,
        field: impl Into<Atom>,
    ) -> Result<&[Applicable]> {
        let field = self.require_field(resource.into(), field.into())?;
        Ok(field.filter_custom_expressions.as_deref().unwrap_or_default())
    }
    fn require_field(&self, resource: crate::Resource, name: Atom) -> Result<&Field> {
        let found = self.resources.iter().find(|r| r.module == resource).ok_or_else(|| {
            AshError::framework(format!("Resource {resource:?} not found in manifest"))
        })?;
        found.field(name).ok_or_else(|| {
            AshError::framework(format!("Field {name:?} not found on resource {resource:?}"))
        })
    }
}

/// The resources of a manifest, for many lookups. See [`Manifest::resource_lookup`].
#[derive(Clone, Debug)]
pub struct ResourceLookup<'a>(HashMap<crate::Resource, &'a Resource>);
impl<'a> ResourceLookup<'a> {
    pub fn resource(&self, resource: impl Into<crate::Resource>) -> Option<&'a Resource> {
        self.get(&resource.into()).copied()
    }
    pub fn require(&self, resource: impl Into<crate::Resource>) -> Result<&'a Resource> {
        let resource = resource.into();
        self.resource(resource).ok_or_else(|| {
            AshError::framework(format!("Resource {resource:?} not found in resource lookup"))
        })
    }
    pub fn field(
        &self,
        resource: impl Into<crate::Resource>,
        name: impl Into<Atom>,
    ) -> Option<&'a Field> {
        self.resource(resource)?.field(name)
    }
    pub fn relationship(
        &self,
        resource: impl Into<crate::Resource>,
        name: impl Into<Atom>,
    ) -> Option<&'a Relationship> {
        self.resource(resource)?.relationship(name)
    }
    /// The fields of an identity.
    pub fn identity(
        &self,
        resource: impl Into<crate::Resource>,
        name: impl Into<Atom>,
    ) -> Option<&'a [Atom]> {
        self.resource(resource)?.identity(name)
    }
    /// The names of the fields of the primary key, none when there is no such resource.
    pub fn primary_key(&self, resource: impl Into<crate::Resource>) -> &'a [Atom] {
        self.resource(resource).map(|r| &r.primary_key[..]).unwrap_or_default()
    }
}
impl<'a> Deref for ResourceLookup<'a> {
    type Target = HashMap<crate::Resource, &'a Resource>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The named types of a manifest, for many lookups. See [`Manifest::type_lookup`].
#[derive(Clone, Debug)]
pub struct TypeLookup<'a>(HashMap<TypeRef, &'a Type>);
impl<'a> TypeLookup<'a> {
    /// The definition of a type that something [refers](TypeKind::TypeRef) to.
    pub fn type_(&self, type_: &TypeRef) -> Option<&'a Type> {
        self.get(type_).copied()
    }
    /// The definition of a type. When it is missing, the manifest is not complete: either because
    /// parts of it were removed, or because of a bug in [`generator::find_reachable`].
    pub fn require(&self, type_: &TypeRef) -> Result<&'a Type> {
        self.type_(type_).ok_or_else(|| {
            AshError::framework(format!(
                "Named type {type_:?} not found in type lookup.\n\nThis indicates a reachability \
                 bug — the type was referenced via :type_ref somewhere in the spec but was not \
                 collected as a standalone type during generation."
            ))
        })
    }
}
impl<'a> Deref for TypeLookup<'a> {
    type Target = HashMap<TypeRef, &'a Type>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The parts of a full name: `Module.split/1` for names of Elixir and Rust.
fn name_segments(name: Atom) -> Vec<&'static str> {
    name.as_str().split("::").flat_map(|part| part.split('.')).collect()
}
/// `Post` for `my_app::blog::Post` and `MyApp.Blog.Post`.
fn last_segment(name: Atom) -> String {
    name_segments(name).last().copied().unwrap_or_default().to_owned()
}
