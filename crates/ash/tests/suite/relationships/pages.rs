//! Pages of related records.

use super::posts::*;
use super::*;
use crate::support::{id, seen};
use ash::page::{Page, PageOpts, PageRequest, PageType};

fn page<'a>(record: &'a Record, relationship: &str) -> &'a Page {
    match &record[relationship] {
        Value::Opaque(opaque) => opaque.downcast_ref::<Page>().expect("a page"),
        value => panic!("expected a page, got {value:?}"),
    }
}
/// Authors with posts called `a post1` and so on, sorted by name.
fn authors_with_posts(counts: &[(&str, usize)]) {
    for (name, count) in counts {
        let author = author(name);
        for i in 1..=*count {
            post_of(&author, &format!("{name} post{i}"));
        }
    }
    seen();
}
fn authors(load: impl Into<LoadStatement>) -> Vec<Record> {
    read(RelAuthor::query().sort("name").load(load))
}
fn hooked(page: PageOpts) -> Query {
    RelPost::query().for_read("paginated_with_hook", (), ()).page(page).sort("title")
}
/// The numbers of records that the hooks saw.
fn hook_counts() -> Vec<String> {
    let mut counts = seen();
    counts.retain(|event| event.parse::<usize>().is_ok());
    counts.sort();
    counts
}
fn titles(names: &[&str]) -> Value {
    names.iter().copied().collect()
}
fn offset(limit: usize, offset: usize) -> PageOpts {
    PageOpts::new().limit(limit).offset(offset)
}

#[test]
fn hooks_only_see_the_records_of_the_pages() {
    authors_with_posts(&[("a", 5), ("b", 5), ("c", 5)]);
    let authors = authors(("posts", hooked(offset(2, 0))));
    assert_eq!(hook_counts(), ["6"]);
    for (author, name) in authors.iter().zip(["a", "b", "c"]) {
        let page = page(author, "posts");
        assert_eq!(page.type_, PageType::Offset);
        assert!(page.more);
        let expected = [format!("{name} post1"), format!("{name} post2")];
        assert_eq!(values(&page.results, "title"), expected.into());
    }
}

#[test]
fn every_record_has_a_page() {
    authors_with_posts(&[("a", 1), ("b", 5), ("c", 0)]);
    let authors = authors(("posts", hooked(offset(2, 0))));
    assert_eq!(hook_counts(), ["3"]);
    let pages: Vec<(Value, bool)> = authors
        .iter()
        .map(|author| page(author, "posts"))
        .map(|page| (values(&page.results, "title"), page.more))
        .collect();
    let expected = [
        (titles(&["a post1"]), false),
        (titles(&["b post1", "b post2"]), true),
        (titles(&[]), false),
    ];
    assert_eq!(pages, expected);
}

#[test]
fn every_page_keeps_the_order() {
    authors_with_posts(&[("a", 5), ("b", 5)]);
    let authors = authors(("posts", hooked(PageOpts::new().limit(3))));
    assert_eq!(hook_counts(), ["6"]);
    let (a, b) = (page(&authors[0], "posts"), page(&authors[1], "posts"));
    assert!(a.more);
    assert_eq!(values(&a.results, "title"), titles(&["a post1", "a post2", "a post3"]));
    assert_eq!(values(&b.results, "title"), titles(&["b post1", "b post2", "b post3"]));
}

#[test]
fn pages_of_two_relationships() {
    authors_with_posts(&[("a", 5)]);
    let load = LoadStatement::from([
        ("posts", hooked(offset(2, 0))),
        ("other_posts", hooked(offset(4, 0))),
    ]);
    let author = authors(load).remove(0);
    assert_eq!(hook_counts(), ["2", "4"]);
    assert!(page(&author, "posts").more && page(&author, "other_posts").more);
    assert_eq!(page(&author, "posts").results.len(), 2);
    assert_eq!(page(&author, "other_posts").results.len(), 4);

    let author = authors(("posts", hooked(offset(5, 0)))).remove(0);
    assert_eq!(hook_counts(), ["5"]);
    assert!(!page(&author, "posts").more);
}

#[test]
fn next_pages_of_has_many() {
    authors_with_posts(&[("a", 9), ("b", 9)]);
    let posts = RelPost::query().page(offset(2, 2)).sort("title");
    let authors_ = authors(("posts", posts));
    let (a, b) = (page(&authors_[0], "posts"), page(&authors_[1], "posts"));
    assert_eq!(values(&a.results, "title"), titles(&["a post3", "a post4"]));
    assert_eq!(values(&b.results, "title"), titles(&["b post3", "b post4"]));
    let next = ash::page(a, PageRequest::Next).unwrap();
    assert_eq!(values(&next.results, "title"), titles(&["a post5", "a post6"]));
    let first = ash::page(&next, PageRequest::First).unwrap();
    assert_eq!(values(&first.results, "title"), titles(&["a post1", "a post2"]));

    let posts =
        RelPost::query().for_read("keyset", (), ()).page(PageOpts::new().limit(2)).sort("title");
    let authors = authors(("posts", posts));
    let (a, b) = (page(&authors[0], "posts"), page(&authors[1], "posts"));
    assert_eq!(values(&a.results, "title"), titles(&["a post1", "a post2"]));
    assert_eq!(values(&b.results, "title"), titles(&["b post1", "b post2"]));
    let next = ash::page(b, PageRequest::Next).unwrap();
    assert_eq!(values(&next.results, "title"), titles(&["b post3", "b post4"]));
    let previous = ash::page(&next, PageRequest::Prev).unwrap();
    assert_eq!(values(&previous.results, "title"), titles(&["b post1", "b post2"]));
}

/// Two posts in the categories 0 to 5, and 5 to 9.
fn posts_in_categories() -> Vec<Record> {
    let categories: Vec<Record> = (0..10).map(|i| category(&format!("category{i}"))).collect();
    post_in("a", &categories[..6]);
    post_in("b", &categories[5..]);
    categories
}
fn posts_with(categories: Query) -> Vec<Record> {
    read(RelPost::query().sort("title").load(("categories", categories)))
}

#[test]
fn next_pages_of_many_to_many() {
    posts_in_categories();
    let names = |page: &Page| values(&page.results, "name");
    let posts = posts_with(RelCategory::query().page(offset(2, 2)).sort("name"));
    let (a, b) = (page(&posts[0], "categories"), page(&posts[1], "categories"));
    assert_eq!(names(a), titles(&["category2", "category3"]));
    assert_eq!(names(b), titles(&["category7", "category8"]));
    let next = ash::page(a, PageRequest::Next).unwrap();
    assert_eq!(names(&next), titles(&["category4", "category5"]));

    let keyset = RelCategory::query().for_read("keyset", (), ());
    let posts = posts_with(keyset.page(PageOpts::new().limit(2)).sort("name"));
    let (a, b) = (page(&posts[0], "categories"), page(&posts[1], "categories"));
    assert_eq!((a.type_, names(a)), (PageType::Keyset, titles(&["category0", "category1"])));
    assert_eq!(names(b), titles(&["category5", "category6"]));
    let next = ash::page(a, PageRequest::Next).unwrap();
    assert_eq!(names(&next), titles(&["category2", "category3"]));
}

#[test]
fn nested_pages() {
    let categories: Vec<Record> = (0..4).map(|i| category(&format!("category{i}"))).collect();
    for name in ["a", "b"] {
        let author = author(name);
        for i in 0..4 {
            let input = map! { title: format!("{name} post{i}"), author_id: id(&author) };
            let categories = &categories[..3];
            create_related(RelPost::resource(), input, "categories", categories);
        }
    }
    let nested = |action: &str, page_: PageOpts| {
        let categories =
            RelCategory::query().for_read(action, (), ()).page(page_.clone()).sort("name");
        let posts = RelPost::query()
            .for_read(action, (), ())
            .load(("categories", categories))
            .page(page_)
            .sort("title");
        let author = authors(("posts", posts)).remove(0);
        let post = page(&author, "posts").results[0].clone();
        assert_eq!(page(&author, "posts").results.len(), 1);
        (post.value("title"), values(&page(&post, "categories").results, "name"))
    };
    assert_eq!(nested("read", offset(1, 1)), ("a post1".into(), titles(&["category1"])));
    let keyset = nested("keyset", PageOpts::new().limit(1));
    assert_eq!(keyset, ("a post0".into(), titles(&["category0"])));

    let count = |limit| PageOpts::new().limit(limit).count(true);
    let categories = RelCategory::query().page(count(1));
    let posts = RelPost::query().load(("categories", categories)).page(count(1));
    let query = RelAuthor::query().sort("name").load(("posts", posts));
    let authors = ash::read(query, opts! { page: count(1) }).unwrap().into_page().unwrap();
    assert_eq!(authors.count, Some(2));
    let posts = page(&authors.results[0], "posts");
    assert_eq!(posts.count, Some(4));
    assert_eq!(page(&posts.results[0], "categories").count, Some(3));
}

#[test]
fn of_limited_relationships() {
    authors_with_posts(&[("a", 5)]);
    let titles_of = |page: &Page| values(&page.results, "title");
    let limited = RelPost::query().sort("title").offset(1).limit(3);
    let author = authors(("posts", limited.page(offset(2, 0)))).remove(0);
    let first = page(&author, "posts");
    assert_eq!((titles_of(first), first.more), (titles(&["a post2", "a post3"]), true));
    let next = ash::page(first, PageRequest::Next).unwrap();
    assert_eq!((titles_of(&next), next.more), (titles(&["a post4"]), false));

    let categories: Vec<Record> = (0..5).map(|i| category(&format!("category{i}"))).collect();
    let post = post_of(&author, "a post6");
    for (priority, category) in categories.iter().enumerate() {
        let input = map! { post_id: id(&post), category_id: id(category), priority: priority };
        create(RelPostCategory::resource(), input);
    }
    // The relationship has a limit of 3.
    let query = RelPostCategory::query().page(PageOpts::new().limit(10));
    let post = load(&post, ("top_post_categories", query));
    let top = page(&post, "top_post_categories");
    assert_eq!((values(&top.results, "priority"), top.more), (list![4, 3, 2], false));
}

#[test]
fn required_pagination_is_not_required_for_relationships() {
    authors_with_posts(&[("a", 1)]);
    let posts = RelPost::query().for_read("required_pagination", (), ());
    assert_eq!(authors(("posts", posts))[0].related_list("posts").len(), 1);
}

#[test]
fn counts() {
    authors_with_posts(&[("a", 3), ("b", 6)]);
    let authors = authors(("posts", RelPost::query().page(offset(2, 2).count(true))));
    assert_eq!(page(&authors[0], "posts").count, Some(3));
    assert_eq!(page(&authors[1], "posts").count, Some(6));
    assert!(authors.iter().all(|author| author.aggregates.is_empty()));

    posts_in_categories();
    let query = RelPost::query().filter(expr!(title in ["a", "b"])).sort("title");
    let categories = RelCategory::query().page(PageOpts::new().limit(2).count(true)).sort("name");
    let posts = read(query.load(("categories", categories)));
    assert_eq!(page(&posts[0], "categories").count, Some(6));
    assert_eq!(page(&posts[1], "categories").count, Some(5));
}
