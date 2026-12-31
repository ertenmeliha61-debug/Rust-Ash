use super::actions::{build_argument, has_default};
use super::types::resolve_option;
use super::{resolve_custom_expressions, resolve_operators, resolve_type};
use crate::manifest::{
    Field, FieldKind, FilterCapabilities, Multitenancy, Relationship, Resource, Type, Visibility,
    last_segment,
};
use crate::resource::{AggregateDef, AggregateKind, Attribute, CalculationDef, Filterable};
use crate::types::{StorageStability, storage_stability};
use crate::{Atom, Keyword, Map, TypeRef, atom};

/// Describes the fields and relationships of a resource. Fields only say what they can be filtered
/// with when the capabilities are given.
pub fn build_resource(
    resource: crate::Resource,
    visibility: Visibility,
    capabilities: Option<&FilterCapabilities>,
) -> Resource {
    let builder = Builder { resource, capabilities, data_layer: resource.data_layer().name() };
    let attributes = (resource.attributes().iter())
        .filter(|a| a.public || visibility.private_attributes)
        .map(|attribute| builder.attribute(attribute));
    let calculations = (resource.calculations().iter())
        .filter(|c| c.field && (c.public || visibility.private_calculations))
        .map(|calculation| builder.calculation(calculation));
    let aggregates = (resource.aggregates().iter())
        .filter(|a| a.public || visibility.private_aggregates)
        .map(|aggregate| builder.aggregate(aggregate));
    let relationships = (resource.relationships().iter())
        .filter(|r| r.public || visibility.private_relationships)
        .map(|r| (r.name, relationship(r)));
    Resource {
        name: last_segment(resource.name()),
        module: resource,
        embedded: resource.is_embedded(),
        primary_key: resource.primary_key().to_vec(),
        description: resource.description().map(str::to_owned),
        labels: resource.dsl.labels.clone(),
        fields: attributes.chain(calculations).chain(aggregates).map(|f| (f.name, f)).collect(),
        relationships: relationships.collect(),
        identities: resource.identities().iter().map(|i| (i.name, i.keys.clone())).collect(),
        multitenancy: resource.multitenancy().map(|m| Multitenancy {
            strategy: m.strategy,
            global: m.global,
            attribute: m.attribute,
        }),
        custom: Map::new(),
    }
}

/// Whether the result of an aggregate can be `nil`. A default prevents that, unless it is a function,
/// which may return `nil` as well.
pub fn aggregate_allows_nil(aggregate: &AggregateDef) -> bool {
    use crate::resource::DefaultValue;
    let has_value = matches!(aggregate.default, Some(DefaultValue::Value(_)));
    let never_nil = matches!(
        aggregate.kind,
        AggregateKind::Count | AggregateKind::Exists | AggregateKind::List
    );
    !never_nil && !(has_value && has_default(&aggregate.default))
}

struct Builder<'a> {
    resource: crate::Resource,
    capabilities: Option<&'a FilterCapabilities>,
    data_layer: Atom,
}
impl Builder<'_> {
    fn attribute(&self, attribute: &Attribute) -> Field {
        let field = Field {
            allow_nil: attribute.allow_nil,
            writable: attribute.writable,
            has_default: has_default(&attribute.default),
            description: attribute.description.clone(),
            labels: attribute.labels.clone(),
            sortable: attribute.sortable,
            primary_key: attribute.primary_key,
            sensitive: attribute.sensitive,
            select_by_default: attribute.select_by_default,
            ..field(
                attribute.name,
                FieldKind::Attribute,
                resolve_type(&attribute.type_, &attribute.constraints),
            )
        };
        let field = self.with_filters(field, attribute.filterable);
        nil_checks_only_unless(is_stable(&attribute.type_, &attribute.constraints), field)
    }
    fn calculation(&self, calculation: &CalculationDef) -> Field {
        let field = Field {
            allow_nil: calculation.allow_nil,
            description: calculation.description.clone(),
            labels: calculation.labels.clone(),
            sortable: calculation.sortable,
            sensitive: calculation.sensitive,
            arguments: Some(calculation.arguments.iter().map(build_argument).collect()),
            ..field(
                calculation.name,
                FieldKind::Calculation,
                resolve_type(&calculation.type_, &calculation.constraints),
            )
        };
        self.with_filters(field, calculation.filterable)
    }
    fn aggregate(&self, aggregate: &AggregateDef) -> Field {
        let (type_, constraints) = self.resource.aggregate_type(aggregate).ok().unzip();
        let constraints = constraints.unwrap_or_default();
        let stable = type_.as_ref().is_none_or(|type_| is_stable(type_, &constraints));
        let field = Field {
            allow_nil: aggregate_allows_nil(aggregate),
            description: aggregate.description.clone(),
            labels: aggregate.labels.clone(),
            sortable: aggregate.sortable && stable,
            aggregate_kind: Some(aggregate.kind.clone()),
            ..field(
                aggregate.name,
                FieldKind::Aggregate,
                resolve_option(type_.as_ref(), &constraints),
            )
        };
        nil_checks_only_unless(stable, self.with_filters(field, aggregate.filterable))
    }
    fn with_filters(&self, mut field: Field, filterable: Filterable) -> Field {
        field.filterable = filterable.is_filterable();
        let Some(capabilities) = self.capabilities.filter(|_| field.filterable) else {
            return field;
        };
        let (mut operators, functions) =
            resolve_operators(&field.type_, capabilities, Some(self.data_layer));
        let (functions, expressions) = if filterable == Filterable::SimpleEquality {
            operators.retain(|operator| operator.name == atom!("=="));
            (vec![], vec![])
        } else {
            (functions, resolve_custom_expressions(&field.type_, capabilities))
        };
        field.filter_operators = Some(operators);
        field.filter_functions = Some(functions);
        field.filter_custom_expressions = Some(expressions);
        field
    }
}

fn field(name: Atom, kind: FieldKind, type_: Type) -> Field {
    Field {
        name,
        kind,
        type_,
        allow_nil: true,
        writable: false,
        has_default: false,
        description: None,
        labels: Default::default(),
        filterable: true,
        sortable: true,
        primary_key: false,
        sensitive: false,
        select_by_default: true,
        arguments: None,
        aggregate_kind: None,
        filter_operators: None,
        filter_functions: None,
        filter_custom_expressions: None,
        custom: Map::new(),
    }
}

fn is_stable(type_: &TypeRef, constraints: &Keyword) -> bool {
    storage_stability(type_, constraints) == StorageStability::Stable
}
/// Values that are stored differently every time can only be compared with `nil`.
fn nil_checks_only_unless(stable: bool, mut field: Field) -> Field {
    if !stable && let Some(operators) = &mut field.filter_operators {
        operators.retain(|operator| operator.name == atom!("is_nil"));
        field.filter_functions = Some(vec![]);
        field.filter_custom_expressions = Some(vec![]);
    }
    field
}

fn relationship(relationship: &crate::resource::Relationship) -> Relationship {
    Relationship {
        name: relationship.name,
        type_: relationship.type_,
        cardinality: relationship.cardinality(),
        destination: relationship.destination(),
        allow_nil: relationship.allow_nil,
        description: relationship.description.clone(),
        labels: relationship.labels.clone(),
        filterable: relationship.filterable,
        sortable: relationship.sortable,
        custom: Map::new(),
    }
}
