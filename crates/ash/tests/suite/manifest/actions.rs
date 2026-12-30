use super::*;
use ash::manifest::generator::build_action;
use ash::resource::ActionType;

fn build(resource: impl Into<AshResource>, action: &str) -> Action {
    build_with(resource, action, Visibility::default())
}
fn build_with(resource: impl Into<AshResource>, action: &str, visibility: Visibility) -> Action {
    let resource = resource.into();
    build_action(resource, resource.action(action).unwrap(), visibility)
}
fn input_names(action: &Action) -> Vec<Atom> {
    action.inputs.iter().map(|input| input.name).collect()
}

#[test]
fn kinds_of_actions() {
    let read = build(Todo, "read");
    assert_eq!((read.name, read.type_), (atom!("read"), ActionType::Read));
    assert!(read.primary && !read.get && read.returns.is_none());
    assert_eq!(build(Todo, "destroy").type_, ActionType::Destroy);
    assert!(build(Todo, "get_by_id").get);

    let complete = build(Todo, "bulk_complete");
    assert_eq!(complete.type_, ActionType::Action);
    let returns = complete.returns.unwrap();
    assert_eq!(returns.kind, TypeKind::Array);
    assert_eq!(returns.item_type.unwrap().kind, TypeKind::Uuid);
    let returns = build(Todo, "get_statistics").returns.unwrap();
    assert_eq!(returns.kind, TypeKind::Map);
    assert_eq!(returns.nested_fields().len(), 4);

    let description = "Delete the authenticated user's own account. Actor-scoped action.";
    assert_eq!(build(User, "destroy_me").description.as_deref(), Some(description));
}

#[test]
fn inputs_are_accepted_attributes_and_then_arguments() {
    let create = build(Todo, "create");
    let names = input_names(&create);
    assert_eq!(names[..2], atoms(["title", "description"]));
    assert_eq!(names[names.len() - 2..], atoms(["auto_complete", "user_id"]));
    assert_eq!(input_names(&build(Todo, "read")), atoms(["filter_completed", "priority_filter"]));

    let user_id = create.input("user_id").unwrap();
    assert_eq!(user_id.type_.kind, TypeKind::Uuid);
    assert_eq!((user_id.allow_nil, user_id.required), (false, Some(true)));
    let auto_complete = create.input("auto_complete").unwrap();
    assert!(auto_complete.has_default);
    assert_eq!(auto_complete.required, Some(false));
}

#[test]
fn private_arguments_are_left_out() {
    let names = atoms(["filter_completed", "priority_filter"]);
    assert_eq!(input_names(&build(OrgTodo, "read")), names);
    let visibility = Visibility { private_arguments: true, ..Default::default() };
    let action = build_with(OrgTodo, "read", visibility);
    assert_contains(&input_names(&action), &atoms(["internal_audit_mode"]));
    // Private attributes are inputs when they are accepted.
    assert_eq!(input_names(&build(Post, "update_internal_code")), atoms(["internal_code"]));
    // An explicit `nil` is no default.
    let tracking = build_with(OrgTodo, "create", visibility);
    assert!(!tracking.input("internal_tracking_id").unwrap().has_default);
}

#[test]
fn pagination() {
    let expected = Pagination {
        offset: true,
        keyset: true,
        required: false,
        countable: true,
        default_limit: Some(20),
        max_page_size: Some(100),
        custom: Map::new(),
    };
    assert_eq!(build(Todo, "read").pagination, Some(expected));
    let recent = build(Todo, "list_recent").pagination.unwrap();
    assert!(!recent.countable && !recent.offset && recent.keyset);
    assert_eq!(build(Todo, "list_high_priority").pagination, None);
    assert_eq!(build(Todo, "get_by_id").pagination, None);
}

#[test]
fn metadata() {
    let action = build(Task, "read_with_metadata");
    let metadata: Vec<_> =
        action.metadata.iter().map(|m| (m.name.as_str(), m.type_.kind, m.allow_nil)).collect();
    let expected = [
        ("some_string", TypeKind::String, false),
        ("some_number", TypeKind::Integer, false),
        ("some_boolean", TypeKind::Boolean, true),
    ];
    assert_eq!(metadata, expected);
}

#[test]
fn required_and_nullable_inputs() {
    let updated = atoms(["hero_image_url", "hero_image_alt", "summary", "body"]);
    let cases = [
        ("create", "hero_image_url", true, false),
        ("create_with_optional_hero_image", "hero_image_url", false, true),
        ("create_with_optional_hero_image", "hero_image_alt", true, false),
        ("update_with_required_hero_image_alt", "hero_image_alt", true, false),
        ("update_with_required_hero_image_alt", "hero_image_url", false, false),
        ("update_with_required_hero_image_alt", "summary", false, false),
        ("update_with_required_hero_image_alt", "body", false, false),
    ];
    let updates = updated.iter().map(|name| ("update", name.as_str(), false, false));
    for (action, name, required, allow_nil) in cases.into_iter().chain(updates) {
        let action = build(Article, action);
        let input = action.input(name).unwrap();
        let found = (input.required, input.allow_nil);
        assert_eq!(found, (Some(required), allow_nil), "{name} of {}", action.name);
    }
}
