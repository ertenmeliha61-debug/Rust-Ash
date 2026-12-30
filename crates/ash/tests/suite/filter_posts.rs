//! Tests for reading with functions in filters, base filters, and filters on embedded values.

use ash::UtcDateTime;
use ash::prelude::*;
use ash::value::{CiString, Duration};
use jiff::SignedDuration;
use jiff::civil::DateTime;

domain! {
    pub Posts;
    resources { allow_unregistered? true }
}
resource! {
    pub Image, domain: Posts, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :meta, :map, allow_nil?: false, default: %{}, public?: true
        attribute :format, :string, allow_nil?: false, default: "jpg", public?: true
    }
    actions {
        default_accept :*
        defaults [:create, :read, :update]
    }
    calculations {
        calculate :viewed?, :boolean, expr(not meta["not-viewed"])
    }
}
resource! {
    pub Bio, data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, public?: true
        attribute :title, :string, public?: true
    }
}
resource! {
    pub Profile, domain: Posts, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :get_path_search {
            argument :input, :map
            filter expr(get_path(embedded_bio, [:title]) == get_path(^arg(:input), :title))
            filter expr(embedded_bio[:title] != "__fake_value_dude__")
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, public?: true
        attribute :embedded_bio, Bio, public?: true
        attribute :private, :string
    }
    calculations {
        calculate :isnt_fred, :string, expr(not (embedded_bio["title"] == "fred"))
    }
    relationships { belongs_to :user, User, public?: true }
}
resource! {
    pub User, domain: Posts, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_invalid_value_behind_is_nil_check {
            argument :ids, {:array, :uuid}
            filter expr(if not is_nil(^arg(:ids)) { id in ^arg(:ids) } else { true })
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :special, :boolean, public?: true
        attribute :roles, {:array, :atom}, public?: true
    }
    relationships {
        has_many :posts, Post, destination_attribute: :author1_id, public?: true
        has_one :profile, Profile, destination_attribute: :user_id, public?: true
    }
    aggregates { count :count_of_posts, :posts, public?: true }
}
resource! {
    pub PostLink, domain: Posts, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        belongs_to :source_post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, Post, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Post, domain: Posts, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
        attribute :points, :integer, public?: true
        attribute :approved_at, :datetime, public?: true
        attribute :recorded_at, :utc_datetime_usec, public?: true
        attribute :happened_at, :naive_datetime, public?: true
        attribute :category, :ci_string, public?: true
        attribute :score, :decimal, public?: true
    }
    relationships {
        belongs_to :author1, User, public?: true
        belongs_to :special_author1, User {
            source_attribute :author1_id
            define_attribute? false
            public? true
            filter expr(special == true)
        }
        has_many :source_post_links, PostLink, public?: true, destination_attribute: :source_post_id
        has_many :same_related_posts, Post {
            through [:source_post_links, :destination_post]
            public? true
        }
        many_to_many :related_posts, Post {
            through PostLink
            source_attribute_on_join_resource :source_post_id
            destination_attribute_on_join_resource :destination_post_id
            public? true
        }
    }
}
resource! {
    pub SoftDeletePost, domain: Posts, data_layer: Ets;
    ets { private? true }
    resource { base_filter [is_nil: :deleted_at] }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        destroy :destroy {
            primary? true
            soft? true
            change set_attribute(:deleted_at, Value::now)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :deleted_at, :utc_datetime, public?: true
    }
}

fn create<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::create_input(T::resource(), input, ()).unwrap()
}
/// The sorted values of a field of the records that match.
fn values<T: ResourceModule>(
    _: T,
    filter: impl Into<ash::filter::FilterInput>,
    field: &str,
) -> Vec<String> {
    let records = ash::read(Query::new(T::resource()).filter(filter), ()).unwrap();
    let mut values: Vec<String> = records.iter().map(|record| record[field].to_string()).collect();
    values.sort();
    values
}
fn titles(filter: Expr) -> Vec<String> {
    values(Post, filter, "title")
}
const NOTHING: [&str; 0] = [];

mod lists {
    use super::*;

    fn user(name: &str, roles: impl Into<Value>) {
        create(User, map! { name: name, roles: roles.into() });
    }
    fn names(filter: Expr) -> Vec<String> {
        values(User, filter, "name")
    }

    #[test]
    fn members() {
        user("one", list![atom!("foo"), atom!("bar")]);
        user("two", list![atom!("foo"), atom!("baz")]);
        user("none", Value::Nil);
        assert_eq!(names(expr!(intersects(roles, [:bar]))), ["one"]);
        assert_eq!(names(expr!(intersects(roles, [:buz]))), NOTHING);
        assert_eq!(names(expr!(has(roles, :bar))), ["one"]);
        assert_eq!(names(expr!(has(roles, :foo))), ["one", "two"]);
        assert_eq!(names(expr!(has(roles, :Foo))), NOTHING);
        assert_eq!(names(expr!(has(roles, nil))), NOTHING);
        assert_eq!(names(expr!(has(roles, :baz))), ["two"]);
        assert_eq!(names(expr!(intersects(roles, [:baz, :bar]))), ["one", "two"]);
    }
    #[test]
    fn length() {
        user("one", list![atom!("user")]);
        user("empty", list![]);
        assert_eq!(names(expr!(length(roles) > 0)), ["one"]);
        user("none", Value::Nil);
        assert_eq!(names(expr!(length(roles) > 0)), ["one"]);
        assert_eq!(names(expr!(length(roles || []) == 0)), ["empty", "none"]);
        let explicit = [atom!("foo")];
        assert_eq!(names(expr!(length(^explicit) > 0)).len(), 3);
        assert_eq!(names(expr!(length(^explicit) > 1)), NOTHING);
        let query = Query::new(User::resource()).filter(expr!(length(name) > 0));
        let error = ash::read(query, ()).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Unknown, "{error}");
    }
    #[test]
    fn values_that_would_be_invalid_are_not_reached() {
        user("one", Value::Nil);
        let read = |params: Map| {
            let action = "with_invalid_value_behind_is_nil_check";
            let query = Query::new(User::resource()).for_read(action, params, ());
            ash::read(query, ()).unwrap().len()
        };
        assert_eq!(read(map! {}), 1);
        assert_eq!(read(map! { ids: list![ash::uuid::generate()] }), 0);
    }
}

#[test]
fn strings() {
    create(Post, map! { title: "foobar", category: "foobar" });
    create(Post, map! { title: "bazbuz", category: "bazbuz" });
    let term = CiString::new("OBA");
    assert_eq!(titles(expr!(contains(title, "oba"))), ["foobar"]);
    assert_eq!(titles(expr!(contains(title, "OBA"))), NOTHING);
    assert_eq!(titles(expr!(contains(title, ^term))), ["foobar"]);
    assert_eq!(titles(expr!(contains(category, "OBA"))), ["foobar"]);
    assert_eq!(titles(expr!(string_downcase(title) == "foobar")), ["foobar"]);
    assert_eq!(titles(expr!(string_length(title) == 6)).len(), 2);
}

#[test]
fn in_compares_the_meaning_of_values() {
    for title in ["a", "b", "c"] {
        create(Post, map! { title: title, score: 1 });
    }
    assert_eq!(titles(expr!(title in ["a", "c"])), ["a", "c"]);
    assert_eq!(titles(expr!(title in ["x", "y"])), NOTHING);
    assert_eq!(titles(expr!(score in [1])).len(), 3);
    assert_eq!(titles(expr!(score in [1.0, "1.00"])).len(), 3);
}

mod times {
    use super::*;

    fn at(text: &str) -> UtcDateTime {
        text.parse().unwrap()
    }
    fn naive(text: &str) -> DateTime {
        text.parse().unwrap()
    }
    fn approved(title: &str, at: UtcDateTime) {
        create(Post, map! { title: title, approved_at: at });
    }

    #[test]
    fn literals() {
        approved("one", at("2025-04-09T12:00:00Z"));
        approved("two", at("2025-04-10T12:00:00Z"));
        assert_eq!(titles(expr!(approved_at == ~U[2025-04-09 12:00:00Z])), ["one"]);
        assert_eq!(titles(expr!(approved_at > ~U[2025-04-09 12:00:00Z])), ["two"]);
    }
    #[test]
    fn relative_to_now() {
        let now = UtcDateTime::now();
        approved("last week", now - SignedDuration::from_hours(168));
        approved("last month", now - SignedDuration::from_hours(672));
        approved("next week", now + SignedDuration::from_hours(168));
        assert_eq!(titles(expr!(approved_at > ago(2, :week))), ["last week", "next week"]);
        assert_eq!(titles(expr!(approved_at > now())), ["next week"]);
        assert_eq!(titles(expr!(approved_at > from_now(2, :day))), ["next week"]);
        let two_weeks = Duration::of(2, "week").unwrap();
        assert_eq!(titles(expr!(approved_at < ago(^two_weeks))), ["last month"]);
        assert_eq!(titles(expr!(approved_at < start_of_day(today()))), ["last month", "last week"]);
    }
    #[test]
    fn start_of_day_in_a_timezone() {
        let start = at("2025-04-09T12:00:00Z");
        approved("one", start);
        approved("two", start - SignedDuration::from_secs(1));
        let zone = "Pacific/Auckland";
        assert_eq!(titles(expr!(approved_at >= start_of_day(^start, "Pacific/Auckland"))), ["one"]);
        assert_eq!(titles(expr!(approved_at < start_of_day(^start, ^zone))), ["two"]);
    }
    #[test]
    fn datetime_add() {
        create(
            Post,
            map! {
                title: "one",
                happened_at: naive("2024-01-31T12:00:00"),
                recorded_at: at("2024-01-31T12:00:00.123456Z"),
            },
        );
        let bound = at("2024-02-01T00:00:00Z");
        assert_eq!(titles(expr!(datetime_add(recorded_at, 1, :day) > ^bound)), ["one"]);
        let day = Duration::of(1, "day").unwrap();
        for (matches, filter) in [
            (true, expr!(datetime_add(happened_at, 1, :month) == ~N[2024-02-29 12:00:00])),
            (false, expr!(datetime_add(happened_at, 1, :hour) > ~N[2024-01-31 14:00:00])),
            (true, expr!(datetime_add(happened_at, ^day) == ~N[2024-02-01 12:00:00])),
            (true, expr!(happened_at + ^day == ~N[2024-02-01 12:00:00])),
        ] {
            assert_eq!(titles(filter.clone()).len(), usize::from(matches), "{filter:?}");
        }
    }
    /// The right side of the comparison that a filter consists of.
    fn right(filter: impl Into<ash::filter::FilterInput>) -> Expr {
        match Filter::parse(Post::resource(), filter).unwrap().expression {
            Some(Expr::Op(op)) => op.right.clone(),
            other => panic!("not an operator: {other:?}"),
        }
    }
    #[test]
    fn known_arguments_are_evaluated_first() {
        let start = at("2024-01-31T12:00:00Z");
        let filter = expr!(recorded_at > datetime_add(^start, 2, :day));
        assert_eq!(right(filter), at("2024-02-02T12:00:00Z").into());
        let filter = expr!(recorded_at > datetime_add(^arg(:at), -1, :day));
        let args = map! { at: start };
        let opts = ash::expr::TemplateOpts { args: Some(&args), ..Default::default() };
        let filter = ash::expr::fill_template(&filter, &opts).unwrap();
        assert_eq!(right(filter), at("2024-01-30T12:00:00Z").into());
        // What `now()` is depends on when the query runs
        assert!(right(expr!(recorded_at > datetime_add(now(), 2, :day))).is_expr());
        assert!(right(expr!(recorded_at > ago(2, :day))).is_expr());
    }
}

#[test]
fn calls() {
    create(Post, map! { title: "one", points: 2 });
    create(Post, map! { title: "two", points: 3 });
    assert_eq!(titles(expr!(points + 1 == 3)), ["one"]);
    assert_eq!(titles(expr!(rem(points, 2) == 1)), ["two"]);
    let ids = Value::tuple([Value::atom("in"), Value::list([ash::uuid::generate()])]);
    assert_eq!(values(Post, kw! { id: ids }, "title"), NOTHING);
}

#[test]
fn distinct_from() {
    create(Post, map! { title: "none" });
    create(Post, map! { title: "tech", category: "tech" });
    create(Post, map! { title: "news", category: "news" });
    assert_eq!(titles(expr!(is_distinct_from(category, nil))), ["news", "tech"]);
    assert_eq!(titles(expr!(is_not_distinct_from(category, nil))), ["none"]);
    assert_eq!(titles(expr!(is_distinct_from(category, "tech"))), ["news", "none"]);
    assert_eq!(titles(expr!(is_not_distinct_from(category, "tech"))), ["tech"]);
    for (filter, expected) in [
        (expr!(is_distinct_from("jpg", "png")), true),
        (expr!(is_distinct_from("jpg", nil)), true),
        (expr!(is_distinct_from("jpg", "jpg")), false),
        (expr!(is_not_distinct_from("jpg", "png")), false),
        (expr!(is_not_distinct_from("jpg", nil)), false),
        (expr!(is_not_distinct_from("jpg", "jpg")), true),
    ] {
        let query = format!("{:?}", Query::new(Image::resource()).filter(filter));
        assert!(query.contains(&format!("filter: #Ash.Filter<{expected}>")), "{query}");
    }
}

/// Statements in definitions mean the same as the ones that are parsed.
#[test]
fn statements_in_definitions() {
    resource! {
        pub Filtered, domain: Posts, data_layer: Ets;
        attributes {
            uuid_primary_key :id
            attribute :title, :string
            attribute :points, :integer
        }
        relationships { belongs_to :author, User }
        actions {
            read :nil_field { filter [is_nil: :title] }
            read :nil_value { filter [title: nil] }
            read :either { filter [or: [[title: "a"], [title: "b", points: 1]]] }
            read :alternatives { filter [or: [title: "a", points: 1]] }
            read :all { filter [and: [[title: "a"], [points: [lt: 5, gte: 1]]]] }
            read :negated { filter [not: [title: "a", points: 1]] }
            read :negated_value { filter [title: [not: "a"], points: [not: [in: [1, 2]]]] }
            read :functions { filter [title: [contains: "a", string_starts_with: "b"]] }
            read :related { filter [author: [or: [[name: "x"], [name: [contains: "y"]]]]] }
            read :mixed { filter [title: "a", or: [expr(points > 1), [author: [name: "x"]]]] }
        }
    }
    for (action, statement) in [
        ("nil_field", kw! { is_nil: atom!("title") }),
        ("nil_value", kw! { title: Value::Nil }),
        ("either", kw! { or: [kw! { title: "a" }, kw! { title: "b", points: 1 }] }),
        ("alternatives", kw! { or: kw! { title: "a", points: 1 } }),
        ("all", kw! { and: [kw! { title: "a" }, kw! { points: kw! { lt: 5, gte: 1 } }] }),
        ("negated", kw! { not: kw! { title: "a", points: 1 } }),
        ("negated_value", kw! { title: kw! { not: "a" }, points: kw! { not: kw! { in: [1, 2] } } }),
        ("functions", kw! { title: kw! { contains: "a", string_starts_with: "b" } }),
        (
            "related",
            kw! { author: kw! {
                or: [kw! { name: "x" }, kw! { name: kw! { contains: "y" } }]
            } },
        ),
        (
            "mixed",
            kw! { title: "a", or: list![
                Value::from(expr!(points > 1)), kw! { author: kw! { name: "x" } }
            ] },
        ),
    ] {
        let resource = Filtered::resource();
        let filter = resource.action(action).unwrap().filter.clone().unwrap();
        assert_eq!(
            Filter::parse(resource, filter).unwrap(),
            Filter::parse(resource, statement).unwrap(),
            "{action}"
        );
    }
}

#[test]
fn base_filters() {
    let post = create(SoftDeletePost, map! {});
    assert_eq!(ash::read(SoftDeletePost, ()).unwrap().first().unwrap()["id"], post["id"]);
    ash::destroy(Changeset::for_destroy(&post, "destroy", (), ()), ()).unwrap();
    assert!(ash::read(SoftDeletePost, ()).unwrap().is_empty());
}

mod paths {
    use super::*;

    #[test]
    fn of_embedded_values() {
        for title in ["fred", "george"] {
            create(Profile, map! { bio: title, embedded_bio: map! { title: title } });
        }
        let bios = |filter: Expr| values(Profile, filter, "bio");
        assert_eq!(bios(expr!(get_path(embedded_bio, :title) == "fred")), ["fred"]);
        assert_eq!(bios(expr!(get_path(embedded_bio, [:title]) == "fred")), ["fred"]);
        let query = Query::new(Profile::resource()).for_read(
            "get_path_search",
            map! { input: map! { title: "fred" } },
            (),
        );
        let found = ash::read(query, opts! { load: "isnt_fred" }).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((&found[0]["bio"], &found[0]["isnt_fred"]), (&"fred".into(), &"false".into()));
    }
    #[test]
    fn of_maps() {
        for viewed in [true, false] {
            let image = create(Image, map! { meta: map! { ("not-viewed"): !viewed } });
            let image = ash::update_input(&image, map! {}, opts! { load: "viewed?" }).unwrap();
            assert_eq!(image["viewed?"], viewed.into());
        }
        let image = create(Image, map! {});
        assert_eq!(ash::load(image, "viewed?", ()).unwrap()["viewed?"], Value::Nil);
    }
}

mod relationships {
    use super::*;
    use ash::changeset::{ManageOpts, ManageType};

    #[test]
    fn filters_of_relationships_are_honored() {
        let user = create(User, map! { name: "broseph", special: false });
        let special = create(User, map! { name: "special", special: true });
        for author in [&user, &special] {
            let input = map! { title: author["name"].clone() };
            let post = Changeset::for_create(Post, "create", input, ()).manage_relationship(
                "author1",
                author,
                ManageOpts::of_type(ManageType::AppendAndRemove),
            );
            ash::create(post, ()).unwrap();
        }
        let load = |title: &str| {
            let query = Query::new(Post::resource()).filter(expr!(title == ^title));
            ash::read_one(query, opts! { load: load![author1, special_author1] }).unwrap().unwrap()
        };
        let post = load("broseph");
        assert_eq!(post["author1"].as_record().unwrap()["id"], user["id"]);
        assert_eq!(post["special_author1"], Value::Nil);
        assert!(load("special")["special_author1"].as_record().is_some());
        assert_eq!(titles(expr!(special_author1 == ^user["id"].clone())), NOTHING);
        assert_eq!(titles(expr!(special_author1.name == "special")), ["special"]);
        assert_eq!(titles(expr!(not is_nil(special_author1.id))), ["special"]);
    }
}

mod errors {
    use super::*;

    #[test]
    fn functions_that_run_code_are_for_trusted_filters() {
        let resource = Profile::resource();
        let lazy = Value::tuple([Value::from(expr!(lazy(|| true)))]);
        let error = Value::tuple([atom!("Ash.Error.Query.NotFound").into(), list![]]);
        assert!(Filter::parse(resource, expr!(lazy(|| true))).is_ok());
        for statement in [kw! { lazy: lazy }, kw! { error: error }] {
            assert!(Filter::parse(resource, statement.clone()).is_ok(), "{statement:?}");
            let error = Filter::parse_input(resource, statement).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NoSuchField);
        }
    }
    #[test]
    fn of_queries_are_kept() {
        let input = map! {
            ("author1"): map! { ("name"): map! { ("contains"): "a", ("special"): map! { ("eq"): true } } }
        };
        let query = Query::new(Post::resource()).filter_input(input);
        assert!(!query.valid);
        assert_eq!(query.errors.len(), 1);
        assert_eq!(query.errors[0].kind(), ErrorKind::NoSuchFilterPredicate);
        assert_eq!(query.errors[0].get("key"), Some(&"special".into()));
    }
}

mod policies {
    use super::*;
    use ash::policy::{FilterCheck, PolicyState};

    /// Refers to a relationship that does not exist.
    struct InvalidExists;
    impl FilterCheck for InvalidExists {
        fn describe(&self) -> Option<String> {
            Some("contains an invalid exists expression".into())
        }
        fn filter(&self, _: &Value, _: &PolicyState) -> Result<Expr> {
            Ok(expr!(exists(postz, true)))
        }
    }
    resource! {
        pub PolicyUser, domain: Posts, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
        policies {
            policy action_type(:read) { authorize_if InvalidExists }
        }
    }

    #[test]
    fn invalid_expressions_are_errors() {
        let error = ash::can((PolicyUser::resource(), "read"), Value::Nil, ()).unwrap_err();
        let message = error.to_string();
        for part in [
            "Invalid `exists/2` expression",
            "Could not find a related resource at path [:postz]",
            "PolicyUser",
        ] {
            assert!(message.contains(part), "{message}");
        }
    }
}

mod at_path {
    use super::*;
    use serde_json::json;

    resource! {
        pub Address, data_layer: :embedded;
        attributes {
            attribute :city, :string, public?: true
            attribute :door_code, :string, public?: false
        }
        actions { defaults [:read, create: [:city, :door_code]] }
    }
    resource! {
        pub Details, data_layer: :embedded;
        attributes {
            attribute :bio, :string, public?: true
            attribute :ssn, :string, public?: false
            attribute :address, Address, public?: true
            attribute :secret_address, Address, public?: false
        }
        actions { defaults [:read, create: [:bio, :ssn, :address, :secret_address]] }
    }
    resource! {
        pub Person, domain: Posts, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :profile, Details, public?: true
            attribute :profiles, {:array, Details}, public?: true
            attribute :anything, :union, public?: true, constraints: [
                types: [
                    profile: [type: Details, tag: :type, tag_value: "profile"],
                    text: [type: :string]
                ]
            ]
            attribute :settings, :map, public?: true, constraints: [
                fields: [theme: [type: :string], token: [type: :string]]
            ]
            attribute :extra, :map, public?: true
        }
        actions { defaults [:read, create: :*] }
    }

    fn seed() {
        for (name, ssn, city, door_code) in [
            ("alice", "123-45-6789", "Springfield", "1111"),
            ("bob", "987-65-4321", "Shelbyville", "2222"),
        ] {
            let profile = map! {
                bio: format!("{name} bio"),
                ssn: ssn,
                address: map! { city: city, door_code: door_code },
                secret_address: map! { city: "Hidden", door_code: door_code },
            };
            ash::seed::seed(
                Person::resource(),
                map! {
                    name: name,
                    profile: profile.clone(),
                    profiles: list![profile],
                    settings: map! { theme: "dark", token: name },
                    extra: map! { ("anything"): name },
                },
                (),
            )
            .unwrap();
        }
    }
    fn names(query: Query) -> Result<Vec<String>> {
        let records = ash::read(query, ())?;
        let mut names: Vec<String> = records.iter().map(|r| r["name"].to_string()).collect();
        names.sort();
        Ok(names)
    }
    fn input(filter: impl Into<ash::filter::FilterInput>) -> Result<Vec<String>> {
        names(Query::new(Person::resource()).filter_input(filter))
    }
    fn json(json: serde_json::Value) -> Map {
        match Value::from(json) {
            Value::Map(map) => (*map).clone(),
            other => panic!("not a map: {other:?}"),
        }
    }

    #[test]
    fn public_keys() {
        seed();
        for (statement, expected) in [
            (json!({"profile": {"at_path": ["bio"], "eq": "alice bio"}}), "alice"),
            (json!({"profile": {"at_path": ["address", "city"], "eq": "Springfield"}}), "alice"),
            (json!({"settings": {"at_path": ["token"], "eq": "bob"}}), "bob"),
            (json!({"extra": {"at_path": ["anything"], "eq": "alice"}}), "alice"),
            (json!({"profile": {"at_path": ["bio"], "not": {"eq": "alice bio"}}}), "bob"),
            (json!({"profile": {"at_path": ["bio"], "not": "alice bio"}}), "bob"),
            (
                json!({"profile": {
                    "at_path": ["address"], "not": {"at_path": ["city"], "eq": "Springfield"}
                }}),
                "bob",
            ),
            (json!({"name": {"not": {"eq": "alice"}}}), "bob"),
            (json!({"name": {"not": "alice"}}), "bob"),
        ] {
            assert_eq!(input(json(statement.clone())).unwrap(), [expected], "{statement}");
        }
        let bio = kw! { at_path: list![atom!("bio")], not: kw! { eq: "alice bio" } };
        assert_eq!(input(kw! { profile: bio }).unwrap(), ["bob"]);
        assert_eq!(input(kw! { name: kw! { not: kw! { eq: "alice" } } }).unwrap(), ["bob"]);
        let expr = expr!(get_path(profile, [:bio]) == "alice bio");
        assert_eq!(input(expr).unwrap(), ["alice"]);
        let expr = expr!(profile[:address][:city] == "Shelbyville");
        assert_eq!(input(expr).unwrap(), ["bob"]);
        let trusted = expr!(get_path(profile, [:ssn]) == "123-45-6789");
        assert_eq!(names(Query::new(Person::resource()).filter(trusted)).unwrap(), ["alice"]);
        // Later elements and members of a union
        let expr = expr!(profiles[0][:address][:city] == "Shelbyville");
        assert_eq!(input(expr).unwrap(), ["bob"]);
    }
    #[test]
    fn private_keys() {
        seed();
        let ssn = || list![atom!("ssn")];
        for statement in [
            json(json!({"profile": {"at_path": ["ssn"], "eq": "123-45-6789"}})),
            map! { ("profile"): map! { ("at_path"): ssn(), ("string_starts_with"): "987" } },
            map! { profile: map! { at_path: ssn(), greater_than: "500" } },
            json(json!({"profile": {"ssn": "123-45-6789"}})),
        ] {
            let error = input(statement.clone()).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Invalid, "{statement:?}");
        }
    }
}
