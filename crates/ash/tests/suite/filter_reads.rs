//! Tests for reading with filters.

use ash::data_layer::ets::Ets;
use ash::data_layer::{DataLayer, DlQuery, DlResult, Feature};
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::sort::Sort;

resource! {
    pub ReadsUser, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.User";
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :special, :boolean, public?: true
        attribute :native_languages, {:array, :string}, public?: true
    }
    relationships {
        has_many :posts, ReadsPost, destination_attribute: :author_id, public?: true
        has_one :profile, ReadsProfile, destination_attribute: :user_id, public?: true
    }
    aggregates { count :count_of_posts, :posts, public?: true }
    calculations {
        calculate :shout, :string, expr(name <> "!"), public?: true
        calculate :greeting, :string, expr(^arg(:word) <> " " <> name) {
            public? true
            argument :word, :string, allow_nil?: false
        }
    }
}
resource! {
    pub ReadsBio, data_layer: :embedded, name: "FilterReads.Bio";
    attributes {
        attribute :title, :string, public?: true
        attribute :bio, :string, public?: true
    }
}
resource! {
    pub ReadsProfile, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.Profile";
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, public?: true
        attribute :embedded_bio, ReadsBio, public?: true
        attribute :tags, {:array, :string}, public?: true
    }
    relationships {
        belongs_to :user, ReadsUser, public?: true, attribute_public?: true
    }
}
resource! {
    pub ReadsPostLink, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.PostLink";
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    relationships {
        belongs_to :source_post, ReadsPost {
            primary_key? true
            allow_nil? false
            public? true
            attribute_public? true
        }
        belongs_to :destination_post, ReadsPost {
            primary_key? true
            allow_nil? false
            public? true
            attribute_public? true
        }
    }
}
resource! {
    pub ReadsPost, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.Post";
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
        attribute :points, :integer, public?: true
        attribute :language, :string, public?: true
        attribute :category, :ci_string, public?: true
    }
    calculations {
        calculate :cool_titles, {:array, :string}, expr(["yo", "dawg"]), public?: true
        calculate :lucky_numbers, {:array, :integer}, expr([7, 13]), public?: true
    }
    relationships {
        belongs_to :author, ReadsUser, public?: true, attribute_public?: true
        has_many :comments, ReadsComment, destination_attribute: :post_id, public?: true
        has_many :source_post_links, ReadsPostLink {
            public? true
            destination_attribute :source_post_id
        }
        has_many :same_related_posts, ReadsPost {
            through [:source_post_links, :destination_post]
            public? true
        }
        many_to_many :related_posts, ReadsPost {
            through ReadsPostLink
            source_attribute_on_join_resource :source_post_id
            destination_attribute_on_join_resource :destination_post_id
            public? true
        }
    }
}
resource! {
    pub ReadsComment, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.Comment";
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :contents, :string, public?: true
        attribute :language, :string, public?: true
    }
    relationships {
        belongs_to :post, ReadsPost, public?: true, attribute_public?: true
    }
}
domain! {
    pub ReadsBlog, name: "FilterReads.Blog";
    resources {
        resource ReadsUser
        resource ReadsProfile
        resource ReadsPostLink
        resource ReadsPost
        resource ReadsComment
        resource FarAuthor
        resource NearPost
        resource FarLink
        resource TypedPost
        resource SecretAuthor
        resource SecretPost
    }
}

fn create<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::create_input(T::resource(), input, ()).unwrap()
}
fn read(query: impl Into<Query>, filter: impl Into<ash::filter::FilterInput>) -> Vec<Record> {
    ash::read(query.into().filter(filter), ()).unwrap().into_iter().collect()
}
/// The sorted values of a field of the records that match.
fn read_field(
    query: impl Into<Query>,
    filter: impl Into<ash::filter::FilterInput>,
    field: &str,
) -> Vec<String> {
    let mut values: Vec<String> =
        read(query, filter).iter().map(|record| record[field].to_string()).collect();
    values.sort();
    values
}
fn titles(filter: impl Into<ash::filter::FilterInput>) -> Vec<String> {
    read_field(ReadsPost, filter, "title")
}
fn names(filter: impl Into<ash::filter::FilterInput>) -> Vec<String> {
    read_field(ReadsUser, filter, "name")
}

#[test]
fn attributes() {
    create(ReadsPost, map! { title: "one", contents: "a", points: 1, category: "News" });
    create(ReadsPost, map! { title: "two", contents: "b", points: 2 });
    assert_eq!(titles(expr!(title == "one")), ["one"]);
    assert_eq!(titles(expr!(title == "one" and contents == "a")), ["one"]);
    assert!(titles(expr!(title == "one" and contents == "b")).is_empty());
    assert!(titles(expr!(title == "none of them")).is_empty());
    assert_eq!(titles(expr!(points < 2)), ["one"]);
    assert_eq!(titles(expr!(points < 3)), ["one", "two"]);
    assert_eq!(titles(expr!(points > 1)), ["two"]);
    assert_eq!(titles(expr!(^"1" < points)), ["two"]);
    assert_eq!(titles(kw! { points: kw! { in: ["2", "3"] } }), ["two"]);
    assert_eq!(titles(kw! { or: [kw! { title: "one" }, kw! { points: 2 }] }), ["one", "two"]);
    assert_eq!(titles(expr!(category == "NEWS")), ["one"]);
    assert_eq!(titles(expr!(is_nil(category))), ["two"]);
    assert_eq!(titles(kw! { category: kw! { contains: "eW" } }), ["one"]);
}
#[test]
fn refs_on_both_sides_of_in() {
    create(ReadsPost, map! { title: "dawg" });
    create(ReadsPost, map! { title: "lame" });
    assert_eq!(titles(expr!(title in cool_titles)), ["dawg"]);
    assert_eq!(titles(expr!(^"7" in lucky_numbers)).len(), 2);
}
#[test]
fn relationships() {
    let two = create(ReadsPost, map! { title: "two" });
    let three = create(ReadsPost, map! { title: "three" });
    let user = create(ReadsUser, map! { name: "broseph", special: true });
    let other = create(ReadsUser, map! { name: "other", special: false });
    let one = create(ReadsPost, map! { title: "one", author_id: user["id"].clone() });
    create(ReadsPost, map! { title: "four", author_id: other["id"].clone() });
    create(
        ReadsPostLink,
        map! { source_post_id: one["id"].clone(), destination_post_id: two["id"].clone() },
    );
    create(
        ReadsPostLink,
        map! { source_post_id: two["id"].clone(), destination_post_id: three["id"].clone() },
    );
    let profile = create(ReadsProfile, map! { bio: "dope", user_id: user["id"].clone() });

    assert_eq!(names(expr!(profile == ^profile["id"].clone())), ["broseph"]);
    assert_eq!(names(expr!(posts == ^one["id"].clone())), ["broseph"]);
    assert_eq!(titles(expr!(author == ^user["id"].clone())), ["one"]);
    assert_eq!(titles(expr!(related_posts == ^two["id"].clone())), ["one"]);
    assert_eq!(titles(expr!(same_related_posts == ^two["id"].clone())), ["one"]);
    assert_eq!(titles(kw! { same_related_posts: kw! { title: "three" } }), ["two"]);
    assert_eq!(titles(expr!(related_posts.title == "two")), ["one"]);
    assert_eq!(titles(expr!(exists(related_posts, title == "two"))), ["one"]);
    assert_eq!(titles(expr!(exists(same_related_posts, title == "two"))), ["one"]);
    assert_eq!(titles(expr!(related_posts.exists(related_posts, title == "three"))), ["one"]);
    assert_eq!(titles(kw! { author: kw! { special: true } }), ["one"]);
    assert_eq!(titles(kw! { author: expr!(contains(name, "ros")) }), ["one"]);
    assert_eq!(titles(kw! { author: kw! { profile: kw! { bio: "dope" } } }), ["one"]);
    assert_eq!(titles(expr!(author.name == author.profile.bio)), Vec::<String>::new());

    assert_eq!(names(expr!(count_of_posts == 1)), ["broseph", "other"]);
    assert_eq!(titles(kw! { author: kw! { shout: "other!" } }), ["four"]);
    assert_eq!(names(expr!(greeting(word: "hi") == "hi other")), ["other"]);
    assert_eq!(
        names(map! { greeting: map! { input: map! { word: "hi" }, eq: "hi other" } }),
        ["other"]
    );
    assert_eq!(names(expr!(count(posts, query: [filter: expr(title == "one")]) == 1)), ["broseph"]);
    assert_eq!(names(expr!(first(posts, field: :title) == "four")), ["other"]);
}
#[test]
fn parents() {
    let author = create(ReadsUser, map! { name: "best", native_languages: ["en", "ko"] });
    let post =
        create(ReadsPost, map! { title: "best", language: "en", author_id: author["id"].clone() });
    create(ReadsComment, map! { contents: "x", language: "ko", post_id: post["id"].clone() });
    assert_eq!(names(expr!(exists(posts, title == parent(name)))).len(), 1);
    assert!(names(expr!(exists(posts, title == parent(name <> "foo")))).is_empty());
    assert_eq!(names(expr!(exists(posts, language in parent(native_languages)))).len(), 1);
    assert_eq!(
        titles(expr!(exists(comments, language in parent(author.native_languages)))).len(),
        1
    );
    assert_eq!(
        names(expr!(exists(posts, exists(comments, language in parent(parent(native_languages))))))
            .len(),
        1
    );
}
#[test]
fn embedded_values() {
    for (title, bio) in [("Dr.", "foo"), ("Highlander", "There can be only one")] {
        create(
            ReadsProfile,
            map! { bio: title, embedded_bio: map! { title: title, bio: bio }, tags: [title, "x"] },
        );
    }
    let bios = |filter: Expr| read_field(ReadsProfile, filter, "bio");
    assert_eq!(bios(expr!(embedded_bio[:title] == "Dr.")), ["Dr."]);
    assert_eq!(bios(expr!(contains(embedded_bio[:bio], "can be only one"))), ["Highlander"]);
    assert_eq!(bios(expr!(tags[0] == "Dr.")), ["Dr."]);
    let input = map! { ("embedded_bio"): map! { ("at_path"): ["title"], ("eq"): "Dr." } };
    let query = Query::new(ReadsProfile::resource()).filter_input(input);
    assert_eq!(ash::read(query, ()).unwrap().into_iter().count(), 1);
}
#[test]
fn unrelated_resources() {
    create(ReadsUser, map! { name: "one" });
    create(ReadsUser, map! { name: "two" });
    create(ReadsPost, map! { title: "one" });
    assert_eq!(names(expr!(exists(ReadsPost, title == parent(name)))), ["one"]);
    assert_eq!(
        names(expr!(count(ReadsPost, query: [filter: expr(title == parent(name))]) == 1)),
        ["one"]
    );
}

/// An [`Ets`] that can only join resources that use it too.
pub struct FarEts;
impl DataLayer for FarEts {
    fn name(&self) -> Atom {
        atom!("FilterReads.FarEts")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::Join(other) => other.data_layer().name() == self.name(),
            Feature::LateralJoin(_) => false,
            feature => Ets.can(resource, feature),
        }
    }
    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        Ets.resource_to_query(resource, domain)
    }
    fn filter(&self, query: DlQuery, filter: &Filter, resource: Resource) -> DlResult<DlQuery> {
        Ets.filter(query, filter, resource)
    }
    fn sort(&self, query: DlQuery, sort: &Sort, resource: Resource) -> DlResult<DlQuery> {
        Ets.sort(query, sort, resource)
    }
    fn limit(&self, query: DlQuery, limit: usize, resource: Resource) -> DlResult<DlQuery> {
        Ets.limit(query, limit, resource)
    }
    fn offset(&self, query: DlQuery, offset: usize, resource: Resource) -> DlResult<DlQuery> {
        Ets.offset(query, offset, resource)
    }
    fn run_query(&self, query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
        Ets.run_query(query, resource)
    }
    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        Ets.create(resource, changeset)
    }
}

resource! {
    pub FarAuthor, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.FarAuthor";
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :hidden, :boolean, public?: true, default: false
    }
}
resource! {
    pub FarLink, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.FarLink";
    ets { private? true }
    actions { defaults [:read, create: :*] }
    relationships {
        belongs_to :post, NearPost {
            primary_key? true
            allow_nil? false
            attribute_public? true
        }
        belongs_to :editor, FarAuthor {
            primary_key? true
            allow_nil? false
            attribute_public? true
        }
    }
}
resource! {
    pub NearPost, domain: ReadsBlog, data_layer: FarEts, name: "FilterReads.NearPost";
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :author, FarAuthor {
            public? true
            attribute_public? true
            filter expr(hidden == false)
        }
        belongs_to :previous, NearPost, public?: true, attribute_public?: true
        many_to_many :editors, FarAuthor {
            through FarLink
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :editor_id
            public? true
        }
    }
}

#[test]
fn across_data_layers() {
    let author = |name: &str, hidden: bool| {
        create(FarAuthor, map! { name: name, hidden: hidden })["id"].clone()
    };
    let post = |title: &str, author: &Value, previous: &Value| {
        create(
            NearPost,
            map! { title: title, author_id: author.clone(), previous_id: previous.clone() },
        )["id"]
            .clone()
    };
    let (best, worst, hidden) =
        (author("best", false), author("worst", false), author("best", true));
    let one = post("one", &best, &Value::Nil);
    let two = post("two", &worst, &one);
    post("three", &hidden, &two);
    create(FarLink, map! { post_id: two.clone(), editor_id: best.clone() });

    let titles = |filter: Expr| read_field(NearPost, filter, "title");
    assert_eq!(titles(expr!(title == "one")), ["one"]);
    assert_eq!(titles(expr!(author.name == "best")), ["one"]);
    assert_eq!(titles(expr!(author.name in ["best", "worst"])), ["one", "two"]);
    assert_eq!(titles(expr!(author.name == "nobody")), Vec::<String>::new());
    assert_eq!(titles(expr!(exists(author, contains(name, "ors")))), ["two"]);
    assert_eq!(titles(expr!(not exists(author, name == "worst"))), ["one", "three"]);
    assert_eq!(titles(expr!(author.name == "best" or title == "two")), ["one", "two"]);
    // The author can be read first, but not together with a post that is joined.
    let query = Query::new(NearPost::resource()).filter(expr!(previous.author.name == "worst"));
    assert!(query.to_error().unwrap().has_kind(ErrorKind::InvalidExpression));
    assert_eq!(titles(expr!(exists(previous.author, name == "best"))), ["two"]);
    assert_eq!(titles(expr!(editors.name == "best")), ["two"]);
    assert_eq!(titles(expr!(exists(editors, name == "best"))), ["two"]);
}

enum_type! { pub ReadsStatus { :draft, :published } }
new_type! { pub ReadsSlug, subtype_of: :string }
resource! {
    pub TypedPost, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.TypedPost";
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :category, :ci_string, public?: true
        attribute :slug, ReadsSlug, public?: true
        attribute :kind, :atom, public?: true
        attribute :status, ReadsStatus, public?: true
        attribute :bio, ReadsBio, public?: true
        attribute :score, :integer, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :valid_at, :range, public?: true, constraints: [inner_type: :integer]
    }
}

mod input_types {
    use super::*;

    fn seed() {
        create(
            TypedPost,
            map! {
                title: "hello",
                category: "Hello",
                slug: "hello-world",
                kind: atom!("greeting"),
                status: atom!("published"),
                bio: map! { title: "Dr." },
                score: 3,
                tags: ["a", "b"],
                valid_at: map! { lower: 1, upper: 10 }
            },
        );
    }
    fn count(json: serde_json::Value) -> usize {
        let Value::Map(input) = Value::from(json) else { panic!("not a map") };
        let query = Query::new(TypedPost::resource()).filter_input((*input).clone());
        ash::read(query, ()).unwrap().into_iter().count()
    }
    fn error(json: serde_json::Value) -> AshError {
        let Value::Map(input) = Value::from(json) else { panic!("not a map") };
        let error = Filter::parse_input(TypedPost::resource(), (*input).clone()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidFilterValue, "{error:?}");
        error
    }

    #[test]
    fn functions_that_do_not_fit_the_type() {
        let message = error(serde_json::json!({"score": {"contains": "x"}})).message_text();
        for part in ["contains", "score", "integer"] {
            assert!(message.contains(part), "{message}");
        }
        error(serde_json::json!({"tags": {"string_starts_with": "a"}}));
        for predicate in ["range_overlaps", "range_adjacent", "range_contains"] {
            let message = error(serde_json::json!({"title": {predicate: "x"}})).message_text();
            assert!(message.contains(predicate) && message.contains("title"), "{message}");
        }
        error(serde_json::json!({"title": {"contains": {"a": 1}}}));
    }
    #[test]
    fn functions_that_fit_the_type() {
        seed();
        for (statement, expected) in [
            (serde_json::json!({"title": {"contains": "ell"}}), 1),
            (serde_json::json!({"category": {"contains": "ELL"}}), 1),
            (serde_json::json!({"slug": {"contains": "-wor"}}), 1),
            (serde_json::json!({"tags": {"has": "a"}}), 1),
            (serde_json::json!({"tags": {"has": "c"}}), 0),
            (serde_json::json!({"kind": {"contains": "greet"}}), 1),
            (serde_json::json!({"status": {"contains": "publish"}}), 1),
            (serde_json::json!({"status": {"in": ["published", "draft"]}}), 1),
            (serde_json::json!({"bio": {"at_path": ["title"], "eq": "Dr."}}), 1),
            (serde_json::json!({"score": "3"}), 1),
            (serde_json::json!({"score": {"eq": "3"}}), 1),
            (serde_json::json!({"score": {"not_eq": "3"}}), 0),
            (serde_json::json!({"valid_at": {"range_contains": 5}}), 1),
            (serde_json::json!({"valid_at": {"range_contains": 50}}), 0),
        ] {
            assert_eq!(count(statement.clone()), expected, "{statement}");
        }
    }
    #[test]
    fn malformed_groups() {
        for operator in ["and", "or"] {
            for value in [serde_json::json!([]), serde_json::json!({}), serde_json::json!("x")] {
                error(serde_json::json!({operator: value}));
            }
        }
    }
}

resource! {
    pub SecretAuthor, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.SecretAuthor",
        authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read, create: :*]
        read :all {}
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :hidden, :boolean, public?: true, default: false
    }
    relationships {
        has_many :posts, SecretPost, destination_attribute: :author_id, public?: true
    }
    aggregates { count :count_of_posts, :posts, public?: true }
    policies {
        policy action(:read) { authorize_if expr(hidden == false) }
        policy action(:all) { authorize_if actor_attribute_equals(:admin, true) }
        policy action_type(:create) { authorize_if always() }
    }
}
resource! {
    pub SecretPost, domain: ReadsBlog, data_layer: Ets, name: "FilterReads.SecretPost",
        authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :author, SecretAuthor, public?: true, attribute_public?: true
    }
    policies { policy always() { authorize_if always() } }
}

mod authorization {
    use super::*;
    use ash::filter::authorization::{
        AuthorizationKey, AuthorizationScope, RelationshipFilters, relationship_filters,
    };

    fn authorize(query: Query, actor: Option<Value>) -> RelationshipFilters {
        let scope = AuthorizationScope { domain: Some(ReadsBlog::domain()), actor, tenant: None };
        relationship_filters(&query, &[], &scope, RelationshipFilters::new()).unwrap()
    }
    fn input(resource: Resource, filter: Expr) -> Query {
        let query = Query::new(resource).filter_input(filter);
        assert!(query.to_error().is_none(), "{:?}", query.to_error());
        query
    }
    fn show(filters: &RelationshipFilters) -> Vec<(String, String)> {
        let name = |key: &AuthorizationKey| match key {
            AuthorizationKey::Relationship { source, name, action } => {
                format!("{}.{name} {action}", source.name().rsplit('.').next().unwrap())
            }
            AuthorizationKey::UnrelatedExists { resource, action } => {
                format!("exists {resource:?} {action}")
            }
            AuthorizationKey::UnrelatedAggregate { resource, action } => {
                format!("aggregate {resource:?} {action}")
            }
        };
        let filter = |filter: &Filter| format!("{:?}", filter.expression.as_ref().unwrap());
        filters.iter().map(|(key, value)| (name(key), filter(value))).collect()
    }
    fn expect(query: Query, expected: &[(&str, &str)]) {
        let expected: Vec<(String, String)> =
            expected.iter().map(|(key, filter)| (key.to_string(), filter.to_string())).collect();
        assert_eq!(show(&authorize(query, None)), expected);
    }

    #[test]
    fn only_input_is_authorized() {
        let post = SecretPost::resource();
        expect(Query::new(post).filter(expr!(author.name == "x")), &[]);
        expect(input(post, expr!(title == "x")), &[]);
        expect(
            input(post, expr!(author.name == "x")),
            &[("SecretPost.author read", "hidden == false")],
        );
    }
    #[test]
    fn every_relationship_of_a_path() {
        expect(
            input(SecretPost::resource(), expr!(author.posts.title == "x")),
            &[("SecretPost.author read", "hidden == false"), ("SecretAuthor.posts read", "true")],
        );
    }
    #[test]
    fn exists() {
        expect(
            input(SecretPost::resource(), expr!(exists(author, true))),
            &[("SecretPost.author read", "hidden == false")],
        );
        expect(
            input(SecretPost::resource(), expr!(exists(SecretAuthor, name == parent(title)))),
            &[("exists FilterReads.SecretAuthor read", "hidden == false")],
        );
    }
    #[test]
    fn aggregates() {
        expect(
            input(SecretPost::resource(), expr!(author.count_of_posts > 1)),
            &[("SecretPost.author read", "hidden == false"), ("SecretAuthor.posts read", "true")],
        );
    }
    #[test]
    fn hidden_records_do_not_match() {
        let author = |name: &str, hidden: bool| {
            create(SecretAuthor, map! { name: name, hidden: hidden })["id"].clone()
        };
        for (title, author) in [("a", author("x", false)), ("b", author("x", true))] {
            create(SecretPost, map! { title: title, author_id: author });
        }
        let titles = |query: Query, authorize: bool| -> Vec<String> {
            let opts = opts! { actor: Value::Nil, authorize: authorize };
            let records = ash::read(query.sort("title"), opts).unwrap();
            records.into_iter().map(|record| record["title"].to_string()).collect()
        };
        let post = SecretPost::resource();
        assert_eq!(titles(input(post, expr!(author.name == "x")), true), ["a"]);
        assert_eq!(titles(input(post, expr!(author.name == "x")), false), ["a", "b"]);
        assert_eq!(titles(input(post, expr!(exists(author, name == "x"))), true), ["a"]);
        assert_eq!(titles(Query::new(post).filter(expr!(author.name == "x")), true), ["a", "b"]);
    }
}
