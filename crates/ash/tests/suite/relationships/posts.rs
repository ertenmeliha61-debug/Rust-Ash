//! Loading authors, posts, their categories and ratings.

use super::*;
use crate::support::{assert_error, id, see, seen};
use ash::CalculationContext;
use ash::resource::calculation::Calculation;
use ash::resource::manual::{
    ManualRelationship, ManualRelationshipContext, RelatedByKey, RelatedRecords, relationship_key,
};
use ash::sort::SortOrder;

domain! { pub RelDomain; resources { allow_unregistered? true } }
domain! { pub RelDomain2; resources { resource RelRating } }

resource! {
    pub RelNoRead, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:create] }
    attributes { uuid_primary_key :id }
    calculations { calculate :id_calc, :uuid, expr(id) }
}
resource! {
    pub RelCampaign, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    preparations {
        prepare |query, _| query.before_action(|query| {
            see("campaigns read");
            query
        })
    }
    attributes { uuid_primary_key :id  attribute :name, :ci_string, public?: true }
}

/// The name of the campaign in capitals. Tells when it runs.
struct UpcaseName;
impl Calculation for UpcaseName {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ("campaign", "name").into()
    }
    fn calculate(&self, authors: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        see("calculated");
        let name = |author: &Record| author["campaign"].field("name").to_string().to_uppercase();
        Ok(Some(authors.iter().map(|author| name(author).into()).collect()))
    }
}
/// Has an expression, and no function.
struct ExclaimName;
impl Calculation for ExclaimName {
    fn expression(&self, _: &CalculationContext) -> Expr {
        expr!(name <> "!")
    }
    fn has_expression(&self) -> bool {
        true
    }
    fn has_calculate(&self) -> bool {
        false
    }
}
resource! {
    pub RelAuthor, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    preparations {
        prepare |query, _| query.before_action(|query| {
            see("authors read");
            query
        })
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :bio, :string, public?: true
    }
    calculations {
        calculate :campaign_upcase, :string, UpcaseName
        calculate :other_campaign_upcase, :string, UpcaseName
        calculate :exclaim_name, :string, ExclaimName
    }
    aggregates { count :posts_count, :posts }
    relationships {
        has_many :posts, RelPost, destination_attribute: :author_id, public?: true
        has_many :other_posts, RelPost, destination_attribute: :author_id, public?: true
        has_one :latest_post, RelPost, destination_attribute: :author_id,
            sort: [inserted_at: :desc], public?: true
        belongs_to :campaign, RelCampaign {
            attribute_type :ci_string
            source_attribute :campaign_name
            destination_attribute :name
            public? true
        }
    }
}

struct PostsInSameCategory;
impl ManualRelationship for PostsInSameCategory {
    fn select(&self) -> Option<Vec<Atom>> {
        None
    }
    fn load(
        &self,
        posts: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        let categories: Vec<Value> = posts.iter().map(|post| post.value("category")).collect();
        let query = context.query.clone().filter(expr!(category in ^categories));
        let others = ash::read(query, ())?.into_records();
        let related = |post: &Record| {
            let same = |other: &&Record| {
                other["category"] == post["category"] && other["id"] != post["id"]
            };
            others.iter().filter(same).cloned().collect::<Vec<_>>()
        };
        Ok(posts.iter().map(related).collect::<Vec<_>>().into())
    }
}
resource! {
    pub RelPost, domain: RelDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :keyset { pagination { required? false  keyset? true  countable true } }
        read :required_pagination {
            pagination { offset? true  default_limit 20  countable :by_default }
        }
        read :paginated_with_hook {
            prepare |query, _| query.after_action(|_, posts: Vec<Record>| {
                see(posts.len().to_string());
                Ok(posts)
            })
            pagination { required? false  keyset? true  offset? true }
        }
        read :all_access
    }
    preparations { prepare build(load: [:category_length, :sum]) }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
        attribute :category, :string, public?: true
        attribute :secret, :string, public?: true
        timestamps()
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :* { authorize_if always() }
        field_policy :secret { authorize_if action([:create, :all_access]) }
    }
    code_interface { define :get_by_id { action :read  get_by [:id] } }
    calculations {
        calculate :category_length, :string, expr(string_length(category))
        calculate :sum, :integer, expr(^arg(:a) + ^arg(:b)) {
            argument :a, :integer, default: 1
            argument :b, :integer, default: 2
        }
    }
    relationships {
        belongs_to :author, RelAuthor, public?: true
        has_many :posts_in_same_category, RelPost { public? true  manual PostsInSameCategory }
        has_many :posts_in_same_category_with_parent, RelPost {
            public? true
            manual PostsInSameCategory
            filter expr(parent(category) == category)
        }
        has_many :ratings, RelRating {
            public? true
            domain RelDomain2
            destination_attribute :post_id
        }
        has_many :ratings_after_creation, RelRating {
            public? true
            domain RelDomain2
            no_attributes? true
            filter expr(parent(inserted_at) < made_at and parent(id) == post_id)
        }
        has_many :posts_with_same_title, RelPost {
            public? true
            no_attributes? true
            filter expr(parent(title) == title and parent(id) != id)
        }
        many_to_many :categories, RelCategory {
            public? true
            through RelPostCategory
            destination_attribute_on_join_resource :category_id
            source_attribute_on_join_resource :post_id
        }
        has_many :post_categories, RelPostCategory { destination_attribute :post_id }
        has_many :top_post_categories, RelPostCategory {
            destination_attribute :post_id
            sort priority: :desc
            limit 3
        }
        many_to_many :top_categories, RelCategory {
            through RelPostCategory
            join_relationship :top_post_categories
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :category_id
        }
        has_many :a_categories, RelCategory {
            through [:post_categories, :category]
            filter expr(name == "A")
        }
        has_one :a_category, RelCategory {
            through [:post_categories, :category]
            filter expr(name == "A")
        }
    }
}
resource! {
    pub RelPostCategory, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { attribute :priority, :integer, public?: true }
    relationships {
        belongs_to :post, RelPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :category, RelCategory, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub RelLinkedCategory, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        attribute :source_name, :string, public?: true, primary_key?: true, allow_nil?: false
        attribute :dest_name, :string, public?: true, primary_key?: true, allow_nil?: false
    }
}
resource! {
    pub RelCategory, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :keyset { pagination { required? false  keyset? true } }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        many_to_many :posts, RelPost {
            public? true
            through RelPostCategory
            destination_attribute_on_join_resource :post_id
            source_attribute_on_join_resource :category_id
        }
        many_to_many :linked_categories, RelCategory {
            public? true
            through RelLinkedCategory
            source_attribute :name
            destination_attribute :name
            destination_attribute_on_join_resource :dest_name
            source_attribute_on_join_resource :source_name
        }
    }
}
resource! {
    pub RelRating, domain: RelDomain2, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :rating, :integer, public?: true
        create_timestamp :made_at, public?: true, writable?: true
    }
    relationships { belongs_to :post, RelPost, public?: true, domain: RelDomain }
}
resource! {
    pub RelEventLog, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    resource { require_primary_key? false }
    actions { defaults [:read, create: [:name, :author_id]] }
    attributes { attribute :name, :string, public?: true  timestamps() }
    relationships { belongs_to :author, RelAuthor, public?: true }
}

struct PostsWithSecret;
impl ManualRelationship for PostsWithSecret {
    fn load(&self, records: &[Record], _: &ManualRelationshipContext) -> Result<RelatedRecords> {
        let query = RelPost::query()
            .for_read("all_access", (), ())
            .filter(expr!(exists(RelPostSecret, contains(parent(secret), secret))));
        let posts = ash::read(query, ())?.into_records();
        let related = |record: &Record| {
            let secret = record["secret"].as_str().unwrap();
            let contains = |post: &&Record| post["secret"].as_str().unwrap().contains(secret);
            (relationship_key(record), posts.iter().filter(contains).cloned().collect())
        };
        Ok(records.iter().map(related).collect::<RelatedByKey>().into())
    }
}
resource! {
    pub RelPostSecret, domain: RelDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { attribute :secret, :string { public? true  primary_key? true  allow_nil? false } }
    relationships { has_many :posts_with_secret, RelPost { manual PostsWithSecret } }
}

pub fn author(name: &str) -> Record {
    create(RelAuthor::resource(), map! { name: name })
}
pub fn post(input: Map) -> Record {
    create(RelPost::resource(), input)
}
pub fn post_of(author: &Record, title: &str) -> Record {
    post(map! { title: title, author_id: id(author) })
}
pub fn category(name: &str) -> Record {
    create(RelCategory::resource(), map! { name: name })
}
pub fn post_in(title: &str, categories: &[Record]) -> Record {
    create_related(RelPost::resource(), map! { title: title }, "categories", categories)
}
/// An author with two posts, which are returned sorted by id.
fn author_with_posts() -> (Record, [Record; 2]) {
    let author = author("zerg");
    let mut posts = [post_of(&author, "post1"), post_of(&author, "post2")];
    posts.sort_by_key(id);
    seen();
    (author, posts)
}

#[test]
fn nothing_to_load_on() {
    assert_eq!(ash::load(Vec::<Record>::new(), "author", ()).unwrap(), []);
    assert_eq!(ash::load(None::<Record>, "author", ()).unwrap(), None);
    let post = post(map! { title: "post1", category: "foo" });
    assert_eq!(load(&post, ())["title"], "post1".into());
    assert_eq!(ash::load(vec![post], (), ()).unwrap()[0]["title"], "post1".into());
}

#[test]
fn expressions_run_in_memory_for_records_that_are_not_stored() {
    let fields = map! { id: ash::uuid::generate(), name: "zach" };
    let author = Record::build(RelAuthor::resource(), fields);
    assert_eq!(load(&author, "exclaim_name")["exclaim_name"], "zach!".into());
}

#[test]
fn manual_relationships() {
    let post1 = post(map! { title: "post1", category: "foo" });
    post(map! { title: "post2", category: "bar" });
    let post3 = post(map! { title: "post2", category: "foo" });
    let statements = [
        LoadStatement::from("posts_in_same_category"),
        ("posts_in_same_category", "ratings").into(),
    ];
    for statement in statements {
        let post = load(&post1, statement);
        assert_eq!(related(&post, "posts_in_same_category", "id"), list![id(&post3)]);
    }
    let post = load(&post1, "posts_in_same_category_with_parent");
    assert!(post["posts_in_same_category_with_parent"].as_list().is_some());
}

#[test]
fn calculations_through_manual_relationships() {
    let post1 = post(map! { title: "post1", category: "foo" });
    post(map! { title: "post2", category: "foo", contents: "text" });
    let same = "posts_in_same_category";
    let nested = LoadStatement::from([("sum", map! { a: 5 })]);
    let nested =
        LoadStatement::from(vec![("category_length", LoadStatement::new()), (same, nested)]);
    let post = load(&post1, (same, nested));
    let other = post.related_list(same).remove(0);
    assert_eq!((&other["title"], &other["category_length"]), (&"post2".into(), &"3".into()));
    let back = other.related_list(same).remove(0);
    assert_eq!((&back["title"], &back["sum"]), (&"post1".into(), &7.into()));
}

#[test]
fn manual_relationships_of_records_with_other_keys() {
    for secret in ["50", "42", "4"] {
        post(map! { title: secret, secret: secret });
    }
    let secret = create(RelPostSecret::resource(), map! { secret: "4" });
    let secret = load(&secret, "posts_with_secret");
    assert_eq!(related(&secret, "posts_with_secret", "secret"), list!["4", "42"]);
}

#[test]
fn parent_expressions_without_attributes() {
    let post1 = post(map! { title: "post1", category: "foo" });
    let tomorrow = post1.get_as::<chrono::DateTime<chrono::Utc>>("inserted_at").unwrap()
        + chrono::Duration::days(1);
    let input = map! { rating: 1, made_at: tomorrow };
    let rating = create_related(RelRating::resource(), input, "post", &post1);
    let query = RelRating::query().load(("post", "ratings_after_creation"));
    let loaded = ash::read_one(query, ()).unwrap().unwrap();
    let post = loaded.related("post").unwrap();
    assert_eq!(related(post, "ratings_after_creation", "id"), list![id(&rating)]);

    let same_title = super::posts::post(map! { title: "post1", category: "bar" });
    super::posts::post(map! { title: "post2", category: "baz" });
    let post = load(&post1, "posts_with_same_title");
    assert_eq!(related(&post, "posts_with_same_title", "id"), list![id(&same_title)]);
}

#[test]
fn keys_are_compared_by_their_type() {
    let input = map! { name: "zerg", campaign_name: "FrEd" };
    let author = create(RelAuthor::resource(), input);
    create(RelCampaign::resource(), map! { name: "fReD" });
    let author = load(&author, "campaign");
    assert_eq!(author["campaign"].field("name").to_string(), "fReD");
    assert_eq!(author["campaign_name"].to_string(), "FrEd");
}

#[test]
fn has_many_and_belongs_to() {
    let (author, posts) = author_with_posts();
    let ids = list![id(&posts[0]), id(&posts[1])];
    assert_eq!(related(&load(&author, "posts"), "posts", "id"), ids);

    let opts = opts! { load: LoadStatement::from(("posts", "author")) };
    let query =
        RelAuthor::query().for_read("read", (), opts).filter(expr!(posts.id == ^id(&posts[0])));
    let authors = read(query);
    assert_eq!(authors.len(), 1);
    assert_eq!(related(&authors[0], "posts", "id"), ids);
    for post in authors[0].related_list("posts") {
        assert_eq!(post["author"].field("id"), id(&author));
    }
    let unloaded = authors[0].clone().unload(&["posts", "author"]);
    assert!(unloaded.related_list("posts").iter().all(|post| post["author"].is_not_loaded()));

    let loaded = load(&load(&author, "posts"), "latest_post");
    assert_eq!(related(&loaded, "posts", "id"), ids);
    assert_eq!(loaded["latest_post"].field("title"), "post2".into());
}

#[test]
fn queries_can_use_other_actions() {
    let author = author("zerg");
    post(map! { title: "post", secret: "42", author_id: id(&author) });
    let query = RelPost::query().for_read("all_access", (), ());
    let secrets = |load| {
        let opts = opts! { authorize: true };
        ash::load(author.clone(), load, opts).unwrap().related_list("posts")[0].value("secret")
    };
    assert_eq!(secrets(LoadStatement::from(("posts", query))), "42".into());
    assert!(secrets("posts".into()).is_forbidden_field());
}

#[test]
fn records_without_a_primary_key() {
    for name in ["a", "b"] {
        let author = author(name);
        let log = map! { name: name, author_id: id(&author) };
        let log = load(&create(RelEventLog::resource(), log), "author");
        assert_eq!(log["author"].field("id"), id(&author));
    }
}

#[test]
fn across_domains() {
    let author = author("zerg");
    let post = post_of(&author, "post1");
    let rating = create_related(RelRating::resource(), map! { rating: 10 }, "post", &post);
    let author = load(&author, ("posts", "ratings"));
    assert_eq!(related(&author.related_list("posts")[0], "ratings", "id"), list![id(&rating)]);
}

mod lazy_loads {
    use super::*;

    #[test]
    fn keep_what_is_there() {
        let (author, _) = author_with_posts();
        let author = load(&author, ["posts", "latest_post"]);
        seen();
        let lazy = lazily(&author, ["posts", "latest_post"]);
        assert_eq!(related(&lazy, "posts", "id"), related(&author, "posts", "id"));

        let author = load(&author, ("posts", "author"));
        assert_eq!(lazily(&author, "posts_count")["posts_count"], 2.into());
        let post3 = post_of(&author, "post3");
        let author = load(&author, load![posts_count, posts: [author]]);
        assert_eq!(author["posts_count"], 3.into());
        let ids = related(&author, "posts", "id");
        assert_eq!(ids.as_list().unwrap().len(), 3);
        assert!(ids.as_list().unwrap().contains(&id(&post3)));
        post_of(&author, "post4");
        let author = lazily(&author, load![posts_count, posts: [author]]);
        assert_eq!(related(&author, "posts", "id"), ids);
        assert_eq!(author["posts_count"], 3.into());

        let mut post = author.related_list("posts").remove(0);
        let renamed = post.related("author").unwrap().clone().with("name", "shouldn't change");
        post.put("author", renamed);
        assert_eq!(lazily(&post, "author")["author"].field("name"), "shouldn't change".into());
    }

    #[test]
    fn go_through_what_is_there() {
        let (author, posts) = author_with_posts();
        let loaded = lazily(&load(&author, "posts"), ("posts", "author"));
        assert_eq!(loaded.related_list("posts").len(), 2);
        for post in loaded.related_list("posts") {
            assert_eq!(post["author"].field("id"), id(&author));
        }
        let post = lazily(&load(&posts[0], "author"), ("author", "posts"));
        assert_eq!(post.related("author").unwrap().related_list("posts").len(), 2);

        let without = super::super::load(&super::author("other"), "posts");
        assert_eq!(lazily(&without, ("posts", "author")).related_list("posts"), []);
    }

    #[test]
    fn keep_the_order() {
        let author = author("zerg");
        for title in ["post1", "post2", "post3"] {
            post_of(&author, title);
        }
        let author = load(&author, ("posts", "author"));
        let mut posts = author.related_list("posts");
        for _ in 0..3 {
            posts.rotate_left(1);
            let author = author.clone().with("posts", posts.clone());
            let sorted = RelPost::query().sort([("title", SortOrder::Desc)]);
            let statement = load![posts: [author: [posts: (sorted)]]];
            let author = lazily(&author, statement);
            let loaded = author.related_list("posts");
            assert_eq!(values(&loaded, "id"), values(&posts, "id"));
            for post in &loaded {
                let titles =
                    values(&post.related("author").unwrap().related_list("posts"), "title");
                assert_eq!(titles, list!["post3", "post2", "post1"]);
            }
        }
    }

    #[test]
    fn neither_calculate_nor_read_again() {
        let campaign = create(RelCampaign::resource(), map! { name: "spring" });
        let author =
            create_related(RelAuthor::resource(), map! { name: "zerg" }, "campaign", &campaign);
        let author = load(&author, ["campaign_upcase", "campaign"]);
        assert_eq!(author["campaign_upcase"], "SPRING".into());
        seen();
        let lazy = lazily(&author, ["campaign_upcase", "campaign"]);
        assert_eq!(lazy["campaign_upcase"], "SPRING".into());
        assert_eq!(lazy["campaign"].field("id"), id(&campaign));
        assert_eq!(seen(), Vec::<String>::new());

        let more = lazily(&author, "other_campaign_upcase");
        assert_eq!(more["other_campaign_upcase"], "SPRING".into());
        assert_eq!(more["campaign_upcase"], "SPRING".into());
        assert_eq!(seen().iter().filter(|event| *event == "calculated").count(), 1);
        load(&author, "campaign_upcase");
        assert!(seen().contains(&"calculated".into()));

        let post = create_related(RelPost::resource(), map! { title: "a" }, "author", &author);
        let post = load(&post, ("author", "campaign_upcase"));
        let author = post.related("author").unwrap();
        assert_eq!(author["campaign_upcase"], "SPRING".into());
        assert_eq!(lazily(author, "campaign_upcase")["campaign_upcase"], "SPRING".into());
    }

    #[test]
    fn through_many_to_many() {
        let categories = [category("lame"), category("cool")];
        post_in("post1", &categories);
        let category = lazily(&load(&categories[0], "posts"), ("posts", "categories"));
        let posts = category.related_list("posts");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].related_list("categories").len(), 2);
    }
}

mod many_to_many {
    use super::*;

    #[test]
    fn of_queries_and_records() {
        let mut categories = [category("lame"), category("cool")];
        let post = post_in("post1", &categories);
        categories.sort_by_key(id);
        let ids = values(&categories, "id");
        let query = RelPost::query().filter(expr!(id == ^id(&post)));
        let posts = read(query.clone().load(("categories", "posts")));
        assert_eq!(related(&posts[0], "categories", "id"), ids);
        for category in posts[0].related_list("categories") {
            assert_eq!(related(&category, "posts", "id"), list![id(&post)]);
        }
        let opts = opts! { load: LoadStatement::from("categories") };
        let post = RelPost::get_by_id(id(&post), (), opts).unwrap();
        assert_eq!(related(&post, "categories", "id"), ids);
    }

    #[test]
    fn other_records_with_the_same_source_attribute() {
        let (first, _, cool) = (category("lame"), category("lame"), category("cool"));
        create(RelLinkedCategory::resource(), map! { source_name: "lame", dest_name: "cool" });
        let category = load(&first, ("linked_categories", RelCategory::query().limit(2)));
        assert_eq!(values(&category.related_list("linked_categories"), "id"), list![id(&cool)]);
    }

    #[test]
    fn filtered_sorted_and_limited() {
        let categories = ["4", "3", "1", "2"].map(category);
        post_in("post1", &categories);
        post_in("post2", &categories[..2]);
        let query = RelCategory::query().filter(expr!(name > "1")).sort("name").limit(2);
        let posts = read(RelPost::query().sort("title").load(("categories", query)));
        assert_eq!(values(&posts[0].related_list("categories"), "name"), list!["2", "3"]);
        assert_eq!(values(&posts[1].related_list("categories"), "name"), list!["3", "4"]);
    }

    fn with_priorities(priorities: &[(&str, i64)]) -> Record {
        let post = post(map! { title: "Test Post" });
        for (name, priority) in priorities {
            let category = category(name);
            let input = map! {
                post_id: id(&post), category_id: id(&category), priority: *priority,
            };
            create(RelPostCategory::resource(), input);
        }
        post
    }

    #[test]
    fn sort_and_limit_of_the_join_relationship() {
        let post = with_priorities(&[("D", 70), ("C", 80), ("B", 90), ("E", 60), ("A", 100)]);
        let post = load(&post, ["categories", "top_post_categories", "top_categories"]);
        assert_eq!(post.related_list("categories").len(), 5);
        let top = post.related_list("top_post_categories");
        assert_eq!(values(&top, "priority"), list![100, 90, 80]);
        assert_eq!(related(&post, "top_categories", "name"), list!["A", "B", "C"]);
    }

    #[test]
    fn the_smaller_limit_applies() {
        let post = with_priorities(&[("a", 100), ("b", 90), ("c", 80), ("d", 70)]);
        let priorities = |limit| {
            let query = RelPostCategory::query().limit(limit);
            let post = load(&post, ("top_post_categories", query));
            values(&post.related_list("top_post_categories"), "priority")
        };
        assert_eq!(priorities(2), list![100, 90]);
        assert_eq!(priorities(0), list![]);
        assert_eq!(priorities(10), list![100, 90, 80]);
    }

    #[test]
    fn filters_of_through_relationships() {
        let priorities = [("D", 70), ("C", 80), ("B", 90), ("E", 60), ("A", 100), ("A", 120)];
        let post = with_priorities(&priorities);
        let post =
            load(&post, ["top_post_categories", "top_categories", "a_categories", "a_category"]);
        let top = post.related_list("top_post_categories");
        assert_eq!(values(&top, "priority"), list![120, 100, 90]);
        assert_eq!(related(&post, "top_categories", "name"), list!["A", "A", "B"]);
        assert_eq!(related(&post, "a_categories", "name"), list!["A", "A"]);
        assert_eq!(post["a_category"].field("name"), "A".into());
    }
}

#[test]
fn has_one_with_sort() {
    let author = author("zerg");
    post_of(&author, "post1");
    let post2 = post_of(&author, "post2");
    let authors = read(RelAuthor::query().load("latest_post"));
    assert_eq!(authors[0]["latest_post"].field("id"), id(&post2));
    let author = load(&author, ("latest_post", RelPost::query().limit(0)));
    assert!(author["latest_post"].is_nil());
}

#[test]
fn invalid_loads() {
    let query = RelPost::query().load(("categories", LoadStatement::from(("posts", "missing"))));
    assert_error(ash::read(query, ()), ":missing is not a valid load");
    let post = post(map! { title: "post1" });
    assert_error(ash::load(post.clone(), "missing", ()), ":missing is not a valid load");
    let opts = opts! { load: LoadStatement::from("missing") };
    assert_error(RelPost::get_by_id(id(&post), (), opts), ":missing is not a valid load");
}

resource! {
    pub RelUnreadableLink, domain: RelDomain, data_layer: Ets;
    attributes {
        integer_primary_key :id
        attribute :source_id, :integer
        attribute :destination_id, :integer
    }
}
resource! {
    pub RelLinked, domain: RelDomain, data_layer: Ets;
    attributes { integer_primary_key :id }
    actions { defaults [:read] }
    relationships {
        many_to_many :others, RelLinked {
            through RelUnreadableLink
            source_attribute_on_join_resource :source_id
            destination_attribute_on_join_resource :destination_id
        }
        has_many :links, RelUnreadableLink, destination_attribute: :source_id
    }
}
#[test]
fn unreadable_resources_can_not_be_loaded() {
    for relationship in ["others", "links"] {
        let errors = RelLinked::query().validate_load(relationship);
        let [error] = &errors[..] else { panic!("{relationship}: {errors:?}") };
        assert_eq!(error.kind(), ErrorKind::NoReadAction);
        // Also when only the join resource can not be read
        assert_eq!(error.get("resource"), Some(&RelUnreadableLink::resource().into()));
        let when = format!("loading relationship {relationship}");
        assert_eq!(error.get("when"), Some(&when.into()));
    }
}

#[test]
fn an_invalid_query_of_a_load_tells_its_errors() {
    let query = RelLinked::query().sort("nowhere").load("nobody");
    let errors = RelPost::query().validate_load(("author", query));
    let [error] = &errors[..] else { panic!("{errors:?}") };
    assert_eq!(error.kind(), ErrorKind::InvalidLoadQuery);
    let expected = "Invalid query\n* [:load] - :nobody is not a valid load\n\
                    * [:sort] - No such field nowhere for resource ";
    assert!(error.to_string().starts_with(expected), "{error}");
}

#[test]
fn a_relationship_loaded_twice_keeps_the_selection() {
    let author = author("author");
    let input = map! { title: "post1", category: "foo", contents: "text", author_id: id(&author) };
    post(input);
    let mut statement = LoadStatement::from(("posts", "author"));
    statement.push(("posts", RelPost::query().select(&["title"])));
    let author = read(RelAuthor::query().load(statement)).remove(0);
    let post = author.related_list("posts").remove(0);
    assert_eq!(post["title"], "post1".into());
    assert!(post["contents"].is_not_loaded());
    assert_eq!(post["author"].field("name"), "author".into());
}

#[test]
fn loads_of_the_action() {
    let author = author("a");
    let input = map! { title: "post", category: "category 1", author_id: id(&author) };
    let post = post(input);
    assert!(post["category_length"].is_not_loaded());
    assert_eq!(load(&post, "author")["category_length"], "10".into());
    let related = load(&author, "posts").related_list("posts").remove(0);
    assert_eq!(related["category_length"], "10".into());
}

#[test]
fn arguments_replace_the_ones_of_the_action() {
    let author = author("a");
    let post = post_of(&author, "post");
    for (args, sum) in [(map! {}, 3), (map! { a: 3, b: 4 }, 7)] {
        let statement = LoadStatement::from([("sum", args)]);
        assert_eq!(load(&post, statement.clone())["sum"], sum.into());
        let author = load(&author, ("posts", statement));
        assert_eq!(author.related_list("posts")[0]["sum"], sum.into());
    }
}

#[test]
fn creating_without_a_read_action() {
    let changeset = Changeset::for_create(RelNoRead::resource(), "create", (), ()).load("id_calc");
    let record = ash::create(changeset, ()).unwrap();
    assert_eq!(record["id"], record["id_calc"]);
}

mod strict_loads {
    use super::*;
    use ash::BulkStatus;

    fn setup() -> (Record, Record) {
        let author = create(RelAuthor::resource(), map! { name: "a", bio: "bio" });
        let input = map! { title: "post", contents: "contents", author_id: id(&author) };
        (author, post(input))
    }
    fn strict_opts() -> Opts {
        opts! { load: LoadStatement::from(("author", "name")), strict: true }
    }
    #[track_caller]
    fn assert_strict(post: &Record) {
        assert_eq!(post["author"].field("name"), "a".into());
        assert!(post["author"].field("bio").is_not_loaded());
    }

    #[test]
    fn select_only_what_is_asked_for() {
        let (author, _) = setup();
        for (statement, everything) in
            [(LoadStatement::from(("posts", "title")), false), ("posts".into(), true)]
        {
            let read = read(RelAuthor::query().load_with(statement.clone(), true)).remove(0);
            let loaded = ash::load(author.clone(), statement, opts! { strict: true }).unwrap();
            for author in [read, loaded] {
                let post = author.related_list("posts").remove(0);
                assert_eq!(post["title"], "post".into());
                assert_eq!(!post["contents"].is_not_loaded(), everything);
            }
        }
    }

    #[test]
    fn on_write_actions() {
        let (author, post) = setup();
        let input = map! { title: "new", author_id: id(&author) };
        let resource = RelPost::resource();
        assert_strict(&ash::create_input(resource, input.clone(), strict_opts()).unwrap());
        let changeset = Changeset::for_create(resource, "create", input.clone(), ());
        assert_strict(&ash::create(changeset.clone(), strict_opts()).unwrap());
        let changeset = changeset.load_with(("author", "name"), true);
        assert_strict(&ash::create(changeset, ()).unwrap());

        let opts = opts! { load: LoadStatement::from(("author", "name")) };
        let created = ash::create_input(resource, input, opts).unwrap();
        assert_eq!(created["author"].field("bio"), "bio".into());

        let updated = ash::update_input(&post, map! { title: "updated" }, strict_opts()).unwrap();
        assert_strict(&updated);
        let opts = strict_opts().return_destroyed(true);
        assert_strict(&ash::destroy(&post, opts).unwrap().unwrap());
    }

    #[test]
    fn on_bulk_actions() {
        use ash::resource::BulkStrategy;
        let (author, _) = setup();
        let input = map! { title: "new", author_id: id(&author) };
        let opts = strict_opts().return_records(true);
        let created = ash::bulk_create(vec![input], RelPost::resource(), "create", opts.clone());
        assert_eq!(created.status, BulkStatus::Success, "{:?}", created.errors);
        assert_strict(&created.records.unwrap()[0]);
        for strategy in [BulkStrategy::Atomic, BulkStrategy::Stream] {
            let opts = opts.clone().strategy(&[strategy]);
            let query = RelPost::query().filter(expr!(title in ["post", "updated"]));
            let input = map! { title: "updated" };
            let updated = ash::bulk_update(query, "update", input, opts.clone());
            assert_eq!(updated.status, BulkStatus::Success, "{:?}", updated.errors);
            assert_strict(&updated.records.unwrap()[0]);
            let id = id(&post_of(&author, "destroy"));
            let query = RelPost::query().filter(expr!(id == ^id));
            let destroyed = ash::bulk_destroy(query, "destroy", (), opts);
            assert_eq!(destroyed.status, BulkStatus::Success, "{:?}", destroyed.errors);
            assert_strict(&destroyed.records.unwrap()[0]);
        }
    }
}
