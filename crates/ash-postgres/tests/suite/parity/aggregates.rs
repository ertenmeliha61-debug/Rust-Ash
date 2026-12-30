//! Aggregates over relationships, on ETS and on PostgreSQL: loaded, in filters and in sorts.

use super::blog::{Blog, RELATIONSHIPS, Target, blogs, reader};
use super::queries::Comparison;
use super::*;
use crate::needs_database;
use ash::expr::{Ref, RefField};
use ash::query::{Aggregate, AggregateOpts};
use ash::resource::{AggregateKind, MultitenancyMode};
use ash::sort::{SortInputItem, SortOrder};
use std::sync::Arc;

/// Paths over more than one relationship.
const PATHS: &[(&[&str], Target)] = &[
    (&["comments", "likes"], Target::Likes),
    (&["comments", "likes"], Target::Likes),
    (&["series", "comments"], Target::Comments),
    (&["last_comments", "likes"], Target::Likes),
    (&["parts", "newest"], Target::Comments),
    (&["parts", "better_comments"], Target::Comments),
    (&["tags", "posts"], Target::Posts),
    (&["tags", "posts", "comments"], Target::Comments),
    (&["tagged_posts", "strong_tags"], Target::Tags),
    (&["comments", "post"], Target::Posts),
];

/// What to aggregate. It becomes an aggregate for each data layer.
#[derive(Clone, Debug)]
struct Spec {
    kind: AggregateKind,
    path: Vec<&'static str>,
    target: Target,
    /// Over all records of the target instead of a path.
    unrelated: bool,
    field: Option<&'static str>,
    uniq: bool,
    include_nil: bool,
    default: Option<Value>,
    filter: Option<Expr>,
    sort: Vec<SortInputItem>,
    join_filters: Vec<(Vec<Atom>, Expr)>,
    /// Over the records of all tenants.
    bypass: bool,
}
impl Spec {
    fn options(&self, blog: Blog) -> AggregateOpts {
        AggregateOpts {
            field: self.field.map(|name| RefField::Name(Atom::new(name))),
            uniq: self.uniq,
            include_nil: self.include_nil,
            default: self.default.clone(),
            filter: self.filter.clone(),
            sort: Some(self.sort.clone().into()),
            join_filters: self.join_filters.clone(),
            resource: self.unrelated.then(|| self.target.resource(blog)),
            multitenancy: self.bypass.then_some(MultitenancyMode::Bypass),
            ..AggregateOpts::default()
        }
    }
    fn aggregate(&self, blog: Blog) -> Result<Aggregate> {
        let path = self.path.iter().map(|name| Atom::new(name)).collect();
        Aggregate::new(blog.post, "value", self.kind.clone(), path, self.options(blog))
    }
}

const NUMBERS: &[&str] = &["score", "price", "weight", "double", "like_count"];
const VALUES: &[&str] = &[
    "score",
    "price",
    "weight",
    "double",
    "like_count",
    "text",
    "flag",
    "at",
    "day",
    "kind",
    "reference",
    "bytes",
];
/// These can not be told apart, or not be sorted, in SQL like in memory.
const OTHERS: &[&str] = &["ci", "duration", "names", "meta", "loud", "costs"];

impl Generator {
    /// `in_sql` leaves out what is only computed in memory.
    fn spec(&mut self, in_sql: bool) -> Spec {
        let (path, target): (Vec<&str>, Target) = match self.chance(30) {
            true => {
                let (path, target) = self.pick(PATHS);
                (path.to_vec(), target)
            }
            false => {
                let (name, target) = self.pick(RELATIONSHIPS);
                (vec![name], target)
            }
        };
        let unrelated = self.chance(8);
        let kind = self.pick(&[
            AggregateKind::Count,
            AggregateKind::Count,
            AggregateKind::Sum,
            AggregateKind::Avg,
            AggregateKind::Min,
            AggregateKind::Max,
            AggregateKind::First,
            AggregateKind::List,
            AggregateKind::Exists,
        ]);
        let field = match (&kind, target) {
            (AggregateKind::Exists, _) => None,
            (AggregateKind::Count, _) if self.chance(50) => None,
            (AggregateKind::Sum | AggregateKind::Avg, Target::Comments) => {
                let costs = !in_sql && self.chance(10);
                Some(if costs { "costs" } else { self.pick(NUMBERS) })
            }
            (_, Target::Comments) => {
                let other = !in_sql && self.chance(30);
                Some(self.pick(if other { OTHERS } else { VALUES }))
            }
            (_, Target::Posts) => Some(self.pick(&["rank", "comment_count"])),
            (_, target) => Some(target.number()),
        };
        let can_be_uniq =
            matches!(kind, AggregateKind::Count) || kind == AggregateKind::List && !in_sql;
        // Another post is unrelated, but not a parent with a series that ETS has loaded.
        let parent = (!unrelated && self.chance(50)).then_some("rank");
        let depth = self.below(2);
        let filter = self.chance(50).then(|| self.blog_condition(target, parent, depth));
        let mut join_filters = vec![];
        if path[..] == ["comments", "likes"] && !unrelated && self.chance(50) {
            let names = |path: &[&str]| path.iter().map(|name| Atom::new(name)).collect();
            if self.chance(60) {
                join_filters.push((names(&path[..1]), expr!(score > parent(rank))));
            }
            if self.chance(60) {
                join_filters.push((names(&path), expr!(size != parent(score))));
            }
        }
        let sort = self.blog_sort(target);
        let uses_others = |what: String| what.contains("_count") || what.contains("best_score");
        let bypass = self.chance(10) && !uses_others(format!("{field:?} {filter:?} {sort:?}"));
        let numeric = matches!(field, Some("score" | "double" | "rank" | "size"));
        Spec {
            uniq: field.is_some() && can_be_uniq && self.chance(40),
            include_nil: matches!(kind, AggregateKind::First | AggregateKind::List)
                && self.chance(30),
            default: (numeric && kind != AggregateKind::List && self.chance(20)).then(|| 7.into()),
            sort,
            path: if unrelated { vec![] } else { path },
            kind,
            target,
            unrelated,
            field,
            filter,
            join_filters,
            bypass,
        }
    }
}

fn same_result(ets: &Value, postgres: &Value) -> bool {
    match (ets, postgres) {
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_result(a, b))
        }
        (a, b) => same_value(a, b),
    }
}

#[test]
fn generated_aggregates() {
    needs_database!();
    let mut generator = Generator::new(seed());
    for (blogs, count) in blogs().into_iter().zip([80, 60]) {
        // Whatever can not be translated is computed in memory.
        let mut comparison = Comparison::without_refusals();
        for _ in 0..count {
            let specs: Vec<Spec> =
                (0..generator.below(4) + 1).map(|_| generator.spec(false)).collect();
            let limit = generator.chance(50).then(|| generator.below(8) + 1);
            let offset = generator.below(3);
            let opts = reader(&mut generator, &blogs);
            let results = blogs.on_both(|blog| {
                let mut query = Query::new(blog.post).sort(["-title", "id"]);
                query = query.limit(limit).offset(offset).load(["best_score", "newest_text"]);
                for (index, spec) in specs.iter().enumerate() {
                    let options = spec.options(blog);
                    query = query.aggregate(index, spec.kind.clone(), &spec.path, options);
                }
                let posts = ash::read(query, opts.clone())?.into_records();
                let values = |post: &Record| -> Vec<Value> {
                    let named = ["id", "best_score", "newest_text"].map(|name| post.value(name));
                    let added = (0..specs.len()).map(|index| {
                        post.aggregates.get(&index.into()).cloned().expect("the aggregate")
                    });
                    named.into_iter().chain(added).collect()
                };
                Ok(posts.iter().map(values).collect::<Vec<_>>())
            });
            comparison.selective += usize::from(results.0.as_ref().is_ok_and(|r| !r.is_empty()));
            let same =
                |a: &Vec<Value>, b: &Vec<Value>| a.iter().zip(b).all(|(a, b)| same_result(a, b));
            let what = (&specs, limit, offset, &opts.actor, opts.authorize, &opts.tenant);
            comparison.check(
                &what,
                results,
                |a, b| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
                |a, b| {
                    let mut pairs = a.iter().zip(b);
                    format!("{:#?}", pairs.find(|(a, b)| !same(a, b)))
                },
            );
        }
        assert!(comparison.selective * 2 > count);
    }
}

#[test]
fn generated_filters_and_sorts_by_aggregates() {
    needs_database!();
    let mut generator = Generator::new(seed());
    for (blogs, count) in blogs().into_iter().zip([150, 100]) {
        let mut comparison = Comparison::without_refusals();
        for index in 0..count {
            let spec = generator.spec(true);
            let opts = reader(&mut generator, &blogs);
            let operator = generator.pick(&["==", "!=", "<", ">="]);
            let is_nil = generator.chance(30);
            let negated = generator.chance(30);
            let number = generator.pick(&[0, 1, 2, 3, 5]);
            let order = generator.pick(&[
                SortOrder::Asc,
                SortOrder::Desc,
                SortOrder::AscNilsFirst,
                SortOrder::DescNilsLast,
            ]);
            let is_number = match spec.kind {
                AggregateKind::Count | AggregateKind::Sum | AggregateKind::Avg => true,
                AggregateKind::Exists | AggregateKind::List => false,
                _ => spec.field.is_some_and(|f| NUMBERS.contains(&f) || f == spec.target.number()),
            };
            let results = blogs.on_both(|blog| {
                let aggregate = spec.aggregate(blog)?;
                let field = RefField::Aggregate(Arc::new(aggregate.clone()));
                // Every third one is about the aggregate of a related post.
                let path = if index % 3 == 2 { vec![atom!("series")] } else { vec![] };
                let value = Expr::reference(Ref::new(field, path));
                let condition = match &spec.kind {
                    AggregateKind::Exists => value,
                    AggregateKind::List => {
                        Expr::op(operator, Expr::call("length", vec![value]), number)
                    }
                    _ if is_number && !is_nil => Expr::op(operator, value, number),
                    _ => Expr::op("is_nil", value, number > 1),
                };
                let condition = if negated { condition.not() } else { condition };
                let mut query = Query::new(blog.post).filter(condition);
                if !matches!(spec.kind, AggregateKind::List) {
                    query = query.sort((aggregate, order));
                }
                let posts = ash::read(query.sort("id"), opts.clone())?.into_records();
                Ok(posts.iter().map(|post| post.value("id")).collect::<Vec<_>>())
            });
            let found = results.0.as_ref().map_or(0, Vec::len);
            comparison.selective += usize::from(found > 0);
            let what = (
                (&spec, operator, is_nil, negated, number, order, index % 3),
                (&opts.actor, opts.authorize, &opts.tenant),
            );
            comparison.check(&what, results, |a, b| a == b, |a, b| format!("{a:?}\n{b:?}"));
        }
        assert!(comparison.selective * 3 > count, "{} of {count}", comparison.selective);
    }
}

/// Whoever reads, a count is the number of records that loading the relationship shows. The policies of
/// what is between them are no part of an aggregate in Ash, so that it can count more than that for
/// the relationships over other resources.
#[test]
fn counts_are_the_number_of_loaded_records() {
    needs_database!();
    let over_others = ["tags", "strong_tags", "likes", "last_likes", "tagged_posts"];
    let mut generator = Generator::new(seed());
    let mut hidden = 0;
    for blogs in blogs() {
        for _ in 0..5 {
            let opts = reader(&mut generator, &blogs);
            let names = RELATIONSHIPS.iter().map(|(name, _)| *name);
            for name in names.filter(|name| !over_others.contains(name)) {
                let read = |blog: Blog, opts: Opts| -> Vec<(i128, i128)> {
                    let count = AggregateOpts::new();
                    let query = Query::new(blog.post).sort("id").load(name);
                    let query = query.aggregate("count", AggregateKind::Count, &[name], count);
                    let posts = ash::read(query, opts).unwrap().into_records();
                    let counts = |post: &Record| {
                        let count = post.aggregates.get(&"count".into()).and_then(Value::as_int);
                        (count.unwrap(), post.related_list(name).len() as i128)
                    };
                    posts.iter().map(counts).collect()
                };
                let (ets, postgres) = blogs.on_both(|blog| read(blog, opts.clone()));
                assert_eq!(ets, postgres, "{name} for {opts:?}");
                assert!(postgres.iter().all(|(count, loaded)| count == loaded), "{name}");
                let all = blogs.on_both(|blog| read(blog, opts.clone().authorize(false))).1;
                hidden += usize::from(all != postgres);
            }
        }
    }
    assert!(hidden > 10, "the policies hide something: {hidden}");
}

/// Records are found by the values that are shown, also in a read over all tenants. ETS only looks at
/// the own tenant in its filters there, but shows the values of all of them, so that nothing about it
/// is generated above.
#[test]
fn reads_over_all_tenants_filter_by_the_aggregates_that_they_show() {
    needs_database!();
    let [_, blogs] = blogs();
    let post = blogs.on_both(|blog| blog.post).1;
    for authorize in [true, false] {
        let read = |filter: Expr| {
            let private = map! { multitenancy: atom!("bypass_all") };
            let query = Query::new(post).set_context(map! { shared: map! { private: private } });
            let query = query.filter(filter).load(["comment_count", "best_score"]);
            let actor = map! { name: "bob", level: 2 };
            let opts = opts! { authorize: authorize, tenant: "two", actor: actor };
            ash::read(query, opts).unwrap().into_records()
        };
        let all = read(true.into());
        for limit in 1..6 {
            for name in ["comment_count", "best_score"] {
                let found = read(Expr::op(">=", Expr::field(name), limit)).len();
                let is_shown = |post: &&Record| {
                    post.value(name).as_int().is_some_and(|value| value >= i128::from(limit))
                };
                assert_eq!(found, all.iter().filter(is_shown).count(), "{name} >= {limit}");
            }
        }
    }
}
/// Next to another aggregate, one over all tenants is only computed in memory.
#[test]
fn aggregates_of_aggregates_over_all_tenants() {
    needs_database!();
    let [_, blogs] = blogs();
    let blog = blogs.on_both(|blog| blog).1;
    let options = AggregateOpts {
        multitenancy: Some(MultitenancyMode::Bypass),
        ..AggregateOpts::new().field("like_count")
    };
    let path = vec![atom!("comments")];
    let sum = Aggregate::new(blog.post, "likes", AggregateKind::Sum, path, options).unwrap();
    let opts = || opts! { authorize: false, tenant: "one" };

    let private = map! { multitenancy: atom!("bypass_all") };
    let comments = Query::new(blog.comment).load("like_count");
    let comments = comments.set_context(map! { shared: map! { private: private } });
    let comments = ash::read(comments, opts()).unwrap().into_records();
    let posts = Query::new(blog.post).load(sum.clone());
    let posts = ash::read(posts, opts()).unwrap().into_records();
    for post in &posts {
        let own = comments.iter().filter(|comment| comment["post_id"] == post["id"]);
        let likes = own.map(|comment| comment.value("like_count").as_int().unwrap());
        let expected = likes.reduce(|a, b| a + b).map_or(Value::Nil, Value::from);
        assert_eq!(post.aggregates.get(&"likes".into()), Some(&expected));
    }
    let sum = Expr::reference(Ref::new(RefField::Aggregate(Arc::new(sum)), vec![]));
    let filtered = Query::new(blog.post).filter(Expr::op(">", sum, 1));
    let error = ash::read(filtered, opts()).unwrap_err().to_string();
    assert!(error.contains("other aggregates in one over all tenants"), "{error}");
}
