//! Tests of ETS queries that need related data: aggregates, calculations and lateral joins.

use ash::data_layer::ets::Ets;
use ash::expr::RefField;
use ash::prelude::*;
use ash::query::AggregateOpts;
use ash::resource::{AggregateKind, CustomAggregate};
use bigdecimal::BigDecimal;
use std::any::Any;

domain! {
    pub RelatedDomain;

    resources { allow_unregistered? true }
}
resource! {
    pub Author, domain: RelatedDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :favorite, :string, public?: true
    }
    relationships {
        has_many :posts, Post { public? true  sort [title: :asc] }
        has_many :best_posts, Post { sort [score: :desc]  limit 2 }
        has_many :worse_posts, Post { no_attributes? true  filter expr(title != parent(favorite)) }
        has_many :comments, through: [:posts, :comments]
        has_many :named_comments, through: [:posts, :comments] { filter expr(body == parent(name)) }
    }
    aggregates {
        count :post_count, :posts { public? true }
        count :good_post_count, :posts { filter expr(score > 1) }
        count :distinct_scores, :posts { field :score  uniq? true }
        sum :total_score, :posts, :score
        sum :total_price, :posts, :price
        avg :average_score, :posts, :score
        avg :average_price, :posts, :price
        max :highest_score, :posts, :score
        min :lowest_score, :posts, :score
        min :missing_score, :posts, :score { filter expr(score > 100)  default 0 }
        first :first_title, :posts, :title
        first :best_title, :posts, :title { sort [score: :desc_nils_last] }
        first :first_score, :posts, :score { sort [title: :asc] }
        first :first_score_or_nil, :posts, :score { sort [title: :asc]  include_nil? true }
        list :titles, :posts, :title
        list :scores, :posts, :score
        list :scores_and_nil, :posts, :score { include_nil? true }
        exists :has_posts, :posts
        exists :has_great_posts, :posts { filter expr(score > 100) }
        count :comment_count, [:posts, :comments]
        count :comments_of_good_posts, [:posts, :comments] { join_filter :posts, expr(score > 1) }
        list :comments_like_title, [:posts, :comments], :body {
            join_filter [:posts, :comments], expr(body == parent(title))
        }
        sum :total_comments, :posts, :comment_count
        max :longest_title, :posts, :title_length
        custom :joined, :posts, :string { implementation Joined  field :title }
        count :all_posts, Post
        count :posts_with_favorite, Post { filter expr(title == parent(favorite)) }
    }
}
resource! {
    pub Post, domain: RelatedDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :price, :decimal, public?: true
    }
    relationships {
        belongs_to :author, Author { public? true  attribute_writable? true }
        has_many :comments, Comment
        many_to_many :tags, Tag {
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
        many_to_many :first_tags, Tag {
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
            sort [name: :asc]
        }
    }
    aggregates { count :comment_count, :comments }
    calculations {
        calculate :title_length, :integer, expr(string_length(title))
        calculate :label, :string, expr(author.name <> ": " <> title)
        calculate :busy?, :boolean, expr(comment_count > 1)
    }
}
resource! {
    pub Comment, domain: RelatedDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
    }
    relationships { belongs_to :post, Post { public? true  attribute_writable? true } }
}
resource! {
    pub Tag, domain: RelatedDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}
resource! {
    pub PostTag, domain: RelatedDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, create: :*] }
    relationships {
        belongs_to :post, Post { primary_key? true  allow_nil? false  public? true }
        belongs_to :tag, Tag { primary_key? true  allow_nil? false  public? true }
    }
}

struct Joined;
impl CustomAggregate for Joined {
    fn describe(&self) -> String {
        "joined".into()
    }
    fn aggregate(&self, values: &[Value]) -> Result<Value> {
        let texts: Vec<String> = values.iter().map(Value::to_string).collect();
        Ok(texts.join("+").into())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn create(resource: impl Into<Resource>, params: Map) -> Record {
    ash::create_input(resource.into(), params, ()).unwrap()
}
/// Ann has the posts a (3 points, comments a and Ann), b (1 point, comment x) and c (no points). Bob
/// has d (1 point).
fn seed() -> (Record, Record) {
    let ann = create(Author::resource(), map! { name: "Ann", favorite: "b" });
    let bob = create(Author::resource(), map! { name: "Bob" });
    let post = |author: &Record, title: &str, score: Option<i64>, price: Option<&str>| {
        let price = price.map(|price| price.parse::<BigDecimal>().unwrap());
        let author_id = author["id"].clone();
        let params = map! { title: title, score: score, price: price, author_id: author_id };
        create(Post::resource(), params)
    };
    let a = post(&ann, "a", Some(3), Some("1.10"));
    let b = post(&ann, "b", Some(1), Some("2.25"));
    post(&ann, "c", None, None);
    post(&bob, "d", Some(1), None);
    for (post, body) in [(&a, "a"), (&a, "Ann"), (&b, "x")] {
        create(Comment::resource(), map! { body: body, post_id: post["id"].clone() });
    }
    for (post, names) in [(&a, ["x", "y", "z"]), (&b, ["y", "w", "v"])] {
        for name in names {
            let tag = create(Tag::resource(), map! { name: name });
            let link = map! { post_id: post["id"].clone(), tag_id: tag["id"].clone() };
            create(PostTag::resource(), link);
        }
    }
    (ann, bob)
}
fn authors(load: &[&str]) -> [Record; 2] {
    let query = Query::new(Author::resource()).sort("name").load(load);
    ash::read(query, ()).unwrap().into_records().try_into().unwrap()
}
fn sorted(value: &Value) -> Vec<Value> {
    let mut values = value.clone().wrap_list();
    values.sort();
    values
}

#[test]
fn counting() {
    seed();
    let [ann, bob] = authors(&[
        "post_count",
        "good_post_count",
        "distinct_scores",
        "has_posts",
        "has_great_posts",
        "comment_count",
        "comments_of_good_posts",
        "all_posts",
        "posts_with_favorite",
    ]);
    let counts = |record: &Record| {
        ["post_count", "good_post_count", "distinct_scores", "comment_count"]
            .map(|name| record[name].as_int().unwrap())
    };
    assert_eq!(counts(&ann), [3, 1, 2, 3]);
    assert_eq!(counts(&bob), [1, 0, 1, 0]);
    assert_eq!((&ann["has_posts"], &ann["has_great_posts"]), (&true.into(), &false.into()));
    assert_eq!(ann["comments_of_good_posts"], 2.into());
    assert_eq!((&ann["all_posts"], &bob["all_posts"]), (&4.into(), &4.into()));
    assert_eq!(ann["posts_with_favorite"], 1.into());
    assert_eq!(bob["posts_with_favorite"], 0.into());
}

#[test]
fn numbers() {
    seed();
    let [ann, bob] = authors(&[
        "total_score",
        "total_price",
        "average_score",
        "average_price",
        "highest_score",
        "lowest_score",
        "missing_score",
        "total_comments",
        "longest_title",
    ]);
    let decimal = |text: &str| Value::decimal(text.parse::<BigDecimal>().unwrap());
    assert_eq!(ann["total_score"], 4.into());
    assert_eq!(ann["total_price"], decimal("3.35"));
    assert_eq!(ann["average_score"], 2.0.into());
    assert_eq!(ann["average_price"], decimal("1.675"));
    assert_eq!((&ann["highest_score"], &ann["lowest_score"]), (&3.into(), &1.into()));
    assert_eq!(ann["missing_score"], 0.into());
    assert_eq!(ann["total_comments"], 3.into());
    assert_eq!(ann["longest_title"], 1.into());
    assert_eq!((&bob["total_price"], &bob["average_price"]), (&Value::Nil, &Value::Nil));
}

#[test]
fn values() {
    seed();
    let [ann, bob] = authors(&[
        "first_title",
        "best_title",
        "first_score",
        "first_score_or_nil",
        "titles",
        "scores",
        "scores_and_nil",
        "comments_like_title",
        "joined",
    ]);
    assert_eq!((&ann["best_title"], &bob["best_title"]), (&"a".into(), &"d".into()));
    assert_eq!((&ann["first_score"], &ann["first_score_or_nil"]), (&3.into(), &3.into()));
    assert_eq!(sorted(&ann["titles"]), ["a", "b", "c"].map(Value::from));
    assert_eq!(sorted(&ann["scores"]), [1, 3].map(Value::from));
    assert_eq!(sorted(&ann["scores_and_nil"]), [1.into(), 3.into(), Value::Nil]);
    assert_eq!(ann["comments_like_title"], list!["a"]);
    assert_eq!(bob["comments_like_title"], Value::list(Vec::<Value>::new()));
    assert_eq!(ann["joined"].to_string().split('+').count(), 3);
    assert_eq!(bob["joined"], "d".into());
}

#[test]
fn filtering_and_sorting_by_related_data() {
    seed();
    let names = |query: Query| -> Vec<String> {
        let records = ash::read(query, ()).unwrap();
        records.iter().map(|r| r.value("title").to_string()).collect()
    };
    let posts = || Query::new(Post::resource());
    assert_eq!(names(posts().filter(expr!(author.name == "Ann")).sort("title")), ["a", "b", "c"]);
    assert_eq!(names(posts().filter(expr!(author.post_count > 1)).sort("-title")), ["c", "b", "a"]);
    assert_eq!(names(posts().filter(expr!(exists(comments, body == "x")))), ["b"]);
    assert_eq!(names(posts().filter(expr!(busy?))), ["a"]);
    assert_eq!(names(posts().filter(expr!(label == "Bob: d"))), ["d"]);
    let by_comments = posts().sort(vec!["-comment_count", "title"]);
    assert_eq!(names(by_comments.clone()), ["a", "b", "c", "d"]);
    assert_eq!(names(by_comments.limit(1).offset(1)), ["b"]);
    assert_eq!(names(posts().sort(vec!["author.name", "-title"])), ["c", "b", "a", "d"]);
}

#[test]
fn calculations_use_related_data() {
    seed();
    let query = Query::new(Post::resource()).sort("title").load(["label", "busy?", "title_length"]);
    let posts = ash::read(query, ()).unwrap();
    let labels: Vec<Value> = posts.iter().map(|post| post["label"].clone()).collect();
    assert_eq!(labels, ["Ann: a", "Ann: b", "Ann: c", "Bob: d"].map(Value::from));
    assert_eq!((&posts[0]["busy?"], &posts[1]["busy?"]), (&true.into(), &false.into()));
    assert_eq!(posts[0]["title_length"], 1.into());
    // What the calculations needed is not left on the records.
    assert!(posts[0]["author"].is_not_loaded() && posts[0]["comment_count"].is_not_loaded());
}

#[test]
fn aggregates_over_a_query() {
    seed();
    let field = |name: &str| AggregateOpts {
        field: Some(RefField::Name(Atom::new(name))),
        ..Default::default()
    };
    let good = Query::new(Post::resource()).filter(expr!(score > 1));
    let aggregates = vec![
        (atom!("count"), AggregateKind::Count, AggregateOpts::default()),
        (atom!("total"), AggregateKind::Sum, field("score")),
        (atom!("distinct"), AggregateKind::Count, AggregateOpts { uniq: true, ..field("score") }),
        (atom!("comments"), AggregateKind::Sum, field("comment_count")),
        (atom!("lengths"), AggregateKind::List, field("title_length")),
        (
            atom!("good"),
            AggregateKind::List,
            AggregateOpts { query: Some(Box::new(good)), ..field("title") },
        ),
    ];
    let values = ash::aggregate(Post, aggregates, ()).unwrap();
    let get = |name: &str| values.get_atom(name).unwrap().clone();
    assert_eq!([get("count"), get("total"), get("distinct")], [4, 5, 2].map(Value::from));
    assert_eq!(get("comments"), 3.into());
    assert_eq!(get("lengths"), list![1, 1, 1, 1]);
    assert_eq!(get("good"), list!["a"]);
    let limited = Query::new(Post::resource()).sort("-title").limit(2);
    assert_eq!(ash::list(limited, "title", ()).unwrap(), ["d", "c"].map(Value::from));
}

#[test]
fn relationships_with_limits() {
    seed();
    let [ann, bob] = authors(&["best_posts", "worse_posts", "comments", "named_comments"]);
    let related = |record: &Record, relationship: &str, field: &str| -> Vec<Value> {
        record.related_list(relationship).iter().map(|r| r.value(field)).collect()
    };
    // Descending puts nil first
    assert_eq!(related(&ann, "best_posts", "title"), ["c", "a"].map(Value::from));
    assert_eq!(related(&bob, "best_posts", "title"), ["d"].map(Value::from));
    let mut worse = related(&ann, "worse_posts", "title");
    worse.sort();
    assert_eq!(worse, ["a", "c", "d"].map(Value::from));
    let mut comments = related(&ann, "comments", "body");
    comments.sort();
    assert_eq!(comments, ["Ann", "a", "x"].map(Value::from));
    assert_eq!(related(&ann, "named_comments", "body"), ["Ann"].map(Value::from));
    assert_eq!(related(&bob, "comments", "body"), []);
}

#[test]
fn a_query_for_a_relationship_applies_to_each_record() {
    seed();
    let tags = Query::new(Tag::resource()).sort("name").limit(2);
    let comments = Query::new(Comment::resource()).sort("body").offset(1);
    let query = Query::new(Post::resource())
        .sort("title")
        .limit(2)
        .load(vec![("tags", tags), ("comments", comments)]);
    let posts = ash::read(query, ()).unwrap();
    let names = |post: &Record, relationship: &str, field: &str| -> Vec<String> {
        post.related_list(relationship).iter().map(|r| r.value(field).to_string()).collect()
    };
    assert_eq!(names(&posts[0], "tags", "name"), ["x", "y"]);
    assert_eq!(names(&posts[1], "tags", "name"), ["v", "w"]);
    assert_eq!(names(&posts[0], "comments", "body"), ["a"]);
    assert_eq!(names(&posts[1], "comments", "body"), [""; 0]);
}
