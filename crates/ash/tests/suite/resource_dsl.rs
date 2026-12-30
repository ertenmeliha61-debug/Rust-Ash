//! Building of resources: defaults, transformers and introspection.

use crate::stub_data_layer::{CAPABLE, WITHOUT_TRANSACTIONS};
use ash::error::ErrorKind;
use ash::page::PageType;
use ash::resource::calculation::builtins::Expression;
use ash::resource::calculation::calculation_each;
use ash::resource::change::change_fn;

use ash::resource::preparation::preparation_fn;
use ash::resource::transformers::{AutoType, Transformer};
use ash::resource::validation::validation_fn;
use ash::resource::*;
use ash::sort::SortInput;
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{AshError, Atom, Expr, Keyword, Record, Resource, TypeRef, Value, expr, kw, list};

fn atoms(names: &[&str]) -> Vec<Atom> {
    names.iter().map(|name| Atom::new(name)).collect()
}
/// A resource with an `id`.
fn posts(name: &str) -> ResourceDsl {
    ResourceDsl::new(format!("ResourceDslTest.{name}.Post").as_str())
        .tap(|dsl| dsl.data_layer = Some(&CAPABLE))
        .add(Attribute::uuid_primary_key("id"))
}
fn public(name: &str, type_: &str) -> Attribute {
    Attribute { public: true, ..Attribute::new(name, type_) }
}
#[track_caller]
fn assert_invalid(dsl: ResourceDsl, expected: &str) -> AshError {
    let error = dsl.build().expect_err("the definition is invalid");
    assert_eq!(error.kind(), ErrorKind::InvalidDsl);
    assert!(error.to_string().contains(expected), "{error}");
    error
}
fn path(error: &AshError) -> Vec<Atom> {
    let path = error.get("path").and_then(Value::as_list).unwrap_or_default();
    path.iter().filter_map(Value::as_atom).collect()
}

mod attributes {
    use super::*;

    #[test]
    fn are_kept_in_order_with_their_defaults() {
        let post = posts("Attributes")
            .add(public("foo", "string"))
            .add(Attribute::new("bar", "boolean"))
            .add(Attribute { default: Some(69.into()), ..Attribute::new("def", "integer") })
            .build()
            .unwrap();
        assert_eq!(post.attribute_names(), atoms(&["id", "foo", "bar", "def"]));
        let id = post.attribute("id").unwrap();
        assert!(id.primary_key && id.public && !id.writable && !id.allow_nil);
        let foo = post.attribute("foo").unwrap();
        assert_eq!(foo.type_, TypeRef::from("string"));
        assert_eq!(foo.source, "foo");
        assert!(!foo.primary_key && foo.allow_nil && foo.writable && foo.select_by_default);
        // Constraints get their defaults.
        assert_eq!(foo.constraints.get_bool("trim?"), Some(true));
        let names: Vec<Atom> = post.public_attributes().map(|a| a.name).collect();
        assert_eq!(names, atoms(&["id", "foo"]));
        assert!(post.attribute("missing").is_none());
        assert!(post.public_attribute("bar").is_none());
        assert_eq!(Record::new(post).value("def"), Value::from(69));
        assert_eq!(Record::new(post).value("foo"), Value::Nil);
    }

    #[test]
    fn timestamps_and_other_shorthands() {
        let post = posts("Timestamps")
            .add(Attribute::create_timestamp("inserted_at"))
            .add(Attribute::update_timestamp("updated_at"))
            .add(Attribute { default: Some(DefaultValue::uuid()), ..Attribute::new("x", "uuid") })
            .add(Attribute { default: Some(1.into()), ..Attribute::new("score", "integer") })
            .build()
            .unwrap();
        let inserted_at = post.attribute("inserted_at").unwrap();
        assert!(!inserted_at.writable && !inserted_at.allow_nil && !inserted_at.public);
        assert_eq!(inserted_at.type_, TypeRef::from("utc_datetime_usec"));

        let names = |attributes: &[std::sync::Arc<Attribute>]| -> Vec<Atom> {
            attributes.iter().map(|a| a.name).collect()
        };
        let (create, update) = (ActionType::Create, ActionType::Update);
        assert_eq!(
            names(post.lazy_matching_default_attributes(create)),
            atoms(&["inserted_at", "updated_at"])
        );
        assert_eq!(names(post.lazy_matching_default_attributes(update)), atoms(&["updated_at"]));
        assert_eq!(names(post.lazy_non_matching_default_attributes(create)), atoms(&["id", "x"]));
        assert_eq!(names(post.static_default_attributes(create)), atoms(&["score"]));
        assert!(post.static_default_attributes(update).is_empty());
        let plain = posts("NoTimestamps").add(public("name", "string")).build().unwrap();
        assert!(plain.lazy_matching_default_attributes(create).is_empty());
    }

    #[test]
    fn defaults_are_cast() {
        let with_default = |name: &str, value: Value| {
            let default = Some(DefaultValue::Value(value));
            posts(name).add(Attribute { default, ..Attribute::new("count", "integer") })
        };
        let post = with_default("CastDefault", "12".into()).build().unwrap();
        assert_eq!(post.attribute("count").unwrap().default, Some(12.into()));
        let post = with_default("NilDefault", Value::Nil).build().unwrap();
        assert_eq!(post.attribute("count").unwrap().default, None);

        let error = assert_invalid(with_default("BadDefault", "x".into()), "Could not cast \"x\"");
        assert_eq!(path(&error), atoms(&["attributes", "attribute", "count"]));
    }

    #[test]
    fn constraints_are_validated() {
        let constraints = kw! { max_length: "long" };
        assert_invalid(
            posts("BadConstraint").add(Attribute { constraints, ..public("title", "string") }),
            "max_length",
        );
    }

    #[test]
    fn primary_keys_can_not_be_nil() {
        assert_invalid(
            posts("NilKey").add(Attribute { primary_key: true, ..Attribute::new("x", "string") }),
            "Primary keys must not be allowed to be nil.",
        );
    }

    #[test]
    fn field_names_are_unique() {
        let calculation =
            CalculationDef::new("foobar", "integer", calculation_each(|_, _| Ok(Value::from(1))));
        let count = AggregateDef::new(
            "foobar",
            AggregateKind::Count,
            AggregateTarget::Relationship(atoms(&["baz"])),
        );
        assert_invalid(
            posts("SameName")
                .add(public("foobar", "string"))
                .add(Relationship::belongs_to("foobar", "Foobar"))
                .add(calculation)
                .add(count),
            "There are 4 fields(attributes, calculations, aggregates, and relationships) that \
             share the name `foobar`",
        );
    }
}

mod relationships {
    use super::*;

    #[test]
    fn belongs_to_creates_its_attribute() {
        let post = posts("BelongsTo")
            .add(Relationship::belongs_to("foo", "Foo"))
            .add(Relationship {
                attribute_writable: Some(true),
                writable: false,
                public: true,
                attribute_always_select: true,
                ..Relationship::belongs_to("bar", "Bar")
            })
            .add(Relationship {
                source_attribute: Some(Atom::new("bazz")),
                allow_nil: false,
                attribute_type: TypeRef::from("integer"),
                ..Relationship::belongs_to("sorted", "Bazzinga")
            })
            .add(Relationship {
                define_attribute: false,
                ..Relationship::belongs_to("undefined", "Undefined")
            })
            .build()
            .unwrap();
        assert_eq!(post.attribute_names(), atoms(&["id", "foo_id", "bar_id", "bazz"]));
        let foo_id = post.attribute("foo_id").unwrap();
        assert_eq!(foo_id.type_, TypeRef::from("uuid"));
        assert!(foo_id.allow_nil && !foo_id.public && foo_id.writable && !foo_id.always_select);
        let bar_id = post.attribute("bar_id").unwrap();
        assert!(bar_id.public && bar_id.writable && bar_id.always_select);
        let bazz = post.attribute("bazz").unwrap();
        assert!(!bazz.allow_nil);
        assert_eq!(bazz.type_, TypeRef::from("integer"));

        let foo = post.relationship("foo").unwrap();
        assert_eq!(foo.source_attribute(), "foo_id");
        assert_eq!(foo.destination_attribute(), "id");
        assert_eq!(foo.cardinality(), Cardinality::One);
        let required: Vec<Atom> =
            post.required_belongs_to_relationships().map(|r| r.name).collect();
        assert_eq!(required, atoms(&["sorted"]));
        assert!(post.public_relationship("bar").is_some());
        assert!(post.public_relationship("foo").is_none());
    }

    #[test]
    fn a_primary_key_relationship_can_not_be_nil() {
        let relationship = Relationship { primary_key: true, ..Relationship::belongs_to("a", "A") };
        assert_invalid(
            posts("NilRelationship").add(relationship.clone()),
            "Relationship cannot be a primary key unless it is also marked as `allow_nil? false`",
        );
        let post = posts("KeyRelationship")
            .add(Relationship { allow_nil: false, ..relationship })
            .build()
            .unwrap();
        assert_eq!(post.primary_key(), atoms(&["id", "a_id"]));
    }

    #[test]
    fn has_many_and_has_one() {
        let sort = || Some(SortInput::from("-inserted_at"));
        let post = posts("Has")
            .add(Relationship::has_many("foo", "Foo"))
            .add(Relationship {
                destination_attribute: Some(Atom::new("bazz")),
                offset: Some(1),
                limit: Some(10),
                ..Relationship::has_many("bar", "Bar")
            })
            .add(Relationship::has_one("one", "One"))
            .add(Relationship { sort: sort(), ..Relationship::has_one("latest", "One") })
            .add(Relationship {
                destination: None,
                through_path: Some(atoms(&["foo", "bar"])),
                ..Relationship::has_many("far", "Far")
            })
            .build()
            .unwrap();
        let foo = post.relationship("foo").unwrap();
        assert_eq!(foo.destination_attribute(), "post_id");
        assert_eq!(foo.source_attribute(), "id");
        assert_eq!(foo.source(), post);
        assert_eq!(foo.cardinality(), Cardinality::Many);
        assert_eq!(post.relationship("bar").unwrap().destination_attribute(), "bazz");
        assert!(!post.relationship("one").unwrap().from_many);
        assert!(post.relationship("latest").unwrap().from_many);
        assert!(post.relationship("far").unwrap().no_attributes);
    }

    #[test]
    fn many_to_many_creates_a_join_relationship() {
        let many = |name: &str, destination: &str, through: &str| Relationship {
            through: Some(ResourceRef::from(through)),
            ..Relationship::many_to_many(name, destination)
        };
        let post = posts("ManyToMany")
            .add(Relationship {
                destination_attribute_on_join_resource: Some(Atom::new("related_post_id")),
                public: true,
                ..many("related_posts", "ResourceDslTest.ManyToMany.Post", "PostLink")
            })
            .add(many("authors", "ResourceDslTest.ManyToMany.ArticleAuthor", "PostAuthor"))
            .build()
            .unwrap();
        ResourceDsl::new("ResourceDslTest.ManyToMany.ArticleAuthor").build().unwrap();

        let names: Vec<Atom> = post.relationships().iter().map(|r| r.name).collect();
        assert_eq!(
            names,
            atoms(&["authors_join_assoc", "related_posts_join_assoc", "related_posts", "authors"])
        );
        let join = post.relationship("related_posts_join_assoc").unwrap();
        assert_eq!(join.type_, RelationshipType::HasMany);
        assert_eq!(join.destination_attribute(), "post_id");
        assert_eq!(join.autogenerated_join_relationship_of, Some(Atom::new("related_posts")));
        assert!(!join.public);

        let related = post.relationship("related_posts").unwrap();
        assert_eq!(related.source_attribute_on_join_resource(), "post_id");
        assert_eq!(related.destination_attribute_on_join_resource(), "related_post_id");
        let authors = post.relationship("authors").unwrap();
        assert_eq!(authors.destination_attribute_on_join_resource(), "article_author_id");
    }

    #[test]
    fn many_to_many_uses_an_existing_join_relationship() {
        let post = posts("JoinRelationship")
            .add(Attribute::new("key", "string"))
            .add(Relationship {
                source_attribute: Some(Atom::new("key")),
                destination_attribute: Some(Atom::new("post_key")),
                ..Relationship::has_many("post_tags", "PostTag")
            })
            .add(Relationship {
                join_relationship: Some(Atom::new("post_tags")),
                ..Relationship::many_to_many("tags", "Tag")
            })
            .build()
            .unwrap();
        assert_eq!(post.relationships().len(), 2);
        let tags = post.relationship("tags").unwrap();
        assert_eq!(tags.through, Some(ResourceRef::from("PostTag")));
        assert_eq!(tags.source_attribute(), "key");
        assert_eq!(tags.source_attribute_on_join_resource(), "post_key");

        assert_invalid(
            posts("NoThrough").add(Relationship::many_to_many("tags", "Tag")),
            "Either `through` or `join_relationship` with an existing relationship is required.",
        );
    }

    #[test]
    fn paths_can_be_followed_and_reversed() {
        let post = ResourceDsl::new("ResourceDslTest.Paths.Post")
            .add(Attribute::uuid_primary_key("id"))
            .add(Relationship { public: true, ..Relationship::has_many("comments", PATHS_COMMENT) })
            .add(Relationship::has_many("same_comments", PATHS_COMMENT))
            .build()
            .unwrap();
        const PATHS_COMMENT: &str = "ResourceDslTest.Paths.Comment";
        let comment = ResourceDsl::new(PATHS_COMMENT)
            .add(Attribute::uuid_primary_key("id"))
            .add(Relationship { public: true, ..Relationship::belongs_to("post", post) })
            .build()
            .unwrap();
        let path = atoms(&["comments", "post"]);
        assert_eq!(post.related(&path), Some(post));
        assert_eq!(post.relationship_at(&path).unwrap().name, "post");
        assert_eq!(post.public_relationship_at(&path).unwrap().name, "post");
        assert!(post.public_relationship_at(&atoms(&["same_comments", "post"])).is_none());
        assert_eq!(post.reverse_relationship(&atoms(&["comments"])), Some(atoms(&["post"])));
        assert_eq!(comment.reverse_relationship(&atoms(&["post"])), Some(atoms(&["comments"])));
        assert!(
            post.synonymous_relationship_paths(&atoms(&["comments"]), &atoms(&["same_comments"]))
        );
        assert!(!post.synonymous_relationship_paths(&atoms(&["comments"]), &path));
    }
}

mod actions {
    use super::*;

    #[test]
    fn default_actions_come_first_and_are_primary() {
        let post = posts("Defaults")
            .add(public("title", "string"))
            .add(Attribute { writable: false, ..public("fixed", "string") })
            .add(Attribute::new("secret", "string"))
            .add(DefaultAction::new(ActionType::Read))
            .add(DefaultAction::new(ActionType::Destroy))
            .add(DefaultAction::accepting(ActionType::Create, Accept::All))
            .add(DefaultAction::accepting(ActionType::Update, ["secret"]))
            .add(Action::read("search").tap(|a| a.primary = true))
            .build()
            .unwrap();
        let names: Vec<Atom> = post.actions().iter().map(|a| a.name).collect();
        assert_eq!(names, atoms(&["update", "create", "destroy", "read", "search"]));
        assert_eq!(post.action("create").unwrap().accepted(), atoms(&["title"]));
        assert_eq!(post.action("update").unwrap().accepted(), atoms(&["secret"]));
        assert_eq!(post.action("destroy").unwrap().accepted(), atoms(&[]));
        assert!(post.action("create").unwrap().primary);
        assert!(!post.action("read").unwrap().primary);
        assert_eq!(post.primary_action(ActionType::Read).unwrap().name, "search");
        assert!(!post.action("update").unwrap().require_atomic);

        let pagination = post.action("read").unwrap().pagination.as_ref().unwrap();
        assert!(pagination.offset && pagination.keyset && !pagination.required);
        assert_eq!(pagination.countable, Countable::Yes);
        assert_eq!(pagination.max_page_size, Some(250));
    }

    #[test]
    fn embedded_resources_have_all_default_actions() {
        let embedded = |name: &str| {
            ResourceDsl::new(format!("ResourceDslTest.{name}").as_str())
                .tap(|dsl| dsl.embedded = true)
                .add(public("street", "string"))
        };
        let address = embedded("Address").add(Action::create("create")).build().unwrap();
        let mut names: Vec<Atom> = address.actions().iter().map(|a| a.name).collect();
        names.sort();
        assert_eq!(names, atoms(&["create", "destroy", "read", "update"]));
        // `default_accept` is `:*` for embedded resources.
        assert_eq!(address.action("create").unwrap().accepted(), atoms(&["street"]));
        assert_eq!(address.action("update").unwrap().accepted(), atoms(&["street"]));

        let bare = embedded("Bare").tap(|dsl| dsl.no_default_actions = true).build().unwrap();
        assert!(bare.actions().is_empty());
    }

    #[test]
    fn default_reads_and_destroys_accept_nothing() {
        assert_invalid(
            posts("DefaultReadAccept").add(DefaultAction::accepting(ActionType::Read, Accept::All)),
            "Do not specify an accept for the default actions of type `:read` and `:destroy`.",
        );
    }

    fn transacting(resource: Resource) -> Vec<Atom> {
        resource.actions().iter().filter(|a| a.is_transactional()).map(|a| a.name).collect()
    }

    #[test]
    fn transactions_depend_on_the_data_layer() {
        let dsl = |name: &str| {
            posts(name)
                .add(DefaultAction::new(ActionType::Read))
                .add(DefaultAction::new(ActionType::Create))
                .add(DefaultAction::new(ActionType::Update))
                .add(DefaultAction::new(ActionType::Destroy))
                .add(Action::create("create_it"))
                .add(Action::update("update_it"))
                .add(Action::destroy("destroy_it"))
                .add(Action::update("update_quickly").tap(|a| a.transaction = Some(false)))
                .add(Action::read("read_it").tap(|a| a.transaction = Some(true)))
                .add(Action::generic("run_it"))
        };
        let post = dsl("Transactions").build().unwrap();
        assert_eq!(
            transacting(post),
            atoms(&[
                "destroy",
                "update",
                "create",
                "create_it",
                "update_it",
                "destroy_it",
                "read_it"
            ])
        );
        let post = dsl("NoTransactions")
            .tap(|dsl| dsl.data_layer = Some(&WITHOUT_TRANSACTIONS))
            .build()
            .unwrap();
        assert_eq!(transacting(post), atoms(&["read_it"]));
    }

    #[test]
    fn accept_is_resolved_and_checked() {
        let dsl = |name: &str| {
            posts(name).add(public("thing", "string")).add(Attribute::new("private", "string"))
        };
        let post = dsl("Accept")
            .tap(|dsl| dsl.default_accept = Some(["private"].into()))
            .add(Action::create("all").tap(|a| {
                a.accept = Some(Accept::All);
                a.arguments.push(Argument::new("foo", "string"));
            }))
            .add(Action::create("default"))
            .add(Action::create("shadowed").tap(|a| {
                a.accept = Some(["thing", "private"].into());
                a.arguments.push(Argument::new("private", "string"));
            }))
            .add(Action::destroy("hard").tap(|a| a.accept = Some(["thing"].into())))
            .add(Action::destroy("soft").tap(|a| a.soft = true))
            .build()
            .unwrap();
        assert_eq!(post.action_inputs("all"), atoms(&["foo", "thing"]));
        assert!(post.is_action_input("all", "foo") && !post.is_action_input("all", "private"));
        assert_eq!(post.action("default").unwrap().accepted(), atoms(&["private"]));
        assert_eq!(post.action("shadowed").unwrap().accepted(), atoms(&["thing"]));
        assert_eq!(post.action("hard").unwrap().accepted(), atoms(&[]));
        assert_eq!(post.action("soft").unwrap().accepted(), atoms(&["private"]));

        let with = |name: &str, f: fn(&mut Action)| dsl(name).add(Action::create("example").tap(f));
        assert_invalid(
            with("AcceptInvalid", |a| a.accept = Some(["invalid"].into())),
            "actions -> example -> accept:\n  Cannot accept [:invalid], because they are not \
             attributes.",
        );
        assert_invalid(
            with("RequireInvalid", |a| a.require_attributes = vec![Atom::new("thing")]),
            "Cannot require [:thing], because they are not accepted.",
        );
    }

    #[test]
    fn the_attributes_to_require() {
        let post = posts("Require")
            .add(Attribute { allow_nil: false, ..public("title", "string") })
            .add(Attribute { allow_nil: false, ..public("body", "string") })
            .add(public("summary", "string"))
            .tap(|dsl| dsl.default_accept = Some(Accept::All))
            .add(Action::create("create"))
            .add(Action::create("strict").tap(|a| {
                a.require_attributes = vec![Atom::new("summary")];
                a.allow_nil_input = vec![Atom::new("title")];
            }))
            .add(Action::create("with_argument").tap(|a| {
                a.arguments.push(Argument::new("title", "string"));
            }))
            .build()
            .unwrap();
        let required = |action: &str| -> Vec<Atom> {
            post.action_attributes_to_require(action).iter().map(|a| a.name).collect()
        };
        assert_eq!(required("create"), atoms(&["title", "body"]));
        assert_eq!(required("strict"), atoms(&["body", "summary"]));
        assert_eq!(required("with_argument"), atoms(&["body"]));
        let all: Vec<Atom> = post.attributes_to_require().iter().map(|a| a.name).collect();
        assert_eq!(all, atoms(&["id", "title", "body"]));
    }

    #[test]
    fn the_attributes_to_select() {
        let post = posts("ActionSelect")
            .add(public("title", "string"))
            .add(Attribute { select_by_default: false, ..public("body", "string") })
            .add(Action::create("simple"))
            .add(Action::create("given").tap(|a| a.action_select = Some(atoms(&["body"]))))
            .add(Action::create("changing").tap(|a| {
                a.steps.push(ActionStep::Change(ChangeDef::new(change_fn(|c, _| c))));
            }))
            .build()
            .unwrap();
        assert_eq!(post.action_select("simple"), Some(&atoms(&["id"])[..]));
        assert_eq!(post.action_select("given"), Some(&atoms(&["body", "id"])[..]));
        assert_eq!(post.action_select("changing"), Some(&atoms(&["id", "title"])[..]));
    }

    #[test]
    fn names_are_unique() {
        assert_invalid(
            posts("SameActions")
                .add(DefaultAction::new(ActionType::Read))
                .add(Action::read("read")),
            "Multiple actions (2) with the name `read` defined",
        );
    }

    #[test]
    fn one_action_per_type_is_primary() {
        let primary = |name: &str| Action::read(name).tap(|a| a.primary = true);
        assert_invalid(
            posts("TwoPrimary").add(primary("one")).add(primary("two")),
            "Multiple actions of type read configured as `primary?: true`, but only one action \
             per type can be the primary",
        );
    }

    #[test]
    fn get_by_adds_arguments_and_a_filter() {
        let by = |field: &str| {
            Action::read("by").tap(|a| {
                a.get_by = atoms(&["id", field]);
                a.filter = Some(expr!(hidden == false));
            })
        };
        let slug = || Attribute { filterable: Filterable::No, ..public("slug", "string") };
        let post = posts("GetBy")
            .add(public("title", "string"))
            .add(Attribute::new("hidden", "boolean"))
            .add(by("title"))
            .build()
            .unwrap();
        let action = post.action("by").unwrap();
        assert!(action.get);
        let arguments: Vec<Atom> = action.arguments.iter().map(|a| a.name).collect();
        assert_eq!(arguments, atoms(&["title", "id"]));
        assert!(!action.argument("id").unwrap().allow_nil);
        assert_eq!(action.argument("id").unwrap().type_, TypeRef::from("uuid"));
        assert_eq!(
            action.filter,
            Some(
                expr!(hidden == false)
                    .and(Expr::field("id").eq(Expr::arg("id")))
                    .and(Expr::field("title").eq(Expr::arg("title")))
            )
        );

        assert_invalid(
            posts("GetByUnfilterable").add(slug()).add(by("slug")),
            "The attribute `:slug` is not filterable, so cannot be used in a `get_by` action",
        );
        assert_invalid(
            posts("GetByMissing").add(by("nope")),
            "`:nope` is not a valid attribute, calculation or aggregate",
        );
    }

    #[test]
    fn pagination_needs_a_kind() {
        let action = Action::read("read").tap(|a| a.pagination = Some(Pagination::default()));
        assert_invalid(posts("NoPagination").add(action), "Must enable `keyset?` or `offset?`");
    }

    #[test]
    fn options_are_validated() {
        let limit = |limit| Pagination { offset: true, default_limit: limit, ..Default::default() };
        assert_invalid(
            posts("ZeroLimit")
                .add(Action::read("read").tap(|a| a.pagination = Some(limit(Some(0))))),
            "invalid value for :default_limit option: expected positive integer, got: 0",
        );
        let on = vec![ActionType::Read];
        assert_invalid(
            posts("ChangeOnRead").add(ChangeDef { on, ..ChangeDef::new(change_fn(|c, _| c)) }),
            "invalid value for :on option: expected one of [:create, :update, :destroy], got: \
             :read",
        );
    }

    #[test]
    fn manual_updates_are_not_atomic() {
        let manual = manual::manual_update_fn(|changeset, _| -> ash::Result<Record> {
            Err(AshError::unknown(format!("{changeset:?}")))
        });
        let post = posts("Manual")
            .add(Action::update("update").tap(|a| a.manual = Some(Manual::Update(manual))))
            .add(Action::update("other"))
            .build()
            .unwrap();
        assert!(!post.action("update").unwrap().require_atomic);
        assert!(post.action("other").unwrap().require_atomic);
    }

    #[test]
    fn pipelines_are_expanded_in_place() {
        let change = || ActionStep::Change(ChangeDef::new(change_fn(|c, _| c)));
        let validation =
            || ActionStep::Validation(ValidationDef::new(validation_fn(|_, _| Ok(()))));
        let preparation = || ActionStep::Preparation(PreparationDef::new(preparation_fn(|q, _| q)));
        let pipe = |names: &[&str]| {
            ActionStep::PipeThrough(PipeThrough {
                names: atoms(names),
                where_: vec![validation_fn(|_, _| Ok(()))],
            })
        };
        let pipeline = || Pipeline {
            name: Atom::new("audit"),
            description: None,
            steps: vec![preparation(), validation(), change()],
        };
        let post = posts("Pipelines")
            .add(pipeline())
            .add(Action::create("create").tap(|a| a.steps = vec![change(), pipe(&["audit"])]))
            .add(Action::read("read").tap(|a| a.steps = vec![pipe(&["audit"]), preparation()]))
            .build()
            .unwrap();
        let create = post.action("create").unwrap();
        assert!(matches!(
            create.steps[..],
            [ActionStep::Change(_), ActionStep::Change(_), ActionStep::Validation(_)]
        ));
        assert_eq!(create.changes().map(|c| c.where_.len()).collect::<Vec<_>>(), [0, 1]);
        let read = post.action("read").unwrap();
        assert!(matches!(
            read.steps[..],
            [ActionStep::Preparation(_), ActionStep::Validation(_), ActionStep::Preparation(_)]
        ));

        assert_invalid(
            posts("NoPipeline")
                .add(Action::create("create").tap(|a| a.steps = vec![pipe(&["nope"])])),
            "Action `create` references pipeline `nope` via `pipe_through`, but no pipeline named \
             `nope` exists.",
        );
        assert_invalid(
            posts("UnsupportedPipeline")
                .add(pipeline())
                .add(Action::generic("run").tap(|a| a.steps = vec![pipe(&["audit"])])),
            "in pipeline `audit` does not support `Ash.ActionInput` (supported: [Ash.Query])",
        );
    }
}

mod identities {
    use super::*;

    #[test]
    fn checks_use_the_domain_of_the_resource() {
        let domain = ash::DomainRef::from("ResourceDslTest.Domain");
        let post = |name: &str| {
            posts(name).add(public("url", "string")).tap(|dsl| dsl.domain = Some(domain))
        };
        let built = post("Identities")
            .add(Identity { eager_check: true, ..Identity::new("eager", &["url"]) })
            .add(Identity { pre_check_with: Some(domain), ..Identity::new("pre", &["url"]) })
            .add(Identity::new("none", &["url"]))
            .build()
            .unwrap();
        let eager = built.identity("eager").unwrap();
        assert!(eager.eager_check && eager.eager_check_with.is_some());
        assert!(!eager.pre_check && eager.pre_check_with.is_none());
        assert!(built.identity("pre").unwrap().pre_check);
        assert!(built.identity("none").unwrap().pre_check_with.is_none());
        assert!(built.dsl.code_interface_domain.is_some());

        let keys: Vec<(UniqueKeyType, Vec<Atom>)> =
            built.unique_keys().iter().map(|k| (k.type_, k.keys.clone())).collect();
        assert_eq!(keys.len(), 4);
        assert_eq!(keys[0], (UniqueKeyType::PrimaryKey, atoms(&["id"])));
        assert_eq!(keys[1], (UniqueKeyType::Identity, atoms(&["url"])));

        let without_domain =
            |name: &str, identity| post(name).tap(|dsl| dsl.domain = None).add(identity);
        let error = assert_invalid(
            without_domain(
                "EagerSite",
                Identity { eager_check: true, ..Identity::new("unique_url", &["url"]) },
            ),
            "Cannot infer eager_check_with, because the domain is not specified on this resource.",
        );
        assert_eq!(path(&error), atoms(&["identities", "unique_url", "eager_check?"]));
        assert_invalid(
            without_domain(
                "PreSite",
                Identity { pre_check: true, ..Identity::new("unique_url", &["url"]) },
            ),
            "Cannot infer pre_check_with, because the domain is not specified on this resource.",
        );
    }
}

mod publications {
    use super::*;
    use ash::notifier::pub_sub::{
        Broker, Payload, PubSubDsl, Publication, PublicationTransform, PublishOn, TopicPart,
    };

    struct NoBroker;
    impl Broker for NoBroker {
        fn broadcast(&self, _: &str, _: &str, _: Payload, _: Option<Atom>) {}
    }
    fn publishing(name: &str, change: impl FnOnce(&mut Publication)) -> ResourceDsl {
        let topic = vec![TopicPart::Text("created".into())];
        let mut publication = Publication::new(PublishOn::Type(ActionType::Create), topic);
        change(&mut publication);
        let expr = expr!(string_length(title));
        posts(name)
            .add(public("title", "string"))
            .add(CalculationDef::new("length", "integer", Expression { expr }))
            .tap(|dsl| {
                let mut pub_sub = PubSubDsl::new(&NoBroker);
                pub_sub.publications.push(publication);
                dsl.pub_sub = Some(pub_sub);
            })
    }

    #[test]
    fn return_what_the_transform_returns() {
        let by_calculation = publishing("PublishCalculation", |publication| {
            publication.transform = Some(PublicationTransform::Calculation(Atom::new("length")));
        });
        let post = by_calculation.build().unwrap();
        let publication = &post.dsl.pub_sub.as_ref().unwrap().publications[0];
        assert_eq!(publication.returns, Some(TypeRef::from("integer")));

        assert_invalid(
            publishing("PublishReturns", |p| p.returns = Some(TypeRef::from("integer"))),
            "A `transform` option is required on publications that specify `returns`",
        );
        let unknown = publishing("PublishUnknown", |publication| {
            publication.transform = Some(PublicationTransform::Calculation(Atom::new("nope")));
        });
        let error = unknown.build().unwrap().verify().unwrap_err().to_string();
        assert!(error.contains("references calculation `nope` as transform"), "{error}");
    }

    #[test]
    fn need_the_notifier() {
        let post = publishing("PublishUnregistered", |_| {}).build().unwrap();
        let warnings = &post.verification().warnings;
        assert!(warnings.iter().any(|w| w.contains("`PubSub` was not found")), "{warnings:?}");
    }
}

mod temporal {
    use super::*;

    fn versioned(name: &str) -> ResourceDsl {
        posts(name).tap(|dsl| {
            dsl.temporal = Some(Temporal {
                attribute: Atom::new("valid_at"),
                recorded_at: Some(Atom::new("recorded_at")),
            });
        })
    }
    fn bounds(lower: bool, upper: bool) -> Keyword {
        kw! {
            inner_type: Value::atom("datetime"),
            lower: kw! { "inclusive?": lower },
            upper: kw! { "inclusive?": upper }
        }
    }
    fn period(constraints: Keyword) -> Attribute {
        Attribute { allow_nil: false, constraints, ..Attribute::new("valid_at", "range") }
    }

    #[test]
    fn the_period_is_added() {
        let post = versioned("Temporal").build().unwrap();
        assert!(post.is_temporal());
        let period = post.temporal_period().unwrap();
        assert_eq!(period.name, "valid_at");
        assert!(period.generated && period.always_select && !period.allow_nil && !period.public);
        let (inner, _) = post.temporal_inner_type().unwrap();
        assert_eq!(inner, TypeRef::from("utc_datetime_usec"));
        let recorded_at = post.attribute("recorded_at").unwrap();
        assert!(!recorded_at.writable && recorded_at.update_default.is_some());
        assert_eq!(post.temporal_recorded_at(), Some(Atom::new("recorded_at")));
    }

    #[test]
    fn a_declared_period_is_kept_and_marked() {
        let post = versioned("OwnPeriod")
            .add(Attribute { public: true, ..period(bounds(true, false)) })
            .build()
            .unwrap();
        let period = post.temporal_period().unwrap();
        assert!(period.generated && period.always_select && period.public);
        let (inner, constraints) = post.temporal_inner_type().unwrap();
        assert_eq!(inner, TypeRef::from("datetime"));
        assert_eq!(constraints.get("precision"), Some(&Value::atom("second")));
    }

    #[test]
    fn a_declared_period_is_checked() {
        let check = |name: &str, attribute: Attribute, expected: &str| {
            assert_invalid(versioned(name).add(attribute), expected);
        };
        check(
            "NotARange",
            Attribute { allow_nil: false, ..Attribute::new("valid_at", "datetime") },
            "to be an `Ash.Type.Range`",
        );
        check(
            "NotOverDatetimes",
            period(bounds(true, false).with("inner_type", Value::atom("date"))),
            "to be a range over datetimes",
        );
        check(
            "NoBounds",
            period(kw! { inner_type: Value::atom("datetime") }),
            "It constrains neither bound",
        );
        check("WrongBounds", period(bounds(false, true)), "Got lower inclusive? false, upper true");
        check(
            "NilPeriod",
            Attribute { allow_nil: true, ..period(bounds(true, false)) },
            "not to be `allow_nil? true`",
        );
    }

    #[test]
    fn the_period_is_not_accepted() {
        assert_invalid(
            versioned("AcceptsPeriod")
                .add(Attribute { public: true, ..period(bounds(true, false)) })
                .add(Action::create("create").tap(|a| a.accept = Some(["valid_at"].into()))),
            "the temporal attribute :valid_at must not be accepted as input (actions: [:create])",
        );
    }

    #[test]
    fn relationships_overlap_in_time() {
        let valid_at = Some(Atom::new("valid_at"));
        let post = versioned("TemporalRelationship")
            .add(Relationship {
                temporal_keys: Some((valid_at, valid_at)),
                ..Relationship::has_many("notes", "Note")
            })
            .add(Relationship {
                temporal_keys: Some((valid_at, None)),
                ..Relationship::has_many("others", "Other")
            })
            .build()
            .unwrap();
        let expected = Expr::call(
            "range_overlaps",
            vec![Expr::parent(Expr::field("valid_at")), Expr::field("valid_at")],
        );
        assert_eq!(post.relationship("notes").unwrap().filter, Some(expected));
        assert_eq!(post.relationship("others").unwrap().filter, None);
    }
}

mod info {
    use super::*;

    fn aggregate(name: &str, kind: AggregateKind, path: &str, field: &str) -> AggregateDef {
        AggregateDef {
            public: true,
            field: Some(Atom::new(field)),
            ..AggregateDef::new(name, kind, AggregateTarget::Relationship(atoms(&[path])))
        }
    }

    fn post_and_comment(name: &str) -> (Resource, Resource) {
        let comment_name = format!("ResourceDslTest.{name}.Comment");
        let post = posts(name)
            .add(public("title", "string"))
            .add(public("metadata", "map"))
            .add(public("authors", "{:array, string}"))
            .add(Attribute::new("points", "integer"))
            .add(Attribute { sortable: false, ..Attribute::new("unsortable", "string") })
            .add(aggregate("count_of_comments", AggregateKind::Count, "comments", "id"))
            .add(aggregate("subjects", AggregateKind::List, "comments", "subject"))
            .add(Relationship {
                public: true,
                ..Relationship::has_many("comments", comment_name.as_str())
            })
            .build()
            .unwrap();
        let formatted = Expression { expr: expr!("Post title: " <> post_title) };
        let comment = ResourceDsl::new(comment_name.as_str())
            .tap(|dsl| dsl.data_layer = Some(&CAPABLE))
            .add(Attribute::uuid_primary_key("id"))
            .add(public("subject", "string"))
            .add(aggregate("post_title", AggregateKind::First, "post", "title"))
            .add(aggregate("post_authors", AggregateKind::First, "post", "authors"))
            .add(CalculationDef {
                public: true,
                ..CalculationDef::new("formatted_post_title", "string", formatted)
            })
            .add(Relationship { public: true, ..Relationship::belongs_to("post", post) })
            .build()
            .unwrap();
        (post, comment)
    }

    #[test]
    fn fields() {
        let (post, _) = post_and_comment("Fields");
        assert!(post.public_field("title").is_some());
        assert!(post.public_field("points").is_none() && post.field("points").is_some());
        let mut names: Vec<Atom> = post.public_fields().iter().map(Field::name).collect();
        names.sort();
        let expected =
            ["authors", "comments", "count_of_comments", "id", "metadata", "subjects", "title"];
        assert_eq!(names, atoms(&expected));
        assert_eq!(post.fields().len(), 9);
        assert!(post.has_field("comments") && !post.has_field("nope"));
    }

    #[test]
    fn sortable_fields() {
        let (post, comment) = post_and_comment("Sortable");
        for (resource, field, expected) in [
            (post, "title", true),
            (post, "points", true),
            (post, "unsortable", false),
            (post, "authors", false),
            (post, "metadata", false),
            (post, "comments", false),
            (post, "nope", false),
            (post, "count_of_comments", true),
            (comment, "post", false),
            (comment, "post_title", true),
            (comment, "post_authors", false),
        ] {
            assert_eq!(resource.sortable(field, false), expected, "{resource:?}.{field}");
        }
        assert!(!post.sortable("points", true));
        assert!(!post.sortable_with("count_of_comments", false, PageType::Keyset));
    }

    #[test]
    fn aggregate_types() {
        let (post, comment) = post_and_comment("AggregateTypes");
        let type_of = |resource: Resource, name: &str| {
            resource.aggregate_type(resource.aggregate(name).unwrap()).unwrap().0
        };
        assert_eq!(type_of(post, "count_of_comments"), TypeRef::from("integer"));
        assert_eq!(type_of(post, "subjects"), TypeRef::array("string"));
        assert_eq!(type_of(comment, "post_title"), TypeRef::from("string"));
        assert_eq!(type_of(comment, "post_authors"), TypeRef::array("string"));
    }

    #[test]
    fn get_by_an_aggregate_takes_the_type_of_the_related_field() {
        let post = posts("GetByAggregate").add(public("title", "string")).build().unwrap();
        let comment = ResourceDsl::new("ResourceDslTest.GetByAggregate.Comment")
            .add(Attribute::uuid_primary_key("id"))
            .add(Relationship::belongs_to("post", post))
            .add(aggregate("post_title", AggregateKind::First, "post", "title"))
            .add(Action::read("by_title").tap(|a| a.get_by = atoms(&["post_title"])))
            .build()
            .unwrap();
        let action = comment.action("by_title").unwrap();
        assert_eq!(action.argument("post_title").unwrap().type_, TypeRef::from("string"));
    }

    #[test]
    fn auto_types_of_calculations() {
        let auto =
            |name: &str, expr: Expr| CalculationDef::new(name, AutoType, Expression { expr });
        let post = posts("AutoTypes")
            .add(public("title", "string"))
            .add(public("score", "integer"))
            .add(auto("same_title", expr!(title)))
            .add(auto("indirect", expr!(same_title)))
            .add(auto("is_good", expr!(score > 10)))
            .build()
            .unwrap();
        let type_of = |name: &str| post.calculation(name).unwrap().type_.clone();
        assert_eq!(type_of("same_title"), TypeRef::from("string"));
        assert_eq!(type_of("indirect"), TypeRef::from("string"));
        assert_eq!(type_of("is_good"), TypeRef::from("boolean"));
        assert!(post.calculations().iter().all(|c| c.type_.name() != "auto"));

        assert_invalid(
            posts("AutoFunction").add(CalculationDef::new(
                "auto",
                AutoType,
                calculation_each(|_, _| Ok(Value::Nil)),
            )),
            "`:auto` type is only supported for expression calculations",
        );
    }

    #[test]
    fn auto_types_can_not_depend_on_themselves() {
        let auto =
            |name: &str, expr: Expr| CalculationDef::new(name, AutoType, Expression { expr });
        let post = posts("AutoCycle").add(auto("a", expr!(b))).add(auto("b", expr!(a))).build();
        let error = post.unwrap().verify().unwrap_err();
        assert!(
            error.to_string().contains("Circular dependency detected between `:auto` calculations"),
            "{error}"
        );
    }

    #[test]
    fn names() {
        let post = ResourceDsl::new("my_app::blog::UserProfile").build().unwrap();
        assert_eq!(post.short_name(), "user_profile");
        assert_eq!(post.trace_name(), "user_profile");
        assert_eq!(Resource::lookup("my_app::blog::UserProfile"), Some(post));
        assert!(Resource::all().contains(&post));
    }

    #[test]
    fn stable_storage() {
        let calculation =
            |name: &str, expr: Expr| CalculationDef::new(name, "string", Expression { expr });
        let post = posts("Stable")
            .add(public("title", "string"))
            .add(calculation("local", expr!(title <> "!")))
            .add(calculation("remote", expr!(author.name)))
            .add(Relationship::belongs_to("author", "Author"))
            .build()
            .unwrap();
        assert!(post.is_stable_storage_field("title"));
        assert!(post.is_stable_storage_field("local"));
        assert!(!post.is_stable_storage_field("remote"));
    }
}

mod extensions {
    use super::*;

    struct Archive;
    impl Transformer for Archive {
        fn transform(&self, dsl: &mut ResourceDsl) -> ash::Result<()> {
            dsl.attributes.push(Attribute {
                default: Some("2020-01-01".into()),
                ..Attribute::new("archived_on", "date")
            });
            for action in &mut dsl.actions {
                action.soft |= action.type_ == ActionType::Destroy;
            }
            dsl.persisted.insert(Atom::new("archived_by"), Value::atom("archived_on"));
            Ok(())
        }
    }
    struct AddOwner;
    impl Transformer for AddOwner {
        fn transform(&self, dsl: &mut ResourceDsl) -> ash::Result<()> {
            dsl.relationships.push(Relationship::belongs_to("owner", "User"));
            Ok(())
        }
        fn early(&self) -> bool {
            true
        }
    }
    struct Archival;
    impl Extension for Archival {
        fn name(&self) -> Atom {
            Atom::new("Archival")
        }
        fn sections(&self) -> Vec<Atom> {
            vec![Atom::new("archive")]
        }
        fn transformers(&self) -> Vec<&'static dyn Transformer> {
            vec![&Archive, &AddOwner]
        }
    }

    #[test]
    fn can_change_the_definition() {
        let post = posts("Extended")
            .tap(|dsl| {
                dsl.extensions.push(&Archival);
                let section = DslSection { options: kw! { "keep?": true }, ..Default::default() };
                dsl.sections.insert(Atom::new("archive"), section);
            })
            .add(DefaultAction::new(ActionType::Destroy))
            .build()
            .unwrap();
        assert!(post.action("destroy").unwrap().soft);
        assert!(post.attribute("owner_id").is_some());
        // Entities that extensions add are completed, too.
        let default = post.attribute("archived_on").unwrap().default.clone().unwrap().resolve();
        assert!(matches!(default, Value::Date(_)));
        assert_eq!(post.section_option("archive", "keep?"), Some(&Value::Bool(true)));
        assert_eq!(post.persisted("archived_by"), Some(&Value::atom("archived_on")));
    }

    #[test]
    fn unknown_sections_are_an_error() {
        let section = |name: &str, section: &str| {
            let section = Atom::new(section);
            posts(name).tap(|dsl| _ = dsl.sections.insert(section, DslSection::default()))
        };
        section("KnownSection", "stub").build().unwrap();
        assert_invalid(section("UnknownSection", "postgres"), "has a section named `postgres`");
    }

    struct Search;
    impl Extension for Search {
        fn name(&self) -> Atom {
            Atom::new("Search")
        }
        fn section_specs(&self) -> Vec<SectionSpec> {
            let option = |name: &str, kind| ConstraintSpec::new(name, kind, "");
            let boost = EntitySpec::new("boost", &["field", "by"])
                .option(option("field", ConstraintKind::Atom).required())
                .option(option("by", ConstraintKind::Integer).default(1));
            let index = EntitySpec::new("index", &["name"])
                .option(option("name", ConstraintKind::Atom).required())
                .option(option("type", ConstraintKind::Type))
                .entity(boost);
            let server = SectionSpec::new("server")
                .option(option("url", ConstraintKind::String).required())
                .option(option("retries", ConstraintKind::Integer).default(3));
            vec![
                SectionSpec::new("search")
                    .option(option("fuzzy?", ConstraintKind::Bool).default(true))
                    .entity(index)
                    .section(server),
            ]
        }
    }
    fn searchable(name: &str, section: Option<DslSection>) -> ResourceDsl {
        posts(name).tap(|dsl| {
            dsl.extensions.push(&Search);
            dsl.sections.extend(section.map(|section| (Atom::new("search"), section)));
        })
    }
    fn index(args: Vec<Value>, options: Keyword) -> DslEntity {
        DslEntity { name: Atom::new("index"), args, options, entities: vec![] }
    }

    #[test]
    fn described_sections_are_completed() {
        // Missing sections have the defaults, and nothing is required.
        let post = searchable("Missing", None).build().unwrap();
        assert_eq!(post.section_option("search", "fuzzy?"), Some(&true.into()));
        let server = post.section("search").unwrap().section("server").unwrap();
        assert_eq!(server.options, kw! { retries: 3 });

        let title = || Value::atom("title");
        let mut second = index(vec![Value::atom("b")], kw! { type: Value::atom("string") });
        // Entities with a single argument look like options.
        second.options.put("boost", title());
        second.entities.push(DslEntity {
            name: Atom::new("boost"),
            args: vec![title(), 2.into()],
            options: kw! {},
            entities: vec![],
        });
        let section = DslSection {
            options: kw! { index: Value::atom("a"), "fuzzy?": false },
            entities: vec![second],
            ..Default::default()
        };
        let post = searchable("Complete", Some(section)).build().unwrap();
        let section = post.section("search").unwrap();
        assert_eq!(section.options, kw! { "fuzzy?": false });
        let [first, second] = &section.entities("index").collect::<Vec<_>>()[..] else { panic!() };
        assert_eq!(first.options, kw! { name: Value::atom("a") });
        assert!(second.args.is_empty());
        assert_eq!(second.option("type"), Some(&Value::Type("string".into())));
        let boosts: Vec<_> = second.entities("boost").map(|b| b.option("by").cloned()).collect();
        assert_eq!(boosts, [Some(1.into()), Some(2.into())]);
        assert_eq!(section.entities("server").count(), 0);
    }

    #[test]
    fn mistakes_in_described_sections() {
        let options = |options| DslSection { options, ..Default::default() };
        let entity = |entity| DslSection { entities: vec![entity], ..Default::default() };
        let nested = |name: &str| DslSection {
            sections: [(Atom::new(name), DslSection::default())].into_iter().collect(),
            ..Default::default()
        };
        let other = DslEntity { name: Atom::new("other"), ..index(vec![], kw! {}) };
        let mut without_field = index(vec![Value::atom("a")], kw! {});
        without_field.entities.push(DslEntity { name: Atom::new("boost"), ..other.clone() });
        let too_many = index(vec![1.into(), 2.into()], kw! {});
        let cases: [(&str, DslSection, &[&str], &str); 8] = [
            ("Option", options(kw! { nope: 1 }), &["search"], "unknown options [:nope]"),
            ("Value", options(kw! { "fuzzy?": 1 }), &["search"], "expected boolean"),
            ("Entity", entity(other), &["search", "other"], "expected one of: `index`"),
            ("Args", entity(too_many), &["search", "index"], "at most 1 arguments, got 2"),
            ("Name", entity(index(vec![], kw! {})), &["search", "index"], "required :name"),
            ("Nested", entity(without_field), &["search", "index", "boost"], "required :field"),
            ("Section", nested("nope"), &["search"], "there is no section named `nope`"),
            ("Required", nested("server"), &["search", "server"], "required :url"),
        ];
        for (name, section, expected, message) in cases {
            let error = assert_invalid(searchable(name, Some(section)), message);
            assert_eq!(path(&error), atoms(expected));
        }
        // Data layers describe their sections, too.
        let ets = posts("EtsOption").tap(|dsl| {
            dsl.data_layer = Some(&ash::data_layer::ets::Ets);
            dsl.sections.insert(Atom::new("ets"), options(kw! { privat: true }));
        });
        assert_invalid(ets, "unknown options [:privat]");
    }
}

#[test]
fn entities_can_be_added_unless_they_exist() {
    let post = posts("AddNew")
        .add_new(public("id", "string"))
        .add_new(public("title", "string"))
        .add_new(public("title", "integer"))
        .timestamps()
        .build()
        .unwrap();
    assert_eq!(post.attribute_names(), atoms(&["id", "title", "inserted_at", "updated_at"]));
    assert_eq!(post.attribute("title").unwrap().type_, TypeRef::from("string"));
}

#[test]
fn inspecting_records() {
    let post = |name: &str| {
        ResourceDsl::new(format!("ResourceDslTest.Inspect.{name}").as_str())
            .add(public("title", "string"))
            .add(Attribute::new("score", "integer"))
            .add(Attribute { sensitive: true, ..public("password", "string") })
            .add(Relationship { public: true, ..Relationship::has_many("comments", "Comment") })
    };
    let inspect = |dsl: ResourceDsl| {
        let record = Record::new(dsl.build().unwrap());
        format!("{:?}", record.with("title", "x").with("password", "secret"))
    };
    assert_eq!(
        inspect(post("Default")),
        "%ResourceDslTest.Inspect.Default{title: \"x\", score: nil, \
         comments: #Ash.NotLoaded<:relationship, field: :comments>}"
    );
    assert_eq!(
        inspect(post("Hidden").tap(|dsl| {
            dsl.inspect_private_fields = false;
            dsl.hide_inspect_fields = atoms(&["comments"]);
        })),
        "%ResourceDslTest.Inspect.Hidden{title: \"x\"}"
    );
    assert_eq!(
        inspect(post("Shown").tap(|dsl| {
            dsl.show_inspect_fields = Some(atoms(&["score", "password"]));
        })),
        "%ResourceDslTest.Inspect.Shown{score: nil}"
    );
}

#[test]
fn definitions_can_be_shared_as_values() {
    let post = posts("Value").build().unwrap();
    assert_eq!(list![post], list![Resource::lookup("ResourceDslTest.Value.Post").unwrap()]);
}

mod actions_on_definitions {
    use ash::data_layer::ets::Ets;
    use ash::prelude::*;

    domain! {
        Shop;
        resources { allow_unregistered? true }
    }
    resource! {
        Temperature, domain: Shop, data_layer: Ets;
        resource { require_primary_key? false }
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*]
        }
        attributes { attribute :temperature, :float, public?: true }
        relationships { belongs_to :location, Location, public?: true }
    }
    resource! {
        Location, domain: Shop, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
    }
    resource! {
        TimeMachine, domain: Shop, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :year, :integer, public?: true
        }
        relationships {
            has_one :next_machine, TimeMachine {
                no_attributes? true
                filter expr(year > parent(year) and id != parent(id))
                sort [year: :asc]
                public? true
            }
        }
    }

    #[test]
    fn records_without_a_primary_key() {
        let location = ash::create_input(Location, map! { name: "here" }, ()).unwrap();
        let params = map! { temperature: 1.5, location_id: location["id"].clone() };
        let expected = ash::create_input(Temperature, params, ()).unwrap();
        let actual = ash::read(Temperature, ()).unwrap();
        assert_eq!(actual.len(), 1);
        assert_eq!(actual[0]["temperature"], expected["temperature"]);
        assert_eq!(actual[0]["location_id"], location["id"]);
    }

    #[test]
    fn relationships_without_attributes() {
        let create = |name: &str, year: i64| {
            ash::create_input(TimeMachine, map! { name: name, year: year }, ()).unwrap()
        };
        let delorean = create("Delorean DMC-12", 1985);
        create("Hot Tub", 2010);
        create("San Dimas Phone Booth", 1988);
        let delorean = ash::load(delorean, "next_machine", ()).unwrap();
        assert_eq!(
            delorean.related("next_machine").unwrap()["name"],
            Value::from("San Dimas Phone Booth")
        );
    }
}
