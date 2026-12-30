//! Tests for filtering, evaluating and sorting of records in memory. Related data is put on the
//! records by hand, so nothing is loaded.

use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::expr::function::Evaluated;
use ash::expr::{EvalOpts, eval, eval_records};
use ash::filter::runtime::{as_of_matches, filter_matches, get_related, matches};
use ash::prelude::*;
use ash::resource::{Attribute, Relationship, ResourceDsl};
use ash::sort::runtime::{runtime_distinct, runtime_sort};
use ash::sort::{SortItem, SortOrder};
use chrono::{DateTime, Utc};
use indexmap::IndexMap;
use std::sync::LazyLock;

/// Supports every kind of filter, but stores nothing.
struct Anything;
impl DataLayer for Anything {
    fn name(&self) -> Atom {
        atom!("FilterRuntime.Anything")
    }
    fn can(&self, _resource: Resource, _feature: Feature<'_>) -> bool {
        true
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}
fn define(name: &str) -> ResourceDsl {
    ResourceDsl::new(name)
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Attribute::uuid_primary_key("id"))
}

static AUTHOR: LazyLock<Resource> = LazyLock::new(|| {
    define("FilterRuntime.Author").add(Attribute::new("name", "string")).build().unwrap()
});
static COMMENT: LazyLock<Resource> = LazyLock::new(|| {
    define("FilterRuntime.Comment")
        .add(Attribute::new("title", "string"))
        .add(Attribute::new("likes", "integer"))
        .add(Attribute::new("post_id", "uuid"))
        .add(Relationship::belongs_to("author", *AUTHOR))
        .build()
        .unwrap()
});
static TAG: LazyLock<Resource> = LazyLock::new(|| {
    define("FilterRuntime.Tag")
        .add(Attribute::new("name", "string"))
        .add(Attribute::new("post_id", "uuid"))
        .build()
        .unwrap()
});
static POST: LazyLock<Resource> = LazyLock::new(|| {
    define("FilterRuntime.Post")
        .add(Attribute::new("title", "string"))
        .add(Attribute::new("score", "integer"))
        .add(Relationship::belongs_to("author", *AUTHOR))
        .add(Relationship::has_many("comments", *COMMENT))
        .add(Relationship::has_many("tags", *TAG))
        .build()
        .unwrap()
});

fn author(name: &str) -> Record {
    Record::build(*AUTHOR, map! { name: name })
}
fn comment(title: &str, likes: i64) -> Record {
    Record::build(*COMMENT, map! { title: title, likes: likes, author: author(title) })
}
fn tag(name: &str) -> Record {
    Record::build(*TAG, map! { name: name })
}
fn post(title: &str) -> Record {
    Record::build(*POST, map! { title: title })
}
fn filter(records: Vec<Record>, expr: Expr) -> Vec<Value> {
    let records = filter_matches(records, Some(&expr), &EvalOpts::default()).unwrap();
    records.iter().map(|record| record.value("title")).collect()
}
/// Evaluates against a record. Unknown is `None`.
fn eval_on(record: &Record, expr: Expr) -> Option<Value> {
    let opts = EvalOpts {
        record: Some(record.clone()),
        unknown_on_unknown_refs: true,
        ..Default::default()
    };
    match eval(&expr, &opts).unwrap() {
        Evaluated::Known(value) => Some(value),
        Evaluated::Unknown => None,
    }
}
fn is_match(record: &Record, expr: Expr) -> bool {
    matches(record, &expr, &EvalOpts::default()).unwrap()
}

#[test]
fn attributes() {
    let posts = || vec![post("a").with("score", 1), post("b").with("score", 2), post("c")];
    assert_eq!(filter(posts(), expr!(title in ["a", "c"])), ["a", "c"].map(Value::from));
    assert_eq!(filter(posts(), expr!(title in ["x", "y"])), Vec::<Value>::new());
    assert_eq!(filter(posts(), expr!(score > 1)), ["b"].map(Value::from));
    // Comparisons with nil are nil, which does not match, also when negated
    assert_eq!(filter(posts(), expr!(not(score > 1))), ["a"].map(Value::from));
    assert_eq!(filter(posts(), expr!(is_nil(score))), ["c"].map(Value::from));
    assert_eq!(filter(posts(), expr!(title == "a" or score == 2)), ["a", "b"].map(Value::from));
    assert_eq!(filter_matches(posts(), None, &EvalOpts::default()).unwrap(), posts());
}

#[test]
fn long_lists() {
    let posts: Vec<Record> = (0..100).map(|i| post(&format!("{i}")).with("score", i)).collect();
    let even: Vec<i64> = (0..50).map(|i| i * 2).collect();
    assert_eq!(filter(posts.clone(), expr!(score in ^even)).len(), 50);
    let mixed: Vec<Value> = (90..110).map(|i| Value::ci_string(i.to_string())).collect();
    assert_eq!(filter(posts.clone(), expr!(title in ^mixed)).len(), 10);
    let titles: Vec<String> = (90..110).map(|i| i.to_string()).collect();
    assert_eq!(filter(posts, expr!(title in ^titles)).len(), 10);
}

#[test]
fn to_one_relationships() {
    let zach = post("a").with("author", author("zach"));
    let posts = vec![zach, post("b").with("author", Value::Nil)];
    assert_eq!(filter(posts.clone(), expr!(author.name == "zach")), ["a"].map(Value::from));
    assert_eq!(eval_on(&posts[0], expr!(author.name)), Some("zach".into()));
    assert_eq!(eval_on(&post("c"), expr!(author.name)), None);
}

#[test]
fn conditions_on_to_many_relationships_apply_to_the_same_record() {
    let post = post("a").with("comments", vec![comment("x", 1), comment("y", 2)]);
    assert!(is_match(&post, expr!(comments.title == "x")));
    assert!(is_match(&post, expr!(comments.title == "y" and comments.likes == 2)));
    assert!(!is_match(&post, expr!(comments.title == "x" and comments.likes == 2)));
    // The author is the one of the same comment
    assert!(is_match(&post, expr!(comments.author.name == "y" and comments.likes == 2)));
    assert!(!is_match(&post, expr!(comments.author.name == "x" and comments.likes == 2)));
    assert!(!is_match(&post.clone().with("comments", list![]), expr!(comments.title == "x")));
    // `exists` is independent of what the rest of the filter refers to
    assert!(is_match(&post, expr!(comments.title == "x" and exists(comments, title == "y"))));
}

#[test]
fn several_to_many_relationships_do_not_multiply_when_the_first_ones_match() {
    let count = 300;
    let post = post("a")
        .with("tags", (0..count).map(|i| tag(&format!("tag-{i}"))).collect::<Vec<_>>())
        .with("comments", (0..count).map(|i| comment(&format!("{i}"), i)).collect::<Vec<_>>());
    let started = std::time::Instant::now();
    assert!(is_match(&post, expr!(tags.name == "tag-0" and comments.title == "0")));
    assert!(started.elapsed().as_millis() < 500);
}

#[test]
fn exists() {
    let post = post("x").with("comments", vec![comment("x", 1), comment("y", 2)]);
    assert!(is_match(&post, expr!(exists(comments, likes == 2))));
    assert!(!is_match(&post, expr!(exists(comments, likes == 3))));
    assert!(is_match(&post, expr!(exists(comments, true))));
    assert!(is_match(&post, expr!(exists(comments.author, name == "y"))));
    assert!(is_match(&post, expr!(comments.exists(author, name == "y"))));
    // The parent is the post
    assert!(is_match(&post, expr!(exists(comments, title == parent(title)))));
    assert!(!is_match(&post, expr!(exists(comments, likes == 2 and title == parent(title)))));
    assert!(is_match(
        &post,
        expr!(exists(comments, exists(author, name == parent(parent(title)))))
    ));
    let empty = post.clone().with("comments", list![]);
    assert_eq!(eval_on(&empty, expr!(exists(comments, true))), Some(false.into()));
    assert_eq!(eval_on(&self::post("x"), expr!(exists(comments, true))), None);
}

#[test]
fn parents_from_the_options() {
    let opts = EvalOpts { parent: vec![post("x")], ..Default::default() };
    let same_title = expr!(title == parent(title));
    let comments = vec![comment("x", 1), comment("y", 2)];
    let found = filter_matches(comments, Some(&same_title), &opts).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["title"], "x".into());
}

#[test]
fn unknown_values_short_circuit() {
    let record = post("a");
    assert_eq!(eval_on(&record, expr!(title == "b" and author.name == "x")), Some(false.into()));
    assert_eq!(eval_on(&record, expr!(title == "a" or author.name == "x")), Some(true.into()));
    assert_eq!(eval_on(&record, expr!(title == "a" and author.name == "x")), None);
    assert_eq!(eval_on(&record, expr!(not(author.name == "x"))), None);
    assert_eq!(eval_on(&record, expr!(if title == "a" { 1 } else { author.name })), Some(1.into()));
    // There is no record at all
    let opts =
        EvalOpts { resource: Some(*POST), unknown_on_unknown_refs: true, ..Default::default() };
    assert_eq!(eval(&expr!(title == "a"), &opts).unwrap(), Evaluated::Unknown);
    assert_eq!(eval(&expr!(false and title == "a"), &opts).unwrap(), Evaluated::from(false));
}

#[test]
fn many_records_at_once() {
    let posts = [post("a"), post("b")];
    let values = eval_records(&expr!(title <> "!"), &posts, &EvalOpts::default()).unwrap();
    assert_eq!(values, [Evaluated::from("a!"), Evaluated::from("b!")]);
}

#[test]
fn upsert_conflicts() {
    let mut opts = EvalOpts { record: Some(post("a")), ..Default::default() };
    let changed = expr!(title != upsert_conflict(:title));
    opts.conflicting_upsert_values = Some(post("b"));
    assert_eq!(eval(&changed, &opts).unwrap(), Evaluated::from(true));
    opts.conflicting_upsert_values = Some(post("a"));
    assert_eq!(eval(&changed, &opts).unwrap(), Evaluated::from(false));
}

#[test]
fn related_records_with_join_filters() {
    let post = post("a").with("comments", vec![comment("x", 1), comment("y", 2)]);
    let path = [atom!("comments"), atom!("author")];
    let names = |filters: IndexMap<Vec<Atom>, Expr>| -> Vec<Value> {
        let related = get_related([&post], &path, &filters, &EvalOpts::default()).unwrap();
        related.unwrap().iter().map(|author| author.value("name")).collect()
    };
    assert_eq!(names(IndexMap::new()), ["x", "y"].map(Value::from));
    let comments = vec![path[0]];
    assert_eq!(
        names([(comments.clone(), expr!(likes > 1))].into_iter().collect()),
        ["y"].map(Value::from)
    );
    let of_parents = expr!(name == "x" and parent(likes) == 1 and parent(parent(title)) == "a");
    assert_eq!(names([(path.to_vec(), of_parents)].into_iter().collect()), ["x"].map(Value::from));
    let opts = EvalOpts { unknown_on_unknown_refs: true, ..Default::default() };
    let unloaded = self::post("a");
    assert!(get_related([&unloaded], &path, &IndexMap::new(), &opts).unwrap().is_none());
}

#[test]
fn as_of_keeps_records_whose_period_holds_the_instant() {
    use ash::resource::Temporal;
    use ash::value::Range;
    let at = |year: i32| format!("{year}-01-01T00:00:00Z").parse::<DateTime<Utc>>().unwrap();
    let versioned = define("FilterRuntime.Versioned")
        .tap(|dsl| dsl.temporal = Some(Temporal::default()))
        .build()
        .unwrap();
    let version = Record::new(versioned).with("valid_at", Range::new(at(2020), at(2022)));
    let without = Record::new(versioned).with("valid_at", Value::Nil);
    let records = vec![version.clone(), without];
    let narrowed = |year: i32| as_of_matches(records.clone(), versioned, Some(at(year)));
    assert_eq!(narrowed(2021), std::slice::from_ref(&version));
    assert_eq!(narrowed(2020), [version]);
    assert_eq!((narrowed(2022), narrowed(2019)), (vec![], vec![]));
    assert_eq!(as_of_matches(records.clone(), versioned, None), records);

    let posts = vec![post("a")];
    assert_eq!(as_of_matches(posts.clone(), *POST, Some(at(2021))), posts);
}

fn by(field: &str, order: SortOrder) -> SortItem {
    SortItem { field: ash::expr::RefField::Name(Atom::new(field)), order }
}
fn sorted(records: Vec<Record>, sort: Vec<SortItem>) -> Vec<Value> {
    let records = runtime_sort(records, &sort, &EvalOpts::default()).unwrap();
    records.iter().map(|record| record.value("title")).collect()
}

#[test]
fn sorting() {
    let posts = || {
        vec![
            post("a").with("score", 2),
            post("b"),
            post("c").with("score", 1),
            post("d").with("score", 2),
        ]
    };
    for (order, expected) in [
        (SortOrder::Asc, "cadb"),
        (SortOrder::Desc, "badc"),
        (SortOrder::AscNilsFirst, "bcad"),
        (SortOrder::AscNilsLast, "cadb"),
        (SortOrder::DescNilsFirst, "badc"),
        (SortOrder::DescNilsLast, "adcb"),
    ] {
        let titles = sorted(posts(), vec![by("score", order)]);
        assert_eq!(titles.iter().filter_map(Value::as_str).collect::<String>(), expected);
    }
    let titles = sorted(posts(), vec![by("score", SortOrder::Asc), by("title", SortOrder::Desc)]);
    assert_eq!(titles, ["c", "d", "a", "b"].map(Value::from));
}

#[test]
fn distinct() {
    let posts = vec![
        post("a").with("score", 1),
        post("b").with("score", 2),
        post("c").with("score", 1),
        post("d"),
        post("e"),
    ];
    let distinct = vec![by("score", SortOrder::Asc)];
    let kept = runtime_distinct(posts, &distinct, &EvalOpts::default()).unwrap();
    let titles: Vec<Value> = kept.iter().map(|record| record.value("title")).collect();
    assert_eq!(titles, ["a", "b", "d"].map(Value::from));
}

/// What an expression or sort refers to is loaded when it is missing.
mod loading {
    use super::*;
    use ash::data_layer::ets::Ets;
    use ash::domain::{DomainDsl, DomainRef};
    use ash::expr::{Exists, RefField};
    use ash::filter::hydrate_refs;
    use ash::filter::runtime::load_for_expressions;
    use ash::filter::{Filter, HydrateContext};
    use ash::resource::{ActionType, Argument, CalculationDef, DefaultAction, ResourceRef};
    use ash::seed::seed;
    use ash::sort::runtime::{runtime_sort_keeping_values, runtime_sort_name};
    use std::sync::Arc;

    fn stored(name: &str) -> ResourceDsl {
        ResourceDsl::new(name)
            .tap(|dsl| {
                dsl.data_layer = Some(&Ets);
                dsl.domain = Some(DomainRef::Lazy(|| *DOMAIN));
                dsl.sections.entry(atom!("ets")).or_default().options.put("private?", true);
            })
            .add(DefaultAction { type_: ActionType::Read, accept: None })
            .add(Attribute::uuid_primary_key("id"))
    }
    static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
        DomainDsl::new("FilterRuntime.Domain")
            .add(ResourceRef::Lazy(|| *WRITER))
            .add(ResourceRef::Lazy(|| *ARTICLE))
            .add(ResourceRef::Lazy(|| *REVIEW))
            .tap(|dsl| dsl.validate_config_inclusion = false)
            .build()
            .unwrap()
    });
    static WRITER: LazyLock<Resource> = LazyLock::new(|| {
        stored("FilterRuntime.Writer").add(Attribute::new("name", "string")).build().unwrap()
    });
    static REVIEW: LazyLock<Resource> = LazyLock::new(|| {
        stored("FilterRuntime.Review")
            .add(Attribute::new("stars", "integer"))
            .add(Attribute::new("article_id", "uuid"))
            .build()
            .unwrap()
    });
    static ARTICLE: LazyLock<Resource> = LazyLock::new(|| {
        let mut prefixed = CalculationDef::new("prefixed", "string", expr!(^arg(:prefix) <> title));
        prefixed.arguments.push(Argument::new("prefix", "string"));
        stored("FilterRuntime.Article")
            .add(Attribute::new("title", "string"))
            .add(Relationship::belongs_to("writer", ResourceRef::Lazy(|| *WRITER)))
            .add(Relationship::has_many("reviews", ResourceRef::Lazy(|| *REVIEW)))
            .add(CalculationDef::new("writer_name", "string", expr!(writer.name)))
            .add(prefixed)
            .build()
            .unwrap()
    });
    fn articles() -> Vec<Record> {
        ["b", "c", "a"]
            .into_iter()
            .map(|title| {
                let name = format!("writer of {title}");
                let writer = seed(*WRITER, map! { name: name }, ()).unwrap();
                let input = map! { title: title, writer_id: writer.value("id") };
                let article = seed(*ARTICLE, input, ()).unwrap();
                if title != "a" {
                    let review = map! { stars: title.len(), article_id: article.value("id") };
                    seed(*REVIEW, review, ()).unwrap();
                }
                article
            })
            .collect()
    }
    fn opts() -> EvalOpts {
        EvalOpts { domain: Some(*DOMAIN), ..Default::default() }
    }
    fn titles(records: &[Record]) -> Vec<&str> {
        records.iter().map(|record| record["title"].as_str().unwrap_or_default()).collect()
    }
    fn matching(expr: Expr) -> Vec<Record> {
        let filter = Filter::parse(*ARTICLE, expr).unwrap();
        filter_matches(articles(), filter.expression.as_ref(), &opts()).unwrap()
    }

    #[test]
    fn filters_load_relationships() {
        let found = matching(expr!(writer.name == "writer of a"));
        assert_eq!(titles(&found), ["a"]);
        // The records are returned as they were
        assert!(found[0]["writer"].is_not_loaded());
        assert_eq!(titles(&matching(expr!(exists(reviews, true)))), ["b", "c"]);
        assert_eq!(titles(&matching(expr!(not exists(reviews, stars == 1)))), ["a"]);
    }
    #[test]
    fn filters_load_calculations() {
        assert_eq!(titles(&matching(expr!(writer_name == "writer of c"))), ["c"]);
        // Every use has its own arguments
        let found =
            matching(expr!(prefixed(prefix: "x") == "xa" and prefixed(prefix: "y") == "ya"));
        assert_eq!(titles(&found), ["a"]);
    }
    #[test]
    fn unrelated_exists() {
        let exists_writer = |expr: Expr| {
            Expr::Exists(Arc::new(Exists {
                path: vec![],
                expr,
                at_path: vec![],
                resource: Some(ResourceRef::Resolved(*WRITER)),
                input: false,
            }))
        };
        let found = matching(exists_writer(expr!(name == "writer of " <> parent(title))));
        assert_eq!(found.len(), 3);
        assert!(matching(exists_writer(expr!(name == parent(title)))).is_empty());
    }
    #[test]
    fn expressions_are_evaluated_with_loaded_data() {
        let context = HydrateContext::new(*ARTICLE);
        let expr = hydrate_refs(&expr!(writer.name <> "!"), &context).unwrap();
        let records = load_for_expressions(articles(), &[&expr], *ARTICLE, &opts()).unwrap();
        let values = eval_records(&expr, &records, &EvalOpts::default()).unwrap();
        assert_eq!(values[0], Evaluated::from("writer of b!"));
        assert_eq!(eval_records(&expr, &articles(), &opts()).unwrap(), values);
    }
    #[test]
    fn sorts_load_what_the_records_do_not_hold() {
        let not_loaded = |mut record: Record| {
            let title = ash::value::NotLoaded {
                field: atom!("title"),
                kind: ash::value::NotLoadedType::Attribute,
                resource: Some(*ARTICLE),
            };
            record.put("title", Value::NotLoaded(title.into()));
            record
        };
        let articles = articles();
        let records: Vec<Record> = articles.iter().cloned().map(not_loaded).collect();
        let sorted = runtime_sort(records, &vec![by("title", SortOrder::Desc)], &opts()).unwrap();
        let ids = |records: &[&Record]| -> Vec<Value> {
            records.iter().map(|record| record.value("id")).collect()
        };
        assert_eq!(
            ids(&sorted.iter().collect::<Vec<_>>()),
            ids(&[&articles[1], &articles[0], &articles[2]])
        );
        assert!(sorted[0]["title"].is_not_loaded());

        let calculation = ash::expr::calc(expr!(writer.name), Some("string".into())).unwrap();
        let sort = vec![SortItem {
            field: RefField::Calculation(calculation.into()),
            order: SortOrder::Asc,
        }];
        let sorted = runtime_sort_keeping_values(articles, &sort, &opts()).unwrap();
        assert_eq!(titles(&sorted), ["a", "b", "c"]);
        let value = sorted[0].calculations.get(&runtime_sort_name(0));
        assert_eq!(value, Some(&Value::from("writer of a")));
    }
    #[test]
    fn sorts_by_the_values_that_records_hold() {
        // Not what is stored
        let held = articles().into_iter().map(|a| a.with("title", "same")).collect::<Vec<_>>();
        let sorted = runtime_sort(held.clone(), &vec![by("title", SortOrder::Asc)], &opts());
        assert_eq!(sorted.unwrap(), held);
    }
}
