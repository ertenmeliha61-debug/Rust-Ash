//! Aggregates of posts and comments.

use super::*;
use crate::support::{assert_error, id};
use ash::actions::read::{CalcScope, add_aggregate_context};
use ash::query::Aggregate;
use ash::sort::SortOrder;
use chrono::{DateTime, Utc};

domain! { pub AggDomain; resources { allow_unregistered? true } }

resource! {
    pub AggComment, domain: AggDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_modify_query { modify_query |_, _| Err("Should fail!".into()) }
        read :by_thing_argument {
            argument :thing, :string, allow_nil?: false
            modify_query |query, data_layer_query| {
                let thing = query.get_argument("thing");
                let filter = ash::Filter::parse(query.resource, expr!(thing == ^thing))?;
                ash::data_layer::filter(data_layer_query, Some(&filter), query.resource)
                    .map_err(|error| error.error)
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :public, :boolean, public?: true, default: false
        attribute :thing, :string, public?: true
        attribute :thing2, :decimal, public?: true
        attribute :thing3, :integer, public?: true
        attribute :thing4, :utc_datetime_usec, public?: true
        create_timestamp :created_at
    }
    calculations { calculate :doubled_thing3, :integer, expr(thing3 * 2), public?: true }
    relationships {
        belongs_to :post, AggPost, public?: true
        belongs_to :parent, AggComment, public?: true
        has_many :children, AggComment, destination_attribute: :parent_id
    }
    policies { policy always() { authorize_if expr(public == true) } }
    aggregates {
        count :count_of_children_relationship_based, :children
        count :count_of_child_posts, [:children, :post]
        count :count_of_children_resource_based, AggComment { filter expr(parent_id == parent(id)) }
    }
}
resource! {
    pub AggTenant, domain: AggDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :create] }
    attributes { uuid_primary_key :id }
}
resource! {
    pub AggPost, domain: AggDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :unpublic
        read :with_foo { prepare build(filter: [foo: true]) }
        read :public_only { prepare build(filter: [public: true]) }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :views, :integer
        attribute :public, :boolean, public?: true, default: false
        attribute :tenant, :string, public?: true
        attribute :thing, :string, public?: true
        attribute :foo, :boolean, default: false, public?: true
    }
    multitenancy { global? true  strategy :attribute  attribute :tenant }
    aggregates {
        count :count_of_comments, :comments
        count :count_of_comments_matching_actor, :comments { filter expr(thing == ^actor(:name)) }
        count :count_of_posts, [:comments, :post]
        count :count_of_comment_posts_with_matching_things, [:comments, :post] {
            join_filter :comments, expr(parent(thing) == thing)
        }
        count :count_of_posts_of_commented_replies, [:comments, :post] {
            join_filter :comments,
                expr(exists(children, public == true and exists(post, not is_nil(id))))
        }
        count :count_of_comments_unauthorized, :comments, authorize?: false
        count :count_of_comments_modify_query, :comments, read_action: :with_modify_query
        min :min_of_thing2, :comments, :thing2, authorize?: false
        first :first_comment_public_or_false, :comments, :public {
            authorize? false
            default false
        }
        first :first_unrelated_comment_public, AggComment, :public {
            authorize? false
            default true
            filter expr(thing == "unrelated-first-public")
        }
        max :max_of_thing2, :comments, :thing2, authorize?: false
        avg :average_of_thing2, :comments, :thing2, authorize?: false
        min :min_of_thing3, :comments, :thing3, authorize?: false
        max :max_of_thing3, :comments, :thing3, authorize?: false
        avg :average_of_thing3, :comments, :thing3, authorize?: false
        min :min_of_thing4, :comments, :thing4, authorize?: false
        max :max_of_thing4, :comments, :thing4, authorize?: false
        sum :sum_of_doubled_thing3, :comments, :doubled_thing3, authorize?: false
        sum :sum_of_count_of_children_relationship_based, :comments,
            :count_of_children_relationship_based
        sum :sum_of_count_of_children_resource_based, :comments, :count_of_children_resource_based
        sum :sum_of_count_of_child_posts, :comments, :count_of_child_posts
    }
    relationships { has_many :comments, AggComment, destination_attribute: :post_id, public?: true }
    policies {
        policy action([:read, :public_only]) { authorize_if expr(public == true) }
        policy action(:unpublic) { authorize_if expr(public == false) }
    }
}
resource! {
    pub AggNoPrimaryReadComment, domain: AggDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [create: :*]  read :list }
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid, public?: true
        attribute :parent_id, :uuid, public?: true
    }
    relationships {
        has_many :replies, AggNoPrimaryReadComment {
            destination_attribute :parent_id
            read_action :list
        }
    }
}
resource! {
    pub AggNoPrimaryReadPost, domain: AggDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        has_many :comments, AggNoPrimaryReadComment {
            destination_attribute :post_id
            read_action :list
        }
        has_many :comments_without_read_action, AggNoPrimaryReadComment {
            destination_attribute :post_id
        }
    }
    aggregates {
        count :comment_count, :comments, read_action: :list
        count :reply_count, [:comments, :replies], read_action: :list
        count :comment_count_without_read_action, :comments_without_read_action
    }
}

fn post(input: Map) -> Record {
    create(AggPost::resource(), input)
}
fn public_post() -> Record {
    post(map! { title: "title", public: true })
}
fn comment(input: Map) -> Record {
    create(AggComment::resource(), input)
}
fn comments(thing: &str) -> Query {
    AggComment::query().filter(expr!(thing == ^thing))
}
fn load(post: &Record, fields: &str, opts: Opts) -> Value {
    ash::load(post.clone(), fields, opts).unwrap().value(fields)
}
fn time(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}
const EARLY: &str = "2020-12-31T23:00:00Z";
const LATE: &str = "2026-01-01T00:00:00Z";

mod of_queries {
    use super::*;

    fn count(query: Query, opts: Opts) -> usize {
        let value =
            aggregate(query.clone(), AggregateKind::Count, Default::default(), opts.clone());
        let count = ash::count(query, opts).unwrap();
        assert_eq!(value.unwrap(), count.into());
        count
    }

    #[test]
    fn records_are_counted() {
        for expected in 0..3 {
            assert_eq!(count(AggPost::query(), trusted()), expected);
            assert_eq!(ash::exists(AggPost::query(), trusted()).unwrap(), expected > 0);
            post(map! { title: "title" });
        }
    }

    #[test]
    fn the_read_action_of_an_aggregate_is_used() {
        post(map! { public: true });
        post(map! { public: false });
        let public_only =
            || AggregateOpts { read_action: Some(atom!("public_only")), ..Default::default() };
        for opts in [trusted(), trusted().action("read")] {
            let count = aggregate(AggPost::query(), AggregateKind::Count, public_only(), opts);
            assert_eq!(count.unwrap(), 1.into());
        }
    }

    #[test]
    fn defaults() {
        comment(map! { thing: "all-nil", public: true });
        comment(map! { thing: "all-nil", public: true });
        for thing in ["missing", "all-nil"] {
            for kind in [AggregateKind::Min, AggregateKind::Max, AggregateKind::Sum] {
                let value = |default: Option<Value>| {
                    let options = AggregateOpts { default, ..of_field("thing3") };
                    aggregate(comments(thing), kind.clone(), options, trusted()).unwrap()
                };
                assert_eq!(value(None), Value::Nil);
                assert_eq!(value(Some("none".into())), "none".into());
            }
        }
        let options = AggregateOpts { default: Some(false.into()), ..of_field("public") };
        let first = aggregate(comments("missing"), AggregateKind::First, options, trusted());
        assert_eq!(first.unwrap(), false.into());
    }

    #[test]
    fn calculated_fields() {
        comment(map! { thing: "calculated", thing3: 1 });
        comment(map! { thing: "calculated", thing3: 2 });
        let sum = ash::sum(comments("calculated"), "doubled_thing3", trusted());
        assert_eq!(sum.unwrap(), 6.into());
        let expr = AggregateOpts {
            expr: Some(expr!(thing3 + 1)),
            expr_type: Some(("integer".into(), kw! {})),
            ..Default::default()
        };
        let sum = aggregate(comments("calculated"), AggregateKind::Sum, expr, trusted());
        assert_eq!(sum.unwrap(), 5.into());
    }

    #[test]
    fn times_are_ordered() {
        for at in [EARLY, LATE] {
            comment(map! { thing: "chrono", thing4: time(at) });
        }
        let sorted = comments("chrono").sort([("thing4", SortOrder::Desc)]);
        let first = ash::first(sorted, "thing4", trusted()).unwrap();
        assert_eq!(first, time(LATE).into());
        let extreme = |f: fn(Query, &str, Opts) -> Result<Value>| {
            f(comments("chrono"), "thing4", trusted()).unwrap()
        };
        assert_eq!(extreme(ash::max), time(LATE).into());
        assert_eq!(extreme(ash::min), time(EARLY).into());
    }

    #[test]
    fn tenants() {
        for tenant in ["foo", "foo", "bar"] {
            post(map! { title: "title", tenant: tenant });
        }
        assert_eq!(count(AggPost::query(), trusted().tenant("foo")), 2);
        assert_eq!(count(AggPost::query(), trusted()), 3);

        ash::tenant::register_converter(AggTenant::resource(), |tenant, _| tenant.value("id"));
        let tenants = [(); 2].map(|_| create(AggTenant::resource(), map! {}));
        for tenant in [&tenants[0], &tenants[0], &tenants[1]] {
            let opts = trusted().tenant(tenant);
            ash::create_input(AggPost::resource(), map! { title: "title" }, opts).unwrap();
        }
        assert_eq!(count(AggPost::query(), trusted().tenant(&tenants[0])), 2);
        assert_eq!(count(AggPost::query(), trusted().tenant(&tenants[1])), 1);
        assert_eq!(count(AggPost::query(), trusted()), 6);
    }

    #[test]
    fn sorted_and_limited_queries() {
        for i in 0..11 {
            post(map! { title: "title", public: i == 10 });
        }
        let query = AggPost::query()
            .for_read("read", (), ())
            .filter(expr!(public == true))
            .sort([("views", SortOrder::Desc)])
            .limit(1);
        assert_eq!(ash::count(query.clone(), ()).unwrap(), 1);
        assert_eq!(ash::read(query, ()).unwrap().len(), 1);
        assert_eq!(count(AggPost::query().limit(3), trusted()), 3);
        assert_eq!(count(AggPost::query().offset(10), trusted()), 1);
    }

    #[test]
    fn authorization() {
        post(map! { title: "title" });
        let authorized = || opts! { authorize: true };
        assert_eq!(count(AggPost::query(), authorized()), 0);
        assert_eq!(count(AggPost::query().for_read("unpublic", (), ()), authorized()), 1);
        assert_eq!(count(AggPost::query(), authorized().action("unpublic")), 1);
        post(map! { title: "title", public: true });
        assert_eq!(count(AggPost::query(), authorized()), 1);
    }

    #[test]
    fn related_records_can_not_be_aggregated() {
        let options = of_field("thing3");
        let path = vec![atom!("comments")];
        let sum = Aggregate::new(AggPost::resource(), "total", AggregateKind::Sum, path, options);
        let result = ash::aggregate_structs(AggPost::query(), vec![sum.unwrap()], trusted());
        let error = assert_error(result, "run the aggregate against");
        let [error] = error.errors() else { panic!("{error}") };
        assert_eq!(
            (error.kind(), error.get_field()),
            (ErrorKind::InvalidQuery, Some(atom!("path")))
        );
        assert!(error.to_string().contains("AggComment"), "{error}");
    }

    #[test]
    fn actions_of_the_query() {
        let with_foo = || AggPost::query().for_read("with_foo", (), ());
        post(map! { title: "without foo", foo: false });
        assert!(!ash::exists(with_foo(), trusted()).unwrap());
        post(map! { title: "with foo", foo: true });
        assert_eq!(ash::count(with_foo(), trusted()).unwrap(), 1);
        assert_eq!(ash::list(with_foo(), "title", trusted()).unwrap(), ["with foo".into()]);
        let query = AggPost::query().for_read("with_foo", map! { bar: "no such input" }, ());
        let error = ash::exists(query, trusted()).unwrap_err();
        assert_eq!(error.errors()[0].kind(), ErrorKind::NoSuchInput);
    }

    #[test]
    fn modified_queries() {
        for thing in ["a", "a", "b"] {
            comment(map! { thing: thing });
        }
        let query = || AggComment::query().for_read("by_thing_argument", map! { thing: "a" }, ());
        assert_eq!(ash::read(query(), trusted()).unwrap().len(), 2);
        assert_eq!(ash::count(query(), trusted()).unwrap(), 2);
        assert!(ash::exists(query(), trusted()).unwrap());
    }

    #[test]
    fn repeated_and_missing_values() {
        for (thing, thing3) in [(Some("a"), Some(1)), (Some("a"), None), (None, None)] {
            comment(map! { thing: thing, thing3: thing3 });
        }
        let sorted = || AggComment::query().sort("thing");
        let count = |opts| ash::count(AggComment, opts).unwrap();
        assert_eq!(count(trusted()), 3);
        assert_eq!(count(trusted().field("thing")), 2);
        assert_eq!(count(trusted().field("thing").uniq(true)), 1);

        let list = |opts| ash::list(sorted(), "thing", opts).unwrap();
        assert_eq!(list(trusted()), ["a", "a"].map(Value::from));
        assert_eq!(list(trusted().uniq(true)), ["a".into()]);
        assert_eq!(list(trusted().include_nil(true)), ["a".into(), "a".into(), Value::Nil]);
        assert_eq!(list(trusted().include_nil(true).uniq(true)), ["a".into(), Value::Nil]);

        let none = || AggComment::query().filter(expr!(thing == "z"));
        assert_eq!(ash::first(none(), "thing", trusted()).unwrap(), Value::Nil);
        let or_b = trusted().default_value("b");
        assert_eq!(ash::first(none(), "thing", or_b.clone()).unwrap(), "b".into());
        assert_eq!(ash::first(sorted(), "thing", or_b).unwrap(), "a".into());
        assert_eq!(ash::sum(none(), "thing3", trusted()).unwrap(), Value::Nil);
        assert_eq!(ash::sum(none(), "thing3", trusted().default_value(0)).unwrap(), 0.into());
    }
}

mod of_related_records {
    use super::*;

    #[test]
    fn false_is_a_value() {
        let post = public_post();
        assert_eq!(load(&post, "first_comment_public_or_false", trusted()), false.into());
        assert_eq!(load(&post, "first_unrelated_comment_public", trusted()), true.into());
        comment(map! { thing: "unrelated-first-public", public: false });
        assert_eq!(load(&post, "first_unrelated_comment_public", trusted()), false.into());
    }

    #[test]
    fn filters_can_use_the_actor() {
        let post = public_post();
        comment(map! { post_id: id(&post), thing: "foobar", public: true });
        let count = |name: &str| {
            let opts = opts! { actor: map! { name: name } };
            load(&post, "count_of_comments_matching_actor", opts)
        };
        assert_eq!(count("foobar"), 1.into());
        assert_eq!(count("other"), 0.into());
    }

    #[test]
    fn authorization() {
        let post = public_post();
        for public in [true, false] {
            comment(map! { post_id: id(&post), public: public });
        }
        for (authorize, count) in [(false, 2), (true, 1)] {
            let opts = opts! { authorize: authorize };
            assert_eq!(load(&post, "count_of_comments", opts.clone()), count.into());
            assert_eq!(load(&post, "count_of_comments_unauthorized", opts), 2.into());
        }
    }

    #[test]
    fn join_filters() {
        let post = post(map! { public: true, thing: "the same" });
        let field = "count_of_comment_posts_with_matching_things";
        comment(map! { post_id: id(&post), public: true, thing: "different" });
        assert_eq!(load(&post, field, trusted()), 0.into());
        comment(map! { post_id: id(&post), public: true, thing: "the same" });
        assert_eq!(load(&post, field, trusted()), 1.into());
    }

    #[test]
    fn join_filters_are_about_the_resource_at_their_path() {
        let post = public_post();
        let field = "count_of_posts_of_commented_replies";
        let parent = comment(map! { post_id: id(&post), public: true });
        assert_eq!(load(&post, field, trusted()), 0.into());
        comment(map! { post_id: id(&post), parent_id: id(&parent), public: true });
        assert_eq!(load(&post, field, trusted()), 1.into());

        let filter = expr!(exists(children, public == true and exists(post, not is_nil(id))));
        let options = AggregateOpts {
            join_filters: vec![(vec![atom!("comments")], filter)],
            ..Default::default()
        };
        let path = vec![atom!("comments"), atom!("post")];
        let aggregate =
            Aggregate::new(AggPost::resource(), "count", AggregateKind::Count, path, options);
        let scope =
            CalcScope { authorize: true, domain: Some(AggDomain::domain()), ..Default::default() };
        add_aggregate_context(aggregate.unwrap(), Some(AggPost::resource()), &scope).unwrap();
    }

    #[test]
    fn numbers_and_times() {
        let post = public_post();
        for (thing2, thing3, thing4) in [(10, 100, EARLY), (20, 200, LATE)] {
            let input = map! {
                post_id: id(&post), thing2: thing2, thing3: thing3, thing4: time(thing4),
            };
            comment(input);
        }
        comment(map! { post_id: id(&post) });
        let load = |field: &str| load(&post, field, trusted());
        for (field, value) in [
            ("min_of_thing2", 10),
            ("max_of_thing2", 20),
            ("average_of_thing2", 15),
            ("average_of_thing3", 150),
        ] {
            assert_eq!(load(field).to_string().parse::<f64>().unwrap(), value as f64, "{field}");
        }
        assert_eq!(load("min_of_thing3"), 100.into());
        assert_eq!(load("max_of_thing3"), 200.into());
        assert_eq!(load("sum_of_doubled_thing3"), 600.into());
        assert_eq!(load("min_of_thing4"), time(EARLY).into());
        assert_eq!(load("max_of_thing4"), time(LATE).into());
    }

    #[test]
    fn modified_queries() {
        let read = ash::read(AggComment::query(), trusted().action("with_modify_query"));
        assert_error(read, "Should fail!");
        let post = public_post();
        let loaded = ash::load(post.clone(), "count_of_comments_modify_query", trusted());
        assert_error(loaded, "Should fail!");

        for thing in ["c", "c", "d"] {
            comment(map! { post_id: id(&post), public: true, thing: thing });
        }
        let query = AggComment::query().for_read("by_thing_argument", map! { thing: "c" }, ());
        for authorize in [true, false] {
            let options =
                AggregateOpts { query: Some(Box::new(query.clone())), ..Default::default() };
            let query =
                AggPost::query().aggregate("c_count", AggregateKind::Count, &["comments"], options);
            let post = ash::read_one(query, opts! { authorize: authorize }).unwrap().unwrap();
            assert_eq!(aggregated(&post, "c_count"), 2.into());
        }
    }

    #[test]
    fn of_aggregates() {
        let post = public_post();
        let parent = comment(map! { post_id: id(&post), public: true });
        let children = |field: &str| load(&post, field, opts! { authorize: true });
        for (public, expected) in [(false, 0), (true, 1)] {
            comment(map! { post_id: id(&post), public: public, parent_id: id(&parent) });
            for field in [
                "sum_of_count_of_children_relationship_based",
                "sum_of_count_of_children_resource_based",
                "sum_of_count_of_child_posts",
            ] {
                assert_eq!(children(field), expected.into(), "{field}");
            }
        }
    }

    #[test]
    fn read_actions() {
        let post = create(AggNoPrimaryReadPost::resource(), map! {});
        let comment = create(AggNoPrimaryReadComment::resource(), map! { post_id: id(&post) });
        create(AggNoPrimaryReadComment::resource(), map! { parent_id: id(&comment) });
        let loaded = ash::load(post.clone(), ["comment_count", "reply_count"], ()).unwrap();
        assert_eq!(loaded["comment_count"], 1.into());
        assert_eq!(loaded["reply_count"], 1.into());
        let error = ash::load(post, "comment_count_without_read_action", ()).unwrap_err();
        assert_eq!(error.errors()[0].kind(), ErrorKind::NoReadAction);
    }

    #[test]
    fn types() {
        let aggregate = AggPost::resource().aggregate("sum_of_doubled_thing3").unwrap();
        let type_ = AggPost::resource().aggregate_type(aggregate);
        assert_eq!(type_.unwrap().0, "integer".into());
    }
}

/// Calculations that use aggregates, in a domain that requires an actor.
mod in_calculations {
    use super::*;

    domain! {
        pub AggActorDomain;
        authorization { require_actor? true }
        resources { allow_unregistered? true }
    }
    resource! {
        pub AggOne, domain: AggActorDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :quantity, :integer, public?: true }
        relationships { belongs_to :two, AggTwo, public?: true }
    }
    resource! {
        pub AggTwo, domain: AggActorDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        relationships { has_many :ones, AggOne, destination_attribute: :two_id }
        aggregates { sum :total_quantity, :ones, :quantity, default: 0 }
    }
    resource! {
        pub AggThree, domain: AggActorDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships {
            belongs_to :two, AggTwo, public?: true
            belongs_to :four, AggFour, public?: true
        }
    }
    resource! {
        pub AggFour, domain: AggActorDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        relationships { has_many :threes, AggThree, destination_attribute: :four_id }
        calculations {
            calculate :total_quantity, :integer, expr(sum(threes.two, field: :total_quantity) || 0)
        }
    }
    resource! {
        pub AggItem, domain: AggActorDomain, data_layer: Ets;
        ets { private? true }
        actions {
            defaults [:read, create: :*]
            read :for_actor {
                prepare |query, context| {
                    assert!(!context.actor().field("id").is_nil(), "an actor is needed");
                    query
                }
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :parent_id, :uuid, public?: true
            attribute :value, :integer, public?: true
            attribute :category, :atom, constraints: [one_of: [:a, :b]], public?: true
        }
    }
    resource! {
        pub AggParent, domain: AggActorDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, :create] }
        attributes { uuid_primary_key :id }
        aggregates {
            sum :sum_of_a, :items, :value { filter expr(category == :a) }
            count :count_of_b, :items { filter expr(category == :b) }
            count :count_for_actor, :items, read_action: :for_actor
        }
        calculations { calculate :combined, :integer, expr(sum_of_a + count_of_b) }
        relationships { has_many :items, AggItem, destination_attribute: :parent_id }
    }

    fn create(resource: Resource, input: Map) -> Record {
        ash::create_input(resource, input, opts! { actor: () }).unwrap()
    }

    #[test]
    fn inline_aggregates_of_aggregates() {
        let four = create(AggFour::resource(), map! {});
        let load = || {
            let four = ash::load(four.clone(), "total_quantity", opts! { actor: () });
            four.unwrap().value("total_quantity")
        };
        assert_eq!(load(), 0.into());
        let two = create(AggTwo::resource(), map! {});
        create(AggThree::resource(), map! { two_id: id(&two), four_id: id(&four) });
        for quantity in [3, 4] {
            create(AggOne::resource(), map! { quantity: quantity, two_id: id(&two) });
        }
        assert_eq!(load(), 7.into());
    }

    #[test]
    fn several_aggregates() {
        let parent = create(AggParent::resource(), map! {});
        for (value, category) in [(10, "a"), (20, "a"), (5, "b"), (15, "b")] {
            let input = map! { parent_id: id(&parent), value: value, category: category };
            create(AggItem::resource(), input);
        }
        for load in [vec!["combined", "sum_of_a", "count_of_b"], vec!["count_of_b", "combined"]] {
            let query =
                AggParent::query().for_read("read", (), opts! { actor: () }).load(load.clone());
            let parent = ash::read_one(query, opts! { actor: () }).unwrap().unwrap();
            assert_eq!(parent["combined"], 32.into());
            assert_eq!(parent["count_of_b"], 2.into());
            assert_eq!(parent["sum_of_a"].is_not_loaded(), !load.contains(&"sum_of_a"));
        }
    }

    #[test]
    fn sorts_are_given_the_actor() {
        let parent = create(AggParent::resource(), map! {});
        create(AggItem::resource(), map! { parent_id: id(&parent) });
        for actor in [Value::Nil, map! { id: 1 }.into()] {
            let query = AggParent::query().sort([("count_of_b", SortOrder::Desc)]);
            assert_eq!(ash::read(query, opts! { actor: actor }).unwrap().len(), 1);
        }
        let opts = opts! { actor: map! { id: 1 } };
        let query = AggParent::query().sort([("count_for_actor", SortOrder::Desc)]);
        assert_eq!(ash::read(query.clone(), opts.clone()).unwrap().len(), 1);
        assert_eq!(ash::count(query, opts.clone()).unwrap(), 1);
        let query = AggParent::query().distinct("count_for_actor");
        assert_eq!(ash::read(query, opts).unwrap().len(), 1);
    }
}

/// `parent(post.title)` in the filter of an aggregate has the value of the related record.
#[test]
fn filters_can_refer_to_records_that_are_related_to_the_parent() {
    let post = post(map! { title: "title" });
    let with_post = comment(map! { post_id: post["id"].clone() });
    let without_post = comment(map! {});
    for parent in [&with_post, &without_post] {
        for thing in ["title", "other"] {
            comment(map! { thing: thing, parent_id: parent["id"].clone() });
        }
    }
    let count = |comment: &Record, filter: Expr| {
        let options = AggregateOpts { filter: Some(filter), ..Default::default() };
        let query =
            AggComment::query().aggregate("n", AggregateKind::Count, &["children"], options);
        aggregated(&ash::load_query(comment.clone(), query, trusted()).unwrap(), "n")
    };
    assert_eq!(count(&with_post, expr!(thing == parent(post.title))), 1.into());
    assert_eq!(count(&without_post, expr!(thing == parent(post.title))), 0.into());
    assert_eq!(count(&with_post, expr!(is_nil(parent(post.title)))), 0.into());
    assert_eq!(count(&without_post, expr!(is_nil(parent(post.title)))), 2.into());
}
