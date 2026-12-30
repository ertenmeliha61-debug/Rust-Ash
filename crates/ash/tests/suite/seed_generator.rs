//! Tests for seeds, generators, and the helpers for tests.

use crate::support::{see, seen};
use ash::changeset::Changeset;
use ash::generator::{
    self, Gen, GeneratorOpts, SeedInput, changeset_generator, generate, generate_many,
    seed_generator, sequence,
};
use ash::prelude::*;
use ash::seed::{self, keep_nil, seed, seed_many, seed_record, skip, upsert, upsert_record};
use ash::testing::{HasErrors, assert_has_error, assert_has_error_of, refute_has_error};
use ash::value::RecordState;

domain! {
    pub SeedDomain;
    resources { allow_unregistered? true }
}

domain! {
    pub SeedOtherDomain;
    resources { resource SeedRating }
}
resource! {
    pub SeedRating, domain: SeedOtherDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :rating, :integer, public?: true }
    relationships { belongs_to :post, SeedPost, domain: SeedDomain, public?: true }
    actions { default_accept :*  defaults [:read, create: :*] }
}

struct Recorder;
impl ash::notifier::Notifier for Recorder {
    fn notify(&self, notification: &ash::notifier::Notification) {
        see(notification.action_name().unwrap().to_string());
    }
}

resource! {
    pub SeedAuthor, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, default: "Fred", public?: true
        attribute :score, :integer, public?: true
    }
    relationships {
        has_many :posts, SeedPost { destination_attribute :author_id  public? true }
        has_one :latest_post, SeedPost {
            destination_attribute :author_id
            sort [inserted_at: :desc]
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :new_post {
            require_atomic? false
            argument :posts, {:array, :map}, allow_nil?: false
            change manage_relationship(:posts, type: :create)
        }
        update :new_private_post {
            require_atomic? false
            argument :posts, {:array, :map} { allow_nil? false  public? false }
            change manage_relationship(:posts, type: :create)
        }
        create :scoped {
            accept [:name]
            change |changeset, _| {
                let marker = changeset.context.get_atom("marker").cloned();
                let scope = changeset.context.get_atom("scope_id").cloned();
                let name = changeset.get_attribute("name");
                let custom = changeset.context.get_atom("custom").cloned();
                changeset
                    .force_change_attribute("score", scope)
                    .force_change_attribute("name", marker.or(custom))
                    .set_context(map! { shared: map! { marker: name } })
            }
        }
    }
}
resource! {
    pub SeedPost, domain: SeedDomain, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
        timestamps()
    }
    relationships {
        belongs_to :author, SeedAuthor, public?: true
        has_many :ratings, SeedRating {
            destination_attribute :post_id
            domain SeedOtherDomain
            public? true
        }
        many_to_many :categories, SeedCategory {
            through SeedPostCategory
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :category_id
            public? true
        }
    }
    identities { identity :title, [:title], pre_check_with: SeedDomain }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :search {
            argument :title_filter, :string
            argument :limit, :integer { allow_nil? false  constraints [min: 1, max: 5] }
        }
        create :with_secret {
            argument :secret, :string { public? false  allow_nil? false }
        }
        destroy :destroy_with_reason {
            argument :reason, :string
            argument :confirmed, :boolean, default: false
        }
    }
}
resource! {
    /// The change that manages its posts belongs to all updates.
    pub SeedGlobalAuthor, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, default: "Fred", public?: true
    }
    relationships { has_many :posts, SeedPost { destination_attribute :author_id } }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :new_post {
            require_atomic? false
            argument :posts, {:array, :map}, allow_nil?: false
        }
    }
    changes { change manage_relationship(:posts, type: :create), on: [:update] }
}
resource! {
    pub SeedEmbedded, data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub SeedPostCategory, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    relationships {
        belongs_to :post, SeedPost { primary_key? true  allow_nil? false }
        belongs_to :category, SeedCategory { primary_key? true  allow_nil? false }
    }
    actions { defaults [:read] }
}
resource! {
    pub SeedCategory, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read] }
}
resource! {
    pub SeedTenantUser, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :org_id, :string
    }
    actions { defaults [:read] }
}
resource! {
    pub SeedContextUser, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships { has_one :profile, SeedContextProfile { destination_attribute :user_id } }
    actions { defaults [:read] }
}
resource! {
    pub SeedContextProfile, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context }
    attributes {
        uuid_primary_key :id
        attribute :image, :string, public?: true
        attribute :user_id, :uuid
    }
    actions { defaults [:read] }
}
resource! {
    pub SeedRequired, domain: SeedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :required_attr, :string { public? true  allow_nil? false }
        attribute :defaulted_attr, :string { public? true  default "default value" }
        attribute :regular_required, :string { public? true  allow_nil? false }
    }
    actions {
        create :create {
            primary? true
            accept :*
            allow_nil_input [:required_attr]
            require_attributes [:defaulted_attr]
        }
        defaults [:read]
    }
}

/// Reads through the data layer, without an action.
fn stored(query: impl Into<Query>) -> Vec<Record> {
    let query = query.into();
    let data_layer_query = query.data_layer_query().unwrap();
    ash::data_layer::run_query(data_layer_query, query.resource).map_err(AshError::from).unwrap()
}
fn stored_one(record: &Record) -> Record {
    let query = Query::new(record.resource).set_tenant(record.metadata.get_atom("tenant").cloned());
    let mut records = stored(query.filter(record.primary_key()));
    assert_eq!(records.len(), 1);
    records.remove(0)
}
fn names(records: &[Record], field: &str) -> Vec<String> {
    let mut names: Vec<String> = records.iter().map(|r| r.value(field).to_string()).collect();
    names.sort();
    names
}

mod seeds {
    use super::*;

    #[test]
    fn from_input_and_from_records() {
        let post = seed(SeedPost, map! { title: "seeded" }, ()).unwrap();
        assert_eq!(post["title"], "seeded".into());
        assert_eq!(post.state, RecordState::Loaded);
        assert!(!post["inserted_at"].is_nil());
        assert_eq!(stored_one(&post)["title"], "seeded".into());

        let post = Record::build(SeedPost::resource(), map! { title: "built" });
        let post = seed_record(post, ()).unwrap();
        assert_eq!(stored_one(&post)["title"], "built".into());
        // A record that was loaded is left alone.
        assert_eq!(seed_record(post.clone(), ()).unwrap(), post);
        assert_eq!(stored(SeedPost).len(), 2);
    }

    #[test]
    fn defaults_and_markers() {
        let name = |input: Map| seed(SeedAuthor, input, ()).unwrap().value("name");
        assert_eq!(name(map! {}), "Fred".into());
        assert_eq!(name(map! { name: skip() }), "Fred".into());
        assert_eq!(name(map! { name: keep_nil() }), Value::Nil);
        assert_eq!(name(map! { ("name"): "Ted" }), "Ted".into());

        let author = Record::build(SeedAuthor::resource(), ());
        assert_eq!(seed_record(author, ()).unwrap().value("name"), "Fred".into());
        let author = Record::build(SeedAuthor::resource(), map! { name: keep_nil() });
        assert_eq!(seed_record(author, ()).unwrap().value("name"), Value::Nil);
    }

    #[test]
    fn invalid_input_is_an_error() {
        let error = seed(SeedAuthor, map! { score: "many" }, ()).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert!(error.has_kind(ErrorKind::InvalidAttribute));
        assert!(stored(SeedAuthor).is_empty());
    }

    #[test]
    fn related_records_are_created() {
        let category = |name: &str| Record::build(SeedCategory::resource(), map! { name: name });
        let post = seed(
            SeedPost,
            map! {
                title: "seeded",
                author: map! { name: "ted dansen" },
                categories: list![category("foo"), map! { name: "bar" }],
                ratings: list![map! { rating: 1 }, map! { rating: 2 }],
            },
            (),
        )
        .unwrap();
        assert_eq!(post.related("author").unwrap()["name"], "ted dansen".into());
        assert_eq!(names(&post.related_list("categories"), "name"), ["bar", "foo"]);

        let author = &stored(SeedAuthor)[0];
        assert_eq!(stored_one(&post)["author_id"], author["id"]);
        let joins = stored(SeedPostCategory);
        assert_eq!(joins.len(), 2);
        assert!(joins.iter().all(|join| join["post_id"] == post["id"]));
        assert_eq!(names(&stored(SeedCategory), "name"), ["bar", "foo"]);
        assert_eq!(names(&post.related_list("ratings"), "rating"), ["1", "2"]);
        let loaded = ash::load(stored_one(&post), ["author", "categories", "ratings"], ()).unwrap();
        assert_eq!(loaded.related("author").unwrap()["name"], "ted dansen".into());
        assert_eq!(names(&loaded.related_list("categories"), "name"), ["bar", "foo"]);
        assert_eq!(names(&loaded.related_list("ratings"), "rating"), ["1", "2"]);

        // The related records are the same ones when what was loaded is used for another post.
        let input = ["author", "categories", "ratings"].map(|name| (name, loaded[name].clone()));
        let input: Map =
            input.into_iter().map(|(name, value)| (Value::atom(name), value)).collect();
        seed(SeedPost, input.with("title", "seeded2"), ()).unwrap();
        assert_eq!((stored(SeedAuthor).len(), stored(SeedRating).len()), (1, 2));
        assert_eq!(stored(SeedCategory).len(), 2);

        let author = seed(
            SeedAuthor,
            map! {
                posts: list![map! { title: "a" }, map! { title: "b" }],
                latest_post: map! { title: "c" },
            },
            (),
        )
        .unwrap();
        assert_eq!(names(&author.related_list("posts"), "title"), ["a", "b"]);
        assert_eq!(author.related("latest_post").unwrap()["title"], "c".into());
        let query =
            Query::new(SeedPost::resource()).filter(expr!(author_id == ^author["id"].clone()));
        assert_eq!(names(&stored(query), "title"), ["a", "b", "c"]);
    }

    #[test]
    fn loaded_records_are_reused() {
        let author = seed(SeedAuthor, map! { name: "ted" }, ()).unwrap();
        let category = seed(SeedCategory, map! { name: "foo" }, ()).unwrap();
        let input = map! { author: &author, categories: list![&category] };
        let first = seed(SeedPost, input.clone().with("title", "1"), ()).unwrap();
        seed(SeedPost, input.with("title", "2"), ()).unwrap();
        assert_eq!(stored(SeedPost).len(), 2);
        assert_eq!(stored(SeedAuthor).len(), 1);
        assert_eq!(stored(SeedCategory).len(), 1);

        // It is moved to its new owner.
        let other = seed(SeedAuthor, map! { posts: list![&first] }, ()).unwrap();
        assert_eq!(stored_one(&first)["author_id"], other["id"]);
        assert_eq!(stored(SeedPost).len(), 2);
    }

    #[test]
    fn the_wrong_kind_of_related_record() {
        let author = Record::build(SeedAuthor::resource(), ());
        let error = seed(SeedPost, map! { categories: list![author] }, ()).unwrap_err();
        assert!(error.to_string().contains("Cannot seed"), "{error}");
    }

    #[test]
    fn many() {
        let posts = seed_many(SeedPost, [map! { title: "a" }, map! { title: "b" }], ()).unwrap();
        assert_eq!(names(&posts, "title"), ["a", "b"]);
    }

    #[test]
    fn attribute_multitenancy() {
        let opts = || Opts::new().tenant("org_1");
        let user = seed(SeedTenantUser, map! { name: "User" }, opts()).unwrap();
        assert_eq!(user["org_id"], "org_1".into());
        assert_eq!(user.get_metadata("tenant"), Some(&"org_1".into()));

        seed::update(&user, map! { name: "User1" }, ()).unwrap();
        assert_eq!(stored_one(&user)["name"], "User1".into());

        let mut without_tenant = user.clone();
        without_tenant.put_metadata("tenant", Value::Nil);
        let updated = seed::update(&without_tenant, map! { name: "User2" }, opts()).unwrap();
        assert_eq!(updated.get_metadata("tenant"), Some(&"org_1".into()));
        assert_eq!(stored_one(&user)["name"], "User2".into());
        let other = Query::new(SeedTenantUser::resource()).set_tenant("org_2");
        assert!(ash::read(other, ()).unwrap().into_records().is_empty());
    }

    #[test]
    fn context_multitenancy_applies_to_related_records() {
        let input = map! { name: "User", profile: map! { image: "x.png" } };
        let user = seed(SeedContextUser, input, Opts::new().tenant("org_1")).unwrap();
        let in_tenant = |resource: Resource, tenant: &str| {
            stored(Query::new(resource).set_tenant(tenant)).len()
        };
        for resource in [SeedContextUser::resource(), SeedContextProfile::resource()] {
            assert_eq!(in_tenant(resource, "org_1"), 1);
            assert_eq!(in_tenant(resource, "org_2"), 0);
        }
        let updated = seed::update(&user, map! { name: "New" }, ()).unwrap();
        assert_eq!(updated["name"], "New".into());
    }

    #[test]
    fn upserts() {
        let input = |contents: &str| map! { title: "upsert", contents: contents };
        let post = upsert(SeedPost, input("old"), None, ()).unwrap();
        assert_eq!(stored_one(&post)["contents"], "old".into());

        let new = Record::build(SeedPost::resource(), input("new"));
        upsert_record(new, Some("title"), ()).unwrap();
        assert_eq!(stored(SeedPost).len(), 1);
        assert_eq!(stored_one(&post)["contents"], "new".into());

        let error = upsert(SeedPost, input("x"), Some("nope"), ()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoIdentityFound);
    }

    #[test]
    fn updates() {
        let author = seed(SeedAuthor, map! { name: "a", score: 1 }, ()).unwrap();
        let updated =
            seed::update(&author, map! { score: 2, posts: list![map! { title: "x" }] }, ())
                .unwrap();
        assert_eq!(updated["score"], 2.into());
        assert_eq!(stored_one(&author)["name"], "a".into());
        assert_eq!(stored(SeedPost)[0]["author_id"], author["id"]);
    }
}

mod inputs {
    use super::*;

    #[test]
    fn action_input_is_valid() {
        for input in generator::action_input(SeedPost, "search", ()).sample_many(100) {
            let query = Query::new(SeedPost::resource()).for_read("search", input.clone(), ());
            assert!(query.valid, "{input:?}: {:?}", query.errors);
            ash::read(query, ()).unwrap();
        }
        assert_eq!(generator::action_input(SeedPost, "read", ()).sample(), map! {});
        for input in generator::action_input(SeedPost, "create", ()).sample_many(100) {
            let changeset =
                Changeset::for_create(SeedPost::resource(), "create", input.clone(), ());
            assert!(changeset.valid, "{input:?}: {:?}", changeset.errors);
        }
        for input in generator::action_input(SeedAuthor, "create", ()).sample_many(50) {
            ash::create_input(SeedAuthor, input, ()).unwrap();
        }
        let named = generator::action_input(SeedAuthor, "create", map! { name: "given" });
        for input in named.sample_many(20) {
            assert_eq!(ash::create_input(SeedAuthor, input, ()).unwrap()["name"], "given".into());
        }
    }

    #[test]
    fn overrides_and_what_can_be_left_out() {
        let generator =
            generator::action_input(SeedPost, "search", map! { title_filter: "x", unknown: 1 });
        for input in generator.sample_many(20) {
            assert_eq!(input.get_atom("title_filter"), Some(&"x".into()));
            assert!(!input.has_name("unknown"));
            assert!(input.has_name("limit"));
        }
        let inputs = generator::action_input(SeedRequired, "create", ()).sample_many(50);
        assert!(inputs.iter().all(|input| input.has_name("regular_required")));
        assert!(inputs.iter().any(|input| !input.has_name("required_attr")));
    }

    #[test]
    fn input_for_existing_records() {
        let post = seed(SeedPost, map! { title: "a" }, ()).unwrap();
        for input in generator::action_input(SeedPost, "update", ()).sample_many(50) {
            let changeset = Changeset::for_update(&post, "update", input, ());
            ash::update(changeset, ()).unwrap();
        }
        let given = generator::action_input(SeedPost, "update", map! { title: "updated" });
        let changeset = Changeset::for_update(&post, "update", given.sample(), ());
        assert_eq!(ash::update(changeset, ()).unwrap()["title"], "updated".into());

        let reasons = map! { reason: "test", confirmed: true };
        let given = generator::action_input(SeedPost, "destroy_with_reason", reasons);
        assert_eq!(given.sample(), map! { reason: "test", confirmed: true });
        let any = generator::action_input(SeedPost, "destroy_with_reason", ());
        for input in [given.sample_many(5), any.sample_many(20)].concat() {
            let post = seed(SeedPost, map! {}, ()).unwrap();
            let changeset = Changeset::for_destroy(&post, "destroy_with_reason", input, ());
            ash::destroy(changeset, ()).unwrap();
        }
        assert_eq!(generator::action_input(SeedPost, "destroy", ()).sample(), map! {});
    }

    #[test]
    fn input_of_global_changes_is_managed_as_well() {
        for input in generator::action_input(SeedGlobalAuthor, "new_post", ()).sample_many(20) {
            assert!(!input.has_name("posts"), "{input:?}");
        }
    }

    #[test]
    #[should_panic(expected = "SeedAuthor.jeremy_bearimy")]
    fn unknown_actions() {
        changeset_generator(SeedAuthor, "jeremy_bearimy", GeneratorOpts::new());
    }

    #[test]
    fn seed_input() {
        let generator = generator::seed_input(
            SeedAuthor,
            map! { posts: Gen::list_of(Gen::fixed_map(map! { title: "x" }), 1..=5) },
        );
        for input in generator.sample_many(20) {
            let author = seed(SeedAuthor, input, ()).unwrap();
            assert!((1..=5).contains(&author.related_list("posts").len()));
        }
        assert_eq!(generator::seed_many(SeedAuthor, 5, ()).unwrap().len(), 5);
        let nil = generator::seed(SeedAuthor, map! { name: keep_nil() }).unwrap();
        assert_eq!(nil["name"], Value::Nil);
        let default = generator::seed(SeedAuthor, map! { name: skip() }).unwrap();
        assert_eq!(default["name"], "Fred".into());
    }

    #[test]
    fn queries_and_changesets() {
        let query = generator::query(SeedPost, "search", map! { limit: 2 }, ());
        assert_eq!(query.get_argument("limit"), 2.into());
        ash::read(query, ()).unwrap();
        assert_eq!(generator::many_queries(SeedPost, "search", 3, (), ()).len(), 3);
        let changesets = generator::many_changesets(SeedPost, "create", 5, (), ());
        assert!(changesets.len() == 5 && changesets.iter().all(|changeset| changeset.valid));
        let changeset = generator::changeset(SeedPost, "create", map! { title: "x" }, ());
        assert_eq!(changeset.get_attribute("title"), "x".into());
        ash::create(changeset, ()).unwrap();
        for changeset in generator::many_changesets(SeedAuthor, "create", 5, (), ()) {
            ash::create(changeset, ()).unwrap();
        }
        assert_eq!(stored(SeedAuthor).len(), 5);
    }
}

#[test]
fn strings_are_long_enough_after_trimming() {
    let constraints = kw! { min_length: 5, "trim?": true };
    let constraints = ash::types::init(&"string".into(), constraints).unwrap();
    let generator = ash::types::generator(&"string".into(), &constraints).unwrap();
    for value in generator.sample_many(100) {
        let result = ash::types::cast(&"string".into(), value.clone(), &constraints);
        assert!(result.is_ok(), "{value:?}: {result:?}");
    }
}

#[test]
fn values_that_are_generated_once_belong_to_a_thread() {
    let once = |value: i64| generator::once("per_thread", move || value).sample();
    assert_eq!((once(1), once(2)), (1.into(), 1.into()));
    let other = std::thread::spawn(move || once(2)).join().unwrap();
    assert_eq!(other, 2.into());
}

/// Values of built in types.
#[test]
fn types_generate_what_they_accept() {
    // These need constraints.
    let skipped = ["range", "encrypted", "hmac", "union", "struct", "keyword", "tuple"];
    let mut without_generator = vec![];
    for (name, type_) in ash::types::registry::short_names() {
        if skipped.contains(&name.as_str()) {
            continue;
        }
        for type_ in [type_.clone(), TypeRef::array(type_)] {
            let constraints = ash::types::init(&type_, kw! {}).unwrap();
            let Some(generator) = ash::types::generator(&type_, &constraints) else {
                without_generator.push(name);
                continue;
            };
            for value in generator.sample_many(50) {
                let result = ash::types::cast(&type_, value.clone(), &constraints);
                assert!(result.is_ok(), "{type_:?} does not accept {value:?}: {result:?}");
            }
        }
    }
    without_generator.sort();
    without_generator.dedup();
    assert_eq!(without_generator, ["file", "function", "module", "term"]);
}

mod seed_generators {
    use super::*;

    fn post(name: &'static str, overrides: Map) -> Gen<Record> {
        let input = map! { title: sequence(name, |i| format!("Post {i}")) };
        let opts = GeneratorOpts::new().overrides(overrides);
        seed_generator((SeedPost::resource(), input), opts)
    }

    #[test]
    fn one_and_many() {
        assert_eq!(generate(post("one", ().into())).unwrap()["title"], "Post 0".into());
        let posts = generate_many(post("one", ().into()), 2).unwrap();
        assert_eq!(names(&posts, "title"), ["Post 1", "Post 2"]);
        let overridden = generate(post("one", map! { title: "x" })).unwrap();
        assert_eq!(overridden["title"], "x".into());
        assert_eq!(stored(SeedPost).len(), 4);
    }

    #[test]
    fn from_a_record() {
        let author = Record::build(SeedAuthor::resource(), map! { score: 3 });
        let opts = GeneratorOpts::new().overrides(map! { name: Gen::member_of(["a", "b"]) });
        let author = generate(seed_generator(author, opts)).unwrap();
        assert_eq!(author["score"], 3.into());
        assert!(["a", "b"].contains(&author["name"].as_str().unwrap()));
        // Generating a stored record does nothing.
        assert_eq!(generate(author.clone()).unwrap(), author);
    }

    #[test]
    fn after_action() {
        let opts = GeneratorOpts::new().after_action(|author| {
            seed(SeedPost, map! { title: "x", author: &author }, ())?;
            Ok(author.with("score", 100))
        });
        let generator = seed_generator((SeedAuthor::resource(), map! {}), opts);
        let authors = generate_many(generator, 2).unwrap();
        assert!(authors.iter().all(|author| author["score"] == 100.into()));
        assert_eq!(stored(SeedPost).len(), 2);
    }

    #[test]
    fn values_can_be_shared() {
        let input = SeedInput::with(|uses| {
            let name = uses.get_atom("name");
            let post = map! { title: name, contents: name };
            Record::build(SeedPost::resource(), post).into()
        });
        let opts = GeneratorOpts::new().uses(map! { name: sequence("shared", |i| i.to_string()) });
        for post in generate_many(seed_generator(input, opts), 3).unwrap() {
            assert_eq!(post["title"], post["contents"]);
        }
    }

    #[test]
    fn the_tenant_is_used() {
        let opts = GeneratorOpts::new().opts(Opts::new().tenant("org_1"));
        let user = generate(seed_generator((SeedTenantUser::resource(), map! {}), opts)).unwrap();
        assert_eq!(user["org_id"], "org_1".into());
    }

    #[test]
    fn invalid_input() {
        for error in [
            generate(post("invalid", map! { title: map! { a: "b" } })).unwrap_err(),
            generate_many(post("invalid", map! { title: map! { a: "b" } }), 2).unwrap_err(),
        ] {
            assert_eq!(error.class(), ErrorClass::Invalid);
            assert!(error.to_string().contains("Invalid value provided for title"), "{error}");
        }
    }

    #[test]
    fn the_rest_can_be_left_out() {
        let author = |attributes: SeedInput, opts: GeneratorOpts| {
            generate(seed_generator(attributes, opts.generate_rest(false))).unwrap()
        };
        let given = |input: Map| SeedInput::from((SeedAuthor::resource(), input));
        let record = author(given(map! {}), GeneratorOpts::new());
        assert_eq!((&record["name"], &record["score"]), (&"Fred".into(), &Value::Nil));
        let overrides = GeneratorOpts::new().overrides(map! { name: "Custom" });
        assert_eq!(author(given(map! { score: 1 }), overrides)["name"], "Custom".into());
        let input = SeedInput::with(|uses| {
            (SeedAuthor::resource(), map! { name: uses.get_atom("name") }).into()
        });
        let uses = GeneratorOpts::new().uses(map! { name: Gen::constant("Generated") });
        let record = author(input, uses);
        assert_eq!((&record["name"], &record["score"]), (&"Generated".into(), &Value::Nil));
        // Without the option everything is generated, or attributes that are required would be missing
        for opts in [GeneratorOpts::new, || GeneratorOpts::new().generate_rest(true)] {
            let required = SeedInput::from((SeedRequired::resource(), map! {}));
            for record in generate_many(seed_generator(required, opts()), 5).unwrap() {
                assert!(!record["regular_required"].is_nil());
            }
        }
    }

    fn without_rest(attributes: Map) -> Record {
        let opts = GeneratorOpts::new().generate_rest(false);
        generate(seed_generator((SeedRequired::resource(), attributes), opts)).unwrap()
    }
    #[test]
    fn only_what_is_given() {
        let record = without_rest(map! { defaulted_attr: "x", regular_required: "y" });
        assert_eq!(record["required_attr"], Value::Nil);
        assert_eq!(record["defaulted_attr"], "x".into());
    }
    #[test]
    #[should_panic(expected = "SeedRequired is required and has no default")]
    fn attributes_required_by_the_action() {
        without_rest(map! { regular_required: "y" });
    }
    #[test]
    #[should_panic(expected = "Attribute :regular_required on")]
    fn attributes_required_by_the_resource() {
        without_rest(map! { defaulted_attr: "x" });
    }
}

mod changeset_generators {
    use super::*;

    #[test]
    fn options_reach_the_changeset() {
        let opts = GeneratorOpts::new()
            .uses(map! { title: sequence("changesets", |i| format!("Post {i}")) })
            .defaults_with(|uses| map! { title: uses.get_atom("title") })
            .private_arguments_with(|uses| map! { secret: uses.get_atom("title") })
            .overrides(map! { ("contents"): "x" })
            .opts(Opts::new().actor(Gen::constant("me")).context(map! { key: 1 }));
        let changesets = changeset_generator(SeedPost, "with_secret", opts).sample_many(2);
        for (index, changeset) in changesets.iter().enumerate() {
            assert!(changeset.valid, "{:?}", changeset.errors);
            assert_eq!(changeset.get_attribute("title"), format!("Post {index}").into());
            assert_eq!(changeset.get_argument("secret"), changeset.get_attribute("title"));
            assert_eq!(changeset.get_attribute("contents"), "x".into());
            assert_eq!(changeset.private.actor, Some("me".into()));
            assert_eq!(changeset.context.get_atom("key"), Some(&1.into()));
        }
    }

    fn post(overrides: Map) -> Gen<Changeset> {
        let defaults = map! { title: sequence("created", |i| format!("Post {i}")) };
        let opts = GeneratorOpts::new().defaults(defaults).overrides(overrides);
        changeset_generator(SeedPost, "create", opts)
    }
    #[test]
    fn one_and_many() {
        assert_eq!(generate(post(().into())).unwrap()["title"], "Post 0".into());
        let posts = generate_many(post(().into()), 2).unwrap();
        assert_eq!(names(&posts, "title"), ["Post 1", "Post 2"]);
        assert_eq!(seen(), ["create"; 3]);
    }
    #[test]
    fn embedded_resources() {
        let opts = GeneratorOpts::new().overrides(map! { name: "a" });
        let embedded = changeset_generator(SeedEmbedded, "create", opts);
        assert_eq!(generate(embedded).unwrap()["name"], "a".into());
        generator::action_input(SeedEmbedded, "create", ()).sample_many(5);
    }
    #[test]
    fn errors() {
        let invalid = || post(map! { title: map! { a: 1 } });
        for error in [generate(invalid()).err(), generate_many(invalid(), 2).err()] {
            let error = error.unwrap();
            assert!(error.to_string().contains("Invalid value provided for title"), "{error}");
        }
    }
    #[test]
    fn after_action() {
        let opts = || GeneratorOpts::new().after_action(|post| Ok(post.with("contents", "after")));
        let generator = || changeset_generator(SeedPost, "create", opts());
        assert_eq!(generate(generator()).unwrap()["contents"], "after".into());
        for post in generate_many(generator(), 2).unwrap() {
            assert_eq!(post["contents"], "after".into());
        }
    }
}

/// Generators for the input of `manage_relationship`.
mod managed {
    use super::*;

    fn author() -> Record {
        generate(changeset_generator(SeedAuthor, "create", GeneratorOpts::new())).unwrap()
    }
    fn uses() -> GeneratorOpts {
        let post = generator::action_input(SeedPost, "create", map! { title: "managed" });
        GeneratorOpts::new().uses(map! { post: post.map(Value::from) })
    }
    fn posts(uses: &Map) -> Map {
        map! { posts: list![uses.get_atom("post").unwrap()] }
    }

    #[test]
    fn arguments_have_to_be_given() {
        let input = generator::action_input(SeedAuthor, "new_post", ()).sample_many(20);
        assert!(input.iter().all(|input| !input.has_name("posts")));

        let author = author();
        let opts = uses().defaults_with(posts);
        let author = generate(changeset_generator(&author, "new_post", opts)).unwrap();
        assert_eq!(names(&author.related_list("posts"), "title"), ["managed"]);
    }

    #[test]
    fn private_arguments() {
        let author = author();
        let opts = uses().private_arguments_with(posts);
        let author = generate(changeset_generator(&author, "new_private_post", opts)).unwrap();
        assert_eq!(names(&author.related_list("posts"), "title"), ["managed"]);
    }

    #[test]
    fn only_the_given_context_is_used_for_a_batch() {
        let generator = || {
            let context = map! { shared: map! { scope_id: 42 }, custom: "no marker" };
            let opts = GeneratorOpts::new()
                .defaults(map! { name: sequence("scoped", |i| format!("Thing {i}")) })
                .opts(Opts::new().context(context));
            changeset_generator(SeedAuthor, "scoped", opts)
        };
        let mut authors = vec![generate(generator()).unwrap()];
        authors.extend(generate_many(generator(), 3).unwrap());
        // A marker would have been set by the change for another record.
        for author in authors {
            assert_eq!(author["score"], 42.into());
            assert_eq!(author["name"], "no marker".into());
        }
    }
}

mod helpers {
    use super::*;

    fn invalid() -> Query {
        Query::new(SeedPost::resource()).load("nope")
    }

    #[test]
    fn errors_are_found() {
        let is_invalid_load = |error: &AshError| error.kind() == ErrorKind::InvalidLoad;
        assert_eq!(assert_has_error(invalid(), is_invalid_load).kind(), ErrorKind::InvalidLoad);
        assert_has_error_of(invalid(), Some(ErrorClass::Invalid), is_invalid_load);
        let result: Result<()> = Err(invalid().to_error().unwrap());
        assert_has_error(&result, is_invalid_load);
        refute_has_error(invalid(), |error| error.kind() == ErrorKind::NotFound);
        refute_has_error(&result, |error| error.kind() == ErrorKind::NotFound);
        refute_has_error(Ok(()), |_| true);
    }
    /// The message of the panic for a changeset, and for the result of its action.
    fn messages(assert: impl Fn(&dyn HasErrors)) -> [String; 2] {
        let changeset = Changeset::for_create(SeedPost, "create", map! { nope: 1 }, ());
        let result = ash::create(changeset.clone(), ());
        let subjects: [&dyn HasErrors; 2] = [&changeset, &result];
        subjects.map(|subject| {
            let run = std::panic::AssertUnwindSafe(|| assert(subject));
            let panic = std::panic::catch_unwind(run).expect_err("an assertion that fails");
            panic.downcast_ref::<String>().unwrap().clone()
        })
    }
    #[test]
    fn failures_say_what_was_expected() {
        let forbidden = Some(ErrorClass::Forbidden);
        let [changeset, result] = messages(|subject| {
            assert_has_error_of(subject, forbidden, |_| true);
        });
        let expected = "to have errors of class Forbidden, got: Invalid";
        assert_eq!(changeset, format!("Expected the changeset {expected}"));
        assert_eq!(result, format!("Expected the value {expected}"));
        for class in [None, Some(ErrorClass::Invalid)] {
            let messages = messages(|subject| {
                assert_has_error_of(subject, class, |_| false);
            });
            for message in messages {
                let expected = "Expected at least one error to match the provided callback";
                assert!(message.starts_with(expected), "{message}");
            }
        }
        for message in messages(|subject| refute_has_error(subject, |_| true)) {
            let expected = "Expected no errors to match the provided callback";
            assert!(message.starts_with(expected), "{message}");
        }
    }
    #[test]
    #[should_panic(expected = "but it had no errors")]
    fn without_errors() {
        assert_has_error(Query::new(SeedPost::resource()), |_| true);
    }
    #[test]
    #[should_panic(expected = "Expected the query to have errors of class Forbidden")]
    fn with_another_class() {
        assert_has_error_of(invalid(), Some(ErrorClass::Forbidden), |_| true);
    }
    #[test]
    #[should_panic(expected = "Expected no errors to match")]
    fn with_an_unexpected_error() {
        refute_has_error(invalid(), |_| true);
    }

    #[test]
    fn metadata_is_ignored() {
        let author = seed(SeedAuthor, map! { name: "a" }, ()).unwrap();
        let mut other = author.clone();
        other.put_metadata("read_by", "someone");
        let nested = |author: &Record| Record::new(SeedPost::resource()).with("author", author);
        ash::assert_stripped_eq!(nested(&author), nested(&other));
        ash::assert_stripped_ne!(author, other.clone().with("name", "b"));
        ash::assert_stripped_in!(other, vec![author.clone()]);
        ash::assert_stripped_not_in!(author, Vec::<Record>::new());
        assert_eq!(other.state, RecordState::Loaded);
        let stripped = ash::testing::strip_metadata(&other);
        assert!(stripped.metadata.is_empty() && stripped.state == RecordState::Built);
    }

    #[test]
    fn metadata_is_ignored_wherever_it_is() {
        let read = |marker: &str| {
            let mut record = Record::new(SeedAuthor::resource()).with("name", "a");
            record.put_metadata("read_by", marker);
            let value = Value::from(record.clone());
            let page = ash::page::PageOpts::new().limit(1);
            let mut page = ash::read(Query::new(SeedPost).page(page), ()).unwrap();
            if let ash::page::Results::Page(page) = &mut page {
                page.results = vec![record.clone()];
            }
            let values = vec![
                value.clone(),
                Value::tuple(vec![value.clone(), Value::tuple(vec![value.clone()])]),
                list![&value, list![&value]],
                map! { user: &value, nested: map! { user: &value } }.into(),
                kw! { user: value.clone() }.into(),
                record.with("related", list![value]).into(),
            ];
            (values, page)
        };
        let ((left, left_page), (right, right_page)) = (read("one"), read("other"));
        for (left, right) in left.into_iter().zip(right) {
            ash::assert_stripped_eq!(left, right);
        }
        let stripped = [left_page, right_page].map(|page| ash::testing::strip_metadata(&page));
        assert!(stripped.iter().all(|results| results.page().is_some()));
        let [left, right] = stripped.map(|results| results.into_records());
        assert!(left[0].metadata.is_empty());
        assert_eq!(left, right);
        for value in [
            Value::Nil,
            42.into(),
            2.5.into(),
            true.into(),
            false.into(),
            Value::atom("atom"),
            "string".into(),
            list![],
            Value::tuple(Vec::<Value>::new()),
            map! { id: 1, name: "Test" }.into(),
        ] {
            assert_eq!(ash::testing::strip_metadata(&value), value);
        }
    }

    #[test]
    fn pages_only_lose_the_metadata_of_their_records() {
        use ash::page::PageOpts;
        for index in 0..3 {
            seed(SeedPost, map! { title: format!("{index}") }, ()).unwrap();
        }
        let first = ash::read(Query::new(SeedPost).page(PageOpts::new().limit(1)), ()).unwrap();
        let after = ash::page::Page::keyset_of(&first[0]).unwrap().to_owned();
        for (options, count) in [
            (PageOpts::new().limit(2).offset(0).count(true), 2),
            (PageOpts::new().limit(1).after(after), 1),
            (PageOpts::new().limit(2).offset(5), 0),
        ] {
            let page = ash::read(Query::new(SeedPost).page(options), ()).unwrap();
            let page = page.into_page().unwrap();
            assert_eq!(page.len(), count);
            assert!(page.iter().all(|record| !record.metadata.is_empty()));
            let stripped = ash::testing::strip_metadata(&page);
            assert!(stripped.iter().all(|record| record.metadata.is_empty()));
            let details = |page: &ash::page::Page| {
                (page.type_, page.limit, page.offset, page.after.clone(), page.count, page.more)
            };
            assert_eq!(details(&stripped), details(&page));
            ash::assert_stripped_eq!(stripped.results, page.results);
        }
    }
}
