use super::{is_named_type, unwrap_new_type};
use crate::manifest::Visibility;
use crate::resource::{self, Argument, Field};
use crate::types::composite::as_keyword;
use crate::types::constraints::type_from_value;
use crate::types::structs::InstanceOf;
use crate::{Atom, Keyword, Resource, TypeRef, atom};
use std::collections::HashSet;

/// Where [`find_reachable`] starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub resource: Resource,
    /// The actions whose types are followed, `None` for all public ones.
    pub actions: Option<Vec<Atom>>,
}
impl Root {
    pub fn with_actions(resource: impl Into<Resource>, actions: Vec<Atom>) -> Self {
        Root { resource: resource.into(), actions: Some(actions) }
    }
}
/// All public actions.
impl<R: Into<Resource>> From<R> for Root {
    fn from(resource: R) -> Self {
        Root { resource: resource.into(), actions: None }
    }
}

/// What [`find_reachable`] found, in the order of discovery. Resources come after the ones that they
/// depend on, unless they depend on each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reachable {
    /// Including embedded resources.
    pub resources: Vec<Resource>,
    /// Enums and new types.
    pub types: Vec<TypeRef>,
}

/// Finds all resources and named types that the fields, relationships and actions of some resources
/// refer to. The actions of resources that are only found on the way are not followed.
pub fn find_reachable<R: Into<Root>>(
    roots: impl IntoIterator<Item = R>,
    visibility: Visibility,
) -> Reachable {
    let mut walk = Walk { visibility, visited: HashSet::new(), found: Reachable::default() };
    for root in roots {
        let Root { resource, actions } = root.into();
        if walk.visited.insert(resource.name()) {
            walk.fields(resource);
            match actions {
                Some(names) => walk.named_actions(resource, &names),
                None => resource.public_actions().for_each(|action| walk.action(resource, action)),
            }
            walk.found.resources.push(resource);
        } else if let Some(names) = actions {
            walk.named_actions(resource, &names);
        }
    }
    walk.found
}

struct Walk {
    visibility: Visibility,
    /// The names of resources and types.
    visited: HashSet<Atom>,
    found: Reachable,
}
impl Walk {
    fn resource(&mut self, resource: Resource) {
        if self.visited.insert(resource.name()) {
            self.fields(resource);
            self.found.resources.push(resource);
        }
    }
    fn fields(&mut self, resource: Resource) {
        let visibility = self.visibility;
        for field in resource.fields() {
            match &field {
                Field::Attribute(attribute) => {
                    if attribute.public || visibility.private_attributes {
                        self.type_(&attribute.type_, &attribute.constraints);
                    }
                }
                Field::Calculation(calculation) => {
                    if calculation.public || visibility.private_calculations {
                        self.type_(&calculation.type_, &calculation.constraints);
                        self.arguments(calculation.arguments.iter());
                    }
                }
                Field::Aggregate(aggregate) => {
                    if (aggregate.public || visibility.private_aggregates)
                        && let Ok((type_, constraints)) = resource.aggregate_type(aggregate)
                    {
                        self.type_(&type_, &constraints);
                    }
                }
                Field::Relationship(_) => {}
            }
        }
        for relationship in resource.relationships() {
            if relationship.public || visibility.private_relationships {
                self.resource(relationship.destination());
            }
        }
    }

    fn named_actions(&mut self, resource: Resource, names: &[Atom]) {
        for action in names.iter().filter_map(|name| resource.action(*name)) {
            self.action(resource, action);
        }
    }
    fn action(&mut self, resource: Resource, action: &resource::Action) {
        let visibility = self.visibility;
        if !action.public && !visibility.private_actions {
            return;
        }
        self.arguments(
            action.arguments.iter().filter(|a| a.public || visibility.private_arguments),
        );
        // Private attributes are not followed otherwise, but they are inputs when they are accepted.
        for attribute in action.accepted().iter().filter_map(|name| resource.attribute(*name)) {
            self.type_(&attribute.type_, &attribute.constraints);
        }
        if let Some(returns) = &action.returns {
            self.type_(returns, &action.constraints);
        }
        for metadata in &action.metadata {
            self.type_(&metadata.type_, &metadata.constraints);
        }
    }
    fn arguments<'a>(&mut self, arguments: impl Iterator<Item = &'a Argument>) {
        for argument in arguments {
            self.type_(&argument.type_, &argument.constraints);
        }
    }

    fn type_(&mut self, type_: &TypeRef, constraints: &Keyword) {
        if is_named_type(type_) {
            if !self.visited.insert(type_.name()) {
                return;
            }
            self.found.types.push(type_.clone());
        }
        let (type_, constraints) = unwrap_new_type(type_, constraints);
        match &type_ {
            TypeRef::Array(inner) => {
                let items = constraints.get(atom!("items")).and_then(as_keyword);
                self.type_(inner, &items.unwrap_or_default());
            }
            TypeRef::Module(module) => {
                let resource = match module.embedded_resource() {
                    Some(resource) => Some(resource),
                    None if type_.is("Ash.Type.Struct") => {
                        InstanceOf::from_constraints(&constraints).and_then(|i| i.resource())
                    }
                    None => None,
                };
                match resource {
                    Some(resource) => self.resource(resource),
                    None if type_.is("Ash.Type.Union") => self.nested(&constraints, atom!("types")),
                    None => self.nested(&constraints, atom!("fields")),
                }
            }
        }
    }
    /// The types of fields or of members of a union.
    fn nested(&mut self, constraints: &Keyword, key: Atom) {
        let declared = constraints.get(key).and_then(as_keyword).unwrap_or_default();
        for (_, config) in declared.iter() {
            let config = as_keyword(config).unwrap_or_default();
            if let Some(type_) = config.get(atom!("type")).and_then(type_from_value) {
                let constraints = config.get(atom!("constraints")).and_then(as_keyword);
                self.type_(&type_, &constraints.unwrap_or_default());
            }
        }
    }
}
