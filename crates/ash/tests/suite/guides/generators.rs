//! The examples of `Ash.Generator` and `Ash.Seed`

use super::*;
use ash::generator::{
    self, Gen, GeneratorOpts, SeedInput, action_input, changeset_generator, generate,
    generate_many, initialize_once, initialize_sequence, once, once_of, seed_generator, seed_input,
    sequence, sequence_of, sequence_with,
};
use ash::seed::{keep_nil, seed, skip};

resource! {
    pub Author, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
    }
    relationships { has_many :posts, Post { public? true } }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :new_post {
            require_atomic? false
            argument :posts, {:array, :map}, allow_nil?: false
            change manage_relationship(:posts, type: :create)
        }
    }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :text, :string, public?: true
        attribute :author_name, :string, public?: true
        attribute :state, :atom, public?: true, default: :draft
    }
    relationships {
        belongs_to :author, Author { public? true }
        has_many :comments, Comment
    }
    aggregates { count :comment_count, :comments }
    actions { default_accept :*  defaults [:read, create: :*] }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
    }
    relationships { belongs_to :post, Post { public? true  allow_nil? false } }
    actions { default_accept :*  defaults [:read, create: :*] }
}

/// Bypasses the action, and saves directly to the data layer.
fn blog_post(overrides: Map) -> Gen<Record> {
    let post = map! {
        title: sequence("title", |i| format!("My Blog Post {i}")),
        text: Gen::repeatedly(|| "Lorem ipsum".into()),
    };
    seed_generator(Record::build(Post, post), GeneratorOpts::new().overrides(overrides))
}
/// Calls the action.
fn blog_post_comment(overrides: Map) -> Gen<Changeset> {
    let post = once("default_blog_post_id", || generate(blog_post(map! {})).unwrap().value("id"));
    let opts = GeneratorOpts::new().defaults(map! { post_id: post }).overrides(overrides);
    changeset_generator(Comment, "create", opts)
}
fn author(overrides: Map) -> Gen<Changeset> {
    let opts = GeneratorOpts::new()
        .defaults(map! { name: sequence("author", |i| format!("Author {i}")) })
        .overrides(overrides);
    changeset_generator(Author, "create", opts)
}

#[test]
fn comment_count_shows_the_count_of_comments() {
    let post = generate(blog_post(map! {})).unwrap();
    let count = || ash::load(post.clone(), "comment_count", ()).unwrap()["comment_count"].clone();
    assert_eq!(count(), 0.into());
    generate_many(blog_post_comment(map! { post_id: post["id"].clone() }), 10).unwrap();
    assert_eq!(count(), 10.into());
    // The default post is only created when it is needed, and only once.
    assert_eq!(ash::count(Post, ()).unwrap(), 1);
    let first = generate(blog_post_comment(map! {})).unwrap();
    let others = generate_many(blog_post_comment(map! {}), 2).unwrap();
    assert!(others.iter().all(|comment| comment["post_id"] == first["post_id"]));
    assert_eq!(ash::count(Post, ()).unwrap(), 2);
}

#[test]
fn seeds() {
    let posts = generate_many(blog_post(map! { state: atom!("published") }), 2).unwrap();
    assert_eq!(posts[0]["title"], "My Blog Post 0".into());
    assert_eq!(posts[1]["title"], "My Blog Post 1".into());
    assert_eq!(
        (&posts[0]["text"], &posts[0]["state"]),
        (&"Lorem ipsum".into(), &atom!("published").into())
    );
    // Everything else is generated when only a resource is given.
    let seeded = generate(seed_generator((Post, map! {}), GeneratorOpts::new())).unwrap();
    assert!(seeded["title"].as_str().is_some());
    // Or not: other attributes have their default.
    let title = map! { title: "only this" };
    let only_given = GeneratorOpts::new().generate_rest(false);
    let seeded = generate(seed_generator((Post, title), only_given)).unwrap();
    assert_eq!((&seeded["text"], &seeded["state"]), (&Value::Nil, &atom!("draft").into()));
}

#[test]
fn text_as_a_constant() {
    for input in seed_input(Post, map! { text: "text" }).sample_many(10) {
        assert_eq!(input.get_atom("text"), Some(&"text".into()));
    }
    let post = generator::seed(Post, map! { text: "text" }).unwrap();
    assert_eq!(post["text"], "text".into());
    let posts = generator::seed_many(Post, 3, map! { text: Gen::member_of(["a", "b"]) }).unwrap();
    assert!(posts.iter().all(|post| post["text"] == "a".into() || post["text"] == "b".into()));
}

#[test]
fn children_through_their_parent() {
    let post_for = |author: &Record| {
        let titles = map! { title: sequence("post_for", |i| format!("Post {i}")) };
        let post_input = action_input(Post, "create", titles).map(Value::from);
        let opts = GeneratorOpts::new()
            .uses(map! { post_input: post_input })
            .defaults_with(|uses| map! { posts: list![uses.get_atom("post_input").cloned()] });
        changeset_generator(author, "new_post", opts)
    };
    let author = generate(author(map! {})).unwrap();
    let updated = generate(post_for(&author)).unwrap();
    assert_eq!(updated.related_list("posts")[0]["title"], "Post 0".into());
    generate(post_for(&author)).unwrap();
    assert_eq!(read_sorted(Post, "title"), texts(["Post 0", "Post 1"]));
}

#[test]
fn values_that_are_used_several_times() {
    // A function using `changeset_generator` just like the one that uses it
    let author = Gen::repeatedly(|| generate(author(map! {})).unwrap().into());
    let opts = GeneratorOpts::new().uses(map! { author: author }).defaults_with(|uses| {
        let author = uses.get_atom("author").unwrap();
        map! {
            title: format!("The post of {}", author.field("name")),
            author_name: author.field("name"),
            author_id: author.field("id"),
        }
    });
    let post = generate(changeset_generator(Post, "create", opts)).unwrap();
    assert_eq!(post["title"], "The post of Author 0".into());
    let post = ash::load(post, "author", ()).unwrap();
    assert_eq!(post["author"].field("name"), post["author_name"]);

    let seeds = seed_generator(
        SeedInput::with(|uses| {
            let title = uses.get_atom("title").cloned();
            Record::build(Post, map! { title: title.clone(), text: title }).into()
        }),
        GeneratorOpts::new().uses(map! { title: Gen::alphanumeric() }),
    );
    let post = generate(seeds).unwrap();
    assert_eq!(post["title"], post["text"]);
}

#[test]
fn after_action() {
    let opts = GeneratorOpts::new()
        .after_action(|author| ash::load(author, "posts", ()))
        .defaults(map! { name: "x" });
    let authors = generate_many(changeset_generator(Author, "create", opts), 2).unwrap();
    assert!(authors.iter().all(|author| author["posts"] == list![]));
}

#[test]
fn sequences() {
    let emails = sequence("unique_email", |i| format!("user{i}@example.com"));
    let expected = ["user0@example.com", "user1@example.com", "user2@example.com"];
    assert_eq!(emails.sample_many(3), texts(expected));

    let backwards = sequence_with(
        "other_email",
        |i| format!("user{i}@example.com"),
        |last| (last.and_then(Value::as_int).unwrap_or(1) - 1).into(),
    );
    let expected = ["user0@example.com", "user-1@example.com", "user-2@example.com"];
    assert_eq!(backwards.sample_many(3), texts(expected));

    // Shared with another thread
    let shared = initialize_sequence("unique_email");
    let next = std::thread::spawn(move || {
        let increment = |last: Option<&Value>| (last.and_then(Value::as_int).unwrap() + 1).into();
        sequence_of(shared, |i| i, increment).sample()
    });
    assert_eq!(next.join().unwrap(), 3.into());
    assert_eq!(emails.sample(), "user4@example.com".into());
}

#[test]
fn once_per_test() {
    let user = || once("user", || generate(author(map! {})).unwrap().value("id"));
    let first = user().sample();
    assert_eq!(user().sample(), first);
    let shared = initialize_once("user");
    let of_other_thread = std::thread::spawn(move || once_of(shared, || "never").sample());
    assert_eq!(of_other_thread.join().unwrap(), first);
}

#[test]
fn mixed_maps() {
    let maps = Gen::mixed_map(map! { a: 1, b: 2 }, &["b"]).sample_many(50);
    assert!(
        maps.iter().all(|map| *map == map! { a: 1 }.into() || *map == map! { a: 1, b: 2 }.into())
    );
    assert!(maps.contains(&map! { a: 1 }.into()) && maps.contains(&map! { a: 1, b: 2 }.into()));
}

#[test]
fn seeding_directly() {
    // Related records are created along the way.
    let author = seed(
        Author,
        map! { name: "Ted", posts: list![map! { title: "First!", state: "draft" }, map! { title: "2nd" }] },
        (),
    )
    .unwrap();
    assert_eq!(author.related_list("posts").len(), 2);
    assert_eq!(ash::count(Post, ()).unwrap(), 2);
    let state = |state: Value| {
        let post = seed(Post, map! { title: "x", state: state }, ()).unwrap();
        post.value("state")
    };
    assert_eq!(state(keep_nil()), Value::Nil);
    assert_eq!(state(skip()), atom!("draft").into());
    // An existing record is used as it is.
    let post = seed(Post, map! { title: "of Ted", author: &author }, ()).unwrap();
    assert_eq!(post["author_id"], author["id"]);
    assert_eq!(ash::count(Author, ()).unwrap(), 1);
}
