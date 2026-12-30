//! Tests for embedded resources.

mod arrays;
mod atomics;
mod changes;
mod errors;
mod loading;
mod persisted;
mod single;
mod source;
mod stored;
mod through;

use ash::resource::validation::validation_fn;
use ash::resource::{
    ActionType, Attribute, CalculationDef, DefaultAction, ResourceDsl, ValidationDef,
};
use ash::types::{self, TypeResult};
use ash::{
    AshError, Atom, Changeset, Domain, Expr, Keyword, Map, Record, Resource, Result, TypeRef,
    Value, kw,
};
use std::sync::LazyLock;

pub fn embedded(name: &str) -> ResourceDsl {
    ResourceDsl::new(format!("embedded.{name}")).tap(|dsl| dsl.embedded = true)
}
pub fn public(name: &str, type_: impl Into<TypeRef>) -> Attribute {
    Attribute { public: true, ..Attribute::new(name, type_) }
}
pub fn writable_id() -> Attribute {
    Attribute { writable: true, ..Attribute::uuid_primary_key("id") }
}

// Validations

fn on(types: &[ActionType], validation: ValidationDef) -> ValidationDef {
    ValidationDef { on: types.to_vec(), ..validation }
}
/// Requires that a field grows when it changes.
fn increasing(field: &'static str) -> ValidationDef {
    on(
        &[ActionType::Update],
        ValidationDef::new(validation_fn(move |subject, _| {
            let changeset = subject.as_changeset().unwrap();
            let decreases = changeset.changing_attribute(field)
                && changeset.get_data(field) >= changeset.get_attribute(field);
            if decreases {
                Err(AshError::invalid_attribute(field, "must be increasing"))
            } else {
                Ok(())
            }
        })),
    )
}
fn present(field: &'static str, types: &[ActionType]) -> ValidationDef {
    on(
        types,
        ValidationDef::new(validation_fn(move |subject, _| {
            match subject.as_changeset().unwrap().get_attribute(field) {
                Value::Nil => Err(AshError::invalid_attribute(field, "must be present")),
                _ => Ok(()),
            }
        })),
    )
}
fn absent_on_destroy(field: &'static str) -> ValidationDef {
    on(
        &[ActionType::Destroy],
        ValidationDef::new(validation_fn(move |subject, _| {
            match subject.as_changeset().unwrap().get_attribute(field) {
                Value::Nil => Ok(()),
                _ => Err(AshError::invalid_attribute(field, "must be absent")),
            }
        })),
    )
}
/// Only profiles named "destroy me" can be destroyed.
fn destroy_me() -> ValidationDef {
    on(
        &[ActionType::Destroy],
        ValidationDef::new(validation_fn(|subject, _| {
            let changeset = subject.as_changeset().unwrap();
            let name =
                [changeset.get_attribute("first_name"), changeset.get_attribute("last_name")];
            if name == ["destroy".into(), "me".into()] {
                Ok(())
            } else {
                Err("must be named \"destroy me\" to remove a profile".into())
            }
        })),
    )
}

// Resources

fn profile(dsl: ResourceDsl) -> Resource {
    let writes = [ActionType::Create, ActionType::Update];
    let counter =
        Attribute { default: Some(0.into()), allow_nil: false, ..public("counter", "integer") };
    let full_name =
        Expr::op("<>", Expr::field("first_name"), Expr::op("<>", " ", Expr::field("last_name")));
    dsl.add(public("first_name", "string"))
        .add(public("last_name", "string"))
        .add(counter)
        .add(present("first_name", &writes))
        .add(present("last_name", &writes))
        .add(increasing("counter"))
        .add(destroy_me())
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new("full_name", "string", full_name)
        })
        .build()
        .unwrap()
}
pub static PROFILE: LazyLock<Resource> = LazyLock::new(|| profile(embedded("Profile")));
pub static PROFILE_WITH_ID: LazyLock<Resource> =
    LazyLock::new(|| profile(embedded("ProfileWithId").add(writable_id())));

fn tag(dsl: ResourceDsl) -> Resource {
    dsl.add(public("name", "string"))
        .add(public("score", "integer"))
        .add(absent_on_destroy("score"))
        .add(increasing("score"))
        .add(present("score", &[ActionType::Create]))
        .build()
        .unwrap()
}
pub static TAG: LazyLock<Resource> = LazyLock::new(|| {
    let key = Attribute { source: "different_key".into(), ..Attribute::new("key", "string") };
    tag(embedded("Tag").add(key))
});
pub static TAG_WITH_ID: LazyLock<Resource> =
    LazyLock::new(|| tag(embedded("TagWithId").add(writable_id()).add(public("type", "string"))));

/// Has nothing but attributes.
pub static SIMPLE: LazyLock<Resource> = LazyLock::new(|| {
    embedded("Simple")
        .add(Attribute { allow_nil: false, ..public("id", "uuid") })
        .add(Attribute { constraints: kw! { min: 1 }, ..public("quantity", "integer") })
        .add(Attribute {
            constraints: kw! { fields: kw!{
                count: kw!{ type: "integer", constraints: kw!{ min: 1 } },
            } },
            ..public("metadata", "map")
        })
        .build()
        .unwrap()
});

pub static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    ash::domain::DomainDsl::new("embedded.Domain")
        .tap(|dsl| dsl.allow_unregistered = true)
        .build()
        .unwrap()
});
/// A resource with attributes that hold embedded resources.
pub fn parent(name: &str, attributes: Vec<Attribute>) -> Resource {
    let all = |type_| DefaultAction { type_, accept: Some(ash::resource::Accept::All) };
    let dsl = ResourceDsl::new(format!("embedded.{name}"))
        .tap(|dsl| dsl.domain = Some((*DOMAIN).into()))
        .tap(|dsl| dsl.validate_domain_inclusion = false)
        .add(writable_id())
        .add(all(ActionType::Create))
        .add(all(ActionType::Update));
    attributes.into_iter().fold(dsl, |dsl, attribute| dsl.add(attribute)).build().unwrap()
}
pub static AUTHOR: LazyLock<Resource> = LazyLock::new(|| {
    let load = || kw! { load: ash::list![ash::atom!("full_name")] };
    parent(
        "Author",
        vec![
            public("profile", *PROFILE),
            public("profile_with_id", *PROFILE_WITH_ID),
            Attribute { constraints: load(), ..public("loaded_profile", *PROFILE) },
            public("tags", TypeRef::array(*TAG)),
            Attribute {
                constraints: kw! { max_length: 2, min_length: 1 },
                ..public("limited", TypeRef::array(*SIMPLE))
            },
            public("tags_with_id", TypeRef::array(*TAG_WITH_ID)),
        ],
    )
});

// Actions

pub fn create(resource: Resource, input: Map) -> Result<Record> {
    ash::create(Changeset::for_create(resource, "create", input, ()), ())
}
pub fn update(record: &Record, input: Map) -> Result<Record> {
    ash::update(Changeset::for_update(record, "update", input, ()), ())
}
pub fn init(type_: impl Into<TypeRef>, constraints: Keyword) -> Keyword {
    types::init(&type_.into(), constraints).unwrap()
}
pub fn cast(type_: impl Into<TypeRef>, value: impl Into<Value>) -> TypeResult {
    let type_ = type_.into();
    let constraints = init(&type_, kw! {});
    types::cast_input(&type_, value.into(), &constraints)
}
/// The errors of a failed action.
pub fn errors<T: std::fmt::Debug>(result: Result<T>) -> Vec<AshError> {
    result.unwrap_err().leaves().into_iter().cloned().collect()
}
pub fn path(segments: &[&str]) -> Vec<Value> {
    segments.iter().map(|name| Value::Atom(Atom::new(name))).collect()
}
