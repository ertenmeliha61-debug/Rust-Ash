//! Actions: how they are called, what they take and what they return.

use crate::blueprint::{self as doc, Input, Labels, Output, Part, Returned, Source};
use crate::known::{Known, action_id};
use crate::phrases::{self, Phrase, Text};
use crate::{features, stages, text, typescript};
use ash::policy::info::authorizes_fields;
use ash::resource::{ActionType, Attribute, Countable, Relationship};
use ash::{Action, Keyword, Resource, TypeRef};
use std::sync::Arc;

pub(crate) fn action(known: &Known, resource: Resource, action: &Action) -> doc::Action {
    let id = action_id(resource, action.name);
    let (voices, triggers) = features::of_action(known, resource, action);
    let starts_itself = !triggers.is_empty();
    doc::Action {
        resource: resource.name().to_string(),
        name: action.name.to_string(),
        type_: action.type_.as_str(),
        primary: action.primary,
        labels: action.labels.or_usual_action(&action.name).into(),
        description: action.description.clone(),
        source: source(action),
        entries: known.entries.get(&id).cloned().unwrap_or_default(),
        triggers,
        inputs: inputs(resource, action),
        parameters: parameters(known, resource, action),
        output: output(known, resource, action),
        typescript: typescript::action(&known.api, resource, action.name),
        stages: stages::stages(known, resource, action, voices, starts_itself),
        // Counted when the reactors are known as well.
        unseen: 0,
        id,
    }
}
fn source(action: &Action) -> Option<Source> {
    let mut source = Source::from(action.location?);
    // The code has it as well.
    if action.arguments.iter().any(|argument| argument.sensitive && argument.default.is_some()) {
        source.code = None;
    }
    Some(source)
}

/// What a caller can give. Private arguments are for the code of the application.
pub(crate) fn inputs(resource: Resource, action: &Action) -> Vec<Input> {
    let arguments = action.arguments.iter().filter(|argument| argument.public);
    let mut inputs: Vec<Input> = arguments
        .map(|argument| Input {
            name: argument.name.to_string(),
            type_: text::type_name(&argument.type_, &argument.constraints),
            from: "argument",
            required: !argument.allow_nil && argument.default.is_none(),
            sensitive: argument.sensitive,
            default: argument.default.as_ref().filter(|_| !argument.sensitive).map(text::default),
            constraints: text::constraints(&argument.type_, &argument.constraints),
            labels: Labels::of(&argument.name, &argument.labels),
            description: argument.description.clone(),
            parts: text::parts(&argument.type_, &argument.constraints),
        })
        .collect();
    let is_create = action.type_ == ActionType::Create;
    let required = resource.action_attributes_to_require(action.name);
    let is_required = |attribute: &Attribute| {
        let by_action = action.require_attributes.contains(&attribute.name);
        let is_needed = required.iter().any(|other| other.name == attribute.name);
        by_action || is_create && is_needed && attribute.default.is_none()
    };
    for attribute in action.accepted().iter().filter_map(|name| resource.attribute(*name)) {
        if !attribute.writable || inputs.iter().any(|input| input.name == attribute.name.as_str()) {
            continue;
        }
        let default = attribute.default.as_ref().filter(|_| is_create && !attribute.sensitive);
        inputs.push(Input {
            name: attribute.name.to_string(),
            type_: text::type_name(&attribute.type_, &attribute.constraints),
            from: "attribute",
            required: is_required(attribute),
            sensitive: attribute.sensitive,
            default: default.map(text::default),
            constraints: text::constraints(&attribute.type_, &attribute.constraints),
            labels: Labels::of(&attribute.name, &attribute.labels),
            description: attribute.description.clone(),
            parts: text::parts(&attribute.type_, &attribute.constraints),
        });
    }
    inputs
}

/// What REST understands in the query, next to the inputs of the action. The tests compare it with the
/// OpenAPI document.
fn parameters(known: &Known, resource: Resource, action: &Action) -> Vec<&'static str> {
    let has_fields = !matches!(action.type_, ActionType::Destroy | ActionType::Action);
    if !has_fields || !known.is_exposed(&action_id(resource, action.name)) {
        return vec![];
    }
    let mut names = vec!["fields"];
    if action.type_ != ActionType::Read || action.get {
        return names;
    }
    let pages = action.pagination.as_ref();
    names.push("limit");
    if pages.is_none_or(|pages| pages.offset) {
        names.push("offset");
    }
    if pages.is_some_and(|pages| pages.keyset) {
        names.extend(["after", "before"]);
    }
    if pages.is_some_and(|pages| pages.countable != Countable::No) {
        names.push("count");
    }
    names.extend(["sort", "filter"]);
    names
}

pub(crate) fn output(known: &Known, resource: Resource, action: &Action) -> Output {
    let name = resource.name();
    let name = text::last_segment(name.as_str());
    let of = |phrase: Phrase| phrase.with([("type", name.into())]);
    let is_exposed = known.is_exposed(&action_id(resource, action.name));
    let status = |status: u16| is_exposed.then_some(status);
    let of_resource = |kind, type_, code| Output {
        kind,
        type_,
        resource: Some(resource.name().to_string()),
        status: status(code),
        fields: record(known, resource, is_exposed),
    };
    match action.type_ {
        ActionType::Read if !action.get => of_resource("page", of(phrases::PAGE_OF), 200),
        // Clients get to know which one it was, but not with REST. In Rust, there is no result.
        ActionType::Destroy if is_exposed => {
            let mut fields = record(known, resource, is_exposed);
            fields.retain(|field| {
                resource.primary_key().iter().any(|key| field.name == key.as_str())
            });
            let type_ = of(phrases::KEY_OF);
            Output { kind: "value", type_, resource: None, status: status(204), fields }
        }
        ActionType::Destroy => nothing(None),
        ActionType::Action => match &action.returns {
            Some(returns) => {
                Output { status: status(200), ..returned(known, returns, action, is_exposed) }
            }
            None => nothing(status(204)),
        },
        ActionType::Create => of_resource("record", Text::own(name), 201),
        _ => of_resource("record", Text::own(name), 200),
    }
}
fn nothing(status: Option<u16>) -> Output {
    Output {
        kind: "nothing",
        type_: phrases::NOTHING.into(),
        resource: None,
        status,
        fields: vec![],
    }
}
fn returned(known: &Known, type_: &TypeRef, action: &Action, is_exposed: bool) -> Output {
    let constraints = &action.constraints;
    let of = |type_: &TypeRef, constraints: &Keyword| {
        let name = text::record_type(type_, constraints)?;
        known.resources.iter().find(|resource| resource.name() == name).copied()
    };
    let items = constraints.get_keyword("items").cloned().unwrap_or_default();
    let one = of(type_, constraints);
    let many = type_.array_inner().and_then(|inner| of(inner, &items));
    let resource = one.or(many);
    let fields = match resource {
        Some(resource) => {
            let mut fields = record(known, resource, is_exposed);
            // Nobody can ask for more of what an action returns itself.
            fields.retain(|field| field.always);
            fields
        }
        None => text::parts(type_, constraints).into_iter().map(from_part).collect(),
    };
    Output {
        kind: if one.is_some() { "record" } else { "value" },
        type_: text::type_name(type_, constraints),
        resource: resource.map(|resource| resource.name().to_string()),
        status: None,
        fields,
    }
}
fn from_part(part: Part) -> Returned {
    Returned {
        name: part.name,
        kind: "attribute",
        type_: part.type_,
        nullable: !part.required,
        always: true,
        labels: part.labels,
        description: part.description,
        parts: part.parts,
    }
}
/// What somebody gets of a record. Clients only see what is public.
fn record(known: &Known, resource: Resource, is_exposed: bool) -> Vec<Returned> {
    let hides = authorizes_fields(resource);
    let is_shown = |is_public: bool| is_public || !is_exposed;
    let attributes =
        resource.attributes().iter().filter(|a| is_shown(a.public)).map(|a| Returned {
            name: a.name.to_string(),
            kind: "attribute",
            type_: text::type_name(&a.type_, &a.constraints),
            nullable: a.allow_nil || hides && !a.primary_key,
            always: a.select_by_default || a.primary_key,
            labels: Labels::of(&a.name, &a.labels),
            description: a.description.clone(),
            parts: text::parts(&a.type_, &a.constraints),
        });
    let calculations = resource.calculations().iter().filter(|c| c.field && is_shown(c.public));
    let calculations = calculations.map(|c| Returned {
        name: c.name.to_string(),
        kind: "calculation",
        type_: text::type_name(&c.type_, &c.constraints),
        nullable: c.allow_nil || hides,
        always: false,
        labels: Labels::of(&c.name, &c.labels),
        description: c.description.clone(),
        parts: text::parts(&c.type_, &c.constraints),
    });
    let aggregates = resource.aggregates().iter().filter(|a| is_shown(a.public)).map(|a| {
        let field = crate::resources::aggregate(resource, a);
        Returned {
            name: field.name,
            kind: "aggregate",
            type_: field.type_,
            nullable: field.optional || hides,
            always: false,
            labels: field.labels,
            description: field.description,
            parts: vec![],
        }
    });
    let relationships = resource.relationships().iter().filter(|r| match is_exposed {
        true => is_followed(known, resource, r),
        false => r.autogenerated_join_relationship_of.is_none(),
    });
    let relationships = relationships.filter_map(|r| {
        let name = r.try_destination()?.name();
        let one = Text::own(text::last_segment(name.as_str()));
        Some(Returned {
            name: r.name.to_string(),
            kind: "relationship",
            type_: match r.is_many() {
                true => phrases::LIST_OF.with([("type", one.into())]),
                false => one,
            },
            nullable: !r.is_many(),
            always: false,
            labels: Labels::of(&r.name, &r.labels),
            description: r.description.clone(),
            parts: vec![],
        })
    });
    attributes.chain(calculations).chain(aggregates).chain(relationships).collect()
}
/// Whether clients can ask for related records.
fn is_followed(known: &Known, resource: Resource, relationship: &Relationship) -> bool {
    let Some(exposed) = known.api.of_resource(resource) else { return false };
    known.api.relationships(exposed).any(|(other, _)| other.name == relationship.name)
}

pub(crate) fn all(known: &Known) -> Vec<doc::Action> {
    let of_resource = |resource: &Resource| {
        let resource = *resource;
        let actions: &'static [Arc<Action>] = resource.actions();
        actions.iter().map(move |action| self::action(known, resource, action))
    };
    known.resources.iter().flat_map(of_resource).collect()
}
