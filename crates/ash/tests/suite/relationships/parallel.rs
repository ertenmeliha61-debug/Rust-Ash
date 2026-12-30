//! Loading in a data layer that several threads can use, where relationships are loaded at the same
//! time.

use super::*;
use crate::support::{id, start_mnesia};
use ash::data_layer::mnesia::Mnesia;

domain! { pub RelParallelDomain; resources { allow_unregistered? true } }

resource! {
    pub RelParallelAuthor, domain: RelParallelDomain, data_layer: Mnesia;
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        has_many :posts, RelParallelPost, destination_attribute: :author_id, public?: true
        has_one :latest_post, RelParallelPost, destination_attribute: :author_id,
            sort: [inserted_at: :desc], public?: true
    }
}
resource! {
    pub RelParallelPost, domain: RelParallelDomain, data_layer: Mnesia,
        authorizers: [PolicyAuthorizer];
    actions { default_accept :*  defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :category, :string, public?: true
        timestamps()
    }
    calculations {
        calculate :title_twice, :string, expr((title || "foo") <> (title || "bar")), public?: true
    }
    relationships {
        belongs_to :author, RelParallelAuthor, public?: true
        has_many :posts_in_same_category, RelParallelPost {
            public? true
            manual |posts, context| {
                let categories: Vec<Value> = posts.iter().map(|post| post.value("category")).collect();
                let query = context.query.clone().filter(expr!(category in ^categories));
                let others = ash::read(query, ())?.into_records();
                let same = |post: &Record| {
                    let same = |other: &&Record| {
                        other["category"] == post["category"] && other["id"] != post["id"]
                    };
                    others.iter().filter(same).cloned().collect::<Vec<_>>()
                };
                Ok(posts.iter().map(same).collect::<Vec<_>>())
            }
        }
        many_to_many :categories, RelParallelCategory {
            public? true
            through RelParallelPostCategory
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :category_id
        }
    }
}
resource! {
    pub RelParallelPostCategory, domain: RelParallelDomain, data_layer: Mnesia;
    actions { default_accept :*  defaults [:read, :destroy, create: :*] }
    relationships {
        belongs_to :post, RelParallelPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :category, RelParallelCategory, primary_key?: true, allow_nil?: false,
            public?: true
    }
}
resource! {
    pub RelParallelCategory, domain: RelParallelDomain, data_layer: Mnesia;
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        many_to_many :posts, RelParallelPost {
            public? true
            through RelParallelPostCategory
            source_attribute_on_join_resource :category_id
            destination_attribute_on_join_resource :post_id
        }
    }
}

fn start() -> impl Drop {
    start_mnesia(&[
        RelParallelAuthor::resource(),
        RelParallelPost::resource(),
        RelParallelPostCategory::resource(),
        RelParallelCategory::resource(),
    ])
}
fn post(input: Map) -> Record {
    create(RelParallelPost::resource(), input)
}
/// An author with two posts.
fn author() -> (Record, [Record; 2]) {
    let author = create(RelParallelAuthor::resource(), map! { name: "zerg" });
    let post = |title: &str| post(map! { title: title, author_id: id(&author) });
    let posts = ["post1", "post2"].map(post);
    (author, posts)
}
fn ids(records: &[Record]) -> Value {
    let mut ids: Vec<Value> = records.iter().map(id).collect();
    ids.sort();
    ids.into()
}
fn read_authorized(query: Query) -> Record {
    let mut records = ash::read(query, opts! { authorize: true }).unwrap().into_records();
    assert_eq!(records.len(), 1);
    records.remove(0)
}

#[test]
fn manual_relationships_and_calculations() {
    let _store = start();
    // The store is shared with other tests.
    let (foo, bar) = (ash::uuid::generate(), ash::uuid::generate());
    let first = post(map! { title: "post1", category: foo.clone() });
    post(map! { title: "post2", category: bar });
    let other = post(map! { title: "post2", category: foo });

    let same = "posts_in_same_category";
    let loaded = load(&first, same);
    assert_eq!(ids(&loaded.related_list(same)), ids(std::slice::from_ref(&other)));
    let loaded = load(&first, (same, same)).related_list(same).remove(0);
    assert_eq!(values(&loaded.related_list(same), "title"), list!["post1"]);

    let loaded = load(
        &first,
        load![title_twice, posts_in_same_category: [
            title_twice, posts_in_same_category: [title_twice]
        ]],
    );
    assert_eq!(loaded["title_twice"], "post1post1".into());
    let other = loaded.related_list(same).remove(0);
    assert_eq!(other["title_twice"], "post2post2".into());
    assert_eq!(values(&other.related_list(same), "title_twice"), list!["post1post1"]);
}

#[test]
fn has_many_and_belongs_to() {
    let _store = start();
    let (author, posts) = author();
    let query = RelParallelAuthor::query().filter(expr!(posts.id == ^id(&posts[0])));
    let loaded = read_authorized(query.clone().load(("posts", "author")));
    assert_eq!(ids(&loaded.related_list("posts")), ids(&posts));
    for post in loaded.related_list("posts") {
        assert_eq!(post["author"].field("id"), id(&author));
    }

    let both = load(&loaded, ["posts", "latest_post"]);
    let lazy = lazily(&both, ["posts", "latest_post"]);
    for loaded in [both, lazy, read_authorized(query.load("latest_post"))] {
        assert_eq!(loaded["latest_post"].field("id"), id(&posts[1]));
    }
}

#[test]
fn many_to_many() {
    let _store = start();
    let categories =
        ["lame", "cool"].map(|name| create(RelParallelCategory::resource(), map! { name: name }));
    let (author, _) = author();
    let input = map! { title: "post", author_id: id(&author) };
    let post =
        create_related(RelParallelPost::resource(), input, "categories", categories.to_vec());
    let query = || RelParallelPost::query().filter(expr!(id == ^id(&post)));
    let loaded = read_authorized(query().load("categories"));
    assert_eq!(ids(&loaded.related_list("categories")), ids(&categories));

    let nested = || LoadStatement::from(("categories", "posts"));
    let mut several = nested();
    several.push("author");
    for (load, with_author) in [(nested(), false), (several, true)] {
        let loaded = read_authorized(query().load(load));
        let related = loaded.related_list("categories");
        assert_eq!(related.len(), 2);
        for category in related {
            assert_eq!(values(&category.related_list("posts"), "id"), list![id(&post)]);
        }
        assert_eq!(loaded.related("author").is_some(), with_author);
    }
}
