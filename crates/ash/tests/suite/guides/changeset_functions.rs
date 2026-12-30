//! The examples in the documentation of `Ash.Changeset` (`lib/ash/changeset/changeset.ex`)

use super::*;
use crate::support::{see, seen};
use ash::changeset::{ManageOpts, OnLookup, OnMatch, OnMissing, OnNoMatch};
use ash::resource::ActionType;

resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :content, :string, public?: true
        attribute :view_count, :integer, default: 0, public?: true
        attribute :published, :boolean, public?: true
        attribute :status, :string, public?: true
        attribute :secret, :string
        attribute :slug, :string
        attribute :weight, :integer, default: 2
        create_timestamp :created_at
    }
    relationships {
        belongs_to :author, Author { public? true  attribute_public? true }
        has_many :comments, Comment { public? true }
        many_to_many :tags, Tag {
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
            join_relationship :post_tags
        }
        has_many :post_tags, PostTag
    }
    validations {
        validate |subject, _| {
            // Functional validations do not see the results of atomics
            match subject.get_attribute("view_count").as_int() {
                Some(views) if views >= 10_000 => {
                    Err(kw! { field: "view_count", message: "must be less than 10000" }.into())
                }
                _ => Ok(()),
            }
        } { on [:create] }
    }
    actions {
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            accept :*
            argument :auto_publish, :boolean
            argument :age, :integer
            change |changeset, _| { see("change"); changeset }
        }
        destroy :archive { argument :reason, :string }
    }
}
resource! {
    pub Author, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read, create: :*, update: :*] }
    relationships { has_many :posts, Post { public? true } }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :rating, :integer, public?: true
        attribute :contents, :string, public?: true
    }
    relationships { belongs_to :post, Post { public? true } }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_action { accept :*  change |changeset, _| { see("created"); changeset } }
        update :update_action {
            accept :*
            require_atomic? false
            change |changeset, _| { see("updated"); changeset }
        }
    }
}
resource! {
    pub Tag, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    identities { identity :unique_name, [:name], pre_check_with: Guides }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub PostTag, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { attribute :type, :string, public?: true }
    relationships {
        belongs_to :post, Post { primary_key? true  allow_nil? false  attribute_public? true }
        belongs_to :tag, Tag { primary_key? true  allow_nil? false  attribute_public? true }
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

fn post() -> Record {
    let post = map! { title: "Original Title", content: "Original content" };
    ash::create_input(Post, post, ()).unwrap()
}
fn for_create(input: Map) -> Changeset {
    Changeset::for_create(Post, "create", input, ())
}
fn for_update(post: &Record, input: Map) -> Changeset {
    Changeset::for_update(post, "update", input, ())
}

#[test]
fn building() {
    let post = post();
    assert_eq!(Changeset::new(Post).action_type, ActionType::Create);
    assert_eq!(Changeset::new(&post).action_type, ActionType::Update);
    // Use as an escape hatch before calling for_action
    let changeset = Changeset::new(Post).change_attribute("title", "Draft Title");
    let changeset = Changeset::for_action(changeset, "create", map! { content: "c" }, ());
    assert!(changeset.valid);
    let created = ash::create(changeset, ()).unwrap();
    assert_eq!((&created["title"], &created["content"]), (&"Draft Title".into(), &"c".into()));
    // What was changed before is validated against the rules of the action, too
    let secret = Changeset::new(Post).change_attribute("secret", "x");
    let secret = Changeset::for_action(secret, "create", map! { title: "a" }, ());
    assert!(secret.to_error().unwrap().to_string().contains("cannot be changed"));

    let input = map! { title: "Hello World", content: "This is my first post" };
    let changeset = for_create(input.clone());
    assert!(changeset.valid);
    // `params` are stored as given
    assert_eq!(changeset.params, input);
    let opts = opts! { actor: "me", tenant: "org_123" };
    let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, opts);
    assert_eq!(changeset.tenant, Some("org_123".into()));
    // Changes run once, when the changeset is built
    seen();
    ash::create(for_create(map! { title: "a" }), ()).unwrap();
    assert_eq!(seen(), ["change"]);

    let changeset = for_update(&post, map! { title: "Updated Title" });
    assert!(changeset.valid);
    let opts = opts! { load: ["comments", "author"] };
    let loading = Changeset::for_update(&post, "update", (), opts);
    assert_eq!(loading.load, load![comments, author]);
    assert!(Changeset::for_destroy(&post, "destroy", (), ()).valid);
    let reason = map! { reason: "User requested deletion" };
    let archive = Changeset::for_destroy(&post, "archive", reason, ());
    assert_eq!(archive.get_argument("reason"), "User requested deletion".into());
}
#[test]
fn selecting_and_loading() {
    let fields = |changeset: Changeset| changeset.select.unwrap();
    let new = || for_create(map! { title: "a" });
    assert_eq!(fields(new().select(&["title", "content"])), ["title", "content"]);
    let mut combined = fields(new().select(&["title"]).select(&["content"]));
    combined.sort();
    assert_eq!(combined, ["content", "title"]);
    let replaced = new().select(&["title", "content"]).replace_select(&["title", "slug"]);
    assert_eq!(fields(replaced), ["title", "slug"]);
    // Unselected fields are left out of the result
    let created = ash::create(new().select(&["title"]), ()).unwrap();
    assert!(created.is_selected("title") && !created.is_selected("view_count"));

    let changeset = new().load("author").load("comments");
    assert_eq!(changeset.load, load![author, comments]);
    let changeset = new().load(load![comments: [post: [author]]]);
    assert!(changeset.loading(&["comments", "post", "author"]));
    assert!(changeset.loading(&["comments"]) && !changeset.loading(&["author"]));
    // Only select the listed fields on a related record
    let author = ash::create_input(Author, map! { name: "ada" }, ()).unwrap();
    let changeset = for_create(map! { title: "a", author_id: author["id"].clone() });
    let created = ash::create(changeset.load_with(load![author: [name]], true), ()).unwrap();
    assert_eq!(created.related("author").unwrap()["name"], "ada".into());
}
#[test]
fn atomics() {
    let post = post();
    // The functional validation is not able to enforce this
    let changeset = for_update(&post, map! {})
        .atomic_update("view_count", expr!(view_count + 20_000))
        .atomic_update("slug", expr!("post-" <> title));
    assert_eq!(changeset.atomics.len(), 2);
    assert!(changeset.changing_attribute("view_count"));
    let post = ash::update(changeset, ()).unwrap();
    assert_eq!(
        (&post["view_count"], &post["slug"]),
        (&20_000.into(), &"post-Original Title".into())
    );
    let popular = expr!(if view_count > 1000 { "popular" } else { "normal" });
    let post = ash::update(for_update(&post, map! {}).atomic_update("status", popular), ());
    assert_eq!(post.unwrap()["status"], "popular".into());

    let created = for_create(map! { title: "a" })
        .atomic_set("created_at", expr!(~U[2020-01-01 00:00:00Z]))
        .atomic_set("slug", expr!(fragment(|_| "generated")));
    let created = ash::create(created, ()).unwrap();
    assert_eq!(created["slug"], "generated".into());
    assert_eq!(created["created_at"].to_string(), "2020-01-01 00:00:00Z");
}
#[test]
fn values() {
    let empty = Record {
        fields: {
            let mut p = post();
            p.put("content", ());
            p.fields
        },
        ..post()
    };
    let changeset = for_update(&empty, map! { title: "New Title" });
    assert!(changeset.is_present("title") && !changeset.is_present("content"));
    assert!(for_update(&empty, map! { content: "x" }).is_present("content"));
    let with_argument = Changeset::new(Post).set_argument("auto_publish", true);
    assert!(with_argument.is_present("auto_publish") && !with_argument.is_present("other_arg"));
    assert_eq!(with_argument.get_argument("auto_publish"), true.into());
    assert_eq!(with_argument.get_argument("nonexistent"), Value::Nil);

    let changeset = for_update(&post(), map! { title: "New Title" });
    assert_eq!(changeset.fetch_attribute("title"), Some("New Title".into()));
    assert_eq!(changeset.fetch_argument_or_attribute("title"), Some("New Title".into()));
    assert_eq!(changeset.fetch_data("title"), Some("Original Title".into()));
    assert_eq!(changeset.fetch_attribute("nonexistent"), None);
    assert_eq!(changeset.fetch_data("nonexistent"), None);
    assert!(changeset.changing_attribute("title") && !changeset.changing_attribute("content"));
}
#[test]
fn changing() {
    // Arguments are validated and cast when for_action is called
    let changeset = Changeset::new(Post).set_argument("age", "25");
    assert_eq!(changeset.get_argument("age"), "25".into());
    let changeset = Changeset::for_action(changeset, "create", map! { title: "John" }, ());
    assert_eq!(changeset.get_argument("age"), 25.into());

    let changes = |changeset: Changeset, names: &[&str]| -> Vec<Value> {
        names.iter().map(|name| changeset.attributes[*name].clone()).collect()
    };
    let new = || for_create(map! { title: "a" });
    let changed = new().change_attributes(map! { view_count: "42", published: "true" });
    assert_eq!(changes(changed, &["view_count", "published"]), [42.into(), true.into()]);
    let changed = new().change_attributes(kw! { title: "Hello World", content: "Post content" });
    assert_eq!(changes(changed, &["title", "content"]), texts(["Hello World", "Post content"]));
    // Unless the value matches the existing value
    let unchanged = for_update(&post(), map! {}).change_attribute("title", "Original Title");
    assert!(!unchanged.changing_attribute("title"));

    // The function gets the value already cast to the correct type
    let updated = new()
        .change_attribute("view_count", "3")
        .update_change("view_count", |views| views.as_int().unwrap() + 1);
    assert_eq!(updated.attributes["view_count"], 4.into());
    // Nothing happens when the attribute does not change
    let same = for_update(&post(), map! {}).update_change("title", |_| "x");
    assert!(!same.changing_attribute("title"));
}

#[test]
fn managing_relationships() {
    let tag = |name: &str| ash::create_input(Tag, map! { name: name }, ()).unwrap();
    for name in ["backend", "frontend"] {
        tag(name);
    }
    let tags = |post: &Record| -> Vec<Value> {
        let post = ash::load(post.clone(), "tags", ()).unwrap();
        let mut names: Vec<_> =
            post.related_list("tags").iter().map(|tag| tag["name"].clone()).collect();
        names.sort();
        names
    };
    let add = || ManageOpts {
        on_lookup: OnLookup::Relate,
        on_no_match: OnNoMatch::Error,
        use_identities: Some(vec!["unique_name".into()]),
        ..ManageOpts::default()
    };
    let remove = || ManageOpts {
        on_match: OnMatch::Unrelate,
        on_no_match: OnNoMatch::Error,
        use_identities: Some(vec!["unique_name".into()]),
        ..ManageOpts::default()
    };
    let changeset = for_update(&post(), map! {}).manage_relationship(
        "tags",
        list![map! { name: "frontend" }],
        add(),
    );
    let post = ash::update(changeset, ()).unwrap();
    assert_eq!(tags(&post), texts(["frontend"]));
    let changeset = for_update(&post, map! {})
        .manage_relationship("tags", list![map! { name: "backend" }], add())
        .manage_relationship("tags", list![map! { name: "frontend" }], remove());
    let post = ash::update(changeset, ()).unwrap();
    assert_eq!(tags(&post), texts(["backend"]));
    // error if a tag with that name doesn't exist
    for opts in [add(), remove()] {
        let changeset = for_update(&post, map! {}).manage_relationship(
            "tags",
            list![map! { name: "nope" }],
            opts,
        );
        assert!(ash::update(changeset, ()).is_err());
    }
}
#[test]
fn managing_with_other_actions() {
    let comment = |id: i64, rating: i64| list![map! { id: id, rating: rating, contents: "foo" }];
    let on_no_match = || OnNoMatch::CreateWith("create_action".into());
    let create = ManageOpts {
        on_no_match: on_no_match(),
        on_missing: OnMissing::Ignore,
        ..ManageOpts::default()
    };
    let update = || ManageOpts {
        on_match: OnMatch::UpdateWith("update_action".into()),
        on_no_match: on_no_match(),
        ..ManageOpts::default()
    };
    let changeset =
        for_update(&post(), map! {}).manage_relationship("comments", comment(10, 1), create);
    let post = ash::update(changeset, ()).unwrap();
    seen();
    let changeset = for_update(&post, map! {})
        .manage_relationship("comments", comment(10, 5), update())
        .manage_relationship("comments", comment(11, 7), update());
    let post = ash::update(changeset, opts! { load: "comments" }).unwrap();
    assert_eq!(seen(), ["updated", "created"]);
    let mut ratings: Vec<_> =
        post.related_list("comments").iter().map(|comment| comment["rating"].clone()).collect();
    ratings.sort();
    assert_eq!(ratings, [5.into(), 7.into()]);
}
#[test]
fn records_as_input() {
    let posts = ["a", "b"].map(|title| ash::create(for_create(map! { title: title }), ()).unwrap());
    let author = ash::create_input(Author, map! { name: "ada" }, ()).unwrap();
    let relate = || ManageOpts { on_lookup: OnLookup::Relate, ..ManageOpts::default() };
    let changeset = Changeset::for_update(&author, "update", (), ()).manage_relationship(
        "posts",
        posts.to_vec(),
        relate(),
    );
    ash::update(changeset, ()).unwrap();
    let author = ash::load(author, "posts", ()).unwrap();
    assert_eq!(author.related_list("posts").len(), 2);

    // The input for the join resource goes into the metadata
    let tag = ash::create_input(Tag, map! { name: "x" }, ()).unwrap();
    let tag = tag.with_metadata(map! { join_keys: map! { type: "a" } });
    let [post, _] = posts;
    let changeset = for_update(&post, map! {}).manage_relationship("tags", vec![tag], relate());
    ash::update(changeset, ()).unwrap();
    assert_eq!(read(PostTag, "type"), texts(["a"]));
}
