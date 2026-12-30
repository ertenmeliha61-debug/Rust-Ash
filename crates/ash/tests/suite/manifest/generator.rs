use super::*;

fn entrypoints(manifest: &Manifest) -> Vec<(AshResource, Atom)> {
    manifest.entrypoints.iter().map(|e| (e.resource, e.action.name)).collect()
}
fn find(manifest: &Manifest, resource: impl Into<AshResource>) -> Option<&ash::manifest::Resource> {
    let resource = resource.into();
    manifest.resources.iter().find(|r| r.module == resource)
}
fn find_type(manifest: &Manifest, type_: impl Into<TypeRef>) -> Option<&Type> {
    let type_ = Some(type_.into());
    manifest.types.iter().find(|t| t.module == type_)
}
fn only<R: Into<AshResource>>(resource: R, action: &str) -> ManifestOpts {
    opts().action_entrypoints([(resource, action)])
}

#[test]
fn a_whole_application() {
    let manifest = manifest();
    let resources = Application::domain().resources();
    assert_eq!(manifest.resources.len(), resources.len());
    assert_eq!(find(&manifest, Todo).unwrap().field("title").unwrap().type_.kind, TypeKind::String);
    for resource in &manifest.resources {
        assert!(!resource.name.is_empty() && !resource.embedded);
    }
    // One entrypoint for each public action
    let actions = resources.iter().flat_map(|r| r.public_actions()).count();
    assert_eq!(manifest.entrypoints.len(), actions);

    let sorted: Vec<Atom> = manifest.resources.iter().map(|r| r.module.name()).collect();
    assert!(sorted.is_sorted_by_key(|name| name.split("::").collect::<Vec<_>>()));
    let key = |(resource, action): &(AshResource, Atom)| (resource.name(), *action);
    assert!(entrypoints(&manifest).iter().map(key).is_sorted());
}

#[test]
fn chosen_entrypoints() {
    let manifest = Manifest::generate(&only(Todo, "read"));
    assert_eq!(entrypoints(&manifest), [(Todo::resource(), atom!("read"))]);
    // Users can be reached, but their actions can not be called.
    assert!(find(&manifest, User).is_some());
    assert!(find(&manifest, Subscription).is_none());

    let none = Manifest::generate(&only(Todo, "no_such_action"));
    assert!(none.entrypoints.is_empty() && find(&none, Todo).is_some());
}

#[test]
fn entrypoints_can_be_configured() {
    let read = |name: &str| ActionEntrypoint::new(Todo, "read").config(map! { name: name });
    let entries = [read("b"), read("a"), ActionEntrypoint::new(Post, "read")];
    let manifest = Manifest::generate(&opts().action_entrypoints(entries));
    let configs: Vec<_> =
        manifest.entrypoints.iter().map(|e| (e.resource, e.config.clone())).collect();
    let expected = [
        (Post::resource(), map! {}),
        (Todo::resource(), map! { name: "b" }),
        (Todo::resource(), map! { name: "a" }),
    ];
    assert_eq!(configs, expected);
}

#[test]
fn named_types_are_references() {
    let manifest = Manifest::generate(&only(Todo, "read"));
    let status = &find(&manifest, Todo).unwrap().field("status").unwrap().type_;
    assert_eq!((status.kind, status.module.clone()), (TypeKind::TypeRef, Some(TodoStatus.into())));
    let definition = find_type(&manifest, TodoStatus).unwrap();
    assert_eq!(definition.kind, TypeKind::Enum);
    assert_contains(definition.values.as_ref().unwrap(), &[Value::atom("pending")]);

    // Every reference has a definition.
    let types = manifest.type_lookup();
    for resource in &manifest.resources {
        for field in resource.all_fields().filter(|f| f.type_.kind == TypeKind::TypeRef) {
            types.require(field.type_.module.as_ref().unwrap()).unwrap();
        }
    }
}

#[test]
fn embedded_resources_are_types() {
    let manifest = manifest();
    let metadata = find_type(&manifest, TodoMetadata::type_ref()).unwrap();
    assert_eq!(metadata.kind, TypeKind::EmbeddedResource);
    assert_eq!(metadata.resource_module, Some(TodoMetadata::resource()));
    let definition = metadata.resource.as_ref().unwrap();
    assert!(definition.embedded && definition.has_field("category"));
    // Named types come first, and both are sorted.
    let kinds: Vec<bool> = manifest.types.iter().map(|t| t.resource.is_some()).collect();
    assert!(kinds.is_sorted());
}

#[test]
fn types_of_aggregates() {
    let manifest = Manifest::generate(&only(AggregateHolder, "read"));
    let holder = find(&manifest, AggregateHolder).unwrap();
    let cases: [(&str, AshResource); 7] = [
        ("first_meta", AggregateFirstMeta.into()),
        ("list_metas", AggregateListMeta.into()),
        ("unrelated_first_meta", AggregateUnrelatedFirstMeta.into()),
        ("unrelated_list_metas", AggregateUnrelatedListMeta.into()),
        ("nested_first_meta", AggregateNestedFirstMeta.into()),
        ("nested_list_metas", AggregateNestedListMeta.into()),
        // The holder has another field with this name.
        ("unrelated_shadowed_meta", AggregateShadowedMeta.into()),
    ];
    for (name, embedded) in cases {
        let type_ = &holder.field(name).unwrap().type_;
        let type_ = type_.item_type.as_deref().unwrap_or(type_);
        assert_eq!(type_.kind, TypeKind::EmbeddedResource, "{name}");
        assert_eq!(type_.resource_module, Some(embedded), "{name}");
        assert_eq!(find_type(&manifest, embedded).unwrap().kind, TypeKind::EmbeddedResource);
    }
}

#[test]
fn private_actions() {
    let private = (Todo::resource(), atom!("internal_reconcile"));
    let with_private = Visibility { private_actions: true, ..Default::default() };
    assert_contains_none(&entrypoints(&manifest()), &[private]);
    let requested = only(Todo, "internal_reconcile");
    assert!(Manifest::generate(&requested).entrypoints.is_empty());
    let everything = Manifest::generate(&opts().visibility(with_private));
    assert_contains(&entrypoints(&everything), &[private]);
    let requested = Manifest::generate(&requested.visibility(with_private));
    assert_eq!(entrypoints(&requested), [private]);
}

#[test]
fn resources_and_types_that_are_always_included() {
    let narrow = || only(NoRelationshipsResource, "read");
    let without = Manifest::generate(&narrow());
    assert_eq!(without.resources.len(), 1);
    assert!(without.types.is_empty());

    let with_user = Manifest::generate(&narrow().always_resource(User));
    assert!(find(&with_user, User).is_some());
    assert_eq!(with_user.entrypoints.len(), 1);
    // What they refer to is included as well.
    let with_dependencies = Manifest::generate(&narrow().always_resource(NotExposed));
    assert!(find(&with_dependencies, Todo).is_some());
    let with_type = Manifest::generate(&narrow().always_type(TodoStatus));
    assert_eq!(with_type.types.len(), 1);
    assert!(find_type(&with_type, TodoStatus).is_some());
}

#[test]
fn capabilities_are_included() {
    let manifest = manifest();
    let filter = manifest.filter_capabilities.as_ref().unwrap();
    assert!(!filter.operators.is_empty() && !filter.functions.is_empty());
    assert!(filter.custom_expressions.iter().any(|e| e.name == "jaro_distance"));
    assert_eq!(manifest.sort_capabilities, Some(SortCapabilities::default()));
    // Fields can only be filtered with predicates.
    for field in manifest.resources.iter().flat_map(|r| r.all_fields()) {
        let operators = names(field.filter_operators.iter().flatten());
        assert_contains(&filter.predicate_operators, &operators);
        let functions = names(field.filter_functions.iter().flatten());
        assert_contains(&filter.predicate_functions, &functions);
    }
}
