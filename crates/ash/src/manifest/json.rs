//! The JSON representation (`Ash.Info.Manifest.JsonSerializer`).

use super::*;
use crate::Labels;
use crate::resource::{Cardinality, MultitenancyStrategy};
use crate::types::structs::InstanceOf;
use serde_json::{Value as Json, json};

impl Manifest {
    /// The representation that generators for other languages work with. Everything that is not
    /// set is left out, and so is what only extensions need: `custom`, and the configuration of
    /// entrypoints. The keys of all objects are sorted.
    pub fn to_json(&self) -> Json {
        object([
            ("schema_version", Some(SCHEMA_VERSION.into())),
            ("resources", Some(list(&self.resources, resource))),
            ("types", Some(list(&self.types, type_))),
            ("entrypoints", Some(list(&self.entrypoints, entrypoint))),
            ("filter_capabilities", self.filter_capabilities.as_ref().map(filter_capabilities)),
            ("sort_capabilities", self.sort_capabilities.as_ref().map(sort_capabilities)),
        ])
    }
    /// [`Manifest::to_json`] as text, with line breaks and indentation when `pretty` is set.
    pub fn to_json_string(&self, pretty: bool) -> String {
        let json = self.to_json();
        if pretty { format!("{json:#}") } else { json.to_string() }
    }
}

/// An object without the entries that are `None`.
fn object<const N: usize>(mut entries: [(&str, Option<Json>); N]) -> Json {
    // The order of the entries counts when serde_json is compiled with `preserve_order`.
    entries.sort_by_key(|(key, _)| *key);
    let present = entries.into_iter().filter_map(|(key, value)| Some((key.to_owned(), value?)));
    Json::Object(present.collect())
}
fn list<T>(items: &[T], serialize: impl Fn(&T) -> Json) -> Json {
    items.iter().map(serialize).collect()
}
fn names(names: &[Atom]) -> Json {
    list(names, |name| name.as_str().into())
}
fn text(text: impl ToString) -> Option<Json> {
    Some(Json::String(text.to_string()))
}

fn filter_capabilities(capabilities: &FilterCapabilities) -> Json {
    json!({
        "operators": list(&capabilities.operators, operator),
        "functions": list(&capabilities.functions, function),
        "custom_expressions": list(&capabilities.custom_expressions, custom_expression),
        "boolean_connectives": names(&capabilities.boolean_connectives),
        "predicate_operators": names(&capabilities.predicate_operators),
        "predicate_functions": names(&capabilities.predicate_functions),
        "predicate_custom_expressions": names(&capabilities.predicate_custom_expressions),
    })
}
fn sort_capabilities(capabilities: &SortCapabilities) -> Json {
    json!({ "directions": list(&capabilities.directions, |order| order.as_str().into()) })
}
fn operator(operator: &Operator) -> Json {
    object([
        ("name", text(operator.name)),
        ("module", text(operator.module)),
        ("aliases", Some(names(&operator.aliases))),
        ("predicate", Some(operator.predicate.into())),
        ("signatures", Some(list(&operator.signatures, signature))),
        ("returns", Some(returns(&operator.returns))),
        ("description", operator.description.clone().map(Json::String)),
    ])
}
fn function(function: &Function) -> Json {
    let signatures = match &function.signatures {
        FunctionSignatures::VarArgs => "var_args".into(),
        FunctionSignatures::Known(signatures) => list(signatures, signature),
    };
    object([
        ("name", text(function.name)),
        ("module", text(function.module)),
        ("predicate", Some(function.predicate.into())),
        ("signatures", Some(signatures)),
        ("returns", Some(returns(&function.returns))),
        ("description", function.description.clone().map(Json::String)),
        ("data_layer_module", function.data_layer.and_then(text)),
    ])
}
fn custom_expression(expression: &CustomExpression) -> Json {
    object([
        ("name", text(expression.name)),
        ("module", text(expression.module)),
        ("predicate", Some(expression.predicate.into())),
        ("signatures", Some(list(&expression.signatures, signature))),
        ("description", expression.description.clone().map(Json::String)),
    ])
}
fn signature(signature: &ArgumentSignature) -> Json {
    json!({ "args": list(&signature.args, arg_spec) })
}
fn returns(returns: &Option<ArgSpec>) -> Json {
    returns.as_ref().map_or_else(|| "unknown".into(), arg_spec)
}
fn arg_spec(spec: &ArgSpec) -> Json {
    match spec {
        ArgSpec::Same => json!({ "kind": "same" }),
        ArgSpec::Any => json!({ "kind": "any" }),
        ArgSpec::Ref => json!({ "kind": "ref" }),
        ArgSpec::NoReturn => json!({ "kind": "concrete", "type_ref": "no_return" }),
        ArgSpec::Array(inner) => json!({ "kind": "array", "of": arg_spec(inner) }),
        ArgSpec::Concrete { type_, constraints } => object([
            ("kind", text("concrete")),
            ("type_ref", text(type_)),
            ("constraints", (!constraints.is_empty()).then(|| format!("{constraints:?}").into())),
        ]),
    }
}

fn resource(resource: &Resource) -> Json {
    let fields = resource.fields.iter().map(|(name, f)| (name.to_string(), field(f)));
    let relationships =
        resource.relationships.iter().map(|(name, r)| (name.to_string(), relationship(r)));
    object([
        ("name", text(&resource.name)),
        ("module", text(resource.module.name())),
        ("embedded", Some(resource.embedded.into())),
        ("primary_key", Some(names(&resource.primary_key))),
        ("fields", Some(Json::Object(fields.collect()))),
        ("relationships", Some(Json::Object(relationships.collect()))),
        ("description", resource.description.clone().map(Json::String)),
        ("labels", labels(&resource.labels)),
        ("multitenancy", resource.multitenancy.as_ref().map(multitenancy)),
    ])
}
fn multitenancy(multitenancy: &Multitenancy) -> Json {
    let strategy = match multitenancy.strategy {
        MultitenancyStrategy::Context => "context",
        MultitenancyStrategy::Attribute => "attribute",
    };
    json!({
        "strategy": strategy,
        "global": multitenancy.global,
        "attribute": multitenancy.attribute.map(|name| name.as_str()),
    })
}
fn field(field: &Field) -> Json {
    let arguments = field.arguments.as_ref().filter(|arguments| !arguments.is_empty());
    let applicable = |found: &Option<Vec<Applicable>>| {
        found.as_ref().map(|found| {
            list(found, |entry| json!({ "name": entry.name.as_str(), "rhs": rhs(&entry.rhs) }))
        })
    };
    object([
        ("kind", text(field.kind.as_str())),
        ("type", Some(type_(&field.type_))),
        ("allow_nil", Some(field.allow_nil.into())),
        ("writable", Some(field.writable.into())),
        ("has_default", Some(field.has_default.into())),
        ("filterable", Some(field.filterable.into())),
        ("sortable", Some(field.sortable.into())),
        ("primary_key", Some(field.primary_key.into())),
        ("sensitive", Some(field.sensitive.into())),
        ("select_by_default", Some(field.select_by_default.into())),
        ("description", field.description.clone().map(Json::String)),
        ("labels", labels(&field.labels)),
        ("arguments", arguments.map(|arguments| list(arguments, argument))),
        ("aggregate_kind", field.aggregate_kind.as_ref().and_then(|kind| text(kind.as_str()))),
        ("filter_operators", applicable(&field.filter_operators)),
        ("filter_functions", applicable(&field.filter_functions)),
        ("filter_custom_expressions", applicable(&field.filter_custom_expressions)),
    ])
}
fn labels(labels: &Labels) -> Option<Json> {
    (!labels.is_empty()).then(|| labels.to_json())
}
fn rhs(rhs_: &Rhs) -> Json {
    match rhs_ {
        Rhs::Same => "same".into(),
        Rhs::Any => "any".into(),
        Rhs::Concrete(type_) => json!({ "concrete": type_.to_string() }),
        Rhs::Array(inner) => json!({ "array": rhs(inner) }),
    }
}
fn relationship(relationship: &Relationship) -> Json {
    let cardinality = match relationship.cardinality {
        Cardinality::One => "one",
        Cardinality::Many => "many",
    };
    object([
        ("type", text(relationship.type_.as_str())),
        ("cardinality", text(cardinality)),
        ("destination", text(relationship.destination.name())),
        ("allow_nil", Some(relationship.allow_nil.into())),
        ("filterable", Some(relationship.filterable.into())),
        ("sortable", Some(relationship.sortable.into())),
        ("description", relationship.description.clone().map(Json::String)),
        ("labels", labels(&relationship.labels)),
    ])
}

fn entrypoint(entrypoint: &Entrypoint) -> Json {
    json!({
        "resource": entrypoint.resource.name().as_str(),
        "action": action(&entrypoint.action),
    })
}
fn action(action: &Action) -> Json {
    object([
        ("name", text(action.name)),
        ("type", text(action.type_.as_str())),
        ("primary", Some(action.primary.into())),
        ("get", Some(action.get.into())),
        ("inputs", Some(list(&action.inputs, argument))),
        ("metadata", Some(list(&action.metadata, metadata))),
        ("description", action.description.clone().map(Json::String)),
        ("labels", labels(&action.labels)),
        ("returns", action.returns.as_ref().map(type_)),
        ("pagination", action.pagination.as_ref().map(pagination)),
    ])
}
fn argument(argument: &Argument) -> Json {
    object([
        ("name", text(argument.name)),
        ("type", Some(type_(&argument.type_))),
        ("allow_nil", Some(argument.allow_nil.into())),
        ("has_default", Some(argument.has_default.into())),
        ("required", Some(argument.required.into())),
        ("sensitive", Some(argument.sensitive.into())),
        ("description", argument.description.clone().map(Json::String)),
        ("labels", labels(&argument.labels)),
    ])
}
fn metadata(metadata: &Metadata) -> Json {
    object([
        ("name", text(metadata.name)),
        ("type", Some(type_(&metadata.type_))),
        ("allow_nil", Some(metadata.allow_nil.into())),
        ("description", metadata.description.clone().map(Json::String)),
    ])
}
fn pagination(pagination: &Pagination) -> Json {
    json!({
        "offset": pagination.offset,
        "keyset": pagination.keyset,
        "required": pagination.required,
        "countable": pagination.countable,
        "default_limit": pagination.default_limit,
        "max_page_size": pagination.max_page_size,
    })
}

fn type_(type_: &Type) -> Json {
    let instance_of = type_.instance_of.map(|instance_of| match instance_of {
        InstanceOf::Resource(resource) => resource.name(),
        InstanceOf::Struct(name) => name,
    });
    let fields = |fields: &Option<Vec<TypeField>>| fields.as_ref().map(|f| list(f, type_field));
    object([
        ("kind", text(type_.kind.as_str())),
        ("name", text(&type_.name)),
        ("allow_nil", Some(type_.allow_nil.into())),
        ("module", type_.module.as_ref().and_then(text)),
        ("values", type_.values.as_ref().map(|v| list(v, |v| v.to_string().into()))),
        ("members", type_.members.as_ref().map(|members| list(members, member))),
        ("resource_module", type_.resource_module.and_then(|r| text(r.name()))),
        ("fields", fields(&type_.fields)),
        ("instance_of", instance_of.and_then(text)),
        ("item_type", type_.item_type.as_deref().map(self::type_)),
        ("element_types", fields(&type_.element_types)),
        ("resource", type_.resource.as_deref().map(resource)),
    ])
}
fn type_field(field: &TypeField) -> Json {
    object([
        ("name", text(field.name)),
        ("type", Some(type_(&field.type_))),
        ("allow_nil", Some(field.allow_nil.into())),
        ("description", field.description.clone().map(Json::String)),
        ("labels", labels(&field.labels)),
    ])
}
fn member(member: &Member) -> Json {
    object([
        ("name", text(member.name)),
        ("type", Some(type_(&member.type_))),
        ("description", member.description.clone().map(Json::String)),
    ])
}
