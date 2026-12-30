//! Random queries for related records find the same with lateral joins (ETS) and without them
//! (Mnesia), at once or page by page.

use super::*;
use crate::support::{id, start_mnesia};
use ash::page::{Page, PageOpts, PageRequest};
use ash::sort::{SortInputItem, SortOrder};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};

domain! { pub RelRandomDomain; resources { allow_unregistered? true } }

/// The same resources in a data layer.
macro_rules! in_data_layer {
    ($module:ident, $data_layer:path) => {
        mod $module {
            use super::*;

            resource! {
                pub Author, domain: RelRandomDomain, data_layer: $data_layer;
                actions { default_accept :*  defaults [:read, create: :*] }
                attributes {
                    uuid_primary_key :id, writable?: true, public?: true
                    attribute :rank, :integer, public?: true
                }
                relationships {
                    has_many :posts, Post, destination_attribute: :author_id
                    has_many :top_posts, Post {
                        destination_attribute :author_id
                        sort position: :desc
                        limit 3
                    }
                    has_many :later_posts, Post {
                        destination_attribute :author_id
                        filter expr(position > parent(rank))
                    }
                    has_many :at_rank, Post {
                        no_attributes? true
                        filter expr(position == parent(rank))
                    }
                    many_to_many :liked, Post {
                        through Like
                        source_attribute_on_join_resource :author_id
                        destination_attribute_on_join_resource :post_id
                    }
                    has_many :likes, Like, destination_attribute: :author_id
                    has_many :liked_through, Post, through: [:likes, :post]
                }
            }
            resource! {
                pub Post, domain: RelRandomDomain, data_layer: $data_layer;
                actions { default_accept :*  defaults [:read, create: :*] }
                attributes {
                    uuid_primary_key :id, writable?: true, public?: true
                    attribute :author_id, :uuid, public?: true
                    attribute :title, :string, public?: true
                    attribute :position, :integer, public?: true
                }
                calculations { calculate :double, :integer, expr(position * 2) }
            }
            resource! {
                pub Like, domain: RelRandomDomain, data_layer: $data_layer;
                actions { default_accept :*  defaults [:read, create: :*] }
                attributes {
                    attribute :author_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
                }
                relationships {
                    belongs_to :post, Post, primary_key?: true, allow_nil?: false, public?: true
                }
            }
        }
    };
}
in_data_layer!(joined, Ets);
in_data_layer!(in_memory, ash::data_layer::mnesia::Mnesia);

const RELATIONSHIPS: [&str; 6] =
    ["posts", "top_posts", "later_posts", "at_rank", "liked", "liked_through"];
const ORDERS: [SortOrder; 4] =
    [SortOrder::Asc, SortOrder::Desc, SortOrder::AscNilsFirst, SortOrder::DescNilsLast];

fn or_nil(rng: &mut StdRng, value: impl Into<Value>) -> Value {
    if rng.random_bool(0.2) { Value::Nil } else { value.into() }
}
/// Stores the same authors and posts in both data layers.
fn setup(rng: &mut StdRng) {
    let both = |joined: Resource, in_memory: Resource, input: Map| -> Value {
        create(in_memory, input.clone());
        let record = create(joined, input);
        record.get("id").cloned().unwrap_or_default()
    };
    let uuid = || ash::uuid::generate();
    let authors: Vec<Value> = (0..6)
        .map(|_| {
            let rank = rng.random_range(0..4);
            let input = map! { id: uuid(), rank: or_nil(rng, rank) };
            both(joined::Author::resource(), in_memory::Author::resource(), input)
        })
        .collect();
    for _ in 0..25 {
        let (author, title) = (authors.choose(rng).unwrap(), ["a", "b", "c"].choose(rng).unwrap());
        let position = rng.random_range(0..5);
        let input = map! {
            id: uuid(), author_id: author.clone(), title: or_nil(rng, *title),
            position: or_nil(rng, position),
        };
        let post = both(joined::Post::resource(), in_memory::Post::resource(), input);
        for author in authors.iter().filter(|_| rng.random_bool(0.3)) {
            let input = map! { author_id: author.clone(), post_id: post.clone() };
            both(joined::Like::resource(), in_memory::Like::resource(), input);
        }
    }
}
fn ids(records: &[Record]) -> Vec<Value> {
    records.iter().map(id).collect()
}
/// The ids on a page and on the ones that follow it.
fn all_pages(record: &Record, relationship: &str) -> Vec<Value> {
    let Value::Opaque(page) = &record[relationship] else {
        panic!("expected a page of {relationship}, not {:?}", record[relationship])
    };
    let mut page = page.downcast_ref::<Page>().unwrap().clone();
    let mut found = ids(&page);
    while page.more {
        page = ash::page(&page, PageRequest::Next).unwrap();
        found.extend(ids(&page));
    }
    found
}

#[test]
fn queries_find_the_same_in_every_way() {
    let _store = start_mnesia(&[
        in_memory::Author::resource(),
        in_memory::Post::resource(),
        in_memory::Like::resource(),
    ]);
    let mut rng = StdRng::seed_from_u64(1);
    setup(&mut rng);
    for _ in 0..30 {
        let relationship = *RELATIONSHIPS.choose(&mut rng).unwrap();
        let sort: Vec<SortInputItem> = (0..rng.random_range(0..3))
            .map(|_| {
                let field = *["title", "position", "double"].choose(&mut rng).unwrap();
                (field, *ORDERS.choose(&mut rng).unwrap()).into()
            })
            .collect();
        let filter = [None, None, Some(expr!(title != "a")), Some(expr!(double > 2))];
        let filter = filter.choose(&mut rng).unwrap().clone();
        let limit = rng.random_bool(0.4).then(|| rng.random_range(0..5));
        let offset = if rng.random_bool(0.4) { rng.random_range(0..3) } else { 0 };
        let page = PageOpts::new().limit(rng.random_range(1..4));
        let page = if rng.random_bool(0.5) { page.offset(0) } else { page };
        let what = format!("{relationship} {sort:?} {filter:?} {limit:?} {offset} {page:?}");

        let found = [
            (joined::Author::resource(), joined::Post::resource()),
            (in_memory::Author::resource(), in_memory::Post::resource()),
        ]
        .map(|(author, post)| {
            let mut related = Query::new(post).sort(sort.clone()).sort("id").offset(offset);
            related.limit = limit;
            if let Some(filter) = &filter {
                related = related.filter(filter.clone());
            }
            let load =
                |related: Query| read(Query::new(author).sort("id").load((relationship, related)));
            let at_once: Vec<_> = load(related.clone())
                .iter()
                .map(|author| ids(&author.related_list(relationship)))
                .collect();
            let paged: Vec<_> = load(related.page(page.clone()))
                .iter()
                .map(|author| all_pages(author, relationship))
                .collect();
            assert_eq!(paged, at_once, "{author:?} {what}");
            at_once
        });
        assert_eq!(found[0], found[1], "{what}");
    }
}
