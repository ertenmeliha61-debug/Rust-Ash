//! `documentation/how-to/write-queries.livemd`

use super::*;
use ash::page::{PageOpts, PageRequest};
use ash::sort::SortOrder;

resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :text, :string { allow_nil? false  public? true }
    }
    calculations { calculate :text_length, :integer, expr(string_length(text)) }
    aggregates { count :count_of_comments, :comments, public?: true }
    relationships { has_many :comments, Comment { public? true } }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :text, :string { allow_nil? false  public? true }
    }
    relationships { belongs_to :post, Post { public? true  attribute_public? true } }
}

const FIRST: &str = "First post about Ash!";
const LEARNING: &str = "Learning to write queries";

fn seed() -> [Record; 2] {
    for resource in [Comment::resource(), Post::resource()] {
        let result = ash::bulk_destroy(Query::new(resource), "destroy", (), ());
        assert!(result.is_success(), "{:?}", result.errors);
    }
    let [first, learning] = [FIRST, LEARNING].map(|text| create(Post, map! { text: text }));
    for (text, post) in [
        ("Great post!", &first),
        ("Very helpful!", &first),
        ("Thanks for the explanation", &learning),
    ] {
        create(Comment, map! { text: text, post_id: post["id"].clone() });
    }
    [first, learning]
}
fn posts() -> Query {
    Query::new(Post::resource())
}

#[test]
fn reading_and_counting() {
    seed();
    assert_eq!(read_sorted(Post, "text"), texts([FIRST, LEARNING]));
    assert_eq!(ash::count(Comment, ()).unwrap(), 3);
}
#[test]
fn filtering() {
    let [first, _] = seed();
    let read = |query: Query| read(query, "text");
    assert_eq!(read(posts().filter(expr!(id == ^first["id"].clone()))), texts([FIRST]));
    assert_eq!(read(posts().filter(expr!(text_length == 25))), texts([LEARNING]));
    assert_eq!(read(posts().filter(expr!(count_of_comments == 2))), texts([FIRST]));
    let input = map! { count_of_comments: map! { eq: 2 } };
    assert_eq!(read(posts().filter_input(input)), texts([FIRST]));
    assert!(!posts().filter_input(map! { text_length: 25 }).valid);
}
#[test]
fn sorting() {
    seed();
    let sorted = texts([FIRST, LEARNING]);
    assert_eq!(read(posts().sort("text"), "text"), sorted);
    let both = [("text", SortOrder::Asc), ("count_of_comments", SortOrder::Desc)];
    assert_eq!(read(posts().sort(both), "text"), sorted);
    assert_eq!(read(posts().sort_input("text,-count_of_comments"), "text"), sorted);
    assert_eq!(read(posts().sort_input("count_of_comments"), "text"), texts([LEARNING, FIRST]));
}
#[test]
fn distinct() {
    seed();
    let comments = || Query::new(Comment::resource());
    assert_eq!(read(comments().distinct("post_id"), "id").len(), 2);
    assert_eq!(read(comments().distinct(["post_id", "text"]), "id").len(), 3);
}
#[test]
fn loading() {
    seed();
    let query = posts().load(["count_of_comments", "text_length", "comments"]).sort("text");
    let posts = ash::read(query, ()).unwrap();
    let loaded: Vec<_> = posts
        .iter()
        .map(|post| {
            let comments = post.related_list("comments").len();
            (post["text_length"].clone(), post["count_of_comments"].clone(), comments)
        })
        .collect();
    assert_eq!(loaded, [(21.into(), 2.into(), 2), (25.into(), 1.into(), 1)]);
}
#[test]
fn limits_and_pages() {
    seed();
    let sorted = || posts().sort("text");
    assert_eq!(read(sorted().limit(1), "text"), texts([FIRST]));
    assert_eq!(read(sorted().offset(1), "text"), texts([LEARNING]));

    let limited = || PageOpts::new().limit(1);
    let page = ash::read(sorted().page(limited()), ()).unwrap().into_page().unwrap();
    assert_eq!(page.results[0]["text"], FIRST.into());
    assert!(page.more);
    let next = ash::page(&page, PageRequest::Next).unwrap();
    assert_eq!(next.results[0]["text"], LEARNING.into());
    assert!(!next.more);

    let keyset = page.results[0].get_metadata("keyset").unwrap().to_string();
    let opts = opts! { page: limited().after(keyset) };
    let after = ash::read(sorted(), opts).unwrap().into_page().unwrap();
    assert_eq!(after.results[0]["text"], LEARNING.into());
    assert!(!after.more);
}
