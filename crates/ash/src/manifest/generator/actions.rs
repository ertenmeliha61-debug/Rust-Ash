use super::resolve_type;
use crate::manifest::{Action, Argument, Metadata, Pagination, Visibility};
use crate::resource::{self, ActionType, Countable, DefaultValue};
use crate::{Atom, Map, Resource};

/// Describes an action. Attributes that it accepts are always part of the inputs, since listing them
/// in `accept` is what makes them available.
pub fn build_action(
    resource: Resource,
    action: &resource::Action,
    visibility: Visibility,
) -> Action {
    let accepted = action.accepted().iter().filter_map(|n| accepted_input(resource, action, *n));
    let arguments = (action.arguments.iter())
        .filter(|argument| argument.public || visibility.private_arguments)
        .map(|argument| {
            let required = !argument.allow_nil && !has_default(&argument.default);
            Argument { required: Some(required), ..build_argument(argument) }
        });
    Action {
        name: action.name,
        type_: action.type_,
        description: action.description.clone(),
        labels: action.labels.clone(),
        primary: action.primary,
        get: action.get,
        inputs: accepted.chain(arguments).collect(),
        metadata: action.metadata.iter().map(metadata).collect(),
        returns: (action.returns.as_ref())
            .filter(|_| action.type_ == ActionType::Action)
            .map(|type_| resolve_type(type_, &action.constraints)),
        pagination: (action.pagination.as_ref())
            .filter(|_| action.type_ == ActionType::Read && !action.get)
            .map(pagination),
        custom: Map::new(),
    }
}

/// Whether there is a default other than `nil`.
pub(super) fn has_default(default: &Option<DefaultValue>) -> bool {
    default.as_ref().is_some_and(|default| match default {
        DefaultValue::Value(value) => !value.is_nil(),
        DefaultValue::Lazy(_) => true,
    })
}

fn accepted_input(resource: Resource, action: &resource::Action, name: Atom) -> Option<Argument> {
    let attribute = resource.attribute(name)?;
    let has_default = has_default(&attribute.default);
    let (allow_nil, required) = if action.allow_nil_input.contains(&name) {
        (true, false)
    } else if action.require_attributes.contains(&name) {
        (false, true)
    } else {
        let is_create = action.type_ == ActionType::Create;
        (attribute.allow_nil, is_create && !attribute.allow_nil && !has_default)
    };
    Some(Argument {
        name,
        type_: resolve_type(&attribute.type_, &attribute.constraints),
        allow_nil,
        has_default,
        required: Some(required),
        description: attribute.description.clone(),
        labels: attribute.labels.clone(),
        sensitive: attribute.sensitive,
        custom: Map::new(),
    })
}

/// An argument without `required`, as calculations have them.
pub(super) fn build_argument(argument: &resource::Argument) -> Argument {
    Argument {
        name: argument.name,
        type_: resolve_type(&argument.type_, &argument.constraints),
        allow_nil: argument.allow_nil,
        has_default: has_default(&argument.default),
        required: None,
        description: argument.description.clone(),
        labels: argument.labels.clone(),
        sensitive: argument.sensitive,
        custom: Map::new(),
    }
}

fn metadata(metadata: &resource::Metadata) -> Metadata {
    Metadata {
        name: metadata.name,
        type_: resolve_type(&metadata.type_, &metadata.constraints),
        allow_nil: metadata.allow_nil,
        description: metadata.description.clone(),
        custom: Map::new(),
    }
}

fn pagination(pagination: &resource::Pagination) -> Pagination {
    Pagination {
        offset: pagination.offset,
        keyset: pagination.keyset,
        required: pagination.required,
        countable: pagination.countable != Countable::No,
        default_limit: pagination.default_limit,
        max_page_size: pagination.max_page_size,
        custom: Map::new(),
    }
}
