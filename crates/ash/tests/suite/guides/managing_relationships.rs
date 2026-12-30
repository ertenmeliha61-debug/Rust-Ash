//! "Managing Relationships" in `documentation/topics/resources/relationships.md`, and
//! `usage-rules/relationships.md`. The updates need `require_atomic? false`, which the guides leave out.

use super::*;
use ash::changeset::{ManageOpts, ManageType, OnLookup, OnMatch, OnMissing, OnNoMatch};
use ash::resource::change::Change;

resource! {
    pub Author, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :email, :string, public?: true
    }
}
resource! {
    pub Tag, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :create_loudly { change update_change(:name, |name| format!("{name}!")) }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :secret, :boolean, default: false
    }
    identities { identity :name, [:name], pre_check?: true }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) { authorize_if expr(not secret) }
    }
}
resource! {
    pub PostTag, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        attribute :tagged_at, :integer, public?: true
        attribute :tagged_by, :string, public?: true
    }
    relationships {
        belongs_to :post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :tag, Tag, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :censor { soft? true  change set_attribute(:text, "censored") }
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :text, :string, public?: true
        attribute :rating, :integer, public?: true
    }
    relationships { belongs_to :post, Post { public? true } }
}
resource! {
    pub Cover, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id, writable?: true  attribute :url, :string, public?: true }
    relationships { belongs_to :post, Post { public? true } }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :author, Author
        belongs_to :reviewer, Author
        has_many :comments, Comment
        has_one :cover, Cover
        many_to_many :tags, Tag {
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
    }
    actions {
        default_accept [:title]
        defaults [:read, :destroy]
        create :create {
            primary? true
            argument :tags, {:array, :map}
            change manage_relationship(:tags, type: :create)
        }
        create :create_with_author {
            argument :author, :map, allow_nil?: false
            change manage_relationship(:author, type: :create)
        }
        update :update {
            require_atomic? false
            primary? true
            argument :add_comment, :map { allow_nil? false }
            argument :tags, {:array, :uuid} { allow_nil? false }
            // First argument is the name of the action argument to use
            // Second argument is the relationship to be managed
            change manage_relationship(:add_comment, :comments, type: :create)
            // Second argument can be omitted when argument name matches relationship name
            change manage_relationship(:tags, type: :append_and_remove)
        }
        update :manage_tags {
            require_atomic? false
            argument :tag_names, {:array, :string}
            change manage_relationship(:tag_names, :tags,
                type: :append_and_remove,
                value_is_key: :name,
                on_lookup: :relate,
                on_no_match: :create
            )
        }
        update :name_tags {
            require_atomic? false
            argument :tag_names, {:array, :string}
            change manage_relationship(:tag_names, :tags,
                value_is_key: :name,
                type: :append_and_remove
            )
        }
        update :identify_tags {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags,
                type: :append_and_remove,
                use_identities: [:name, :_primary_key]
            )
        }
        update :annotate_tags {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags,
                type: :append_and_remove,
                join_keys: [:tagged_at, :tagged_by]
            )
        }
        update :complex_update {
            require_atomic? false
            argument :add_tags, {:array, :string}
            argument :remove_tags, {:array, :string}
            change manage_relationship(:remove_tags, :tags,
                type: :remove,
                value_is_key: :name,
                meta: [order: 2]
            )
            change manage_relationship(:add_tags, :tags,
                type: :append,
                value_is_key: :name,
                meta: [order: 1]
            )
        }
        update :assign_reviewer {
            require_atomic? false
            argument :reviewer_id, :uuid
            change manage_relationship(:reviewer_id, :reviewer, type: :append_and_remove)
        }
        update :update_cover {
            require_atomic? false
            argument :cover, :map
            change manage_relationship(:cover, type: :direct_control)
        }
        update :manage_comments {
            require_atomic? false
            argument :comments, {:array, :map}
            change manage_relationship(:comments, type: :direct_control)
        }
        update :censor_missing {
            require_atomic? false
            argument :comments, {:array, :map}
            change manage_relationship(:comments,
                on_no_match: {:create, :create},
                on_match: {:update, :update},
                on_missing: {:destroy, :censor}
            )
        }
        update :strict_comments {
            require_atomic? false
            argument :comments, {:array, :map}
            change manage_relationship(:comments, on_match: :error, on_no_match: :ignore)
        }
        update :shout_tags {
            require_atomic? false
            argument :tags, {:array, :map}
            change manage_relationship(:tags, on_no_match: {:create, :create_loudly})
        }
        update :auto_tag { require_atomic? false  change ConditionalTagging }
        update :process { require_atomic? false  argument :raw_items, {:array, :string}  change ProcessItems }
        update :tag_with_records { require_atomic? false  change TagWithRecords }
    }
}

/// Only manages tags if certain conditions are met.
struct ConditionalTagging;
impl Change for ConditionalTagging {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let title = changeset.get_attribute("title").to_string();
        if !title.contains("Rust") {
            return changeset;
        }
        let options = ManageOpts {
            on_no_match: OnNoMatch::Create,
            value_is_key: Some(atom!("name")),
            ..ManageOpts::of_type(ManageType::Append)
        };
        changeset.manage_relationship("tags", ["rust"], options)
    }
}
/// Transforms the raw data first.
struct ProcessItems;
impl Change for ProcessItems {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        match changeset.fetch_argument("raw_items") {
            Some(items) => {
                let items = items.wrap_list().into_iter().enumerate();
                let items: Vec<Map> =
                    items.map(|(rating, text)| map! { text: text, rating: rating }).collect();
                changeset.manage_relationship("comments", items, ManageType::DirectControl)
            }
            None => changeset,
        }
    }
}
/// Uses records instead of their ids.
struct TagWithRecords;
impl Change for TagWithRecords {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        match ash::read(Tag, opts! { authorize: false }) {
            Ok(tags) => {
                changeset.manage_relationship("tags", tags.into_records(), ManageType::Append)
            }
            Err(error) => changeset.add_error(error),
        }
    }
}

fn post(title: &str) -> Record {
    ash::create_input(Post, map! { title: title }, ()).unwrap()
}
fn tag(name: &str) -> Record {
    create(Tag, map! { name: name })
}
fn update(post: &Record, action: &str, input: Map) -> Result<Record> {
    let post = ash::update(Changeset::for_update(post, action, input, ()), ())?;
    let all = ["tags", "comments", "cover", "author", "reviewer"];
    ash::load(post, all, opts! { authorize: false })
}
fn related(record: &Record, relationship: &str, field: &str) -> Vec<Value> {
    let related = record.related_list(relationship);
    let mut values: Vec<Value> = related.iter().map(|record| record.value(field)).collect();
    values.sort();
    values
}
fn names(names: &[&str]) -> Map {
    map! { tag_names: names.to_vec() }
}

#[test]
fn from_arguments() {
    let [a, b] = ["a", "b"].map(tag);
    let post = post("My Post");
    let input = |tags: &[&Record]| {
        map! {
            tags: tags.iter().map(|tag| tag["id"].clone()).collect::<Value>(),
            add_comment: map! { text: "comment text", rating: 5 },
        }
    };
    let updated = update(&post, "update", input(&[&a, &b])).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["a", "b"]));
    let updated = update(&updated, "update", input(&[&b])).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["b"]));
    assert_eq!(related(&updated, "comments", "text"), texts(["comment text", "comment text"]));
    assert!(update(&post, "update", map! {}).is_err());
}

#[test]
fn creating_related_data() {
    let author = map! { name: "John Doe", email: "john@example.com" };
    let input = map! { title: "My Post", author: author };
    let post = ash::create(Changeset::for_create(Post, "create_with_author", input, ()), ());
    let post = post.unwrap();
    assert_eq!(post.related("author").unwrap()["name"], "John Doe".into());

    let tags = list![map! { name: "elixir" }, map! { name: "ash" }];
    let post = ash::create_input(Post, map! { title: "New Post", tags: tags }, ()).unwrap();
    assert_eq!(related(&post, "tags", "name"), texts(["ash", "elixir"]));
}

#[test]
fn keys_and_identities() {
    let existing = tag("a");
    let post = post("My Post");
    // Creates what is missing
    let updated = update(&post, "manage_tags", names(&["a", "b"])).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["a", "b"]));
    assert!(related(&updated, "tags", "id").contains(&existing["id"]));
    assert_eq!(ash::count(Tag, ()).unwrap(), 2);
    let updated = update(&updated, "manage_tags", names(&["b", "c"])).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["b", "c"]));
    // What exists is ignored
    let updated = update(&updated, "complex_update", map! { add_tags: ["a", "b", "c"] }).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["a", "b", "c"]));
    // Or not
    let updated = update(&updated, "name_tags", names(&["a"])).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["a"]));
    let error = update(&updated, "name_tags", names(&["d"])).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");

    let tags = list![map! { name: "b" }, map! { id: existing["id"].clone() }];
    let updated = update(&updated, "identify_tags", map! { tags: tags }).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["a", "b"]));
}

#[test]
fn join_keys() {
    let a = tag("a");
    let tags = list![map! { id: a["id"].clone(), tagged_at: 7, tagged_by: "me" }];
    update(&post("My Post"), "annotate_tags", map! { tags: tags }).unwrap();
    let links = ash::read(PostTag, ()).unwrap();
    assert_eq!([&links[0]["tagged_at"], &links[0]["tagged_by"]], [&7.into(), &"me".into()]);
}

#[test]
fn several_of_them() {
    for name in ["a", "b", "c"] {
        tag(name);
    }
    let post = update(&post("My Post"), "name_tags", names(&["a"])).unwrap();
    let post = update(&post, "complex_update", map! { remove_tags: ["a"] }).unwrap();
    assert_eq!(related(&post, "tags", "name"), []);
    let post = update(&post, "complex_update", map! { add_tags: ["a"] }).unwrap();
    // `b` is added first, whatever the order of the changes
    let input = map! { add_tags: ["b", "c"], remove_tags: ["a", "b"] };
    let updated = update(&post, "complex_update", input).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["c"]));
}

#[test]
fn one_related_record() {
    let [zach, tobey] = ["zach", "tobey"].map(|name| create(Author, map! { name: name }));
    let assign = |post: &Record, reviewer: Value| {
        update(post, "assign_reviewer", map! { reviewer_id: reviewer }).unwrap()
    };
    let post = assign(&post("My Post"), zach["id"].clone());
    assert_eq!(post.related("reviewer").unwrap()["name"], "zach".into());
    let post = assign(&post, tobey["id"].clone());
    assert_eq!(post.related("reviewer").unwrap()["name"], "tobey".into());
    assert!(assign(&post, Value::Nil).related("reviewer").is_none());

    let cover =
        |post: &Record, cover: Value| update(post, "update_cover", map! { cover: cover }).unwrap();
    let post = cover(&post, map! { url: "a" }.into());
    let first = post.related("cover").unwrap().clone();
    let post = cover(&post, map! { id: first["id"].clone(), url: "b" }.into());
    let second = post.related("cover").unwrap();
    assert_eq!([&second["id"], &second["url"]], [&first["id"], &"b".into()]);
    assert!(cover(&post, Value::Nil).related("cover").is_none());
    assert_eq!(ash::count(Cover, ()).unwrap(), 0);
}

#[test]
fn many_related_records() {
    let comments = |texts: &[(&str, Option<Value>)]| {
        let comment = |(text, id): &(&str, Option<Value>)| match id {
            Some(id) => map! { text: *text, id: id.clone() },
            None => map! { text: *text },
        };
        map! { comments: texts.iter().map(comment).collect::<Value>() }
    };
    let post = post("My Post");
    let post = update(&post, "manage_comments", comments(&[("a", None), ("b", None)])).unwrap();
    let id = |text: &str| {
        let comments = post.related_list("comments");
        Some(comments.iter().find(|comment| comment["text"] == text.into()).unwrap()["id"].clone())
    };
    let input = || comments(&[("a2", id("a")), ("c", None)]);
    let updated = update(&post, "manage_comments", input()).unwrap();
    assert_eq!(related(&updated, "comments", "text"), texts(["a2", "c"]));
    assert_eq!(ash::count(Comment, ()).unwrap(), 2);

    let updated = update(&updated, "censor_missing", comments(&[("a3", id("a"))])).unwrap();
    assert_eq!(related(&updated, "comments", "text"), texts(["a3", "censored"]));
    assert!(update(&updated, "strict_comments", comments(&[("a4", id("a"))])).is_err());
    let updated = update(&updated, "strict_comments", comments(&[("d", None)])).unwrap();
    assert_eq!(related(&updated, "comments", "text"), texts(["a3", "censored"]));

    let tags = list![map! { name: "a" }];
    let updated = update(&updated, "shout_tags", map! { tags: tags }).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["a!"]));
}

#[test]
fn from_code() {
    let updated = update(&post("I like Rust"), "auto_tag", map! {}).unwrap();
    assert_eq!(related(&updated, "tags", "name"), texts(["rust"]));
    let updated = update(&post("I like C"), "auto_tag", map! {}).unwrap();
    assert_eq!(related(&updated, "tags", "name"), []);
    let updated = update(&updated, "process", map! { raw_items: ["a", "b"] }).unwrap();
    assert_eq!(related(&updated, "comments", "text"), texts(["a", "b"]));
    assert_eq!(related(&updated, "comments", "rating"), [0.into(), 1.into()]);
}

#[test]
fn authorization() {
    let secret = create(Tag, map! { name: "secret", secret: true });
    let post = post("My Post");
    let by_id = map! { add_comment: map! {}, tags: [&secret["id"]] };
    let changeset =
        Changeset::for_update(&post, "update", by_id.clone(), opts! { authorize: true });
    let error = ash::update(changeset, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    let changeset = Changeset::for_update(&post, "update", by_id, opts! { authorize: false });
    ash::update(changeset, ()).unwrap();
    // Records are used without reading them again
    let post = self::post("Another post");
    let changeset = Changeset::for_update(&post, "tag_with_records", (), opts! { authorize: true });
    ash::update(changeset, ()).unwrap();
}

#[test]
fn types_are_shortcuts() {
    use {OnLookup as L, OnMatch as M, OnMissing as S, OnNoMatch as N};
    for (type_, on_lookup, on_no_match, on_match, on_missing) in [
        (ManageType::Append, L::Relate, N::Error, M::Ignore, S::Ignore),
        (ManageType::AppendAndRemove, L::Relate, N::Error, M::Ignore, S::Unrelate),
        (ManageType::Remove, L::Ignore, N::Error, M::Unrelate, S::Ignore),
        (ManageType::DirectControl, L::Ignore, N::Create, M::Update, S::Destroy),
        (ManageType::Create, L::Ignore, N::Create, M::Ignore, S::Ignore),
    ] {
        let expected =
            ManageOpts { on_lookup, on_no_match, on_match, on_missing, ..Default::default() };
        assert_eq!(ManageOpts::of_type(type_), expected);
    }
}
