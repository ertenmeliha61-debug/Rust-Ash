//! Tests for parsing filters, resolving names in expressions, and reasoning about filters.

use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::expr::{BoolOp, Operator, Ref, RefField};
use ash::filter::{self, HydrateContext, InputName, fetch_simple_equality_predicate, hydrate_refs};
use ash::prelude::*;
use ash::resource::{
    AggregateDef, AggregateKind, AggregateTarget, Argument, Attribute, CalculationDef, Filterable,
    Identity, Relationship, ResourceDsl,
};
use std::sync::{Arc, LazyLock};

/// Supports every kind of filter, but stores nothing.
struct Anything;
impl DataLayer for Anything {
    fn name(&self) -> Atom {
        atom!("Filter.Anything")
    }
    fn can(&self, _resource: Resource, _feature: Feature<'_>) -> bool {
        true
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}
/// Can not join resources.
struct NoJoin;
impl DataLayer for NoJoin {
    fn name(&self) -> Atom {
        atom!("Filter.NoJoin")
    }
    fn can(&self, _resource: Resource, feature: Feature<'_>) -> bool {
        !matches!(feature, Feature::Join(_))
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}

fn define(name: &str) -> ResourceDsl {
    ResourceDsl::new(name)
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Attribute::uuid_primary_key("id"))
        .add(Action::read("read").tap(|action| action.primary = true))
}
fn public(name: &str, type_: &str) -> Attribute {
    Attribute { public: true, ..Attribute::new(name, type_) }
}
fn public_relationship(relationship: Relationship) -> Relationship {
    Relationship { public: true, ..relationship }
}

static USER: LazyLock<Resource> = LazyLock::new(|| {
    define("Filter.User")
        .add(public("name", "string"))
        .add(public("special", "boolean"))
        .add(Attribute { public: true, ..Attribute::new("roles", TypeRef::array("atom")) })
        .add(Attribute { sensitive: true, ..public("secret", "string") })
        .add(public_relationship(Relationship {
            destination_attribute: Some(atom!("author1_id")),
            ..Relationship::has_many("posts", "Filter.Post")
        }))
        .add(public_relationship(Relationship::has_one("profile", "Filter.Profile")))
        .add(AggregateDef {
            public: true,
            ..AggregateDef::new(
                "count_of_posts",
                AggregateKind::Count,
                AggregateTarget::Relationship(vec![atom!("posts")]),
            )
        })
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new("has_friend", "boolean", expr!(true))
        })
        .add(CalculationDef {
            arguments: vec![Argument { allow_nil: false, ..Argument::new("text", "string") }],
            ..CalculationDef::new("name_plus_text", "string", expr!(name <> ^arg(:text)))
        })
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new("shout", "string", expr!(name <> "!"))
        })
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new("loud_and_counted", "string", expr!(shout <> count_of_posts))
        })
        .build()
        .unwrap()
});
static PROFILE: LazyLock<Resource> = LazyLock::new(|| {
    define("Filter.Profile")
        .add(public("bio", "string"))
        .add(Attribute::new("private", "string"))
        .add(public("extra", "map"))
        .add(public_relationship(Relationship::belongs_to("user", "Filter.User")))
        .build()
        .unwrap()
});
static POST_LINK: LazyLock<Resource> = LazyLock::new(|| {
    ResourceDsl::new("Filter.PostLink")
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Relationship {
            primary_key: true,
            allow_nil: false,
            ..public_relationship(Relationship::belongs_to("source_post", "Filter.Post"))
        })
        .add(Relationship {
            primary_key: true,
            allow_nil: false,
            ..public_relationship(Relationship::belongs_to("destination_post", "Filter.Post"))
        })
        .build()
        .unwrap()
});
static POST: LazyLock<Resource> = LazyLock::new(|| {
    let author = |name: &str, attribute: &str| Relationship {
        source_attribute: Some(Atom::new(attribute)),
        ..public_relationship(Relationship::belongs_to(name, "Filter.User"))
    };
    define("Filter.Post")
        .add(public("title", "string"))
        .add(public("contents", "string"))
        .add(public("points", "integer"))
        .add(public("score", "float"))
        .add(public("post_date", "date"))
        .add(public("approved_at", "utc_datetime"))
        .add(public("category", "ci_string"))
        .add(Attribute { filterable: Filterable::No, ..public("unfilterable", "string") })
        .add(Attribute { filterable: Filterable::SimpleEquality, ..public("simple", "string") })
        .add(public("org", "string"))
        .add(public("slug", "string"))
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new("lucky_numbers", TypeRef::array("integer"), expr!([7, 13]))
        })
        .add(author("author1", "author1_id"))
        .add(author("author2", "author2_id"))
        .add(Relationship {
            destination_attribute: Some(atom!("source_post_id")),
            ..public_relationship(Relationship::has_many("source_post_links", "Filter.PostLink"))
        })
        .add(public_relationship(Relationship {
            through_path: Some(vec![atom!("source_post_links"), atom!("destination_post")]),
            destination: None,
            ..Relationship::has_many("same_related_posts", "Filter.Post")
        }))
        .add(public_relationship(Relationship {
            through: Some("Filter.PostLink".into()),
            source_attribute_on_join_resource: Some(atom!("source_post_id")),
            destination_attribute_on_join_resource: Some(atom!("destination_post_id")),
            ..Relationship::many_to_many("related_posts", "Filter.Post")
        }))
        .add(Identity::new("org_slug", &["org", "slug"]))
        .build()
        .unwrap()
});

/// Defines all resources, since they refer to each other by name.
fn post() -> Resource {
    LazyLock::force(&USER);
    LazyLock::force(&PROFILE);
    LazyLock::force(&POST_LINK);
    *POST
}
fn user() -> Resource {
    post();
    *USER
}
fn profile() -> Resource {
    post();
    *PROFILE
}
fn parse(filter: impl Into<filter::FilterInput>) -> Filter {
    match Filter::parse(post(), filter) {
        Ok(filter) => filter,
        Err(error) => panic!("{error:?}: {error}"),
    }
}
fn show(filter: impl Into<filter::FilterInput>) -> String {
    let filter = format!("{:?}", parse(filter));
    filter.strip_prefix("#Ash.Filter<").and_then(|f| f.strip_suffix('>')).unwrap().to_owned()
}
fn error(resource: Resource, filter: impl Into<filter::FilterInput>) -> AshError {
    Filter::parse(resource, filter).expect_err("the filter should be invalid")
}
fn string_keys(json: serde_json::Value) -> Map {
    match Value::from(json) {
        Value::Map(map) => (*map).clone(),
        other => panic!("not a map: {other:?}"),
    }
}
fn input(resource: Resource, json: serde_json::Value) -> Result<String, AshError> {
    let filter = Filter::parse_input(resource, string_keys(json))?;
    Ok(format!("{:?}", filter.expression.unwrap()))
}

mod statements {
    use super::*;

    #[test]
    fn maps_keywords_and_expressions_mean_the_same() {
        let expected = r#"title == "a""#;
        assert_eq!(show(expr!(title == "a")), expected);
        assert_eq!(show(map! { title: "a" }), expected);
        assert_eq!(show(kw! { title: "a" }), expected);
        assert_eq!(show(map! { title: map! { eq: "a" } }), expected);
        assert_eq!(show(map! { ("title"): map! { ("eq"): "a" } }), expected);
        assert_eq!(show(kw! { title: kw! { equals: "a" } }), expected);
    }
    #[test]
    fn nothing_matches_everything() {
        assert!(Filter::parse(post(), Expr::Value(Value::Nil)).unwrap().is_empty());
        assert_eq!(show(map! {}), "true");
        assert_eq!(show(expr!(false)), "false");
    }
    #[test]
    fn predicates_are_combined_with_and() {
        assert_eq!(
            show(kw! { points: kw! { greater_than: 1, lt: 3 }, title: "a" }),
            r#"points > 1 and points < 3 and title == "a""#
        );
    }
    #[test]
    fn boolean_operators() {
        assert_eq!(
            show(kw! { or: [kw! { title: "a" }, kw! { title: "b", points: 1 }] }),
            r#"(title == "b" and points == 1) or title == "a""#
        );
        assert_eq!(show(kw! { not: kw! { title: "a" } }), r#"not (title == "a")"#);
        assert_eq!(show(kw! { title: kw! { not: "a" } }), r#"not (title == "a")"#);
        assert_eq!(
            show(kw! { and: [map! { title: "a" }, map! { points: 1 }] }),
            r#"title == "a" and points == 1"#
        );
    }
    #[test]
    fn entries_of_a_keyword_are_alternatives_for_or() {
        assert_eq!(
            show(kw! { or: kw! { title: "a", points: 1 } }),
            r#"title == "a" or points == 1"#
        );
    }
    #[test]
    fn indexed_maps_are_lists() {
        assert_eq!(
            input(
                post(),
                serde_json::json!({
                    "or": {"10": {"title": "c"}, "2": {"title": "b"}, "0": {"title": "a"}}
                })
            )
            .unwrap(),
            r#"title == "a" or title == "b" or title == "c""#
        );
    }
    #[test]
    fn empty_lists_of_statements_are_an_error() {
        let error = error(post(), kw! { or: Value::list(Vec::<Value>::new()) });
        assert_eq!(error.kind(), ErrorKind::InvalidFilterValue);
        assert_eq!(error.get_message(), Some("expected a non-empty list or map"));
    }
    #[test]
    fn is_nil_as_a_key() {
        assert_eq!(show(kw! { is_nil: atom!("title") }), "is_nil(title)");
        assert_eq!(show(kw! { title: kw! { is_nil: true } }), "is_nil(title)");
    }
    #[test]
    fn functions_as_predicates() {
        assert_eq!(show(kw! { title: kw! { contains: "x" } }), r#"contains(title, "x")"#);
        assert_eq!(
            show(kw! { contains: Value::tuple([Value::from(expr!(title)), "x".into()]) }),
            r#"contains(title, "x")"#
        );
    }
    #[test]
    fn tuples_are_predicates() {
        let id = "00000000-0000-0000-0000-000000000001";
        assert_eq!(
            show(kw! { id: Value::tuple([Value::atom("in"), Value::list([id])]) }),
            format!("id in [{id:?}]")
        );
    }
    #[test]
    fn related_fields() {
        assert_eq!(
            show(kw! { author1: kw! { name: "x", profile: kw! { bio: "y" } } }),
            r#"author1.name == "x" and author1.profile.bio == "y""#
        );
        assert_eq!(
            show(expr!(author1.name == "x" and related_posts.title == "y")),
            r#"author1.name == "x" and related_posts.title == "y""#
        );
    }
    #[test]
    fn expressions_below_a_relationship_are_about_the_related_record() {
        assert_eq!(
            show(kw! { author1: expr!(contains(name, "x") or name == profile.bio) }),
            r#"contains(author1.name, "x") or author1.name == author1.profile.bio"#
        );
        assert_eq!(
            show(kw! { author1: kw! { name: kw! { eq: expr!(profile.bio) } } }),
            "author1.name == author1.profile.bio"
        );
        assert_eq!(
            show(kw! { author1: expr!(exists(posts, title == "x")) }),
            r#"author1.exists(posts, title == "x")"#
        );
    }
    #[test]
    fn values_for_relationships_are_compared_with_the_primary_key() {
        let id = "00000000-0000-0000-0000-000000000001";
        assert_eq!(show(kw! { author1: id }), format!("author1.id == {id:?}"));
        assert_eq!(show(expr!(author1 == ^id)), format!("author1.id == {id:?}"));
        assert_eq!(show(kw! { related_posts: id }), format!("related_posts.id == {id:?}"));
        assert_eq!(show(kw! { author1: kw! { in: [id] } }), format!("author1.id in [{id:?}]"));
        let error = error(post(), kw! { author1: "x" });
        assert_eq!(error.kind(), ErrorKind::InvalidFilterValue);
        assert_eq!(
            error.get_message(),
            Some("a single value must be castable to the primary key of the resource: Filter.User")
        );
    }
    #[test]
    fn predicates_and_fields_mix_below_to_one_relationships() {
        let id = "00000000-0000-0000-0000-000000000001";
        assert_eq!(
            show(kw! { author1: kw! { eq: id, has_friend: true } }),
            format!("author1.id == {id:?} and author1.has_friend == true")
        );
        assert_eq!(
            show(kw! { author1: kw! { count_of_posts: 0 } }),
            "author1.#count<posts from #Ash.Query<resource: Filter.Post>> == 0"
        );
        assert_eq!(
            show(kw! { author1: kw! { or: [kw! { name: "x" }, kw! { eq: id }] } }),
            format!(r#"author1.name == "x" or author1.id == {id:?}"#)
        );
        assert_eq!(
            show(kw! { author1: kw! { not: kw! { eq: id } } }),
            format!("not (author1.id == {id:?})")
        );
        // What is no id is compared as it is
        assert_eq!(
            show(kw! { author1: kw! { eq: 1, has_friend: true } }),
            "author1.id == 1 and author1.has_friend == true"
        );
        assert_eq!(
            show(kw! { author1: kw! { profile: id } }),
            format!("author1.profile.id == {id:?}")
        );
    }
    #[test]
    fn through_relationships_are_followed() {
        assert_eq!(
            show(kw! { same_related_posts: kw! { title: "x" } }),
            r#"source_post_links.destination_post.title == "x""#
        );
    }
    #[test]
    fn calculations_with_arguments() {
        let parse = |statement: Map| {
            let filter = Filter::parse(user(), map! { name_plus_text: statement }).unwrap();
            format!("{:?}", filter.expression.unwrap())
        };
        let expected = parse(map! { input: map! { text: "x" }, eq: "ax" });
        assert!(
            expected.contains(r#"text: "x""#) && expected.ends_with(r#"== "ax""#),
            "{expected}"
        );
        assert_eq!(parse(map! { ("input"): map! { ("text"): "x" }, ("eq"): "ax" }), expected);
        let filter = Filter::parse(user(), expr!(name_plus_text(text: "x") == "ax")).unwrap();
        assert_eq!(format!("{:?}", filter.expression.unwrap()), expected);

        let error = error(user(), map! { name_plus_text: map! { eq: "x" } });
        assert_eq!(error.kind(), ErrorKind::InvalidCalculationArgument);
    }
    #[test]
    fn records_stand_for_their_primary_key() {
        let id = "00000000-0000-0000-0000-000000000001";
        let record = Record::new(user()).with("id", id);
        assert_eq!(show(kw! { author1: &record }), format!("author1.id == {id:?}"));
    }
    #[test]
    fn filters_can_be_nested() {
        let author = Filter::parse(user(), expr!(name == "x")).unwrap();
        let filter = post();
        let filter = Filter::parse(
            filter,
            filter::FilterInput::List(vec![
                author.move_to_relationship_path(&[atom!("author1")]).into(),
                map! { points: 1 }.into(),
            ]),
        )
        .unwrap();
        assert_eq!(format!("{filter:?}"), r#"#Ash.Filter<author1.name == "x" and points == 1>"#);
    }
}

mod errors {
    use super::*;

    #[test]
    fn unknown_fields() {
        let error = error(post(), kw! { flarb: 1 });
        assert_eq!(error.kind(), ErrorKind::NoSuchField);
        assert_eq!(error.message_text(), "No such field flarb for resource Filter.Post");
        assert!(Filter::parse(post(), expr!(flarb == 1)).is_err());
    }
    #[test]
    fn unknown_predicates() {
        let error = error(post(), kw! { title: kw! { flarb: 1 } });
        assert_eq!(error.kind(), ErrorKind::NoSuchFilterPredicate);
        assert_eq!(error.message_text(), "No such filter predicate for Filter.Post: :flarb");
    }
    #[test]
    fn unknown_functions() {
        let unknown = error(post(), expr!(not_a_function(title) == "x"));
        assert_eq!(
            unknown.message_text(),
            "No such function not_a_function for resource Filter.Post"
        );
        let calculation = error(user(), expr!(name_plus_text("text") == "foobar"));
        assert!(calculation.message_text().contains("calculation with the same name"));
    }
    #[test]
    fn values_that_can_not_be_cast() {
        assert_eq!(
            error(post(), kw! { points: kw! { in: ["not a number"] } }).kind(),
            ErrorKind::InvalidFilterValue
        );
        assert_eq!(
            error(post(), expr!(^"not a number" in lucky_numbers)).kind(),
            ErrorKind::InvalidFilterValue
        );
        assert_eq!(
            error(post(), kw! { title: kw! { in: "x" } }).kind(),
            ErrorKind::InvalidFilterValue
        );
    }
    #[test]
    fn unfilterable_fields() {
        let unfilterable = error(post(), kw! { unfilterable: "x" });
        assert_eq!(unfilterable.message_text(), "unfilterable cannot be referenced in filters");
        parse(kw! { simple: "x" });
        parse(expr!(simple == "x" and title == "y"));
        for filter in
            [expr!(simple != "x"), expr!(simple == "x" or title == "y"), expr!(not simple == "x")]
        {
            let error = error(post(), filter);
            assert!(error.has_kind(ErrorKind::InvalidFilterReference));
            assert!(
                error
                    .to_string()
                    .contains("simple cannot be referenced in filters, except by simple equality")
            );
        }
        // Different refs to the field have to be equal to different things.
        assert!(
            Filter::parse(post(), expr!(simple == "x" and related_posts.simple == "y")).is_err()
        );
    }
    #[test]
    fn invalid_statements() {
        let error = error(user(), kw! { posts: ["x"] });
        assert_eq!(error.kind(), ErrorKind::InvalidFilterValue);
        assert_eq!(error.get("value"), Some(&"x".into()));
    }
}

mod untrusted_input {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_public_fields() {
        assert_eq!(input(profile(), json!({"bio": "foo"})).unwrap(), r#"bio == "foo""#);
        let error = input(profile(), json!({"private": "x"})).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoSuchField);
        assert_eq!(error.get("field"), Some(&"private".into()));
        assert!(Filter::parse_input(profile(), expr!(private == "x")).is_err());
        assert!(Filter::parse(profile(), kw! { private: "x" }).is_ok());
    }
    #[test]
    fn names_are_not_interned() {
        let name = "a_field_that_nobody_ever_defined";
        let error = input(profile(), json!({name: 1})).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoSuchField);
        input(profile(), json!({"bio": {name: 1}})).unwrap_err();
        assert!(Atom::existing(name).is_none());
    }
    #[test]
    fn refs_are_marked_as_input() {
        let filter = Filter::parse_input(profile(), expr!(user.name == bio)).unwrap();
        let refs = filter::list_refs(&filter.expression.unwrap(), false, false);
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().all(|r| r.input));
        let filter = Filter::parse(profile(), expr!(user.name == bio)).unwrap();
        assert!(
            filter::list_refs(&filter.expression.unwrap(), false, false).iter().all(|r| !r.input)
        );
    }
    #[test]
    fn private_functions_are_rejected() {
        for name in ["lazy", "error", "fragment"] {
            assert!(
                Filter::parse_input(
                    profile(),
                    kw! { name: 1 }
                        .into_iter()
                        .map(|(_, _)| (Atom::new(name), Value::tuple(["x"])))
                        .collect::<Keyword>()
                )
                .is_err(),
                "{name}"
            );
        }
    }
    #[test]
    fn nested_predicates() {
        assert_eq!(
            input(post(), json!({"author1": {"name": {"contains": "a"}}})).unwrap(),
            r#"contains(author1.name, "a")"#
        );
        assert_eq!(
            input(post(), json!({"author1": [{"name": {"contains": "a"}}, {"special": true}]}))
                .unwrap(),
            r#"contains(author1.name, "a") and author1.special == true"#
        );
        let error =
            input(post(), json!({"author1": {"name": {"contains": "a", "special": {"eq": true}}}}))
                .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoSuchFilterPredicate);
        assert_eq!(error.get("key"), Some(&"special".into()));
        assert_eq!(error.get("resource"), Some(&user().into()));
        for predicate in [json!({"in": "x"}), json!({"is_nil": "yes"})] {
            let error = input(post(), json!({"author1": {"name": predicate}})).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidFilterValue);
        }
    }
    #[test]
    fn lists_below_relationships_have_the_same_errors() {
        let to_one = input(post(), json!({"author1": ["x"]})).unwrap_err();
        let to_many = input(user(), json!({"posts": ["x"]})).unwrap_err();
        assert_eq!(to_one.kind(), ErrorKind::InvalidFilterValue);
        assert_eq!(to_one.get("value"), to_many.get("value"));
    }
    #[test]
    fn at_path() {
        let extra = |json| input(profile(), json!({"extra": json})).unwrap();
        assert_eq!(extra(json!({"at_path": ["a"], "eq": 1})), r#"extra["a"] == 1"#);
        assert_eq!(
            extra(json!({"at_path": ["a", 0], "in": [1], "is_nil": false})),
            r#"extra["a"][0] in [1] and not is_nil(extra["a"][0])"#
        );
        assert_eq!(
            extra(json!({"at_path": ["a"], "not": {"at_path": ["b"], "eq": 1}})),
            r#"not (extra["a"]["b"] == 1)"#
        );
        assert_eq!(extra(json!({"at_path": ["a"], "not": 1})), r#"not (extra["a"] == 1)"#);
    }
    #[test]
    fn private_keys_can_not_be_reached_with_at_path() {
        let embedded = |name: &str| ResourceDsl::new(name).tap(|dsl| dsl.embedded = true);
        let address = embedded("Filter.Address")
            .add(public("city", "string"))
            .add(Attribute::new("door_code", "string"))
            .build()
            .unwrap();
        let details = embedded("Filter.Details")
            .add(public("bio", "string"))
            .add(Attribute::new("ssn", "string"))
            .add(Attribute { public: true, ..Attribute::new("address", TypeRef::from(address)) })
            .add(Attribute::new("secret_address", TypeRef::from(address)))
            .build()
            .unwrap();
        let details_type = TypeRef::from(details);
        let field = |type_: TypeRef| kw! { type: type_ };
        let person = define("Filter.Person")
            .add(Attribute { public: true, ..Attribute::new("profile", &details_type) })
            .add(Attribute {
                public: true,
                ..Attribute::new("profiles", TypeRef::array(&details_type))
            })
            .add(Attribute {
                constraints: kw! { types: kw! {
                    profile: field(details_type.clone()), text: field("string".into())
                } },
                ..public("anything", "union")
            })
            .add(Attribute {
                constraints: kw! { fields: kw! { theme: field("string".into()) } },
                ..public("settings", "map")
            })
            .add(public("extra", "map"))
            .build()
            .unwrap();
        for (statement, private) in [
            (json!({"profile": {"at_path": ["ssn"], "eq": "1"}}), "ssn"),
            (json!({"profile": {"at_path": ["ssn"], "not": {"eq": "1"}}}), "ssn"),
            (json!({"profile": {"not": {"at_path": ["ssn"], "eq": "1"}}}), "ssn"),
            (json!({"profile": {"at_path": ["address", "door_code"], "eq": "1"}}), "door_code"),
            (
                json!({"profile": {
                    "at_path": ["address"], "not": {"at_path": ["door_code"], "eq": "1"}
                }}),
                "door_code",
            ),
            (
                json!({"profile": {"at_path": ["secret_address", "city"], "eq": "1"}}),
                "secret_address",
            ),
            (json!({"profile": {"at_path": ["__meta__"], "is_nil": false}}), "__meta__"),
            (json!({"profiles": {"at_path": [0, "ssn"], "eq": "1"}}), "ssn"),
            (json!({"anything": {"at_path": ["ssn"], "eq": "1"}}), "ssn"),
        ] {
            let error = input(person, statement.clone()).expect_err(&statement.to_string());
            assert_eq!(error.kind(), ErrorKind::NoSuchField, "{statement}");
            assert_eq!(error.get("field"), Some(&private.into()), "{statement}");
        }
        for expr in [
            expr!(get_path(profile, [:ssn]) == "1"),
            expr!(profile[:ssn] == "1"),
            expr!(profile[:address][:door_code] == "1"),
        ] {
            let error = Filter::parse_input(person, expr.clone()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NoSuchField, "{expr:?}");
            assert!(Filter::parse(person, expr).is_ok());
        }
        for statement in [
            json!({"profile": {"at_path": ["bio"], "eq": "x"}}),
            json!({"profile": {"at_path": ["address", "city"], "eq": "x"}}),
            json!({"settings": {"at_path": ["theme"], "eq": "x"}}),
            json!({"extra": {"at_path": ["whatever"], "eq": "x"}}),
        ] {
            input(person, statement).unwrap();
        }
    }
    #[test]
    fn names_can_be_translated() {
        let transform = Arc::new(|_: Resource, name: InputName<'_>| match name {
            InputName::Field("postDate") => Some(atom!("post_date")),
            InputName::Field("authorOne") => Some(atom!("author1")),
            _ => None,
        });
        let statement = string_keys(
            json!({"postDate": {"lt": "2020-01-01"}, "authorOne": {"name": "x"}, "title": "y"}),
        );
        let filter = Filter::parse_input_with(post(), statement, transform).unwrap();
        assert_eq!(
            format!("{:?}", filter.expression.unwrap()),
            r#"author1.name == "x" and post_date < ~D[2020-01-01] and title == "y""#
        );
    }
}

mod names {
    use super::*;

    fn hydrate(resource: Resource, expr: Expr) -> Result<Expr, AshError> {
        hydrate_refs(&expr, &HydrateContext::new(resource))
    }
    fn reference(expr: &Expr) -> &Ref {
        match expr {
            Expr::Ref(reference) => reference,
            other => panic!("not a ref: {other:?}"),
        }
    }

    #[test]
    fn refs_point_at_definitions() {
        let title = hydrate(post(), expr!(title)).unwrap();
        assert!(matches!(&reference(&title).field, RefField::Attribute(a) if a.name == "title"));
        assert_eq!(reference(&title).resource, Some(post()));

        let count = hydrate(post(), expr!(author1.count_of_posts)).unwrap();
        assert!(matches!(&reference(&count).field, RefField::Aggregate(_)));
        assert_eq!(reference(&count).resource, Some(user()));

        let calculation = hydrate(user(), expr!(shout)).unwrap();
        let RefField::Calculation(calculation) = &reference(&calculation).field else {
            panic!("not a calculation");
        };
        assert_eq!(calculation.load, Some(atom!("shout")));
        assert_eq!(calculation.calc_name, Some(atom!("shout")));

        let author = hydrate(post(), expr!(author1)).unwrap();
        assert_eq!(reference(&author).relationship_path, vec![atom!("author1")]);
        assert_eq!(reference(&author).name(), "id");
    }
    #[test]
    fn templates_for_refs() {
        let path = atom!("author1");
        assert_eq!(
            hydrate(post(), expr!(^ref([path], :name) == ^ref(:title))).unwrap(),
            hydrate(post(), expr!(author1.name == title)).unwrap()
        );
    }
    #[test]
    fn invalid_references() {
        let error = hydrate(post(), expr!(nope)).unwrap_err();
        assert_eq!(error.message_text(), "Invalid reference nope");
        assert!(hydrate(post(), expr!(nope.name)).is_err());
    }
    #[test]
    fn operators_cast_to_the_type_of_the_other_side() {
        let right = |expr: Expr| match hydrate(post(), expr).unwrap() {
            Expr::Op(op) => op.right.clone(),
            other => panic!("not an operator: {other:?}"),
        };
        assert_eq!(right(expr!(points != "5")), 5.into());
        assert_eq!(right(expr!(points == "5")), 5.into());
        let date = chrono::NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
        assert_eq!(right(expr!(post_date == "2020-01-01")), date.into());
        // What can not be cast is compared as it is
        assert_eq!(right(expr!(points == "x")), "x".into());
        assert_eq!(right(expr!(points in ["2", 1, 2])), Expr::from([1, 2]));
        assert_eq!(
            right(expr!(post_date > "2020-01-01")),
            Expr::from(chrono::NaiveDate::from_ymd_opt(2020, 1, 1).unwrap())
        );
        let left = |expr: Expr| match hydrate(post(), expr).unwrap() {
            Expr::Op(op) => op.left.clone(),
            other => panic!("not an operator: {other:?}"),
        };
        assert_eq!(left(expr!(^"5" < points)), 5.into());
        assert_eq!(left(expr!(^"7" in lucky_numbers)), 7.into());
    }
    #[test]
    fn constant_expressions_are_evaluated() {
        assert_eq!(hydrate(post(), expr!(1 + 1 == 2)).unwrap(), true.into());
        assert_eq!(hydrate(post(), expr!(1 == 2 and title == "x")).unwrap(), false.into());
        assert_eq!(
            hydrate(post(), expr!(if 1 == 1 { title } else { contents })).unwrap(),
            hydrate(post(), expr!(title)).unwrap()
        );
        assert_eq!(hydrate(post(), expr!([1, 1 + 1])).unwrap(), Expr::from([1, 2]));
    }
    #[test]
    fn untaken_branches_are_not_resolved() {
        assert_eq!(
            hydrate(post(), expr!(if ^Value::Nil { id in ^Value::from(1) } else { true })).unwrap(),
            true.into()
        );
    }
    #[test]
    fn exists() {
        let resolved = hydrate(user(), expr!(exists(posts, title == "bar"))).unwrap();
        let Expr::Exists(exists) = &resolved else { panic!("not an exists") };
        assert_eq!(exists.path, vec![atom!("posts")]);
        assert!(exists.expr != expr!(title == "bar"));

        let through = hydrate(post(), expr!(exists(same_related_posts, title == "x"))).unwrap();
        assert_eq!(
            format!("{through:?}"),
            r#"exists(source_post_links.destination_post, title == "x")"#
        );
    }
    #[test]
    fn exists_errors() {
        let syntax = hydrate(user(), Expr::exists(&["posts", "=="], true)).unwrap_err();
        let message = syntax.message_text();
        assert!(message.contains("Invalid `exists/2` expression on Filter.User"));
        assert!(message.contains(r#"exists(foo.bar == "bar")"#));
        assert!(message.contains(r#"exists(foo, bar == "bar")"#));

        let unknown = hydrate(user(), expr!(exists(postz, true))).unwrap_err().message_text();
        assert!(unknown.contains("Could not find a related resource at path [:postz]"));
        assert!(unknown.contains("Ensure the relationship name is spelled correctly"));
        let nested = hydrate(user(), expr!(exists(posts.comentz, true))).unwrap_err();
        assert!(
            nested
                .message_text()
                .contains("Could not find a related resource at path [:posts, :comentz]")
        );
    }
    #[test]
    fn parents() {
        let expr = expr!(exists(posts, title == parent(name)));
        let Expr::Exists(exists) = hydrate(user(), expr).unwrap() else { panic!() };
        let Expr::Op(op) = &exists.expr else { panic!() };
        let Expr::Parent(parent) = &op.right else { panic!("{:?}", op.right) };
        assert_eq!(reference(parent).resource, Some(user()));

        // Without a parent the name is resolved later.
        let expr = hydrate(post(), expr!(title == parent(name))).unwrap();
        assert!(filter::has_parent_expr(&expr));
        let context = HydrateContext::new(post()).with_parent_stack(vec![user()]);
        let Expr::Op(op) = hydrate_refs(&expr, &context).unwrap() else { panic!() };
        let Expr::Parent(parent) = &op.right else { panic!() };
        assert_eq!(reference(parent).resource, Some(user()));
    }
    #[test]
    fn has_parent_expr() {
        let has_parent = |expr: Expr| filter::has_parent_expr(&expr);
        assert!(has_parent(expr!(title == parent(name))));
        assert!(!has_parent(expr!(exists(posts, title == parent(name)))));
        assert!(has_parent(expr!(exists(posts, title == parent(parent(name))))));
        assert!(!has_parent(expr!(title == "x")));
    }
    #[test]
    fn inline_aggregates() {
        let expr =
            expr!(count(posts, query: [filter: expr(points > 1 and author1_id == parent(id))]) > 2);
        let resolved = hydrate(user(), expr).unwrap();
        let aggregates = filter::used_aggregates(&resolved, &[]);
        assert_eq!(aggregates.len(), 1);
        assert_eq!(aggregates[0].relationship_path, vec![atom!("posts")]);
        assert_eq!(aggregates[0].kind, AggregateKind::Count);
        let filter = aggregates[0].query.as_ref().unwrap().filter.as_ref().unwrap();
        assert_eq!(format!("{filter:?}"), "#Ash.Filter<points > 1 and author1_id == parent(id)>");

        let names = |expr: Expr| {
            let resolved = hydrate(user(), expr).unwrap();
            filter::used_aggregates(&resolved, &[]).into_iter().map(|a| a.name).collect::<Vec<_>>()
        };
        assert_ne!(
            names(expr!(first(posts, field: :title) == "x")),
            names(expr!(first(posts, field: :contents) == "x"))
        );
        assert!(hydrate(user(), expr!(count(nope) > 1)).is_err());
        assert!(hydrate(user(), expr!(count(posts, query: [limit: 1]) > 1)).is_err());
    }
    #[test]
    fn upsert_conflicts() {
        let expr = expr!(points > upsert_conflict(:points));
        let resolved = hydrate(post(), expr.clone()).unwrap();
        assert_eq!(format!("{resolved:?}"), "points > upsert_conflict(:points)");
        let context = HydrateContext {
            conflicting_upsert_values: Some(Record::new(post()).with("points", 7)),
            ..HydrateContext::new(post())
        };
        assert_eq!(format!("{:?}", hydrate_refs(&expr, &context).unwrap()), "points > 7");
    }
    #[test]
    fn data_layers_that_can_not_join() {
        let define = |name: &str| define(name).tap(|dsl| dsl.data_layer = Some(&NoJoin));
        let author = define("Filter.NoJoinAuthor").add(public("name", "string")).build().unwrap();
        let comment = define("Filter.NoJoinComment")
            .add(public("title", "string"))
            .add(public("body", "string"))
            .add(Attribute::new("post_id", "uuid"))
            .build()
            .unwrap();
        let post = define("Filter.NoJoinPost")
            .add(Relationship::belongs_to("author", author))
            .add(Relationship {
                destination_attribute: Some(atom!("post_id")),
                ..Relationship::has_many("comments", comment)
            })
            .build()
            .unwrap();
        assert!(Filter::parse(post, expr!(comments.title == "foo")).is_ok());
        assert!(Filter::parse(post, expr!(comments.title == comments.body)).is_ok());
        let error = error(post, expr!(comments.title == author.name));
        assert_eq!(error.kind(), ErrorKind::InvalidExpression);
    }
    #[test]
    fn unfilterable_relationships() {
        let hidden = define("Filter.HiddenAuthor").add(public("name", "string")).build().unwrap();
        let post = define("Filter.PostWithHiddenAuthor")
            .add(Relationship { filterable: false, ..Relationship::belongs_to("author", hidden) })
            .build()
            .unwrap();
        for filter in [
            Filter::parse(post, expr!(author.name == "x")),
            Filter::parse(post, kw! { author: kw! { name: "x" } }),
        ] {
            assert!(filter.unwrap_err().message_text().contains(
                "Filter.PostWithHiddenAuthor.author has been configured as filterable?: false"
            ));
        }
    }
}

mod simplification {
    use super::*;

    #[test]
    fn equality_does_not_become_in() {
        assert_eq!(
            show(expr!(title == "foo" or title == "bar")),
            r#"title == "foo" or title == "bar""#
        );
        assert_eq!(
            show(expr!(title in ["foo", "bar", "baz"] or title == "bar")),
            r#"title == "bar" or title in ["bar", "baz", "foo"]"#
        );
        assert_eq!(
            show(expr!(title in ["foo", "bar"] or title in ["bar", "baz"])),
            r#"title in ["bar", "foo"] or title in ["bar", "baz"]"#
        );
        let alternatives = show(expr!(
            title == "foo"
                or (title == "bar" and points == 5)
                or (title == "baz" and points == 10)
        ));
        for title in ["foo", "bar", "baz"] {
            assert!(alternatives.contains(&format!("title == {title:?}")), "{alternatives}");
        }
    }
    #[test]
    fn constants_are_dropped() {
        let all = ["foo", "bar", "baz"].into_iter().fold(expr!(false), |all, name| {
            let one = expr!(^expr!(true) and ^ref(:title) == ^name);
            expr!(^all or ^one)
        });
        assert_eq!(show(all), r#"title == "foo" or title == "bar" or title == "baz""#);
    }
    #[test]
    fn in_is_narrowed_by_other_predicates() {
        assert_eq!(
            show(expr!(title in ["foo", "bar", "baz"] and title != "bar")),
            r#"title in ["baz", "foo"]"#
        );
        assert_eq!(
            show(expr!(title in ["foo", "bar", "baz"] and title in ["bar", "baz", "bif"])),
            r#"title in ["bar", "baz"]"#
        );
        assert_eq!(
            show(expr!(title in ["foo", "bar"] and title in ["bar", "baz", "bif"])),
            r#"title == "bar""#
        );
        assert_eq!(show(expr!(title in ["foo"] and title in ["bar"])), "false");
    }
    #[test]
    fn predicates_are_merged_into_conjunctions() {
        let filter = parse(expr!(title == "a" and points > 1));
        assert_eq!(filter.and(expr!(title in ["a", "b"])).unwrap(), filter);
    }
    #[test]
    fn duplicates_are_dropped() {
        let filter = parse(expr!(title != "foo"));
        assert_eq!(filter.and(expr!(title != "foo")).unwrap(), filter);
        let filter = parse(expr!(contains(title, "x")));
        assert_eq!(filter.or(expr!(contains(title, "x"))).unwrap(), filter);
    }
    /// `1` and `1.0` are equal in expressions, but only fields of an unknown type have such values.
    #[test]
    fn values_of_different_kinds_are_not_merged() {
        let resource = define("Filter.Untyped")
            .add(Attribute { public: true, ..Attribute::new("any", "term") })
            .build()
            .unwrap();
        let filter = |expr: Expr| Filter::parse(resource, expr).unwrap();
        for expr in [
            expr!(any in [1, 2] and any in [1.0, 3]),
            expr!(any in [1, 2] and any != 1.0),
            expr!(any == 1.0 and any in [1, 2]),
        ] {
            let filter = filter(expr.clone());
            assert!(
                matches!(filter.expression, Some(Expr::Bool(BoolOp::And, ..))),
                "{expr:?} became {filter:?}"
            );
        }
        let float = filter(expr!(any == 1.0));
        assert_ne!(float.strict_subset(&filter(expr!(any == 1))), Some(false));
        assert_eq!(float.strict_subset(&filter(expr!(any == 2))), Some(false));
        let same = filter(expr!(any in [1, 2] and any in [2, 3]));
        assert_eq!(format!("{same:?}"), "#Ash.Filter<any == 2>");
    }
    #[test]
    fn contradictions_are_left_alone() {
        assert_eq!(
            show(expr!(title == "foo" and title in ["bar", "baz"])),
            r#"title == "foo" and title in ["bar", "baz"]"#
        );
    }
}

mod reasoning {
    use super::*;
    use ash::expr::sat::to_sat_expression;
    use ash::filter::predicate::{PredicateComparison, compare};
    use ash_sat::Expression;

    fn is_superset(filter: &Filter, candidate: &Filter) -> bool {
        filter.strict_subset_of(candidate)
    }

    #[test]
    fn of_itself() {
        let filter = parse(map! { points: 1 });
        assert!(is_superset(&filter, &filter));
        assert!(is_superset(&filter, &filter.and(kw! { title: "Title" }).unwrap()));
        assert!(!is_superset(&filter, &filter.or(kw! { title: "Title" }).unwrap()));
        assert_eq!(filter.strict_subset(&filter.or(kw! { title: "Title" }).unwrap()), None);
    }
    #[test]
    fn of_everything() {
        let everything = Filter::everything(post());
        let filter = parse(map! { points: 1 });
        assert!(is_superset(&everything, &filter));
        assert!(!is_superset(&filter, &everything));
        let other = Filter::parse(user(), map! { name: "x" }).unwrap();
        assert!(!is_superset(&everything, &other));
    }
    #[test]
    fn sets_of_values() {
        let one_two = parse(expr!(points in [1, 2]));
        assert!(is_superset(&one_two, &parse(expr!(points == 1))));
        assert!(!is_superset(&parse(expr!(points == 1)), &one_two));
        assert!(is_superset(&parse(expr!(points in [1, 2, 3])), &one_two));
        let either = parse(expr!(points == 1 or points == 2));
        assert!(is_superset(&one_two, &either) && is_superset(&either, &one_two));
        assert!(!is_superset(&one_two, &parse(expr!(points == 3))));
        assert_eq!(one_two.strict_subset(&parse(expr!(points == 3))), Some(false));

        let filter = parse(kw! { or: [
            kw! { points: kw! { in: [1, 2, 3] } }, kw! { points: 4 }, kw! { points: 5 }
        ] });
        let candidate = kw! { or: [kw! { points: 1 }, kw! { points: 3 }, kw! { points: 5 }] };
        assert!(is_superset(&filter, &parse(candidate.clone())));
        assert!(is_superset(&filter, &parse(candidate.with("not", kw! { points: 7 }))));
    }
    #[test]
    fn nil_checks() {
        let negated = parse(kw! { not: kw! { is_nil: atom!("points") } });
        let not_nil = parse(kw! { points: kw! { is_nil: false } });
        assert!(is_superset(&negated, &not_nil) && is_superset(&not_nil, &negated));
        let specific = parse(kw! { points: 1 });
        assert!(is_superset(&not_nil, &specific));
        assert!(!is_superset(&specific, &not_nil));
        assert!(is_superset(&not_nil, &parse(expr!(points < 5))));
    }
    #[test]
    fn limits() {
        let filter = parse(kw! { points: kw! { greater_than: 1, less_than: 3 } });
        assert!(is_superset(&filter, &parse(kw! { points: 2 })));
        assert!(!is_superset(&filter, &parse(kw! { points: 4 })));
        assert!(is_superset(&parse(expr!(points < 5)), &parse(expr!(points < 3))));
        assert!(!is_superset(&parse(expr!(points < 3)), &parse(expr!(points < 5))));
        assert!(is_superset(&parse(expr!(points < 5)), &parse(expr!(points in [1, 4]))));
        assert!(!is_superset(&parse(expr!(points < 4)), &parse(expr!(points in [1, 4]))));
        assert!(is_superset(&parse(expr!(score <= 1.5)), &parse(expr!(score < 1.5))));
        assert!(is_superset(&parse(expr!(score <= 1.5)), &parse(expr!(score == 1.5))));
    }
    #[test]
    fn relationships() {
        let (id1, id2) = (ash::uuid::generate(), ash::uuid::generate());
        let filter = parse(kw! { author1: kw! { id: kw! { in: [&id1, &id2] } } });
        assert!(is_superset(&filter, &parse(kw! { author1: &id1 })));
        // The attribute that the relationship joins on is the same thing.
        assert!(is_superset(&filter, &parse(kw! { author1_id: &id1 })));
        assert!(is_superset(
            &parse(kw! { author1: kw! { in: [&id1, &id2] } }),
            &parse(kw! { author1: &id1 })
        ));
        // A many to many relationship is not joined on the primary key.
        assert!(!is_superset(&parse(kw! { related_posts: &id1 }), &parse(kw! { id: &id1 })));
    }
    #[test]
    fn input_refs_mean_the_same() {
        let input = Filter::parse_input(post(), kw! { points: 1 }).unwrap();
        assert!(is_superset(&input, &parse(kw! { points: 1 })));
    }

    fn sat(expr: Expr) -> Expression<Expr> {
        let expr = hydrate_refs(&expr, &HydrateContext::new(post())).unwrap();
        to_sat_expression(post(), &expr)
    }
    fn less_than(expr: &Expression<Expr>) -> Value {
        match expr {
            Expression::Variable(Expr::Op(op)) if op.op == Operator::LessThan => {
                op.right.as_value().unwrap().clone()
            }
            other => panic!("not a less than: {other:?}"),
        }
    }
    fn not(expr: Expression<Expr>) -> Expression<Expr> {
        match expr {
            Expression::Not(inner) => *inner,
            other => panic!("not a negation: {other:?}"),
        }
    }
    #[test]
    fn comparisons_are_expressed_as_less_than() {
        assert_eq!(less_than(&sat(expr!(points <= 1))), 2.into());
        assert_eq!(less_than(&sat(expr!(points < 1))), 1.into());
        assert_eq!(less_than(&not(sat(expr!(points >= 1)))), 1.into());
        assert_eq!(less_than(&not(sat(expr!(points > 1)))), 2.into());

        let date = |day| Value::from(chrono::NaiveDate::from_ymd_opt(2021, 1, day).unwrap());
        assert_eq!(less_than(&sat(expr!(post_date <= ^date(1)))), date(2));
        assert_eq!(less_than(&sat(expr!(post_date < ^date(1)))), date(1));
        assert_eq!(less_than(&not(sat(expr!(post_date >= ^date(1))))), date(1));
        assert_eq!(less_than(&not(sat(expr!(post_date > ^date(1))))), date(2));
    }
    #[test]
    fn comparison_of_predicates() {
        use PredicateComparison::*;
        let compare = |left: Expr, right: Expr| {
            let resolve = |e| hydrate_refs(&e, &HydrateContext::new(post())).unwrap();
            compare(&resolve(left), &resolve(right))
        };
        assert_eq!(compare(expr!(points == 1), expr!(points == 1)), MutuallyInclusive);
        assert_eq!(compare(expr!(points == 1), expr!(points == 2)), MutuallyExclusive);
        assert_eq!(compare(expr!(points == 1), expr!(points in [1, 2])), RightIncludesLeft);
        assert_eq!(compare(expr!(points in [1, 2]), expr!(points == 1)), LeftIncludesRight);
        assert_eq!(compare(expr!(points in [1, 2]), expr!(points in [2, 3])), Unknown);
        assert_eq!(compare(expr!(points == 1), expr!(title == "x")), Unknown);
        assert_eq!(compare(expr!(points == 1), expr!(points < 2)), RightIncludesLeft);
        assert_eq!(compare(expr!(points < 2), expr!(points == 2)), MutuallyExclusive);
        let is_nil = |value: bool| Expr::op("is_nil", Expr::field("points"), value);
        assert_eq!(
            compare(is_nil(true), is_nil(false)),
            MutuallyExclusiveAndCollectivelyExhaustive
        );
        assert_eq!(compare(is_nil(false), expr!(points == 1)), LeftIncludesRight);
        assert_eq!(compare(expr!(points < 1), is_nil(true)), MutuallyExclusive);
    }
    /// Without casting values to the type of a field.
    #[test]
    fn comparison_of_values_of_different_kinds() {
        use PredicateComparison::*;
        let one_of = |values: Value| Expr::operator(Operator::In, 1, values);
        let equal = |value: Value| Expr::operator(Operator::Eq, 1, value);
        let compare = |left, right| ash::filter::predicate::compare(&left, &right);
        let decimal = |text: &str| Value::from(text.parse::<bigdecimal::BigDecimal>().unwrap());
        let ci = |text: &str| Value::from(ash::value::CiString::new(text));
        for (left, right, expected) in [
            (one_of(list![2, 3]), one_of(list![2, 3]), MutuallyInclusive),
            (one_of(list![2, 3]), one_of(list![4, 5]), MutuallyExclusive),
            (one_of(list![1, 2]), one_of(list![3.0, 4]), MutuallyExclusive),
            (one_of(list![1, 3]), one_of(list![1.0, 4]), Unknown),
            (one_of(list![decimal("1"), 3]), one_of(list![1, 4]), Unknown),
            (one_of(list![ci("FOO"), "a"]), one_of(list!["foo", "b"]), Unknown),
            (one_of(list![1.0, 2.0]), equal(1.into()), LeftIncludesRight),
            (one_of(list![1.0, 2.0]), equal(3.into()), MutuallyExclusive),
            (equal(1.into()), one_of(list![1.0, 2.0]), RightIncludesLeft),
            (equal(2.into()), equal(3.into()), MutuallyExclusive),
        ] {
            assert_eq!(compare(left.clone(), right.clone()), expected, "{left:?}, {right:?}");
        }
    }
}

mod primary_keys {
    use super::*;

    const ID: &str = "00000000-0000-0000-0000-000000000001";

    fn get(resource: Resource, id: impl Into<Value>) -> Result<Map, AshError> {
        filter::get_filter(resource, &id.into())
    }

    #[test]
    fn single_keys() {
        assert_eq!(get(post(), ID).unwrap(), map! { id: ID });
        assert_eq!(get(post(), map! { id: ID }).unwrap(), map! { id: ID });
        assert_eq!(get(post(), kw! { id: ID }).unwrap(), map! { id: ID });
        assert_eq!(get(post(), map! { ("id"): ID, other: 1 }).unwrap(), map! { id: ID });
        assert_eq!(get(post(), Record::new(post()).with("id", ID)).unwrap(), map! { id: ID });
        let error = get(post(), "nope").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidPrimaryKey);
    }
    #[test]
    fn composite_keys() {
        post();
        let key = map! { source_post_id: ID, destination_post_id: ID };
        assert_eq!(get(*POST_LINK, key.clone()).unwrap(), key);
        assert!(get(*POST_LINK, map! { source_post_id: ID }).is_err());
        assert!(get(*POST_LINK, ID).is_err());
    }
    #[test]
    fn identities() {
        let key = map! { org: "a", slug: "b" };
        assert_eq!(get(post(), key.clone().with("title", "c")).unwrap(), key);
        assert!(get(post(), map! { org: "a" }).is_err());
        assert!(get(post(), map! { org: "a", slug: Value::Nil }).is_err());
    }
    #[test]
    fn filters() {
        let filter = Filter::for_primary_key(post(), &ID.into()).unwrap();
        assert_eq!(format!("{filter:?}"), format!("#Ash.Filter<id == {ID:?}>"));
    }
}

mod operations {
    use super::*;

    fn expression(expr: Expr) -> Expr {
        parse(expr).expression.unwrap()
    }
    fn user_expression(expr: Expr) -> Expr {
        Filter::parse(user(), expr).unwrap().expression.unwrap()
    }
    fn names(refs: &[Ref]) -> Vec<String> {
        refs.iter()
            .map(|r| {
                let mut path: Vec<&str> =
                    r.relationship_path.iter().map(|name| name.as_str()).collect();
                let name = r.name();
                path.push(name.as_str());
                path.join(".")
            })
            .collect()
    }

    #[test]
    fn list_refs() {
        let expr = expression(expr!(
            title == "a" and (author1.name == contents or exists(author2, name == "x"))
        ));
        assert_eq!(
            names(&filter::list_refs(&expr, false, false)),
            ["author1.name", "contents", "author2.name", "title"]
        );
        let calculated = user_expression(expr!(loud_and_counted == "x"));
        assert_eq!(names(&filter::list_refs(&calculated, false, false)), ["loud_and_counted"]);
        assert_eq!(
            names(&filter::list_refs(&calculated, true, false)),
            ["loud_and_counted", "shout", "name", "count_of_posts"]
        );
    }
    #[test]
    fn list_refs_expands_paths() {
        let expr = expr!(extra[:a][:b] == 1);
        assert_eq!(names(&filter::list_refs(&expr, false, true)), ["extra.a.b"]);
        assert_eq!(names(&filter::list_refs(&expr, false, false)), ["extra"]);
    }
    #[test]
    fn relationship_paths() {
        let path = |path: &[&str]| path.iter().map(|p| Atom::new(p)).collect::<Vec<_>>();
        let expr = expression(expr!(
            title == "a" and author1.name == "x" and exists(author2.posts, author1.name == "y")
        ));
        assert_eq!(filter::relationship_paths(&expr, false), [path(&[]), path(&["author1"])]);
        assert_eq!(
            filter::relationship_paths(&expr, true),
            [path(&[]), path(&["author1"]), path(&["author2", "posts", "author1"])]
        );
        let with_refs = filter::relationship_paths_with_refs(&expr, true, false);
        assert_eq!(names(&with_refs[&path(&["author2", "posts", "author1"])]), ["author1.name"]);
    }
    #[test]
    fn used_calculations_and_aggregates() {
        let expr = expression(expr!(author1.loud_and_counted == "x"));
        let at = [atom!("author1")];
        let calculations = filter::used_calculations(&expr, &at);
        assert_eq!(calculations.len(), 2);
        assert_eq!(filter::used_aggregates(&expr, &at).len(), 1);
        assert_eq!(filter::used_aggregates(&expr, &[]).len(), 0);
    }
    #[test]
    fn simple_equality() {
        let filter = expression(expr!(title == "a" and "b" == contents and points > 1));
        assert_eq!(fetch_simple_equality_predicate(&filter, atom!("title")), Some("a".into()));
        assert_eq!(fetch_simple_equality_predicate(&filter, atom!("contents")), Some("b".into()));
        assert_eq!(fetch_simple_equality_predicate(&filter, atom!("points")), None);
        for other in [
            expr!(title == "a" or points == 1),
            expr!(not title == "a"),
            expr!(related_posts.title == "a"),
            expr!(title == contents),
        ] {
            let other = expression(other);
            assert_eq!(fetch_simple_equality_predicate(&other, atom!("title")), None, "{other:?}");
        }
    }
    #[test]
    fn simple_filters() {
        let filter = parse(expr!(title == "a" and (points > 1 and not contents == "x")));
        assert_eq!(filter.to_simple_filter().unwrap().predicates.len(), 3);
        let filter = parse(expr!(title == "a" and (points > 1 or contents == "x")));
        assert!(filter.to_simple_filter().is_err());
        assert_eq!(filter.to_simple_filter_lossy().predicates.len(), 1);
    }
    #[test]
    fn combining() {
        let filter = parse(expr!(title == "a"));
        assert_eq!(
            format!("{:?}", filter.add(kw! { points: 1 }, BoolOp::Or).unwrap()),
            r#"#Ash.Filter<title == "a" or points == 1>"#
        );
        let everything = Filter::everything(post());
        assert_eq!(everything.and(filter.clone()).unwrap(), filter);
        assert_eq!(filter.and(everything).unwrap(), filter);
        assert!(filter.and(kw! { nope: 1 }).is_err());
    }
    #[test]
    fn sensitive_values_are_hidden() {
        let filter = Filter::parse(
            user(),
            expr!(secret == "x" and name == "y" and contains(secret <> name, "z")),
        )
        .unwrap();
        let text = format!("{filter:?}");
        assert!(text.contains(r#"secret == "**redacted**""#), "{text}");
        assert!(text.contains(r#"name == "y""#), "{text}");
        assert!(!text.contains(r#""z""#), "{text}");
    }
    #[test]
    fn update_aggregates() {
        let expr =
            expression(expr!(author1.loud_and_counted == "x" and author2.count_of_posts > 1));
        let mut seen = vec![];
        let updated =
            filter::update_aggregates(&expr, post(), &[], &mut |aggregate, r, parents| {
                assert!(parents.is_empty());
                seen.push(r.relationship_path.clone());
                Ok(ash::query::Aggregate { default_value: 7.into(), ..aggregate.clone() })
            })
            .unwrap();
        assert_eq!(seen, [vec![atom!("author1")], vec![atom!("author2")]]);
        let aggregates = filter::used_aggregate_refs(&updated);
        assert_eq!(aggregates.len(), 2);
        for reference in aggregates {
            let RefField::Aggregate(aggregate) = reference.field else { panic!() };
            assert_eq!(aggregate.default_value, 7.into());
        }
    }
}

mod extensions {
    use super::*;
    use ash::expr::CustomExpression;
    use ash::expr::function::{Evaluated, FunctionArgs, FunctionExpr, FunctionRef, ReturnType};

    /// `filter_shout(text)`: `text <> "!"`, and a fragment for the data layer.
    struct Shout;
    impl CustomExpression for Shout {
        fn name(&self) -> Atom {
            atom!("filter_shout")
        }
        fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
            vec![vec![("string".into(), kw! {})]]
        }
        fn expression(&self, data_layer: Atom, arguments: &[Expr]) -> Option<Expr> {
            let text = arguments[0].clone();
            match data_layer.as_str() {
                "Filter.Anything" => Some(expr!(fragment("shout(?)", ^text))),
                "Filter.NoJoin" => None,
                _ => Some(expr!(^text <> "!")),
            }
        }
    }
    /// A function of a data layer.
    struct Ilike;
    impl ash::expr::Function for Ilike {
        fn name(&self) -> Atom {
            atom!("filter_ilike")
        }
        ash::signatures! { ["string", "string"] => "boolean" }
        fn predicate(&self) -> bool {
            true
        }
        fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated, AshError> {
            Ok((args[0].to_string().to_lowercase() == args[1].to_string().to_lowercase()).into())
        }
    }
    struct WithIlike {
        in_filters: bool,
    }
    impl DataLayer for WithIlike {
        fn name(&self) -> Atom {
            atom!("Filter.WithIlike")
        }
        fn can(&self, _resource: Resource, feature: Feature<'_>) -> bool {
            self.in_filters || !matches!(feature, Feature::FilterFunction(_))
        }
        fn functions(&self, _resource: Resource) -> Vec<FunctionRef> {
            vec![&Ilike]
        }
        fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
            unreachable!("nothing is read")
        }
    }

    #[test]
    fn custom_expressions() {
        ash::config::update(|config| config.custom_expressions.push(&Shout));
        let filter = parse(expr!(filter_shout(title) == "x!"));
        let Some(Expr::Op(op)) = &filter.expression else { panic!("{filter:?}") };
        let Expr::Custom(custom) = &op.left else { panic!("{filter:?}") };
        assert_eq!(format!("{:?}", custom.expression), r#"fragment("shout(?)", title)"#);
        assert_eq!(format!("{:?}", custom.simple_expression.as_ref().unwrap()), r#"title <> "!""#);
        assert_eq!(format!("{:?}", op.left), r#"fragment("shout(?)", title)"#);

        let unsupported = define("Filter.WithoutShout")
            .tap(|dsl| dsl.data_layer = Some(&NoJoin))
            .add(public("title", "string"))
            .build()
            .unwrap();
        let error = error(unsupported, expr!(filter_shout(title) == "x!"));
        assert!(error.message_text().starts_with(
            "Custom expression: `suite::filter::extensions::Shout` returned `:unknown` for data layer `Filter.NoJoin`"
        ));
    }
    #[test]
    fn functions_of_the_data_layer() {
        static SUPPORTED: WithIlike = WithIlike { in_filters: true };
        static UNSUPPORTED: WithIlike = WithIlike { in_filters: false };
        assert!(matches!(ash::expr::Function::args(&Ilike), FunctionArgs::Overloads(_)));
        assert_eq!(ash::expr::Function::returns(&Ilike), [ReturnType::of("boolean")]);
        let define = |name: &str, data_layer: &'static WithIlike| {
            define(name)
                .tap(|dsl| dsl.data_layer = Some(data_layer))
                .add(public("title", "string"))
                .build()
                .unwrap()
        };
        let resource = define("Filter.WithIlike", &SUPPORTED);
        for filter in [
            Filter::parse(resource, expr!(filter_ilike(title, "X"))),
            Filter::parse_input(resource, map! { title: map! { filter_ilike: "X" } }),
        ] {
            assert_eq!(
                format!("{:?}", filter.unwrap().expression.unwrap()),
                r#"filter_ilike(title, "X")"#
            );
        }
        assert!(Filter::parse(post(), expr!(filter_ilike(title, "X"))).is_err());

        let resource = define("Filter.WithoutIlike", &UNSUPPORTED);
        let error = error(resource, expr!(filter_ilike(title, "X")));
        assert_eq!(
            error.message_text(),
            r#"data layer `Filter.WithIlike` does not support the function filter_ilike(title, "X")"#
        );
        // Without refs the function does not have to run in the data layer.
        let filter = Filter::parse(resource, expr!(filter_ilike("x", "X"))).unwrap();
        assert_eq!(filter.expression, Some(true.into()));
    }
    #[test]
    fn combinations() {
        use ash::query::{Combination, QueryCalculation};
        let calculation = |type_: Option<TypeRef>| {
            QueryCalculation::from_expr("rank", expr!(points), type_, kw! {}).unwrap()
        };
        let resolve = |combination: Combination| {
            let context = HydrateContext {
                first_combination: Some(Box::new(combination)),
                ..HydrateContext::new(post())
            };
            hydrate_refs(&expr!(^combinations(:rank) > 1), &context)
        };
        let resolved =
            resolve(Combination::base().calculate("rank", calculation(Some("integer".into()))));
        assert_eq!(format!("{:?}", resolved.unwrap()), "combinations(rank) > 1");
        let error = resolve(Combination::base().calculate("rank", calculation(None))).unwrap_err();
        assert!(error.message_text().contains("must be added with a type"));
        assert!(resolve(Combination::base()).is_err());
    }
}

/// Filters with many alternatives neither take long nor need much stack.
#[test]
fn long_filters() {
    let any = (0..2000).map(|n| expr!(points == ^n)).reduce(|a, b| expr!(^a or ^b)).unwrap();
    let filter = parse(any);
    assert!(filter.strict_subset_of(&parse(expr!(points == 7))));
    assert!(!filter.strict_subset_of(&parse(expr!(points == 2000))));
    let ids: Vec<i64> = (0..20_000).rev().collect();
    let filter = filter.and(expr!(points in ^ids)).unwrap();
    assert!(format!("{filter:?}").ends_with("points in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, ...]>"));
}

mod unstable_storage {
    use super::*;
    use ash::filter::unstable::{unstable_storage_refs, unstable_storage_refs_in};
    use ash::types::{StorageStability, StorageType, TypeResult};

    /// Text that is stored differently every time.
    struct Scrambled;
    impl Type for Scrambled {
        fn name(&self) -> Atom {
            atom!("Filter.Scrambled")
        }
        fn storage_type(&self, _constraints: &Keyword) -> StorageType {
            StorageType::Binary
        }
        fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn storage_stability(&self, _constraints: &Keyword) -> StorageStability {
            StorageStability::Opaque
        }
    }
    static NOTE: LazyLock<Resource> = LazyLock::new(|| {
        define("Filter.Note")
            .add(public("title", "string"))
            .add(Attribute { public: true, ..Attribute::new("text", TypeRef::new(&Scrambled)) })
            .add(CalculationDef::new("quoted", "string", expr!(title <> text)))
            .add(CalculationDef::new("indirect", "string", expr!(quoted <> "!")))
            .add(CalculationDef::new("has_text", "boolean", expr!(not is_nil(text))))
            .add(Relationship::belongs_to("previous", "Filter.Note"))
            .build()
            .unwrap()
    });

    #[test]
    fn only_nil_checks_are_possible() {
        for (filter, field) in [
            (expr!(text == "x"), "text"),
            (expr!(title == "x" and text in ["x"]), "text"),
            (expr!(previous.text == "x"), "text"),
            (expr!(exists(previous, text == "x")), "text"),
            (expr!(quoted == "x"), "text"),
            (expr!(indirect == "x"), "text"),
        ] {
            let error = error(*NOTE, filter.clone());
            assert_eq!(error.kind(), ErrorKind::InvalidFilterReference, "{filter:?}");
            assert_eq!(
                error.message_text(),
                format!("{field} cannot be referenced in filters, except in is_nil checks")
            );
        }
        for filter in [expr!(is_nil(text)), expr!(not is_nil(previous.text)), expr!(has_text)] {
            Filter::parse(*NOTE, filter).unwrap();
        }
    }
    #[test]
    fn refs() {
        assert_eq!(unstable_storage_refs_in(&expr!(title <> text), *NOTE).len(), 1);
        assert_eq!(unstable_storage_refs_in(&expr!(is_nil(text)), *NOTE).len(), 0);
        // Names that can not be resolved do not hide the others.
        assert_eq!(unstable_storage_refs_in(&expr!(text == nope), *NOTE).len(), 1);
        let context = HydrateContext::new(*NOTE);
        let resolved = hydrate_refs(&expr!(title > upsert_conflict(:text)), &context).unwrap();
        assert_eq!(unstable_storage_refs(&resolved).len(), 1);
    }
}
