//! Relationships that are loaded with limits, sorts and pages of their own, on ETS and on PostgreSQL.

use super::blog::{RELATIONSHIPS, Target, blogs, reader};
use super::queries::Comparison;
use super::*;
use crate::needs_database;
use ash::page::{Page, PageOpts, PageRequest};

/// What was loaded for a relationship: the records with some of their values, and for a page also its
/// count, and whether there are more.
type Loaded = (Vec<Value>, Option<Option<usize>>, bool);

/// The id of each record, with what was loaded on it.
fn values(records: &[Record], fields: &[&str]) -> Vec<Value> {
    let values = |record: &Record| -> Value {
        let mut values: Vec<Value> = fields.iter().map(|name| record.value(*name)).collect();
        let likes = record.related_list("likes");
        values.extend(likes.iter().map(|like| like.value("id")));
        values.push(record.value("id"));
        values.into()
    };
    records.iter().map(values).collect()
}
fn page_of(value: &Value) -> Option<Page> {
    match value {
        Value::Opaque(page) => page.downcast_ref::<Page>().cloned(),
        _ => None,
    }
}
/// All pages, one after the other.
fn loaded(record: &Record, relationship: &str, fields: &[&str]) -> Result<Vec<Loaded>> {
    let Some(mut page) = page_of(&record.value(relationship)) else {
        return Ok(vec![(values(&record.related_list(relationship), fields), None, false)]);
    };
    let mut pages = vec![(values(&page, fields), Some(page.count), page.more)];
    while page.more && pages.len() < 4 {
        page = ash::page(&page, PageRequest::Next)?;
        pages.push((values(&page, fields), None, page.more));
    }
    Ok(pages)
}

#[test]
fn generated_loads() {
    needs_database!();
    let mut generator = Generator::new(seed());
    for (blogs, count) in blogs().into_iter().zip([200, 150]) {
        let mut comparison = Comparison::without_refusals();
        for _ in 0..count {
            let (name, target) = generator.pick(RELATIONSHIPS);
            let depth = generator.below(3);
            let filter =
                generator.chance(50).then(|| generator.blog_condition(target, None, depth));
            let sort = generator.blog_sort(target);
            let limit = generator.chance(40).then(|| generator.below(4));
            let offset = if generator.chance(30) { generator.below(3) } else { 0 };
            let page = generator.chance(40).then(|| {
                let page = PageOpts::new().limit(generator.below(3) + 1);
                let page =
                    if generator.chance(50) { page.offset(generator.below(3)) } else { page };
                let counts = generator.chance(50) && limit.is_none() && offset == 0;
                if counts { page.count(true) } else { page }
            });
            let fields: &[&str] = match target {
                Target::Comments if generator.chance(40) => &["like_count", "double", "text"],
                Target::Posts if generator.chance(40) => &["comment_count", "newest_text"],
                _ => &[],
            };
            let nested = target == Target::Comments && generator.chance(20);
            let opts = reader(&mut generator, &blogs);
            // For a single record, Ash can read in another way. It refuses `distinct` with a limit of
            // one there, in both data layers.
            let one = generator.chance(20);
            let distinct = generator.chance(25) && limit != Some(1);
            let distinct = distinct.then(|| generator.blog_distinct(target));
            let results = blogs.on_both(|blog| {
                let mut related = Query::new(target.resource(blog)).sort(sort.clone());
                if let Some(filter) = &filter {
                    related = related.filter(filter.clone());
                }
                related = related.limit(limit).offset(offset).load(fields);
                if let Some((distinct, first)) = &distinct {
                    related = related.distinct(distinct.clone()).distinct_sort(first.clone());
                }
                if nested {
                    let likes = Query::new(blog.like).sort(["-size", "id"]).limit(2);
                    related = related.load(("likes", likes));
                }
                if let Some(page) = &page {
                    related = related.page(page.clone());
                }
                let mut posts = Query::new(blog.post).sort("id").load((name, related));
                if one {
                    posts = posts.limit(1).offset(7);
                }
                let posts = ash::read(posts, opts.clone())?.into_records();
                posts.iter().map(|post| loaded(post, name, fields)).collect::<Result<Vec<_>>>()
            });
            let is_found = |(records, ..): &Loaded| !records.is_empty();
            let found = results.0.iter().flatten().flatten().any(is_found);
            comparison.selective += usize::from(found);
            let what = (
                (name, one, nested, fields),
                (&filter, &sort, limit, offset, &page, &distinct),
                (&opts.actor, opts.authorize, &opts.tenant),
            );
            comparison.check(
                &what,
                results,
                |a, b| a == b,
                |a, b| {
                    let differs = a.iter().zip(b).position(|(a, b)| a != b).unwrap_or_default();
                    format!("post {differs}: {:?}\n{:?}", a.get(differs), b.get(differs))
                },
            );
        }
        assert!(comparison.selective * 4 > count, "{} of {count}", comparison.selective);
    }
}

#[test]
fn generated_reads_of_distinct_records() {
    needs_database!();
    let mut generator = Generator::new(seed());
    for (blogs, count) in blogs().into_iter().zip([200, 100]) {
        let mut comparison = Comparison::without_refusals();
        for _ in 0..count {
            let target = generator.pick(&[Target::Comments, Target::Comments, Target::Posts]);
            let filter = generator.chance(50).then(|| generator.blog_condition(target, None, 1));
            let sort = generator.blog_sort(target);
            let (distinct, first) = generator.blog_distinct(target);
            let limit = generator.chance(40).then(|| generator.below(6));
            let offset = if generator.chance(30) { generator.below(4) } else { 0 };
            let opts = reader(&mut generator, &blogs);
            let results = blogs.on_both(|blog| {
                let query = || {
                    let query = Query::new(target.resource(blog)).sort(sort.clone());
                    let query = query.distinct(distinct.clone()).distinct_sort(first.clone());
                    let query = query.limit(limit).offset(offset);
                    match &filter {
                        Some(filter) => query.filter(filter.clone()),
                        None => query,
                    }
                };
                let records = ash::read(query(), opts.clone())?.into_records();
                Ok((values(&records, &[]), ash::count(query(), opts.clone())?))
            });
            comparison.selective += usize::from(results.0.iter().any(|(_, count)| *count > 1));
            let what = (
                (target, &filter, &sort, &distinct, &first, limit, offset),
                (&opts.actor, opts.authorize, &opts.tenant),
            );
            comparison.check(&what, results, |a, b| a == b, |a, b| format!("{a:?}\n{b:?}"));
        }
        assert!(comparison.selective * 3 > count, "{} of {count}", comparison.selective);
    }
}
