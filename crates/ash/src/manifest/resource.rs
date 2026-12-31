use super::{Applicable, Argument, Type};
use crate::resource::{AggregateKind, Cardinality, MultitenancyStrategy, RelationshipType};
use crate::{Atom, Labels, Map};
use std::collections::BTreeMap;

/// The shape of a resource. Its actions are in [`Manifest::entrypoints`](super::Manifest::entrypoints).
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    /// The last part of the full name.
    pub name: String,
    pub module: crate::Resource,
    pub embedded: bool,
    pub primary_key: Vec<Atom>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    /// Attributes, calculations and aggregates by name.
    pub fields: BTreeMap<Atom, Field>,
    pub relationships: BTreeMap<Atom, Relationship>,
    /// The fields of the identities. Not part of the JSON.
    pub identities: BTreeMap<Atom, Vec<Atom>>,
    pub multitenancy: Option<Multitenancy>,
    pub custom: Map,
}
impl Resource {
    pub fn field(&self, name: impl Into<Atom>) -> Option<&Field> {
        self.fields.get(&name.into())
    }
    pub fn relationship(&self, name: impl Into<Atom>) -> Option<&Relationship> {
        self.relationships.get(&name.into())
    }
    pub fn identity(&self, name: impl Into<Atom>) -> Option<&[Atom]> {
        self.identities.get(&name.into()).map(Vec::as_slice)
    }
    /// Whether there is a field or a relationship with this name.
    pub fn has_field(&self, name: impl Into<Atom>) -> bool {
        let name = name.into();
        self.fields.contains_key(&name) || self.relationships.contains_key(&name)
    }
    /// All fields, sorted by name.
    pub fn all_fields(&self) -> impl Iterator<Item = &Field> {
        self.fields.values()
    }
    /// The attributes, calculations or aggregates, sorted by name.
    pub fn fields_by_kind(&self, kind: FieldKind) -> impl Iterator<Item = &Field> {
        self.fields.values().filter(move |field| field.kind == kind)
    }
    /// All relationships, sorted by name.
    pub fn all_relationships(&self) -> impl Iterator<Item = &Relationship> {
        self.relationships.values()
    }
    /// The relationships that lead to one of these resources, sorted by name.
    pub fn accessible_relationships(
        &self,
        allowed: &[crate::Resource],
    ) -> impl Iterator<Item = &Relationship> {
        self.relationships.values().filter(|r| allowed.contains(&r.destination))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldKind {
    Attribute,
    Calculation,
    Aggregate,
}
impl FieldKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FieldKind::Attribute => "attribute",
            FieldKind::Calculation => "calculation",
            FieldKind::Aggregate => "aggregate",
        }
    }
}

/// An attribute, calculation or aggregate.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: Atom,
    pub kind: FieldKind,
    pub type_: Type,
    /// Whether the value can be `nil`. For aggregates that depends on their kind, and not on
    /// `include_nil?`: a `count` never is, a `first` is when nothing is related.
    pub allow_nil: bool,
    pub writable: bool,
    pub has_default: bool,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub filterable: bool,
    pub sortable: bool,
    pub primary_key: bool,
    pub sensitive: bool,
    pub select_by_default: bool,
    /// Calculations only.
    pub arguments: Option<Vec<Argument>>,
    /// Aggregates only.
    pub aggregate_kind: Option<AggregateKind>,
    /// What the field can be filtered with. `None` when it is not filterable.
    pub filter_operators: Option<Vec<Applicable>>,
    pub filter_functions: Option<Vec<Applicable>>,
    pub filter_custom_expressions: Option<Vec<Applicable>>,
    pub custom: Map,
}

/// A relationship. With [`Cardinality::One`] it can be used in paths of filters and sorts, with
/// [`Cardinality::Many`] filters need an `exists`, and there is no way to sort.
#[derive(Clone, Debug, PartialEq)]
pub struct Relationship {
    pub name: Atom,
    pub type_: RelationshipType,
    pub cardinality: Cardinality,
    pub destination: crate::Resource,
    pub allow_nil: bool,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub filterable: bool,
    pub sortable: bool,
    pub custom: Map,
}

/// How the records of tenants are separated.
#[derive(Clone, Debug, PartialEq)]
pub struct Multitenancy {
    pub strategy: MultitenancyStrategy,
    /// Whether the resource can be used without a tenant.
    pub global: bool,
    pub attribute: Option<Atom>,
}
