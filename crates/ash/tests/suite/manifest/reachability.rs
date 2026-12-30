use super::*;
use ash::manifest::generator::{Reachable, Root, find_reachable};

fn reachable(roots: impl IntoIterator<Item = Root>) -> Reachable {
    find_reachable(roots, Visibility::default())
}

#[test]
fn resources_and_types_of_fields() {
    let found = reachable([Todo.into()]);
    assert_contains(
        &found.resources,
        &[
            Todo::resource(),
            User::resource(),
            TodoComment::resource(),
            // Only through the user
            Post::resource(),
            TodoMetadata::resource(),
            LinkContent::resource(),
        ],
    );
    let types = [
        TodoStatus.into(),
        Percentage.into(),
        TodoStatistics.into(),
        // Only an argument of a calculation
        DateGrouping.into(),
        // Only the type of a field of a typed struct, which is a new type
        "utc_datetime".into(),
    ];
    assert_contains(&found.types, &types);
    // Private attributes and actions
    assert_contains_none(&found.types, &[EmailString.into()]);
    // Everything is only found once.
    let mut names: Vec<Atom> = found.resources.iter().map(|resource| resource.name()).collect();
    names.extend(found.types.iter().map(TypeRef::name));
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
}

#[test]
fn dependencies_come_first() {
    let found = reachable([parsing::Resource.into()]);
    let position = |resource: AshResource| found.resources.iter().position(|r| *r == resource);
    assert!(position(parsing::Profile::resource()) < position(parsing::NestedProfile::resource()));
    assert_eq!(found.resources.last(), Some(&parsing::Resource::resource()));
}

#[test]
fn several_roots_or_none() {
    let found = reachable([NoRelationshipsResource.into(), EmptyResource.into()]);
    assert_eq!(found.resources, [NoRelationshipsResource::resource(), EmptyResource::resource()]);
    assert_eq!(reachable([]), Reachable::default());
}

#[test]
fn embedded_resources_behind_aggregates() {
    let found = reachable([AggregateHolder.into()]);
    let embedded = [
        AggregateFirstMeta::resource(),
        AggregateListMeta::resource(),
        AggregateNestedFirstMeta::resource(),
        AggregateNestedListMeta::resource(),
        AggregateShadowedMeta::resource(),
        AggregateUnrelatedFirstMeta::resource(),
        AggregateUnrelatedListMeta::resource(),
    ];
    assert_contains(&found.resources, &embedded);
    assert_contains_none(&found.resources, &[AggregateSource::resource()]);
}

/// Posts are found through users first, but their actions only count as roots.
#[test]
fn actions_of_resources_that_were_found_before() {
    let types: [TypeRef; 4] = [
        EmailString.into(),
        CustomMetadata.into(),
        parsing::Options.into(),
        parsing::PreferencesKeyword.into(),
    ];
    let actions = atoms(["get_custom_metadata", "update_internal_code"]).to_vec();
    let found = reachable([User.into(), Root::with_actions(Post, actions)]);
    assert_contains(&found.types, &types);
    assert_contains_none(&reachable([User.into()]).types, &types);
}

resource! {
    pub Hidden, embedded: true;
    attributes { attribute :grouping, DateGrouping }
    calculations { calculate :status, TodoStatus, Nothing { argument :size, Percentage } }
    actions {
        action :internal, :string {
            public? false
            argument :email, EmailString
            argument :secret, CustomMetadata, public?: false
            run |_input, _context| Ok(Value::Nil)
        }
    }
}

#[test]
fn private_things_can_be_followed() {
    let types_with = |visibility: Visibility| find_reachable([Hidden], visibility).types;
    let none = Visibility::default();
    assert!(types_with(none).is_empty());
    let attributes = Visibility { private_attributes: true, ..none };
    assert_eq!(types_with(attributes), [DateGrouping.into()]);
    let calculations = Visibility { private_calculations: true, ..none };
    assert_eq!(types_with(calculations), [TodoStatus.into(), Percentage.into()]);
    let internal = || [Root::with_actions(Hidden, atoms(["internal"]).to_vec())];
    assert!(find_reachable(internal(), none).types.is_empty());
    let actions = Visibility { private_actions: true, ..none };
    assert_eq!(find_reachable(internal(), actions).types, [EmailString.into()]);
    let arguments = Visibility { private_arguments: true, ..actions };
    let found = find_reachable(internal(), arguments).types;
    assert_eq!(found, [EmailString.into(), CustomMetadata.into()]);

    let relationships = Visibility { private_relationships: true, ..none };
    let found = find_reachable([AggregateHolder], relationships).resources;
    assert_contains(&found, &[AggregateSource::resource(), AggregateChild::resource()]);
    let aggregates = Visibility { private_aggregates: true, ..none };
    let found = find_reachable([AggregateSource], aggregates).resources;
    assert_contains(&found, &[AggregateNestedFirstMeta::resource()]);
}
