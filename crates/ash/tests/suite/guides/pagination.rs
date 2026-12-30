//! `documentation/topics/advanced/pagination.livemd`

use super::*;
use ash::page::{Page, PageOpts, PageRequest, PageType};
use ash::sort::SortOrder::*;

domain! {
    pub Blog, validate_config_inclusion?: false;
    resources {
        resource Post {
            define :list_posts, action: :read
            define :list_posts_with_keyset, action: :keyset, type: :read
            define :create_post, action: :create, args: [:title, :text]
            define :add_comment_to_post, action: :add_comment, type: :update, args: [:comment]
        }
        resource Comment
    }
}
resource! {
    pub Post, domain: Blog, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :text, :string, allow_nil?: false
        attribute :extra, :map, default: %{}, public?: true
    }
    actions {
        defaults [create: [:title, :text]]

        read :read {
            primary? true
            prepare build(sort: :title)

            pagination {
                required? false
                offset? true
                keyset? true
                countable true
            }
        }
        read :keyset {
            prepare build(sort: :title)
            pagination keyset?: true
        }
        read :unpaginated
        update :add_comment {
            require_atomic? false
            argument :comment, :string, allow_nil?: false
            change manage_relationship(:comment, :comments, value_is_key: :text, type: :create)
        }
    }
    relationships { has_many :comments, Comment, sort: [:created_at] }
}
resource! {
    pub Comment, domain: Blog, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, allow_nil?: false
        create_timestamp :created_at
    }
    actions { defaults [:read, create: [:text, :post_id], update: [:text, :post_id]] }
    relationships { belongs_to :post, Post }
}

/// Creates 5 posts with 5 comments each.
fn seed() {
    for post in 1..=5 {
        let post =
            Blog::create_post(format!("post {post}"), format!("text {post}"), (), ()).unwrap();
        for comment in 1..=5 {
            Blog::add_comment_to_post(&post, format!("comment {comment}"), (), ()).unwrap();
        }
    }
}
fn limit(limit: usize) -> PageOpts {
    PageOpts::new().limit(limit)
}
fn list_posts(page: PageOpts) -> Page {
    Blog::list_posts((), opts! { page: page }).unwrap().into_page().unwrap()
}
fn numbers(page: &Page, field: &str) -> Vec<i64> {
    let number = |record: &Record| {
        record[field].to_string().split(' ').next_back().unwrap().parse().unwrap()
    };
    page.results.iter().map(number).collect()
}

#[test]
fn without_pages() {
    seed();
    let posts = Blog::list_posts((), opts! { load: "comments" }).unwrap();
    assert!(posts.page().is_none());
    assert_eq!(posts.len(), 5);
    for (index, post) in posts.iter().enumerate() {
        assert_eq!(post["title"], format!("post {}", index + 1).into());
        let comments = post.related_list("comments");
        let texts: Vec<_> = comments.iter().map(|comment| comment["text"].to_string()).collect();
        assert_eq!(texts, ["comment 1", "comment 2", "comment 3", "comment 4", "comment 5"]);
    }
}
#[test]
fn offsets() {
    seed();
    let page = list_posts(limit(2));
    assert_eq!(page.type_, PageType::Offset);
    assert_eq!((page.limit, page.offset, page.count), (Some(2), 0, None));
    assert_eq!(numbers(&page, "title"), [1, 2]);
    assert!(page.more);
    // Retrieving the next page
    let next_offset = page.offset + page.limit.unwrap();
    let second = list_posts(limit(2).offset(next_offset));
    assert_eq!(numbers(&second, "title"), [3, 4]);
    let last = ash::page(&second, PageRequest::Next).unwrap();
    assert_eq!((numbers(&last, "title"), last.offset), (vec![5], 4));
    assert!(!last.more);
    // Going to a page by number, to the previous and to the last page
    let third = ash::page(&page, PageRequest::Number(3)).unwrap();
    assert_eq!(numbers(&third, "title"), [5]);
    let back = ash::page(&third, PageRequest::Prev).unwrap();
    assert_eq!(numbers(&back, "title"), [3, 4]);
    let first = ash::page(&third, PageRequest::First).unwrap();
    assert_eq!(numbers(&first, "title"), [1, 2]);
    let counted = list_posts(limit(2).count(true));
    assert_eq!(counted.count, Some(5));
    // The last page is full
    let last = ash::page(&counted, PageRequest::Last).unwrap();
    assert_eq!(numbers(&last, "title"), [4, 5]);
}
#[test]
fn keysets() {
    seed();
    let list = |page: PageOpts| {
        let page = Blog::list_posts_with_keyset((), opts! { page: page });
        page.map(|results| results.into_page().unwrap())
    };
    let page = list(limit(2)).unwrap();
    assert_eq!(page.type_, PageType::Keyset);
    assert_eq!((numbers(&page, "title"), page.more), (vec![1, 2], true));
    assert_eq!((&page.before, &page.after, page.count), (&None, &None, None));
    // The keyset is stored in the metadata of the records
    let last_keyset = page.results[1].get_metadata("keyset").unwrap().to_string();
    let second = list(limit(2).after(&last_keyset)).unwrap();
    assert_eq!((numbers(&second, "title"), &second.after), (vec![3, 4], &Some(last_keyset)));
    let last = ash::page(&second, PageRequest::Next).unwrap();
    assert_eq!((numbers(&last, "title"), last.more), (vec![5], false));
    let back = ash::page(&last, PageRequest::Prev).unwrap();
    assert_eq!(numbers(&back, "title"), [3, 4]);

    // Anything malformed is rejected
    let error = list(limit(2).after("made up")).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
    assert_eq!(list(limit(2).count(true)).ok().and_then(|page| page.count), Some(5));
}
#[test]
fn both_types() {
    seed();
    let offset = list_posts(limit(2));
    let keyset = offset.results[1].get_metadata("keyset").unwrap().to_string();
    // Explicitly use keyset pagination for the next page
    let next = list_posts(limit(2).after(keyset));
    assert_eq!((next.type_, numbers(&next, "title")), (PageType::Keyset, vec![3, 4]));
    // Explicitly use offset pagination
    let next = list_posts(limit(2).offset(2));
    assert_eq!((next.type_, numbers(&next, "title")), (PageType::Offset, vec![3, 4]));
}
#[test]
fn keysets_of_other_types() {
    seed();
    let read = |query: Query| ash::read(query.page(limit(2)), opts! { action: "keyset" });
    // Values that can not be read back safely need a signing secret.
    let error = read(Query::new(Post).sort("extra")).unwrap_err();
    assert!(error.to_string().contains("extra"), "{error}");
    // Reads that don't build a keyset page are unaffected
    assert_eq!(ash::read(Query::new(Post).sort("extra"), ()).unwrap().len(), 5);
    // Expressions without a type need one
    let backwards =
        expr!(fragment(|args| args[0].to_string().chars().rev().collect::<String>(), title));
    let typed = ash::expr::calc(backwards, Some("string".into())).unwrap();
    let page = read(Query::new(Post).sort([(typed, Desc)])).unwrap().into_page().unwrap();
    assert_eq!(numbers(&page, "title"), [5, 4]);
    let next = ash::page(&page, PageRequest::Next).unwrap();
    assert_eq!(numbers(&next, "title"), [3, 2]);
}
#[test]
fn custom_actions_are_not_paginated() {
    seed();
    let opts = opts! { action: "unpaginated", page: limit(2) };
    assert!(ash::read(Post, opts).is_err());
    let query = || Query::new(Post).for_read("unpaginated", (), ());
    let error = ash::stream(query(), ()).map(|_| ()).unwrap_err();
    assert!(error.to_string().contains("does not support streaming"), "{error}");
}
#[test]
fn relationships() {
    seed();
    let first_two = Query::new(Comment).page(limit(2));
    let posts = Blog::list_posts((), opts! { load: [("comments", first_two.clone())] }).unwrap();
    let comments = posts[0].related_page("comments").unwrap();
    assert_eq!((numbers(comments, "text"), comments.more), (vec![1, 2], true));
    let second = ash::page(comments, PageRequest::Next).unwrap();
    assert_eq!((numbers(&second, "text"), second.offset), (vec![3, 4], 2));
    assert!(second.results.iter().all(|comment| comment["post_id"] == posts[0]["id"]));

    // Also on paginated data, nested, and with a count
    let counted = first_two.page(limit(2).count(true));
    let of_posts = load![post: [comments: (counted)]];
    let page = list_posts(limit(1));
    let nested = load![comments: (Query::new(Comment).page(limit(1)).load(of_posts))];
    let page = ash::load(page, nested, ()).unwrap();
    let comments = page.results[0].related_page("comments").unwrap();
    let post = comments.results[0].related("post").unwrap();
    assert_eq!(post.related_page("comments").unwrap().count, Some(5));
}
