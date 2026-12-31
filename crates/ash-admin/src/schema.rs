//! What the page has to know about the resources: only what the people who use it may see.

use crate::Admin;
use ash::describe::StateMachine;
use ash::manifest::{Action, Argument, Field, FieldKind, Relationship, Type, TypeKind};
use ash::resource::{ActionType, Cardinality, DefaultValue, RelationshipType};
use ash::{Atom, Labels, Resource, Value};
use ash_api::{Api, Exposed, Selected, Selection};
use serde_json::{Value as Json, json};

/// `web/src/lib/schema.ts` is the contract with the page.
pub(crate) fn document(admin: &Admin) -> Json {
    let api = &admin.api;
    let shown = |domain: &ash::Domain| {
        let known = domain.resources().iter().filter(|r| api.of_resource(**r).is_some());
        known.map(|r| r.name().to_string()).collect::<Vec<_>>()
    };
    let domains = admin.domains.iter().map(|domain| {
        json!({
            "id": domain.name().as_str(),
            "name": last(domain.name().as_str()),
            "labels": domain.dsl.labels.to_json(),
            "resources": shown(domain),
        })
    });
    json!({
        "title": admin.title,
        "domains": domains.collect::<Vec<_>>(),
        "resources": api.resources().iter().map(|r| resource(api, r)).collect::<Vec<_>>(),
        "max_upload": admin.max_upload,
        "jobs": admin.domains.iter().any(|domain| domain.resources().iter().any(has_jobs)),
    })
}
/// The page of the jobs is always there when an action is added to the queue or has a schedule.
fn has_jobs(resource: &Resource) -> bool {
    resource.actions().iter().any(|action| {
        let described = ash_jobs::describe_action(*resource, action);
        !described.triggers.is_empty() || !described.features.is_empty()
    })
}

fn resource(api: &Api, exposed: &Exposed) -> Json {
    let machines = machines(exposed.resource);
    // In the order of the definition, which is the one that people expect.
    let position = |field: &&Field| {
        let mut attributes = exposed.resource.attributes().iter();
        attributes.position(|attribute| attribute.name == field.name).unwrap_or(usize::MAX)
    };
    let mut fields: Vec<&Field> = safe_fields(exposed).collect();
    fields.sort_by_key(position);
    let fields = fields.into_iter().map(|field| {
        let machine = machines.iter().find(|machine| machine.field == field.name);
        self::field(api, field, machine)
    });
    let relationships = api.relationships(exposed).map(|(r, to)| relationship(exposed, r, to));
    let is_view = |action: &&Action| is_view(action);
    let mut views: Vec<&Action> = exposed.actions.iter().filter(is_view).collect();
    // The primary one is what the page opens with.
    views.sort_by_key(|action| !action.primary);
    let mut others: Vec<&Action> =
        exposed.actions.iter().filter(|action| action.type_ != ActionType::Read).collect();
    others.sort_by_key(|action| {
        exposed.resource.actions().iter().position(|other| other.name == action.name)
    });
    json!({
        "id": exposed.resource.name().as_str(),
        "name": exposed.shape.name,
        "labels": exposed.shape.labels.to_json(),
        "key": names(&exposed.shape.primary_key),
        "title": titles(exposed),
        "fields": fields.collect::<Vec<_>>(),
        "relationships": relationships.collect::<Vec<_>>(),
        "states": machines.iter().map(|machine| states(exposed, machine)).collect::<Vec<_>>(),
        "views": views.into_iter().map(view).collect::<Vec<_>>(),
        "actions": others.into_iter().map(|action| self::action(api, exposed, action)).collect::<Vec<_>>(),
    })
}
fn names(all: &[Atom]) -> Vec<&str> {
    all.iter().map(Atom::as_str).collect()
}
fn last(name: &str) -> &str {
    name.rsplit(['.', ':']).next().unwrap_or(name)
}
fn machines(resource: Resource) -> Vec<StateMachine> {
    let extensions = resource.extensions().into_iter();
    extensions.flat_map(|extension| extension.describe_resource(resource).states).collect()
}
fn states(exposed: &Exposed, machine: &StateMachine) -> Json {
    let state = |(name, labels): &(Atom, Labels)| json!({"name": name.as_str(), "labels": labels.to_json()});
    let transitions = machine.transitions.iter().map(|one| {
        json!({"action": one.action.as_str(), "from": names(&one.from), "to": names(&one.to)})
    });
    json!({
        "field": safe_field(exposed, machine.field.as_str()).map(|field| field.name.as_str()),
        "states": machine.states.iter().map(state).collect::<Vec<_>>(),
        "transitions": transitions.collect::<Vec<_>>(),
    })
}

/// The fields that can be shown: a sensitive one is not even named.
pub(crate) fn safe_fields(exposed: &Exposed) -> impl Iterator<Item = &Field> {
    exposed.shape.all_fields().filter(|field| {
        let needs_input = field.arguments.iter().flatten().any(is_required);
        !field.sensitive && !exposed.resource.is_sensitive(field.name) && !needs_input
    })
}
pub(crate) fn safe_field<'a>(exposed: &'a Exposed, name: &str) -> Option<&'a Field> {
    safe_fields(exposed).find(|field| field.name.as_str() == name)
}
/// The names of the fields that tell people which record it is, the best one first.
pub(crate) fn titles(exposed: &Exposed) -> Vec<&str> {
    const USUAL: [&str; 14] = [
        "name",
        "title",
        "subject",
        "display_name",
        "full_name",
        "label",
        "number",
        "code",
        "reference",
        "email",
        "username",
        "slug",
        "sku",
        "phone",
    ];
    let is_text = |name: &&str| {
        let field = safe_field(exposed, name);
        let kinds = [TypeKind::String, TypeKind::CiString, TypeKind::Integer, TypeKind::Atom];
        field.is_some_and(|field| kinds.contains(&field.type_.kind))
    };
    USUAL.into_iter().filter(is_text).take(3).collect()
}
/// What is needed to say which record it is, with the key.
pub(crate) fn short(exposed: &Exposed) -> Selection {
    let key = exposed.shape.primary_key.iter().map(Atom::as_str);
    let mut names: Vec<&str> = key.filter(|name| safe_field(exposed, name).is_some()).collect();
    names.extend(titles(exposed));
    names.dedup();
    Selection(names.into_iter().map(Selected::new).collect())
}
/// Everything about a record that can be shown, or only the fields with some names. The records that it belongs to are
/// there with their names.
pub(crate) fn selection(api: &Api, exposed: &Exposed, only: Option<&[String]>) -> Selection {
    let is_wanted = |name: &str| {
        let is_key = exposed.shape.primary_key.iter().any(|key| key.as_str() == name);
        is_key || only.is_none_or(|only| only.iter().any(|one| one == name))
    };
    let fields = safe_fields(exposed).filter(|field| is_wanted(field.name.as_str()));
    let fields = fields.filter_map(|field| {
        let nested = inside(api, &field.type_, 0)?;
        Some(Selected { nested, ..Selected::new(field.name.as_str()) })
    });
    let related = api.relationships(exposed).filter(|(relationship, _)| {
        relationship.cardinality == Cardinality::One && is_wanted(relationship.name.as_str())
    });
    let related = related.map(|(relationship, to)| Selected {
        nested: short(to),
        ..Selected::new(relationship.name.as_str())
    });
    let all: Vec<Selected> = fields.chain(related).collect();
    Selection(all)
}
/// What to show of the values of a type. Empty when there is nothing to hide, and `None` when it can not be hidden.
fn inside(api: &Api, type_: &Type, depth: usize) -> Option<Selection> {
    if depth > 8 {
        return None;
    }
    let type_ = definition(api, type_);
    if let Some(item) = &type_.item_type {
        return inside(api, item, depth + 1);
    }
    let Some(resource) = type_.effective_resource() else {
        let members = type_.members.iter().flatten().map(|member| &member.type_);
        let mut parts = members.chain(type_.nested_fields().iter().map(|field| &field.type_));
        let is_open = |part: &Type| inside(api, part, depth + 1).is_some_and(|s| s.is_empty());
        return parts.all(is_open).then(Selection::default);
    };
    let mut shapes = api.manifest().types.iter().filter_map(|type_| type_.resource.as_deref());
    let Some(shape) = shapes.find(|shape| shape.module == resource) else {
        return Some(of_resource(resource));
    };
    let open = shape.fields_by_kind(FieldKind::Attribute).filter(|field| !field.sensitive);
    let open = open.filter_map(|field| {
        let nested = inside(api, &field.type_, depth + 1)?;
        Some(Selected { nested, ..Selected::new(field.name.as_str()) })
    });
    Some(Selection(open.collect()))
}
/// The public fields of any resource that are not sensitive.
pub(crate) fn of_resource(resource: Resource) -> Selection {
    let safe = resource.public_attributes().filter(|a| !resource.is_sensitive(a.name));
    Selection(safe.map(|attribute| Selected::new(attribute.name.as_str())).collect())
}

fn field(api: &Api, field: &Field, machine: Option<&StateMachine>) -> Json {
    let name = field.name.as_str();
    json!({
        "name": name,
        "labels": field.labels.or_usual(name).to_json(),
        "type": type_(api, &field.type_, machine, 0),
        "computed": field.kind != FieldKind::Attribute,
        "filterable": field.filterable,
        "sortable": field.sortable,
    })
}
fn relationship(exposed: &Exposed, relationship: &Relationship, to: &Exposed) -> Json {
    let known = exposed.resource.relationship(relationship.name);
    let own = known.and_then(|known| known.source_attribute);
    let there = known.and_then(|known| known.destination_attribute);
    // Through other records, there is no field that says whom they belong to.
    let is_direct = known.is_some_and(|known| known.through.is_none() && known.filter.is_none());
    let there = there.filter(|_| is_direct);
    let there = there.and_then(|name| safe_field(to, name.as_str())).filter(|f| f.filterable);
    json!({
        "name": relationship.name.as_str(),
        "labels": relationship.labels.to_json(),
        "to": to.resource.name().as_str(),
        "many": relationship.cardinality == Cardinality::Many,
        "owner": relationship.type_ == RelationshipType::BelongsTo,
        "attribute": own.map(|name| name.to_string()),
        "there": there.map(|field| field.name.as_str()),
    })
}

/// Reads of many records that need no input.
fn is_view(action: &Action) -> bool {
    action.type_ == ActionType::Read && !action.get && !action.inputs.iter().any(is_required)
}
/// The read that lists records: the one with a name, or the usual one.
pub(crate) fn view_named<'a>(exposed: &'a Exposed, name: Option<&str>) -> Option<&'a Action> {
    let mut views = exposed.actions.iter().filter(|action| is_view(action));
    match name {
        Some(name) => views.find(|action| action.name.as_str() == name),
        None => views.clone().find(|action| action.primary).or_else(|| views.next()),
    }
}
fn view(action: &Action) -> Json {
    let pages = action.pagination.as_ref();
    json!({
        "name": action.name.as_str(),
        "labels": action.labels.or_usual_action(&action.name).to_json(),
        "primary": action.primary,
        // Without any pages of its own, the page is cut out of all records.
        "by_offset": pages.is_none_or(|pages| pages.offset || !pages.keyset),
    })
}

fn action(api: &Api, exposed: &Exposed, action: &Action) -> Json {
    let inputs = action.inputs.iter().map(|input| argument(api, exposed, action, input));
    json!({
        "name": action.name.as_str(),
        "type": action.type_.as_str(),
        "labels": action.labels.or_usual_action(&action.name).to_json(),
        "primary": action.primary,
        "about": about(exposed, action),
        "inputs": inputs.collect::<Vec<_>>(),
    })
}
/// The input of a generic action that takes the key of a record of this resource, such as `id` or `order_id`.
fn about<'a>(exposed: &Exposed, action: &'a Action) -> Option<&'a str> {
    let [key] = &exposed.shape.primary_key[..] else { return None };
    if action.type_ != ActionType::Action {
        return None;
    }
    let long = format!("{}_{key}", exposed.resource.short_name());
    let mut names = action.inputs.iter().map(|input| input.name.as_str());
    names.find(|name| *name == key.as_str() || *name == long)
}
fn is_required(input: &Argument) -> bool {
    input.required.unwrap_or(!input.allow_nil && !input.has_default)
}
/// What the action uses when nothing is given, unless that is made up anew each time.
fn default(exposed: &Exposed, action: &Action, input: &Argument) -> Option<Json> {
    let defined = exposed.resource.action(action.name)?;
    let argument = defined.arguments.iter().find(|argument| argument.name == input.name);
    let default = match argument {
        Some(argument) => argument.default.as_ref(),
        None if action.type_ == ActionType::Create => {
            exposed.resource.attribute(input.name)?.default.as_ref()
        }
        None => None,
    };
    match default? {
        DefaultValue::Value(value) if !input.sensitive => Some(value.to_json()),
        _ => None,
    }
}
fn argument(api: &Api, exposed: &Exposed, action: &Action, input: &Argument) -> Json {
    let name = input.name.as_str();
    let to = api.relationships(exposed).find(|(relationship, _)| {
        let known = exposed.resource.relationship(relationship.name);
        relationship.cardinality == Cardinality::One
            && known.and_then(|known| known.source_attribute) == Some(input.name)
    });
    let machine = machines(exposed.resource).into_iter().find(|m| m.field == input.name);
    let labels = match &to {
        // `Customer` is what people look for, and not `Customer ID`.
        Some((relationship, _)) if !relationship.labels.is_empty() => &relationship.labels,
        _ => &input.labels,
    };
    json!({
        "name": name,
        "labels": labels.or_usual(name).to_json(),
        "type": type_(api, &input.type_, machine.as_ref(), 0),
        "required": is_required(input),
        "nullable": input.allow_nil,
        "sensitive": input.sensitive,
        "default": default(exposed, action, input),
        "to": to.map(|(_, to)| to).or_else(|| named_after(api, input))
            .map(|to| to.resource.name().to_string()),
    })
}

/// The only resource whose key an input like `customer_id` can be, when no relationship says so.
fn named_after<'a>(api: &'a Api, input: &Argument) -> Option<&'a Exposed> {
    let name =
        input.name.as_str().strip_suffix("_id").filter(|_| input.type_.kind == TypeKind::Uuid)?;
    let mut all = api.resources().iter().filter(|exposed| {
        let has_key = exposed.shape.primary_key.len() == 1;
        has_key && exposed.is_readable() && exposed.resource.short_name().as_str() == name
    });
    all.next().filter(|_| all.next().is_none())
}
/// Whether an input takes files, and then whether it takes several.
pub(crate) fn file_input(api: &Api, type_: &Type) -> Option<bool> {
    let type_ = definition(api, type_);
    match &type_.item_type {
        Some(item) => is_named(definition(api, item), "Ash.Type.File").then_some(true),
        None => is_named(type_, "Ash.Type.File").then_some(false),
    }
}
fn is_named(type_: &Type, name: &str) -> bool {
    type_.module.as_ref().is_some_and(|module| module.name() == name)
}
/// What the page has to know the type as.
fn kind(type_: &Type) -> &'static str {
    if is_named(type_, "Ash.Type.File") {
        return "file";
    }
    // `ash-files` stores a file as its name, size and type.
    if is_named(type_, "Ash.Files.Attachment") {
        return "attachment";
    }
    type_.kind.as_str()
}
/// The type itself, when it is only named where it is used.
fn definition<'a>(api: &'a Api, type_: &'a Type) -> &'a Type {
    if type_.kind != TypeKind::TypeRef {
        return type_;
    }
    let mut types = api.manifest().types.iter();
    types.find(|other| other.module == type_.module).unwrap_or(type_)
}
fn type_(api: &Api, type_: &Type, machine: Option<&StateMachine>, depth: usize) -> Json {
    let type_ = definition(api, type_);
    let one_of = type_.constraints.get("one_of").and_then(Value::as_list);
    let values = type_.values.as_deref().or(one_of);
    let labels = type_.module.as_ref().and_then(|module| module.module()?.enum_type());
    let value = |value: &Value| {
        let text = value.as_text().map_or_else(|| value.to_string(), str::to_owned);
        let state = machine.and_then(|m| m.states.iter().find(|(name, _)| name.as_str() == text));
        json!({
            "value": value.to_json(),
            "label": labels.and_then(|labels| labels.label(value)),
            "labels": state.map(|(_, labels)| labels.clone())
                .or_else(|| Some(labels?.labels(value)))
                .filter(|labels| !labels.is_empty())
                .map(|labels| labels.to_json()),
        })
    };
    let limit = |name: &str| type_.constraints.get(name).map(Value::to_json);
    json!({
        "kind": if values.is_some() { "enum" } else { kind(type_) },
        "values": values.map(|values| values.iter().map(value).collect::<Vec<_>>()),
        "item": type_.item_type.as_ref().filter(|_| depth < 3)
            .map(|item| self::type_(api, item, None, depth + 1)),
        "min": limit("min"),
        "max": limit("max"),
        "min_length": limit("min_length"),
        "max_length": limit("max_length"),
        "scale": limit("scale"),
    })
}
