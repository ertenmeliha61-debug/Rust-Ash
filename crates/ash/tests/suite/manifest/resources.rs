use super::*;
use ash::manifest::generator::{aggregate_allows_nil, build_capabilities, build_resource};
use ash::resource::*;
use ash::types::builtin::{EncryptionKey, encryption_keys};
use ash::value::LazyFn;

fn build(resource: impl Into<AshResource>) -> ash::manifest::Resource {
    build_resource(resource.into(), Visibility::default(), None)
}
fn build_with_filters(resource: impl Into<AshResource>) -> ash::manifest::Resource {
    let (capabilities, _) = build_capabilities(&[]);
    build_resource(resource.into(), Visibility::default(), Some(&capabilities))
}

#[test]
fn a_resource() {
    let todo = build(Todo);
    assert_eq!((todo.name.as_str(), todo.module), ("Todo", Todo::resource()));
    assert!(!todo.embedded && build(TodoMetadata).embedded);
    assert_eq!(todo.primary_key, atoms(["id"]));
    let holder = "Its embedded types can only be reached through aggregates";
    assert!(build(AggregateHolder).description.unwrap().starts_with(holder));
}

#[test]
fn attributes() {
    let todo = build(Todo);
    for name in ["title", "description", "completed", "status"] {
        assert_eq!(todo.field(name).unwrap().kind, FieldKind::Attribute);
    }
    let title = todo.field("title").unwrap();
    assert!(!title.allow_nil && !title.primary_key && title.writable && !title.has_default);
    assert!(title.filterable && title.sortable && title.select_by_default && !title.sensitive);
    let id = todo.field("id").unwrap();
    assert!(id.primary_key && id.has_default && !id.writable);
    assert_eq!(id.type_.kind, TypeKind::Uuid);
    // `false` is a default, private attributes are left out.
    assert!(todo.field("completed").unwrap().has_default);
    assert!(todo.field("updated_at").is_none());
}

#[test]
fn calculations() {
    let todo = build(Todo);
    for name in ["is_overdue", "days_until_due"] {
        assert_eq!(todo.field(name).unwrap().kind, FieldKind::Calculation);
    }
    let itself = todo.field("self").unwrap();
    let arguments = itself.arguments.as_ref().unwrap();
    let names: Vec<Atom> = arguments.iter().map(|argument| argument.name).collect();
    assert_eq!(names, atoms(["prefix", "count", "enabled", "data"]));
    assert!(arguments.iter().all(|a| a.allow_nil && !a.has_default && a.required.is_none()));
    assert_eq!(itself.type_.resource_module, Some(Todo::resource()));
}

#[test]
fn aggregates_are_nil_depending_on_their_kind() {
    let todo = build(Todo);
    let cases = [
        ("comment_count", "count", false),
        ("helpful_comment_count", "count", false),
        ("has_comments", "exists", false),
        ("comment_authors", "list", false),
        ("recent_comment_ids", "list", false),
        ("weighted_scores", "list", false),
        ("latest_comment_content", "first", true),
        ("highest_rating", "max", true),
        ("average_rating", "avg", true),
        ("latest_comment_id", "first", true),
        ("total_weighted_score", "sum", true),
        ("first_weighted_score", "first", true),
        ("max_weighted_score", "max", true),
    ];
    for (name, kind, allow_nil) in cases {
        let field = todo.field(name).unwrap();
        assert_eq!(field.kind, FieldKind::Aggregate);
        assert_eq!(field.aggregate_kind.as_ref().unwrap().as_str(), kind);
        assert_eq!(field.allow_nil, allow_nil, "{name}");
    }
}

#[test]
fn defaults_of_aggregates_replace_nil() {
    let aggregate = |kind: AggregateKind, default: Option<DefaultValue>| AggregateDef {
        default,
        ..AggregateDef::new("a", kind, AggregateTarget::Relationship(vec![]))
    };
    let custom = AggregateKind::Custom("string".into());
    let nullable = [
        AggregateKind::First,
        AggregateKind::Max,
        AggregateKind::Min,
        AggregateKind::Sum,
        AggregateKind::Avg,
        custom,
    ];
    for kind in nullable {
        assert!(aggregate_allows_nil(&aggregate(kind.clone(), None)));
        assert!(aggregate_allows_nil(&aggregate(kind.clone(), Some(Value::Nil.into()))));
        assert!(!aggregate_allows_nil(&aggregate(kind.clone(), Some(0.into()))));
        assert!(!aggregate_allows_nil(&aggregate(kind.clone(), Some(false.into()))));
        // A function may return `nil`.
        let lazy = LazyFn::new("zero", || 0);
        assert!(aggregate_allows_nil(&aggregate(kind, Some(lazy.into()))));
    }
    for kind in [AggregateKind::Count, AggregateKind::Exists, AggregateKind::List] {
        assert!(!aggregate_allows_nil(&aggregate(kind, None)));
    }
}

#[test]
fn types_of_aggregates() {
    let todo = build(Todo);
    let kind = |name: &str| todo.field(name).unwrap().type_.kind;
    assert_eq!(kind("comment_count"), TypeKind::Integer);
    assert_eq!(kind("has_comments"), TypeKind::Boolean);
    assert_eq!(kind("average_rating"), TypeKind::Float);
    assert_eq!(kind("highest_rating"), TypeKind::Integer);
    assert_eq!(kind("first_comment_author_info"), TypeKind::Union);
    let ids = &todo.field("recent_comment_ids").unwrap().type_;
    assert_eq!(ids.item_type.as_ref().unwrap().kind, TypeKind::Uuid);

    // Custom aggregates say which type they have, also when another one is based on them. One
    // without a valid field has no type.
    let add = |name: &str, kind, target, field: Option<&str>| AggregateDef {
        public: true,
        field: field.map(Atom::new),
        constraints: kw! { max_length: 10 },
        ..AggregateDef::new(name, kind, target)
    };
    let children = || AggregateTarget::Relationship(vec![atom!("children")]);
    let source = AggregateSource::dsl()
        .tap(|dsl| dsl.name = atom!("App.ManifestCustomAggregates"))
        .tap(|dsl| dsl.validate_domain_inclusion = false)
        .add(add("custom", AggregateKind::Custom("string".into()), children(), None))
        .add(add("unknown", AggregateKind::First, children(), Some("nope")))
        .build()
        .unwrap();
    let described = build(source);
    let custom = &described.field("custom").unwrap().type_;
    assert_eq!(custom.kind, TypeKind::String);
    assert_eq!(custom.constraints, kw! { max_length: 10 });
    let unknown = &described.field("unknown").unwrap().type_;
    assert_eq!((unknown.kind, unknown.name.as_str()), (TypeKind::Unknown, "Unknown"));
    let holder = AggregateHolder::dsl()
        .tap(|dsl| dsl.name = atom!("App.ManifestFirstCustomAggregate"))
        .tap(|dsl| dsl.validate_domain_inclusion = false)
        .add(add(
            "first_custom",
            AggregateKind::First,
            AggregateTarget::Resource(source.into()),
            Some("custom"),
        ))
        .build()
        .unwrap();
    let first = build(holder).fields.remove(&atom!("first_custom")).unwrap().type_;
    assert_eq!((first.kind, first.constraints), (TypeKind::String, kw! { max_length: 10 }));
}

#[test]
fn relationships() {
    let todo = build(Todo);
    let user = todo.relationship("user").unwrap();
    assert_eq!(user.type_, RelationshipType::BelongsTo);
    assert_eq!((user.cardinality, user.destination), (Cardinality::One, User::resource()));
    assert!(!user.allow_nil && user.filterable && user.sortable);
    let comments = todo.relationship("comments").unwrap();
    assert_eq!(
        (comments.type_, comments.cardinality),
        (RelationshipType::HasMany, Cardinality::Many)
    );
    assert!(comments.allow_nil && comments.filterable && comments.sortable);
}

#[test]
fn tenants_and_identities() {
    let tenants = build(OrgTodo).multitenancy.unwrap();
    assert_eq!((tenants.strategy, tenants.attribute), (MultitenancyStrategy::Context, None));
    let tenants = build(UserSettings).multitenancy.unwrap();
    assert_eq!(tenants.strategy, MultitenancyStrategy::Attribute);
    assert_eq!((tenants.attribute, tenants.global), (Some(atom!("user_id")), false));
    assert_eq!(build(Todo).multitenancy, None);
    let by_status = atoms(["user_id", "is_active?"]);
    assert_eq!(build(Subscription).identity("by_user_and_status"), Some(&by_status[..]));
}

#[test]
fn private_fields_can_be_included() {
    let visibility = Visibility { private_attributes: true, ..Default::default() };
    let holder = build_resource(AggregateHolder::resource(), visibility, None);
    assert!(holder.has_field("shadowed_meta") && !holder.has_field("sources"));
    let metadata = build_resource(TodoMetadata::resource(), Visibility::ALL, None);
    assert!(metadata.has_field("internal_score") && metadata.has_field("internal_notes"));
    let source = build_resource(AggregateSource::resource(), Visibility::ALL, None);
    assert!(source.has_field("child_first_meta") && source.has_field("children"));
    let nothing = build(AggregateSource);
    assert!(nothing.relationships.is_empty() && nothing.fields.len() == 1);
}

#[test]
fn filters_need_capabilities() {
    let title = build(Todo).fields.remove(&atom!("title")).unwrap();
    assert!(title.filterable);
    assert_eq!((title.filter_operators, title.filter_functions), (None, None));
    assert_eq!(title.filter_custom_expressions, None);
}

#[test]
fn filters() {
    let todo = build_with_filters(Todo);
    let title = todo.field("title").unwrap();
    let operators = title.filter_operators.as_ref().unwrap();
    let rhs = |name: &str| &operators.iter().find(|o| o.name == name).unwrap().rhs;
    assert_eq!(rhs("=="), &Rhs::Same);
    assert_eq!(rhs("in"), &Rhs::Array(Box::new(Rhs::Same)));
    assert!(title.filter_functions.is_some() && title.filter_custom_expressions.is_some());

    let is_overdue = todo.field("is_overdue").unwrap();
    let operators = names(is_overdue.filter_operators.iter().flatten());
    assert_contains(&operators, &atoms(["==", "is_nil"]));
    for aggregate in todo.fields_by_kind(FieldKind::Aggregate) {
        assert_eq!(aggregate.filter_operators.is_some(), aggregate.filterable);
    }
}

fn encryption_key() -> Value {
    let key = || vec![EncryptionKey::aes_256("v1", [1; 32])];
    encryption_keys("manifest.encryption_key", key)
}
resource! {
    pub Filters, embedded: true;
    attributes {
        attribute :secret, :string, public?: true, filterable?: false
        attribute :code, :string, public?: true, filterable?: :simple_equality
        attribute :encrypted, :encrypted, public?: true, constraints: [keys: (encryption_key())]
    }
}

#[test]
fn fields_with_limited_filters() {
    let resource = build_with_filters(Filters);
    let secret = resource.field("secret").unwrap();
    assert!(!secret.filterable);
    assert_eq!((&secret.filter_operators, &secret.filter_functions), (&None, &None));
    assert_eq!(secret.filter_custom_expressions, None);

    let code = resource.field("code").unwrap();
    assert!(code.filterable);
    assert_eq!(names(code.filter_operators.iter().flatten()), atoms(["=="]));
    assert_eq!(code.filter_functions, Some(vec![]));

    // Encrypting the same value twice yields different bytes.
    let encrypted = resource.field("encrypted").unwrap();
    assert_eq!(names(encrypted.filter_operators.iter().flatten()), atoms(["is_nil"]));
    assert_eq!(encrypted.filter_functions, Some(vec![]));
}
