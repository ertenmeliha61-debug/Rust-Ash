//! Manifests (`Ash.Info.Manifest`), for a test application with all kinds of fields and types.

mod actions;
mod capabilities;
mod generator;
mod json;
mod operators;
mod reachability;
mod resources;
mod support;
mod types;

use ash::Resource as AshResource;
use ash::manifest::*;
use ash::manifest::{Action, Type};
use ash::prelude::*;
use ash::types::AsType;
use support::*;

fn names<'a>(found: impl IntoIterator<Item = &'a Applicable>) -> Vec<Atom> {
    found.into_iter().map(|applicable| applicable.name).collect()
}
#[track_caller]
fn assert_contains<T: PartialEq + std::fmt::Debug>(all: &[T], expected: &[T]) {
    for item in expected {
        assert!(all.contains(item), "{item:?} is missing in {all:?}");
    }
}
#[track_caller]
fn assert_contains_none<T: PartialEq + std::fmt::Debug>(all: &[T], excluded: &[T]) {
    for item in excluded {
        assert!(!all.contains(item), "{item:?} should not be in {all:?}");
    }
}
fn atoms<const N: usize>(names: [&str; N]) -> [Atom; N] {
    names.map(Atom::new)
}

#[test]
fn application_is_valid() {
    for resource in Application::domain().resources() {
        assert!(resource.verify().is_ok(), "{resource:?}: {:?}", resource.verify());
    }
}

#[test]
fn lookups_of_capabilities() {
    let manifest = manifest();
    let operators = manifest.operator_lookup();
    assert_eq!(operators[&atom!("==")].module, "Ash.Query.Operator.Eq");
    assert_eq!(operators[&atom!("!=")].module, "Ash.Query.Operator.NotEq");
    assert_eq!(manifest.function_lookup()[&atom!("contains")].name, "contains");
    let expressions = manifest.custom_expression_lookup();
    assert!(expressions[&atom!("jaro_distance")].module.ends_with("support::JaroDistance"));

    let empty = Manifest::default();
    assert!(empty.operator_lookup().is_empty());
    assert!(empty.function_lookup().is_empty());
    assert!(empty.custom_expression_lookup().is_empty());
}

#[test]
fn filters_of_a_field() {
    let manifest = manifest();
    let operators = manifest.applicable_filter_operators(Todo, "title").unwrap();
    assert_contains(&names(operators), &atoms(["==", "in", "is_nil"]));
    let functions = manifest.applicable_filter_functions(Todo, "title").unwrap();
    assert_contains(&names(functions), &atoms(["contains"]));
    // `jaro_distance` is not a predicate.
    let expressions = manifest.applicable_filter_custom_expressions(Todo, "title").unwrap();
    assert_contains_none(&names(expressions), &atoms(["jaro_distance"]));

    let error = manifest.applicable_filter_operators(AggregateFirstMeta, "score").unwrap_err();
    assert!(error.to_string().contains("not found in manifest"), "{error}");
    let error = manifest.applicable_filter_functions(Todo, "no_such_field").unwrap_err();
    assert!(error.to_string().contains("Field :no_such_field not found on resource"), "{error}");
}

#[test]
fn lookups_of_resources_actions_and_types() {
    let manifest = manifest();
    let resources = manifest.resource_lookup();
    assert_eq!(resources.len(), manifest.resources.len());
    assert_eq!(resources.resource(Todo).unwrap().name, "Todo");
    assert_eq!(resources.require(Todo).unwrap().module, Todo::resource());
    assert!(resources.contains_key(&Todo::resource()));
    assert!(resources.resource(TodoMetadata).is_none());
    let error = resources.require(TodoMetadata).unwrap_err().to_string();
    assert!(error.contains("not found in resource lookup"), "{error}");

    assert_eq!(resources.field(Todo, "title").unwrap().kind, FieldKind::Attribute);
    assert!(resources.field(Todo, "user").is_none());
    assert_eq!(resources.relationship(Todo, "user").unwrap().destination, User::resource());
    assert_eq!(resources.identity(User, "unique_email"), Some(&atoms(["email"])[..]));
    assert_eq!(resources.primary_key(TenantSetting), atoms(["tenant_id", "setting_key"]));
    assert!(resources.primary_key(TodoMetadata).is_empty());

    let actions = manifest.action_lookup();
    assert!(actions[&(Todo::resource(), atom!("read"))].primary);
    assert!(!actions.contains_key(&(Todo::resource(), atom!("internal_reconcile"))));

    let types = manifest.type_lookup();
    let status = TypeRef::from(TodoStatus);
    assert_eq!(types.type_(&status).unwrap().kind, TypeKind::Enum);
    assert_eq!(types.require(&TodoMetadata::type_ref()).unwrap().name, "TodoMetadata");
    let error = types.require(&TypeRef::from("string")).unwrap_err().to_string();
    assert!(error.contains("reachability bug"), "{error}");
}

#[test]
fn fields_of_a_resource() {
    let manifest = manifest();
    let todo = manifest.resource_lookup().resource(Todo).unwrap();
    let is_sorted = |names: Vec<Atom>| names.is_sorted() && !names.is_empty();
    assert!(is_sorted(todo.all_fields().map(|field| field.name).collect()));
    assert!(is_sorted(todo.all_relationships().map(|r| r.name).collect()));
    let aggregates: Vec<Atom> =
        todo.fields_by_kind(FieldKind::Aggregate).map(|field| field.name).collect();
    assert_eq!(aggregates.len(), 15);
    assert!(is_sorted(aggregates));
    assert!(todo.has_field("title") && todo.has_field("user") && !todo.has_field("nope"));
    let accessible: Vec<Atom> =
        todo.accessible_relationships(&[User::resource()]).map(|r| r.name).collect();
    assert_eq!(accessible, atoms(["user"]));
}
