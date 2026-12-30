//! The examples in the documentation of `Ash.Query` (`lib/ash/query/query.ex`)

use super::*;
use crate::support::{see, seen};
use ash::changeset::{AfterAction, BeforeAction};
use ash::notifier::{Notification, Notifier};
use ash::page::PageOpts;
use ash::query::{AggregateOpts, Combination, QueryPart};
use ash::resource::AggregateKind;
use ash::sort::SortOrder::*;

struct Seen;
impl Notifier for Seen {
    fn notify(&self, notification: &Notification) {
        see(format!("notified {}", notification.metadata["at"]));
    }
}

resource! {
    pub Author, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :active, :boolean, default: true
        attribute :score, :integer, default: 0
    }
    relationships { has_many :posts, Post }
    aggregates { count :post_count, :posts }
    calculations {
        calculate :full_name, :string, expr(name <> ^arg(:separator) <> name) {
            argument :separator, :string {
                default " "
                constraints [allow_empty?: true, trim?: false]
            }
        }
    }
    actions { defaults [:read] }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets, simple_notifiers: [Seen];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string
        attribute :content, :string
        attribute :likes, :integer, default: 0
        attribute :published, :boolean, default: true
        attribute :published_on, :date
        attribute :tags, {:array, :string}, default: []
        attribute :metadata, :map, select_by_default?: false
    }
    relationships {
        belongs_to :author, Author
        has_many :comments, Comment
    }
    actions {
        defaults [:read]
        read :published {
            argument :since, :date
            filter expr(published == true and (is_nil(^arg(:since)) or published_on >= ^arg(:since)))
        }
        read :complex_search {
            argument :search_text, :string
            modify_query |query, data_layer_query| {
                let text = query.arguments["search_text"].clone();
                let filter = Filter::parse(Post::resource(), expr!(contains(title, ^text)))?;
                let data_layer = Post::resource().data_layer();
                Ok(data_layer.filter(data_layer_query, &filter, Post::resource())?)
            }
        }
    }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :rating, :integer, default: 1 }
    relationships { belongs_to :post, Post  belongs_to :author, Author }
    actions { defaults [:read] }
}

fn posts() -> Query {
    Query::new(Post)
}
fn authors() -> Query {
    Query::new(Author)
}
fn post(title: &str, likes: i64) -> Record {
    create(Post, map! { title: title, likes: likes })
}

#[test]
fn overview() {
    let [ada, bob] = ["ada", "bob"].map(|name| create(Author, map! { name: name }));
    for (author, title, published) in
        [(&ada, "a", true), (&ada, "b", false), (&bob, "c", true), (&bob, "d", true)]
    {
        let author_id = author["id"].clone();
        let post = map! { author_id: author_id, title: title, published: published, likes: 11 };
        let post = create(Post, post);
        create(Comment, map! { post_id: post["id"].clone() });
    }
    assert_eq!(read(posts().filter(expr!(likes > 10)).sort(["title"]), "title").len(), 4);

    let query = authors()
        .aggregate(
            "published_post_count",
            AggregateKind::Count,
            &["posts"],
            AggregateOpts::new().filter(expr!(published == true)),
        )
        .sort([("published_post_count", Desc)])
        .limit(10);
    let sorted = ash::read(query, ()).unwrap();
    let counts: Vec<_> =
        sorted.iter().map(|author| author.aggregates["published_post_count"].clone()).collect();
    assert_eq!(counts, [2.into(), 1.into()]);

    let query = authors().load("post_count").load(load![posts: [comments]]).sort("name");
    let authors = ash::read(query, ()).unwrap();
    assert_eq!(authors[0]["post_count"], 2.into());
    assert_eq!(authors[0].related_list("posts")[0].related_list("comments").len(), 1);
}
#[test]
fn escape_hatches() {
    create(Post, map! { title: "Fred", tags: vec!["important", "x"] });
    post("other", 0);
    let contains = |args: &[Value]| {
        let (all, some) = (args[0].as_list().unwrap(), args[1].as_list().unwrap());
        some.iter().all(|item| all.contains(item))
    };
    let query = posts()
        .filter(expr!(fragment(|args| args[0].to_string().to_lowercase(), title) == "fred"))
        .filter(expr!(fragment(contains, tags, ["important"])));
    assert_eq!(read(query, "title"), texts(["Fred"]));

    let query = posts().for_read("complex_search", map! { search_text: "oth" }, ());
    assert_eq!(read(query, "title"), texts(["other"]));

    // Build a query, and get the corresponding data layer query
    let read = ash::data_layer_query(posts().for_read("read", (), ()), ()).unwrap();
    let query = Post::resource().data_layer().limit(read.query.clone(), 1, Post::resource());
    let results = Post::resource().data_layer().run_query(query.ok().unwrap(), Post::resource());
    assert_eq!(results.ok().unwrap().len(), 1);
}
#[test]
fn combinations() {
    for (name, score) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
        create(Author, map! { name: name, score: score, active: name != "d" });
    }
    let query = authors().filter(expr!(active == true)).combination_of(vec![
        // must always begin with a base combination
        Combination::base().sort([("score", Desc)]).filter(expr!(name != "c")).limit(2),
        Combination::union().sort([("score", Asc)]).filter(expr!(name != "b")).limit(1),
    ]);
    assert_eq!(read_sorted(query, "name"), texts(["a", "b"]));
}
#[test]
fn filters_and_actions() {
    let day = |text: &str| Value::Date(text.parse().unwrap());
    create(Post, map! { title: "old", published_on: day("2022-01-01"), likes: 200 });
    create(Post, map! { title: "new", published_on: day("2024-01-01") });
    create(Post, map! { title: "draft", published: false, likes: 300 });
    assert_eq!(read(posts().filter(kw! { published: true }), "title").len(), 2);
    assert_eq!(read(posts().filter(expr!(likes > 100)), "title").len(), 2);
    let both = posts().filter(expr!(published == true)).filter(expr!(likes > 100));
    assert_eq!(read(both, "title"), texts(["old"]));

    let published = |params: Map| posts().for_read("published", params, ());
    let query = published(map! { since: day("2023-01-01") });
    assert_eq!(query.action.as_ref().unwrap().name, "published");
    assert_eq!(query.get_argument("since"), day("2023-01-01"));
    assert_eq!(query.fetch_argument("since"), Some(day("2023-01-01")));
    assert_eq!(read(query, "title"), texts(["new"]));
    let string_keys: Map =
        [(Value::from("since"), Value::from("2023-01-01"))].into_iter().collect();
    assert_eq!(published(string_keys).get_argument("since"), day("2023-01-01"));
    assert_eq!(published(map! {}).get_argument("since"), Value::Nil);
    assert_eq!(published(map! {}).fetch_argument("since"), None);
    assert_eq!(published(map! { since: () }).fetch_argument("since"), Some(Value::Nil));

    let query = posts().set_argument("category", "tech").set_argument("published", true);
    assert_eq!(query.arguments.len(), 2);
    let query = posts().set_tenant("org_123").filter(kw! { published: true });
    assert_eq!(query.tenant, Some("org_123".into()));
    let query = posts().put_context("source", "api").put_context("locale", "en_US");
    assert_eq!(query.context, map! { source: "api", locale: "en_US" });
}
#[test]
fn hooks() {
    let restricted = post("restricted", 1);
    let query = posts()
        .around_transaction(|query, run| {
            see("start");
            let result = run(query);
            see("end");
            result
        })
        .before_transaction(|query| {
            see("before_transaction");
            Ok(query)
        })
        .before_action(|query| if query.sort.is_empty() { query.sort("title") } else { query })
        .before_action_first(|query| {
            see(format!("sorted: {}", !query.sort.is_empty()));
            query
        })
        .before_action(|query| {
            see(format!("sorted: {}", !query.sort.is_empty()));
            query
        })
        .after_action(|_, records| {
            see(format!("loaded {}", records.len()));
            let enriched = records.into_iter().map(|record| record.with("content", "enriched"));
            Ok(enriched.collect::<Vec<_>>())
        })
        .after_transaction(|_, result| {
            see("after_transaction");
            result
        });
    assert_eq!(read(query, "content"), texts(["enriched"]));
    let expected = [
        "start",
        "before_transaction",
        "sorted: false",
        "sorted: true",
        "loaded 1",
        "after_transaction",
        "end",
    ];
    assert_eq!(seen(), expected);

    // Add notifications after the action
    let notification = |at: &str| {
        let mut notification = Notification::new(Post::resource());
        notification.metadata = map! { at: at };
        notification
    };
    let query = posts()
        .before_action(move |query| {
            BeforeAction::with_notifications(query, vec![notification("before")])
        })
        .after_action(move |_, records| {
            Ok(AfterAction::with_notifications(records, vec![notification("after")]))
        });
    ash::read(query, ()).unwrap();
    assert_eq!(seen(), ["notified before", "notified after"]);

    // Validate results and potentially error
    let id = restricted["id"].clone();
    let query = posts().after_action(move |_, records| {
        if records.iter().any(|record| record["id"] == id) {
            Err("Access denied to restricted posts".into())
        } else {
            Ok(records)
        }
    });
    let error = ash::read(query.clone(), ()).unwrap_err();
    assert!(error.to_string().contains("Access denied to restricted posts"), "{error}");
    // Retry once
    let attempts = query.before_action(|query| {
        see("attempt");
        query
    });
    let query =
        attempts.around_transaction(|query, run| run(query.clone()).or_else(|_| run(query)));
    ash::read(query, ()).unwrap_err();
    assert_eq!(seen(), ["attempt", "attempt"]);

    // An error stops the read
    for query in [
        posts().before_transaction(|query| Ok(query.add_error("not now"))),
        posts().before_transaction(|_| Err("not now".into())),
        posts().before_action(|query| query.add_error("not now")),
    ] {
        let query = query.after_action(|_, records| {
            see("ran");
            Ok(records)
        });
        let error = ash::read(query, ()).unwrap_err();
        assert!(error.to_string().contains("not now"), "{error}");
    }
    assert_eq!(seen(), [""; 0]);
}
#[test]
fn selecting() {
    create(Post, map! { title: "a", content: "b", likes: 3, metadata: map! { x: 1 } });
    // Whether title, content, likes and metadata are there
    let selected = |query: Query| {
        let post = ash::read_one(query, ()).unwrap().unwrap();
        assert!(!post["id"].is_nil() && !post["id"].is_not_loaded());
        ["title", "content", "likes", "metadata"].map(|field| post.is_selected(field))
    };
    let some = || posts().select(&["title", "content"]);
    assert_eq!(selected(posts()), [true, true, true, false]);
    assert_eq!(selected(some()), [true, true, false, false]);
    assert_eq!(
        selected(posts().select(&["title"]).select(&["content"])),
        [true, true, false, false]
    );
    let replaced = posts().select(&["title"]).select_only(&["content".into()]);
    assert_eq!(selected(replaced), [false, true, false, false]);
    assert_eq!(selected(posts().ensure_selected(&["metadata"])), [true; 4]);
    assert_eq!(selected(some().ensure_selected(&["likes"])), [true, true, true, false]);
    assert_eq!(selected(posts().deselect(&["content"])), [true, false, true, false]);
    assert_eq!(selected(some().deselect(&["content"])), [true, false, false, false]);
    assert_eq!(selected(posts().deselect(&[])), [true, true, true, false]);
    // Primary key attributes can not be deselected
    assert_eq!(selected(posts().deselect(&["id"])), [true, true, true, false]);

    assert!(posts().selecting("title") && !posts().selecting("metadata"));
    assert!(some().selecting("title") && !some().selecting("likes") && some().selecting("id"));
}
#[test]
fn loading() {
    let author = create(Author, map! { name: "ada" });
    let post = create(Post, map! { title: "a", author_id: author["id"].clone() });
    let ids = map! { post_id: post["id"].clone(), author_id: author["id"].clone() };
    create(Comment, ids);

    let query = posts().load(load![comments: [author]]);
    assert!(query.loading(&["comments"]) && query.loading(&["comments", "author"]));
    assert!(!query.loading(&["author"]) && !query.loading(&["author", "posts"]));

    // Load relationships with custom queries
    let none = authors().filter(kw! { active: false });
    let post = ash::load(post, load![comments: [author: (none)]], ()).unwrap();
    assert!(post.related_list("comments")[0].related("author").is_none());

    // Load calculations with arguments
    let author = ash::load(author, load![full_name: { separator: ", " }], ()).unwrap();
    assert_eq!(author["full_name"], "ada, ada".into());

    // Only load specific fields on relationships
    let query = authors().load_with(load![name, posts: [title]], true);
    let author = ash::read_one(query, ()).unwrap().unwrap();
    let post = &author.related_list("posts")[0];
    assert!(post.is_selected("title") && !post.is_selected("content"));
}
#[test]
fn sorting() {
    let [ada, bob] = ["ada", "bob"].map(|name| create(Author, map! { name: name, score: 1 }));
    create(Author, map! { score: 2 });
    let names = |query: Query| read(query, "name");
    let (a, b, nil) = (|| Value::from("ada"), || Value::from("bob"), Value::Nil);
    assert_eq!(names(authors().sort("name")), [a(), b(), nil.clone()]);
    assert_eq!(names(authors().sort([("name", Desc)])), [nil.clone(), b(), a()]);
    assert_eq!(names(authors().sort([("name", DescNilsLast)])), [b(), a(), nil.clone()]);
    assert_eq!(names(authors().sort([("score", Desc), ("name", Asc)])), [nil.clone(), a(), b()]);
    // A comma separated list of fields, each with an optional prefix
    assert_eq!(names(authors().sort("-score,name")), [nil.clone(), a(), b()]);
    assert_eq!(names(authors().sort("--name")), [b(), a(), nil.clone()]);
    assert_eq!(names(authors().sort("++name")), [nil.clone(), a(), b()]);
    assert_eq!(names(authors().sort(["-score", "+name"])), [nil.clone(), a(), b()]);
    // Calculations
    let separated = ("full_name", map! { separator: " " }, Desc);
    assert_eq!(names(authors().sort([separated])), [nil.clone(), b(), a()]);
    // Ad hoc calculations
    let query = authors().calculate("backwards", "integer", expr!(-score), ());
    assert_eq!(names(query.sort("-backwards,name")), [a(), b(), nil.clone()]);
    // Expressions
    for _ in 0..2 {
        create(Post, map! { title: "of bob", author_id: bob["id"].clone() });
    }
    create(Post, map! { title: "of ada", author_id: ada["id"].clone() });
    let most_posts = [(expr!(count(posts)), Desc)];
    assert_eq!(names(authors().sort(most_posts).limit(2)), [b(), a()]);
    // Specify a type (required in some cases when we can't determine a type)
    let lower = expr!(fragment(|args| args[0].to_string().to_lowercase(), name));
    let lower = ash::expr::calc(lower, Some("string".into())).unwrap();
    assert_eq!(names(authors().filter(expr!(not is_nil(name))).sort([(lower, Desc)])), [b(), a()]);
    // Related fields
    let titles = read(posts().sort("author.name,title"), "title");
    assert_eq!(titles, texts(["of ada", "of bob", "of bob"]));
    assert_eq!(read(posts().sort([("author.name", Desc)]), "title")[2], "of ada".into());
    // Only if there is no sort yet
    assert_eq!(names(authors().default_sort("name")), [a(), b(), nil.clone()]);
    assert_eq!(names(authors().sort("-name").default_sort("name")), [nil, b(), a()]);

    assert_eq!(read(posts().distinct("title"), "title").len(), 2);
    assert_eq!(read(posts().distinct(["title", "id"]), "title").len(), 3);
}
#[test]
fn limits_and_pages() {
    for i in 0..9 {
        post(&i.to_string(), i);
    }
    let titles = |query: Query| read(query, "title");
    assert_eq!(titles(posts().sort("likes").offset(3).limit(3)), texts(["3", "4", "5"]));
    // `None` keeps the limit
    assert_eq!(posts().limit(3).limit(None).limit, Some(3));
    assert_eq!(posts().limit(3).unset(&[QueryPart::Limit]).limit, None);

    let page = PageOpts::new().limit(4).offset(4).count(true);
    let page = ash::read(posts().sort("likes").page(page), ()).unwrap().into_page().unwrap();
    assert_eq!((page.results[0]["title"].clone(), page.count), ("4".into(), Some(9)));
    // Disable pagination (return all results)
    let all = posts().page(PageOpts::new().limit(4)).page(false);
    assert_eq!(titles(all).len(), 9);
}
#[test]
fn building() {
    for (name, score) in [("fred", 1), ("fred", 2), ("marge", 3)] {
        create(Author, map! { name: name, score: score });
    }
    let options = kw! {
        filter: kw! { name: "fred" },
        sort: kw! { score: atom!("desc") },
        load: list![atom!("full_name"), atom!("post_count")],
        offset: 1,
    };
    let found = ash::read_one(Query::build(Author, &options), ()).unwrap().unwrap();
    assert_eq!((&found["score"], &found["full_name"]), (&1.into(), &"fred fred".into()));
    let query = Query::build(Author, &kw! { filter: expr!(name == "marge") });
    assert_eq!(read(query, "score"), [3.into()]);
}
#[test]
fn calculations_and_aggregates() {
    let author = create(Author, map! { name: "ada" });
    for likes in [1, 3] {
        let published = likes == 3;
        let author_id = author["id"].clone();
        create(Post, map! { likes: likes, published: published, author_id: author_id });
    }
    let of_likes = || AggregateOpts::new().field("likes");
    let of_published = of_likes().query(posts().filter(kw! { published: true }));
    let with_default = of_likes().filter(expr!(likes > 10)).default_value(0);
    let query = authors()
        .aggregate("post_count", AggregateKind::Count, &["posts"], ())
        .aggregate("total_likes", AggregateKind::Sum, &["posts"], of_likes())
        .aggregate("avg_published_likes", AggregateKind::Avg, &["posts"], of_published)
        .aggregate("popular_likes", AggregateKind::Sum, &["posts"], with_default)
        .calculate("display_name", "string", expr!(name <> "!"), ())
        .calculate("discounted", "integer", expr!(score + ^arg(:rate)), map! { rate: 5 });
    let author = ash::read_one(query, ()).unwrap().unwrap();
    for (name, expected) in [
        ("post_count", Value::from(2)),
        ("total_likes", 4.into()),
        ("avg_published_likes", 3.0.into()),
        ("popular_likes", 0.into()),
    ] {
        assert_eq!(author.aggregates[name], expected, "{name}");
    }
    assert_eq!(author.calculations["display_name"], "ada!".into());
    assert_eq!(author.calculations["discounted"], 5.into());

    let args = map! { separator: "-" };
    let query = authors().load_calculation_as("full_name", "dashed", args, ());
    let author = ash::read_one(query, ()).unwrap().unwrap();
    assert_eq!(author.calculations["dashed"], "ada-ada".into());
}
#[test]
fn applying_to_records() {
    let author = create(Author, map! { name: "ada" });
    let post = |title: &str, likes: i64| {
        let author_id = author["id"].clone();
        let post = map! { title: title, likes: likes, published: likes > 5, author_id: author_id };
        Record::build(Post::resource(), post)
    };
    let records = || vec![post("C", 5), post("A", 10), post("B", 7)];
    let titles = |query: Query| -> Vec<Value> {
        let results = query.apply_to(records(), ()).unwrap();
        results.iter().map(|record| record["title"].clone()).collect()
    };
    assert_eq!(titles(posts().filter(kw! { published: true })), texts(["A", "B"]));
    assert_eq!(titles(posts().sort([("likes", Desc)]).limit(1)), texts(["A"]));
    let loaded = posts().load("author").apply_to(records(), ()).unwrap();
    assert_eq!(loaded[0].related("author").unwrap()["name"], "ada".into());
}
#[test]
fn unsetting() {
    let query = posts().filter(kw! { published: true }).sort("title").limit(10).load("author");
    let query = query.unset(&[QueryPart::Filter, QueryPart::Sort, QueryPart::Limit]);
    assert!(query.filter.is_none() && query.sort.is_empty() && query.limit.is_none());
    assert!(query.loading(&["author"]));
    assert!(!query.unset(&[QueryPart::Load]).loading(&["author"]));
}
