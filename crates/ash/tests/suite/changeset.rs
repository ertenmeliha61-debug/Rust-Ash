//! Building changesets, and what they do when their action runs.

use ash::changeset::{ManageOpts, ManageType, OnLookup, OnMatch, OnMissing, OnNoMatch, Phase};
use ash::prelude::*;
use ash::resource::change::{Change, IntoChange};
use ash::resource::validation::Validation;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

domain! {
    pub TestDomain, name: "ChangesetTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

/// Fails with a keyword list, which is resolved against the action.
struct KeywordError(&'static str, &'static str);
impl Validation for KeywordError {
    fn validate(&self, _subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        Err(kw! { field: Atom::new(self.0), message: self.1 }.into())
    }
}

fn slugify(changeset: Changeset) -> Changeset {
    match changeset.get_attribute("title").as_str() {
        Some(title) => {
            let slug = title.to_lowercase().replace(' ', "-");
            changeset.force_change_new_attribute("slug", slug)
        }
        None => changeset,
    }
}

resource! {
    pub Category, name: "ChangesetTest.Category", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    identities { identity :unique_name, [:name], pre_check_with: TestDomain }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]

        create :create_with_confirmation {
            argument :confirm_name, :string { allow_nil? false }
            argument :false_optional_argument, :boolean { allow_nil? false  default false }
            argument :true_optional_argument, :boolean { allow_nil? false  default true }
            validate confirm(:name, :confirm_name)
        }
        create :create_with_required_argument {
            argument :confirm_name, :string { allow_nil? false }
        }
        create :with_name_validation {
            validate present(:name), message: "this validates the name is present"
        }
        create :create_with_private_argument {
            argument :ip_address_public, :string, allow_nil?: false, public?: true
        }
        create :create_with_keyword_argument_validation {
            argument :token, :string, allow_nil?: false
            validate (KeywordError("token", "invalid token"))
        }
        create :create_with_keyword_attribute_validation {
            validate (KeywordError("name", "invalid name"))
        }
        create :create_with_private_only_argument {
            argument :secret, :string, allow_nil?: true, public?: false
        }
        update :update_with_private_argument {
            require_atomic? true
            argument :secret, :string, allow_nil?: true, public?: false
            argument :public_note, :string, allow_nil?: true, public?: true
        }
        create :with_constrained_name_validation {
            validate present(:short_name), message: "this validates the short name is present"
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string { public? true }
        attribute :short_name, :string { public? true  constraints [max_length: 5] }
    }
    relationships {
        many_to_many :posts, Post {
            public? true
            through PostCategory
            destination_attribute_on_join_resource :post_id
            source_attribute_on_join_resource :category_id
        }
    }
}

resource! {
    pub Author, name: "ChangesetTest.Author", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string { public? true }
    }
    relationships {
        has_many :posts, Post { destination_attribute :author_id  public? true }
        has_many :unique_posts, UniqueNamePerAuthor {
            destination_attribute :author_id
            public? true
        }
        has_many :composite_key_posts, CompositeKeyPost {
            destination_attribute :author_id
            public? true
        }
    }
}

resource! {
    pub PostCategory, name: "ChangesetTest.PostCategory", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { attribute :priority, :integer, default: 0, public?: true }
    relationships {
        belongs_to :post, Post, public?: true, primary_key?: true, allow_nil?: false
        belongs_to :category, Category, public?: true, primary_key?: true, allow_nil?: false
    }
}

resource! {
    pub Post, name: "ChangesetTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string { public? true }
        attribute :contents, :string { public? true }
    }
    relationships {
        belongs_to :author, Author { public? true }
        many_to_many :categories, Category {
            public? true
            through PostCategory
            destination_attribute_on_join_resource :category_id
            source_attribute_on_join_resource :post_id
        }
    }
}

resource! {
    pub SlugifiedPost, name: "ChangesetTest.SlugifiedPost", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            change |changeset, _context| changeset.before_transaction(|c| Ok(slugify(c)))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string { public? true  allow_nil? false }
        attribute :slug, :string { allow_nil? false }
    }
}

resource! {
    pub CompositeKeyPost, name: "ChangesetTest.CompositeKeyPost", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :serial, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
    }
    relationships { belongs_to :author, Author { public? true } }
}

resource! {
    pub UniqueNamePerAuthor, name: "ChangesetTest.UniqueNamePerAuthor", domain: TestDomain,
        data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    identities {
        identity :unique_name_per_author, [:title, :author_id], pre_check_with: TestDomain
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string { public? true }
    }
    relationships { belongs_to :author, Author { public? true } }
}

resource! {
    pub Tag, name: "ChangesetTest.Tag", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string { public? true  allow_nil? false }
        attribute :category, :string { public? true }
        attribute :priority, :integer { public? true }
    }
}

/// Only works on batches.
struct SetPublishedAt;
impl Change for SetPublishedAt {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _context: &Context) -> Vec<Changeset> {
        let publish = |changeset: Changeset| {
            if changeset.fetch_change("published") == Some(Value::Bool(true)) {
                changeset.force_change_attribute("first_published_at", Value::now())
            } else {
                changeset
            }
        };
        changesets.into_iter().map(publish).collect()
    }
}

resource! {
    pub PublishablePost, name: "ChangesetTest.PublishablePost", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :slug, :string, public?: true
        attribute :published, :boolean, default: false, public?: true
        attribute :first_published_at, :utc_datetime, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:name, :published]
            change SetPublishedAt
            change |changeset, _context| set_slug_on_publish(changeset)
        }
        update :update {
            accept [:name, :published]
            require_atomic? false
            change SetPublishedAt
            change |changeset, _context| set_slug_on_publish(changeset)
        }
    }
}
fn set_slug_on_publish(changeset: Changeset) -> Changeset {
    if changeset.fetch_change("first_published_at").is_none() {
        return changeset;
    }
    let name = changeset.get_attribute("name");
    let slug = name.as_str().unwrap_or("untitled").to_lowercase().replace(' ', "-");
    changeset.force_change_attribute("slug", slug)
}

resource! {
    pub ConstraintChanges, name: "ChangesetTest.ConstraintChanges", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :publication_status, :atom { public? true  allow_nil? false  default :draft }
        attribute :published_at, :utc_datetime_usec, public?: true
    }
    changes {
        change set_attribute(:publication_status, :published) {
            where [
                attribute_does_not_equal(:published_at, nil),
                compare(:published_at, less_than_or_equal_to: Value::now)
            ]
        }
    }
}

resource! {
    pub WrongActionType, name: "ChangesetTest.WrongActionType", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, :destroy]
        create :create { accept [:name] }
        create :update { accept [:name] }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

fn strings(pairs: &[(&str, &str)]) -> Map {
    pairs.iter().map(|(key, value)| (Value::str(*key), Value::str(*value))).collect()
}
fn create_with<R: ResourceModule>(resource: R, params: impl Into<Map>) -> Record {
    ash::create(Changeset::for_create(resource, "create", params, ()), ()).unwrap()
}
fn kinds(changeset: &Changeset) -> Vec<ErrorKind> {
    changeset.errors.iter().map(|error| error.kind()).collect()
}
fn capitalize(value: Value) -> Value {
    let text = value.as_str().unwrap();
    Value::str(text[..1].to_uppercase() + &text[1..])
}

#[test]
fn before_transaction_hooks_can_set_values() {
    let post = create_with(SlugifiedPost, map! { title: "Foo Bar" });
    assert_eq!(post["slug"], Value::str("foo-bar"));
}

mod new {
    use super::*;

    #[test]
    fn wraps_a_resource_in_a_create_changeset() {
        let changeset = Changeset::new(Category);
        assert_eq!(changeset.action_type, ash::resource::ActionType::Create);
        assert!(changeset.attributes.is_empty() && changeset.errors.is_empty() && changeset.valid);
        assert_eq!(changeset.data_record().unwrap().resource, Category::resource());
    }

    #[test]
    fn wraps_a_record_in_an_update_changeset() {
        let record = create_with(Category, map! { name: "foo" });
        let changeset = Changeset::new(&record);
        assert_eq!(changeset.action_type, ash::resource::ActionType::Update);
        assert!(changeset.attributes.is_empty() && changeset.errors.is_empty() && changeset.valid);
        assert_eq!(changeset.get_data("name"), Value::str("foo"));
    }
}

mod hooks {
    use super::*;

    #[test]
    fn before_transaction() {
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .before_transaction(|c| Ok(c.update_change("name", capitalize)));
        assert_eq!(ash::create(changeset, ()).unwrap()["name"], Value::str("Foo"));
    }

    #[test]
    fn before_action() {
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .before_action(|c| c.update_change("name", capitalize));
        assert_eq!(ash::create(changeset, ()).unwrap()["name"], Value::str("Foo"));
    }

    #[test]
    fn after_action() {
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .after_action(|_, record| Ok(record.with("name", "modified")));
        let category = ash::create(changeset, ()).unwrap();
        assert_eq!(category["name"], Value::str("modified"));
        let stored = ash::get(Category::resource(), category.value("id"), ()).unwrap();
        assert_eq!(stored["name"], Value::str("foo"));
    }

    #[test]
    fn around_transaction() {
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .around_transaction(|changeset, callback| {
                let name = format!("{}_before", changeset.get_attribute("name"));
                let record = callback(changeset.force_change_attribute("name", name))?;
                let name = format!("{}_after", record["name"]);
                Ok(record.with("name", name))
            });
        assert_eq!(ash::create(changeset, ()).unwrap()["name"], Value::str("foo_before_after"));
    }

    #[test]
    fn hooks_run_in_order_and_know_their_phase() {
        let log = Arc::new(std::sync::Mutex::new(vec![]));
        let note = |name: &'static str| {
            let log = log.clone();
            move |changeset: &Changeset| log.lock().unwrap().push((name, changeset.phase))
        };
        let (a, b, c, d) = (note("a"), note("b"), note("c"), note("d"));
        let (e, f, g, h) = (note("e"), note("f"), note("g"), note("h"));
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .after_action(move |changeset, record| {
                f(changeset);
                Ok(record)
            })
            .after_action(move |changeset, record| {
                g(changeset);
                Ok(record)
            })
            .before_action(move |changeset| {
                e(&changeset);
                changeset
            })
            .before_action_first(move |changeset| {
                d(&changeset);
                changeset
            })
            .around_action(move |changeset, callback| {
                c(&changeset);
                callback(changeset)
            })
            .before_transaction(move |changeset| {
                b(&changeset);
                Ok(changeset)
            })
            .around_transaction(move |changeset, callback| {
                a(&changeset);
                callback(changeset)
            })
            .after_transaction(move |changeset, result| {
                h(changeset);
                result
            });
        ash::create(changeset, ()).unwrap();
        let expected = vec![
            ("a", Phase::AroundTransaction),
            ("b", Phase::BeforeTransaction),
            ("c", Phase::AroundAction),
            ("d", Phase::BeforeAction),
            ("e", Phase::BeforeAction),
            ("f", Phase::AfterAction),
            ("g", Phase::AfterAction),
            ("h", Phase::AfterTransaction),
        ];
        assert_eq!(*log.lock().unwrap(), expected);
    }

    #[test]
    fn after_transaction_sees_and_replaces_errors() {
        let fallback = create_with(Category, map! { name: "fallback" });
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .before_action(|changeset| changeset.add_error("no"))
            .after_transaction(move |_, result| {
                assert!(result.unwrap_err().has_kind(ErrorKind::InvalidChanges));
                Ok(fallback.clone())
            });
        assert_eq!(ash::create(changeset, ()).unwrap()["name"], Value::str("fallback"));
    }

    #[test]
    fn a_failing_hook_stops_the_action() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .before_action(|changeset| changeset.add_error("first"))
            .before_action(move |changeset| {
                counter.fetch_add(1, Ordering::SeqCst);
                changeset
            });
        let error = ash::create(changeset, ()).unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(error.to_string().contains("first"), "{error}");
    }

    #[test]
    fn panics_reach_the_caller_after_the_hooks_ran() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let changeset = Changeset::for_create(Category, "create", map! { name: "foo" }, ())
            .before_action(|_| -> Changeset { panic!("boom") })
            .after_transaction(move |_, result| {
                counter.fetch_add(1, Ordering::SeqCst);
                assert_eq!(result.as_ref().unwrap_err().message_text().trim(), "boom");
                result
            });
        let run = std::panic::AssertUnwindSafe(|| ash::create(changeset, ()));
        let payload = std::panic::catch_unwind(run).unwrap_err();
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"boom"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

mod values {
    use super::*;

    #[test]
    fn attributes_fall_back_to_the_data() {
        let category = create_with(Category, map! { name: "foo" });
        let changeset = Changeset::for_update(&category, "update", map! { name: "bar" }, ());
        assert_eq!(changeset.get_attribute("name"), Value::str("bar"));
        assert_eq!(changeset.get_data("name"), Value::str("foo"));
        assert_eq!(changeset.fetch_change("name"), Some(Value::str("bar")));

        let changeset = Changeset::new(&category);
        assert_eq!(changeset.get_attribute("name"), Value::str("foo"));
        assert_eq!(changeset.fetch_change("name"), None);
        assert_eq!(changeset.get_attribute("not_there"), Value::Nil);
    }

    fn without_data() -> Changeset {
        let post = Record::new(Post::resource());
        let changeset = Changeset::new(&post).change_attribute("title", "a");
        Changeset { data: ash::changeset::ChangesetData::NotAvailable, ..changeset }
    }
    #[test]
    fn original_data_may_be_unknown() {
        let changeset = without_data();
        assert_eq!(changeset.get_attribute("title"), Value::str("a"));
        assert_eq!(changeset.fetch_data("contents"), None);
        assert_eq!(changeset.fetch_attribute("contents"), None);
        let changeset = changeset.force_change_attribute("contents", Value::Nil);
        assert_eq!(changeset.fetch_change("contents"), Some(Value::Nil));
    }
    #[test]
    #[should_panic(expected = "Original data is not available for this changeset")]
    fn original_data_that_is_needed() {
        without_data().get_data("title");
    }
    #[test]
    #[should_panic(expected = "Original data is not available for this changeset")]
    fn attributes_that_are_not_changed_without_data() {
        without_data().get_attribute("contents");
    }

    #[test]
    fn context() {
        let changeset = Changeset::new(Category)
            .set_context(map! { key: "value", nested: map! { a: 1 } })
            .put_context("nested", map! { b: 2 })
            .set_context(map! { shared: map! { everywhere: true } });
        assert_eq!(changeset.context.get_atom("key"), Some(&Value::str("value")));
        let nested = Value::map(map! { a: 1, b: 2 });
        assert_eq!(changeset.context.get_atom("nested"), Some(&nested));
        assert_eq!(changeset.context.get_atom("everywhere"), Some(&Value::Bool(true)));
        let opts = changeset.build_context().to_opts();
        assert_eq!(opts.context, Some(map! { shared: map! { everywhere: true } }));
    }

    #[test]
    fn unchanged_values_are_not_changes() {
        let category = create_with(Category, map! { name: "foo" });
        let changeset = Changeset::for_update(&category, "update", map! { name: "foo" }, ());
        assert!(!changeset.changing_attribute("name"));
        assert_eq!(changeset.casted_attributes.get_atom("name"), Some(&Value::str("foo")));
        let changeset = changeset.force_change_attribute("name", "bar");
        assert!(changeset.changing_attribute("name"));
        let changeset = changeset.force_change_attribute("name", "foo");
        assert!(!changeset.changing_attribute("name"));
    }

    #[test]
    fn changing_new_attributes() {
        let changeset = Changeset::new(Post).change_new_attribute("contents", "some content");
        let changeset = Changeset::for_create(changeset, "create", map! { title: "title1" }, ());
        assert_eq!(changeset.get_attribute("title"), Value::str("title1"));
        assert_eq!(changeset.get_attribute("contents"), Value::str("some content"));

        let changeset = Changeset::new(Post).change_new_attribute("title", "another title");
        let changeset = Changeset::for_create(changeset, "create", map! { title: "title1" }, ());
        assert_eq!(changeset.get_attribute("title"), Value::str("title1"));
        let changeset = changeset.force_change_new_attribute("title", "third");
        assert_eq!(changeset.get_attribute("title"), Value::str("title1"));
    }

    #[test]
    fn changing() {
        let post = create_with(Post, map! { title: "title2" });
        let changeset = Changeset::for_create(Post, "create", map! { title: "title1" }, ());
        assert!(changeset.changing_attribute("title"));
        assert!(!changeset.changing_attribute("contents"));
        assert!(!changeset.changing_relationship("author"));
        let changeset = Changeset::new(Author).manage_relationship(
            "posts",
            vec![post],
            ManageOpts::of_type(ManageType::AppendAndRemove),
        );
        assert!(changeset.changing_relationship("posts"));
        assert!(!changeset.clear_change("posts").changing_relationship("posts"));
    }

    #[test]
    fn unknown_and_not_writable_attributes() {
        let changeset = Changeset::new(Post).change_attribute("nope", 1);
        assert_eq!(kinds(&changeset), [ErrorKind::NoSuchAttribute]);
        let changeset = Changeset::new(Post).change_attribute("id", "x");
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidAttribute]);
        assert_eq!(changeset.errors[0].get_message(), Some("Attribute is not writable"));
    }

    #[test]
    fn update_change() {
        let lowercase = |value: Value| Value::from(value.as_str().unwrap().to_lowercase());
        let changeset =
            Changeset::new(Tag).change_attribute("name", "FOO").update_change("name", lowercase);
        let changeset = Changeset::for_create(changeset, "create", (), ());
        assert_eq!(changeset.get_attribute("name"), Value::str("foo"));

        // Not called for attributes that do not change, or could not be cast
        let unexpected = |_: Value| -> Value { panic!("I should not be called") };
        Changeset::new(Tag).update_change("category", unexpected);
        Changeset::new(Tag)
            .change_attribute("priority", "foo")
            .update_change("priority", unexpected);

        // Called with the cast value
        let changeset = Changeset::new(Tag)
            .change_attribute("priority", "3")
            .update_change("priority", |value| Value::Int(value.as_int().unwrap() + 1));
        assert_eq!(changeset.get_attribute("priority"), Value::from(4));
    }

    #[test]
    fn presence() {
        let changeset = Changeset::for_create(Post, "create", map! { title: "title" }, ());
        assert!(changeset.is_present("title"));
        let changeset = Changeset::for_create(Post, "create", map! { title: Value::Nil }, ());
        assert!(!changeset.is_present("title"));

        let author = create_with(Author, ());
        let manage = |input: Value| {
            Changeset::for_create(Post, "create", (), ()).manage_relationship(
                "author",
                input,
                ManageOpts::of_type(ManageType::AppendAndRemove),
            )
        };
        let changeset = manage(author.into());
        assert!(changeset.is_present("author") && changeset.is_present("author_id"));
        let changeset = manage(Value::Nil);
        assert!(!changeset.is_present("author") && !changeset.is_present("author_id"));
        let changeset = Changeset::for_create(Post, "create", (), ());
        assert!(!changeset.is_present("author") && !changeset.is_present("author_id"));
    }

    #[test]
    fn nil_is_a_change_when_the_original_value_is_not_known() {
        let post = create_with(Post, ());
        let changeset =
            Changeset::for_update(&post, "update", (), ()).force_change_attribute("title", "foo");
        assert_eq!(changeset.attributes.keys().collect::<Vec<_>>(), [&atom!("title")]);
        assert_eq!(changeset.fetch_change("title"), Some(Value::str("foo")));

        let built = Record::build(Post::resource(), map! { id: post.value("id") });
        let changeset = Changeset::for_update(built, "update", (), ())
            .force_change_attribute("title", Value::Nil);
        assert_eq!(changeset.fetch_change("title"), Some(Value::Nil));
    }

    #[test]
    fn selecting() {
        let changeset = Changeset::new(Post);
        assert!(changeset.selecting("title") && !changeset.selecting("author"));
        let changeset = changeset.select(&["title"]);
        assert!(changeset.selecting("title") && changeset.selecting("id"));
        assert!(!changeset.selecting("contents"));
        let changeset = changeset.ensure_selected(&["contents"]);
        assert!(changeset.selecting("contents"));
        let changeset = changeset.deselect(&["title"]).load("author");
        assert!(!changeset.selecting("title"));
        assert!(changeset.loading(&["author"]) && changeset.selecting("author"));
        assert!(Changeset::new(Post).deselect(&["title"]).selecting("contents"));

        // Loading an attribute selects it
        let changeset = Changeset::new(Post).select(&["title"]).load("contents");
        assert!(changeset.load.is_empty() && changeset.selecting("contents"));
        let changeset = Changeset::new(Post).load("nope");
        assert!(!changeset.valid);
    }

    #[test]
    fn applying_attributes() {
        let record = Changeset::for_create(Post, "create", map! { title: "a" }, ())
            .apply_attributes()
            .unwrap();
        assert_eq!(record["title"], Value::str("a"));
        assert!(!record["id"].is_nil(), "defaults are set");
        let changeset = Changeset::for_create(Tag, "create", (), ());
        assert!(changeset.apply_attributes().unwrap_err().has_kind(ErrorKind::Required));
        assert!(changeset.force_apply_attributes()["name"].is_nil());
    }

    #[test]
    fn debug_output() {
        let changeset = Changeset::for_create(
            Category,
            "create_with_confirmation",
            map! { name: "foo", confirm_name: "foo" },
            opts! { tenant: "t" },
        );
        let text = format!("{changeset:?}");
        assert!(
            text.starts_with(
                "#Ash.Changeset<domain: ChangesetTest.Domain, action_type: :create, action: \
                 :create_with_confirmation, tenant: \"t\", attributes: %{name: \"foo\"}, \
                 relationships: %{}, arguments: %{confirm_name: \"foo\", false_optional_argument: \
                 false, true_optional_argument: true}, errors: [], data: %ChangesetTest.Category{"
            ),
            "{text}"
        );
        assert!(text.ends_with("valid?: true>"), "{text}");
    }
}

mod arguments {
    use super::*;

    #[test]
    fn can_be_set_before_the_action_is_known() {
        for (key, name) in [(Value::atom("name"), "foo"), (Value::str("name"), "bar")] {
            let params: Map = [(key, name)].into_iter().collect();
            let changeset = Changeset::new(Category).set_argument("confirm_name", name);
            let changeset =
                Changeset::for_create(changeset, "create_with_confirmation", params, ());
            ash::create(changeset, ()).unwrap();
        }
    }

    #[test]
    fn used_in_invalid_changes() {
        let changeset = Changeset::new(Category).set_argument("confirm_name", "bar");
        let params = strings(&[("name", "foo")]);
        let changeset = Changeset::for_create(changeset, "create_with_confirmation", params, ());
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidAttribute]);
        assert_eq!(changeset.errors[0].get_field(), Some(atom!("confirm_name")));
        assert_eq!(changeset.errors[0].get_message(), Some("confirmation did not match value"));
        assert!(changeset.errors[0].path().is_empty());
        let error = ash::create(changeset, ()).unwrap_err();
        assert!(error.to_string().contains("confirmation did not match value"), "{error}");
    }

    #[test]
    fn required() {
        let params = strings(&[("name", "foo")]);
        let changeset =
            Changeset::for_create(Category, "create_with_required_argument", params, ());
        let error = ash::create(changeset, ()).unwrap_err();
        assert!(error.to_string().contains("argument confirm_name is required"), "{error}");
    }

    #[test]
    fn defaults() {
        let changeset = Changeset::for_create(Category, "create_with_confirmation", (), ());
        assert_eq!(changeset.get_argument("true_optional_argument"), Value::Bool(true));
        assert_eq!(changeset.get_argument("false_optional_argument"), Value::Bool(false));
    }

    #[test]
    fn unknown_ones_are_errors() {
        let changeset = Changeset::for_create(Category, "create_with_confirmation", (), ())
            .force_set_argument("unknown_argument", "foo");
        let error = changeset.errors.iter().find(|e| e.kind() == ErrorKind::NoSuchInput).unwrap();
        assert_eq!(error.get("input"), Some(&Value::atom("unknown_argument")));
        assert_eq!(changeset.fetch_argument("unknown_argument"), None);

        let changeset = Changeset::new(Category).set_argument("unknown_argument", "foo");
        assert!(changeset.valid);
        let changeset = Changeset::for_create(changeset, "create", (), ());
        assert_eq!(kinds(&changeset), [ErrorKind::NoSuchInput]);
        assert_eq!(changeset.errors[0].get("action"), Some(&Value::atom("create")));
    }

    #[test]
    fn keyword_errors_of_validations_find_out_what_they_are_about() {
        let action = "create_with_keyword_argument_validation";
        let changeset = Changeset::for_create(Category, action, map! { token: "bad" }, ());
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidArgument]);
        assert_eq!(changeset.errors[0].get_field(), Some(atom!("token")));
        assert_eq!(changeset.errors[0].get_message(), Some("invalid token"));
        assert!(changeset.errors[0].path().is_empty());

        let action = "create_with_keyword_attribute_validation";
        let changeset = Changeset::for_create(Category, action, map! { name: "bad" }, ());
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidAttribute]);
        assert_eq!(changeset.errors[0].get_field(), Some(atom!("name")));
    }

    #[test]
    fn private_ones_are_not_input() {
        let action = "create_with_private_only_argument";
        for params in [strings(&[("secret", "attacker")]), map! { secret: "attacker" }] {
            let changeset = Changeset::for_create(Category, action, params, ());
            assert_eq!(changeset.fetch_argument("secret"), None);
        }
        let changeset = Changeset::for_create(
            Category,
            action,
            (),
            opts! { private_arguments: map! { secret: "mine" } },
        );
        assert_eq!(changeset.get_argument("secret"), Value::str("mine"));
    }

    #[test]
    fn private_ones_are_not_input_of_atomic_updates() {
        let resource = Category::resource();
        let action = resource.action("update_with_private_argument").unwrap();
        let build = |params: Map| match Changeset::fully_atomic(resource, action, params, ()) {
            Ok(ash::types::Atomic::Atomic(changeset)) => changeset,
            other => panic!("expected a changeset, got: {other:?}"),
        };
        for params in [strings(&[("secret", "attacker")]), map! { secret: "attacker" }] {
            let changeset = build(params);
            assert_eq!(kinds(&changeset), [ErrorKind::NoSuchInput]);
            assert_eq!(changeset.fetch_argument("secret"), None);
        }
        let changeset = build(strings(&[("public_note", "hello")]));
        assert!(changeset.valid, "{:?}", changeset.errors);
        assert_eq!(changeset.get_argument("public_note"), Value::str("hello"));
    }

    #[test]
    fn public_ones_are_not_private() {
        let action = "create_with_private_argument";
        let private = map! { ip_address_public: "123" };
        let changeset =
            Changeset::for_create(Category, action, (), opts! { private_arguments: private });
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidArgument]);
        assert_eq!(
            changeset.errors[0].get_message(),
            Some("can't set public arguments using the private_arguments option.")
        );

        let changeset = Changeset::for_create(Category, action, (), ())
            .set_private_argument("ip_address_public", "123");
        assert_eq!(kinds(&changeset), [ErrorKind::Required, ErrorKind::InvalidArgument]);
        assert_eq!(
            changeset.errors[1].get_message(),
            Some("can't set public arguments with set_private_argument/3")
        );
        assert!(changeset.errors.iter().all(|e| e.get_field() == Some("ip_address_public".into())));
        let changeset =
            Changeset::for_create(Category, action, map! { ip_address_public: "123" }, ());
        assert!(changeset.errors.is_empty());
    }
}

mod for_action {
    use super::*;

    #[test]
    fn unknown_input_is_an_error_with_suggestions() {
        let changeset = Changeset::for_create(Post, "create", map! { titel: "x" }, ());
        assert_eq!(kinds(&changeset), [ErrorKind::NoSuchInput]);
        assert_eq!(changeset.errors[0].get("did_you_mean"), Some(&list![atom!("title")]));
        let text = changeset.errors[0].to_string();
        assert!(text.contains("No such input `titel` for action ChangesetTest.Post.create"));
        assert!(text.contains("Did you mean:"), "{text}");

        // Names that start with an underscore are ignored, as sent by forms
        let changeset = Changeset::for_create(Post, "create", strings(&[("_unused", "x")]), ());
        assert!(changeset.valid);
        for skip in [ash::resource::Accept::All, ["titel"].into()] {
            let opts = opts! { skip_unknown_inputs: skip };
            let changeset = Changeset::for_create(Post, "create", map! { titel: "x" }, opts);
            assert!(changeset.valid);
        }
        let changeset = Changeset::for_create(Post, "create", map! { id: "x" }, ());
        assert_eq!(kinds(&changeset), [ErrorKind::NoSuchInput]);
    }

    #[test]
    fn the_action_decides_the_type() {
        let create = Changeset::for_action(Category, "create", map! { name: "a" }, ());
        assert_eq!(create.action_type, ash::resource::ActionType::Create);
        assert_eq!(create.get_attribute("name"), Value::str("a"));
        let same = Changeset::for_create(Category, "create", map! { name: "a" }, ());
        assert_eq!(format!("{create:?}"), format!("{same:?}"));
        let record = ash::create(create, ()).unwrap();
        let update = Changeset::for_action(&record, "update", map! { name: "b" }, ());
        assert_eq!(update.action_type, ash::resource::ActionType::Update);
        let destroy = Changeset::for_action(&record, "destroy", (), ());
        assert_eq!(destroy.action_type, ash::resource::ActionType::Destroy);
        let read = Changeset::for_action(Category, "read", (), ());
        assert!(read.errors[0].to_string().contains("Passed a read action"));
    }

    #[test]
    fn messages_of_validations() {
        let build = |action: &str, params: &[(&str, &str)]| {
            Changeset::for_create(Category, action, strings(params), ())
        };
        let changeset = build("with_name_validation", &[("name", "")]);
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidAttribute]);
        let message = "this validates the name is present";
        assert_eq!(changeset.errors[0].get_message(), Some(message));

        // Not reported for a value that could not be cast
        let action = "with_constrained_name_validation";
        let changeset = build(action, &[("short_name", "far too long to fit")]);
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidAttribute]);
        let text = changeset.errors[0].to_string();
        assert!(text.contains("length must be less than or equal to"), "{text}");
        let changeset = build(action, &[("short_name", "")]);
        let message = "this validates the short name is present";
        assert_eq!(changeset.errors[0].get_message(), Some(message));
    }

    #[test]
    fn mistakes_are_errors() {
        let category = create_with(Category, ());
        for (type_, changeset) in [
            ("create", Changeset::for_create(Category, "bananas", (), ())),
            ("update", Changeset::for_update(&category, "bananas", (), ())),
            ("destroy", Changeset::for_destroy(&category, "bananas", (), ())),
        ] {
            assert_eq!(kinds(&changeset), [ErrorKind::NoSuchAction]);
            let error = changeset.errors[0].to_string();
            let expected = format!("No such action :bananas of type :{type_} for resource");
            assert!(error.contains(&expected), "{error}");
        }
        let changeset = Changeset::for_create(Category, "bananas", (), ());
        assert!(ash::create(changeset, ()).unwrap_err().has_kind(ErrorKind::NoSuchAction));

        let record = create_with(WrongActionType, map! { name: "test" });
        let text = |changeset: Changeset| changeset.errors[0].to_string();
        let error = text(Changeset::for_update(&record, "update", map! { name: "x" }, ()));
        assert!(
            error.contains(
                "Action :update is a :create action, but we were expecting an :update action"
            ),
            "{error}"
        );
        assert!(error.contains("Perhaps") && error.contains("is not an :update action?"));
        let error = text(Changeset::for_update(WrongActionType, "update", (), ()));
        assert!(error.contains("The first argument of `Changeset::for_update` must be one of"));
        let error = text(Changeset::for_create(&record, "create", (), ()));
        assert!(error.contains("The first argument of `Changeset::for_create` must be a resource"));
    }

    #[test]
    fn batch_changes_and_changes_run_in_order() {
        let post = create_with(PublishablePost, map! { name: "My First Post", published: true });
        assert_eq!(post["slug"], Value::str("my-first-post"));
        assert!(!post["first_published_at"].is_nil());

        let post = create_with(PublishablePost, map! { name: "My First Post" });
        assert!(post["first_published_at"].is_nil());
        let changeset = Changeset::for_update(&post, "update", map! { published: true }, ());
        let post = ash::update(changeset, ()).unwrap();
        assert_eq!(post["slug"], Value::str("my-first-post"));
        assert!(!post["first_published_at"].is_nil());
    }

    #[test]
    fn global_changes_with_conditions() {
        let record = create_with(ConstraintChanges, ());
        assert_eq!(record["publication_status"], Value::atom("draft"));
        let past = "2024-01-01T09:22:22Z";
        let changeset = Changeset::for_update(&record, "update", map! { published_at: past }, ());
        let record = ash::update(changeset, ()).unwrap();
        assert_eq!(record["publication_status"], Value::atom("published"));
        let future = "3024-01-01T09:22:22Z";
        let record = create_with(ConstraintChanges, map! { published_at: future });
        assert_eq!(record["publication_status"], Value::atom("draft"));
    }

    #[test]
    fn closures_are_changes() {
        let change = ash::resource::change::change_fn(|changeset, context| {
            changeset.put_context("actor", context.actor())
        });
        let context = Context { actor: Some(Value::from(1)), ..Default::default() };
        let changeset = change.into_change().change(Changeset::new(Post), &context);
        assert_eq!(changeset.context.get_atom("actor"), Some(&Value::from(1)));
    }
}

mod errors {
    use super::*;

    #[test]
    fn kinds_of_input() {
        let changeset = Changeset::new(Post).add_error("plain");
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidChanges]);
        assert!(!changeset.valid);
        let changeset =
            Changeset::new(Post).add_error(kw! { field: atom!("title"), message: "bad" });
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidAttribute]);
        let changeset = Changeset::new(Post)
            .add_error_at(kw! { fields: list![atom!("title")], message: "bad" }, &["a".into()]);
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidChanges]);
        assert_eq!(changeset.errors[0].path(), [Value::str("a")]);
        let class = ash::error::to_error_class(vec![AshError::from("a"), AshError::from("b")]);
        // It stays one error, until the class of all errors is computed.
        let changeset = Changeset::new(Post).add_error(class).add_error("c");
        assert_eq!(changeset.errors.len(), 2);
        assert_eq!(changeset.to_error().expect("it is invalid").errors().len(), 3);
    }

    #[test]
    fn handlers() {
        let changeset = Changeset::new(Post).handle_errors(|_, error| {
            if error.get_message() == Some("ignored") { vec![] } else { vec![error.message("new")] }
        });
        let ignored = changeset.clone().add_error("ignored");
        assert!(!ignored.valid && ignored.errors.is_empty());
        let handled = changeset.add_error("other");
        assert_eq!(handled.errors[0].get_message(), Some("new"));
    }
}

mod relationships {
    use super::*;

    fn create_and_lookup() -> ManageOpts {
        ManageOpts {
            on_lookup: OnLookup::Relate,
            on_no_match: OnNoMatch::Create,
            ..Default::default()
        }
    }
    fn creating() -> ManageOpts {
        ManageOpts::of_type(ManageType::Create)
    }
    fn create(changeset: Changeset) -> Record {
        ash::create(changeset, ()).unwrap()
    }
    fn update(changeset: Changeset) -> Record {
        ash::update(changeset, ()).unwrap()
    }
    fn titles(resource: Resource) -> Vec<String> {
        let records = ash::read(resource, ()).unwrap().into_records();
        let mut titles: Vec<String> = records.iter().map(|r| r["title"].to_string()).collect();
        titles.sort();
        titles
    }

    #[test]
    fn plain_values_are_keys() {
        let inputs = |opts: ManageOpts| {
            let changeset =
                Changeset::new(Post).manage_relationship("categories", vec!["foo", "bar"], opts);
            changeset.relationships["categories"][0].0.clone()
        };
        assert_eq!(
            inputs(create_and_lookup()),
            [Value::map(map! { id: "foo" }), Value::map(map! { id: "bar" })]
        );
        let by_name = ManageOpts { value_is_key: Some(atom!("name")), ..create_and_lookup() };
        assert_eq!(
            inputs(by_name),
            [Value::map(map! { name: "foo" }), Value::map(map! { name: "bar" })]
        );
        let ordered = ManageOpts { order_is_key: Some(atom!("position")), ..creating() };
        assert_eq!(inputs(ordered)[1], Value::map(map! { id: "bar", position: 1 }));
    }

    #[test]
    fn maps_with_indexes_are_lists() {
        let input: Map = [("1", "b"), ("0", "a")]
            .into_iter()
            .map(|(key, title)| (Value::str(key), Value::map(map! { title: title })))
            .collect();
        let changeset = Changeset::new(Author).manage_relationship("posts", input, creating());
        assert_eq!(
            changeset.relationships["posts"][0].0,
            [Value::map(map! { title: "a" }), Value::map(map! { title: "b" })]
        );
    }

    #[test]
    fn options_of_the_dsl() {
        let opts = ManageOpts::from_keyword(&kw! {
            type: atom!("append_and_remove"),
            on_lookup: (atom!("relate"), atom!("link"), atom!("find")),
            on_match: atom!("ignore"),
            on_missing: atom!("ignore"),
            "authorize?": false,
        });
        let opts = opts.unwrap();
        let OnLookup::RelateWith(lookup) = &opts.on_lookup else { panic!("{opts:?}") };
        assert_eq!((lookup.action, lookup.read_action), (Some(atom!("link")), Some(atom!("find"))));
        assert_eq!(opts.on_no_match, OnNoMatch::Error);
        assert_eq!((opts.on_match, opts.on_missing), (OnMatch::Ignore, OnMissing::Ignore));
        assert!(!opts.authorize);
        let error = ManageOpts::from_keyword(&kw! { on_match: atom!("dance") }).unwrap_err();
        assert!(error.to_string().contains("invalid value for :on_match option"), "{error}");
        assert!(ManageOpts::from_keyword(&kw! { nope: 1 }).is_err());
    }

    #[test]
    fn mistakes() {
        let opts = || ManageOpts::of_type(ManageType::AppendAndRemove);
        let post = create_with(Post, map! { title: "a title" });
        let changeset =
            Changeset::new(Author).manage_relationship("composite_key_posts", vec![post], opts());
        assert_eq!(kinds(&changeset), [ErrorKind::InvalidRelationship]);
        let message = "cannot provide structs that don't match the destination";
        assert_eq!(changeset.errors[0].get_message(), Some(message));

        let changeset = Changeset::new(Author).manage_relationship("na", vec!["x"], opts());
        assert!(changeset.relationships.is_empty());
        assert_eq!(kinds(&changeset), [ErrorKind::NoSuchRelationship]);

        let changeset = Changeset::new(Post).manage_relationship("author", vec!["a", "b"], opts());
        let message = "cannot manage a belongs_to relationship with a list of records";
        assert_eq!(changeset.errors[0].get_message(), Some(message));
    }

    #[test]
    fn belongs_to() {
        let post = create(Changeset::new(Post).manage_relationship(
            "author",
            map! { name: "title" },
            creating(),
        ));
        let names = || {
            let authors = ash::read(Author, ()).unwrap().into_records();
            authors.iter().map(|a| a["name"].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(names(), ["title"]);
        let post = ash::load(post, "author", ()).unwrap();
        assert_eq!(post.related("author").unwrap()["name"], Value::str("title"));

        let opts = ManageOpts { on_missing: OnMissing::Destroy, ..creating() };
        let changeset =
            Changeset::new(&post).manage_relationship("author", map! { name: "title2" }, opts);
        let post = update(changeset);
        assert_eq!(names(), ["title2"]);
        let post = ash::load(post, "author", ()).unwrap();
        assert_eq!(post.related("author").unwrap()["name"], Value::str("title2"));
    }

    #[test]
    fn eager_validation() {
        create_with(Category, map! { name: "foo" });
        let input = |names: &[&str]| -> Vec<Map> {
            names.iter().map(|name| map! { name: *name }).collect()
        };
        for opts in [
            ManageOpts { eager_validate: true, ..Default::default() },
            ManageOpts {
                eager_validate_with: Some(TestDomain::domain().into()),
                ..Default::default()
            },
        ] {
            let opts = ManageOpts {
                on_lookup: OnLookup::Relate,
                use_identities: Some(vec![atom!("unique_name")]),
                ..opts
            };
            let changeset = Changeset::new(Post).manage_relationship(
                "categories",
                input(&["foo", "bar"]),
                opts.clone(),
            );
            assert_eq!(kinds(&changeset), [ErrorKind::NotFound]);
            assert_eq!(changeset.errors[0].path(), [Value::atom("categories")]);
            let changeset =
                Changeset::new(Post).manage_relationship("categories", input(&["foo"]), opts);
            assert!(changeset.valid, "{:?}", changeset.errors);
        }
    }

    #[test]
    fn has_many() {
        let input = vec![map! { title: "title" }, map! { title: "title" }];
        let author =
            create(Changeset::new(Author).manage_relationship("posts", input.clone(), creating()));
        assert_eq!(titles(Post::resource()), ["title", "title"]);

        let posts = ash::read(Post, ()).unwrap().into_records();
        let changes: Vec<Map> = posts
            .iter()
            .map(|post| map! { ("id"): post.value("id"), title: "new_title" })
            .collect();
        let opts = ManageOpts { on_match: OnMatch::Update, ..Default::default() };
        update(Changeset::new(&author).manage_relationship("posts", changes, opts));
        assert_eq!(titles(Post::resource()), ["new_title", "new_title"]);

        // Unrelated records stay, and records are only compared by their primary key by default
        let nothing = Vec::<Map>::new();
        let other =
            create(Changeset::new(Author).manage_relationship("posts", input.clone(), creating()));
        let opts = ManageOpts { on_missing: OnMissing::Unrelate, ..Default::default() };
        let other =
            update(Changeset::new(&other).manage_relationship("posts", nothing.clone(), opts));
        assert_eq!(titles(Post::resource()), ["new_title", "new_title", "title", "title"]);
        assert!(ash::load(other, "posts", ()).unwrap().related_list("posts").is_empty());
        for post in ash::read(Post, ()).unwrap().into_records() {
            if post["author_id"].is_nil() {
                ash::destroy(Changeset::for_destroy(&post, "destroy", (), ()), ()).unwrap();
            }
        }

        let opts = ManageOpts { on_missing: OnMissing::Destroy, ..Default::default() };
        update(Changeset::new(&author).manage_relationship("posts", nothing, opts));
        assert!(titles(Post::resource()).is_empty());

        let opts = ManageOpts { on_no_match: OnNoMatch::Ignore, ..Default::default() };
        let changeset = Changeset::new(Author).manage_relationship("posts", input.clone(), opts);
        assert!(create(changeset).related_list("posts").is_empty());
        assert!(titles(Post::resource()).is_empty());

        let opts = ManageOpts { on_no_match: OnNoMatch::Error, ..Default::default() };
        let changeset = Changeset::new(Author).manage_relationship("posts", input, opts);
        let error = ash::create(changeset, ()).unwrap_err().to_string();
        let message = "Invalid value provided for posts: changes would create a new related record";
        assert!(error.contains(message), "{error}");
    }

    #[test]
    fn lookups_use_every_identity_by_default() {
        create_with(Category, map! { name: "foo" });
        let input = vec![map! { name: "foo" }, map! { name: "bar" }];
        let changeset =
            Changeset::new(Post).manage_relationship("categories", input, create_and_lookup());
        let post = create(changeset);
        let mut names: Vec<String> =
            post.related_list("categories").iter().map(|c| c["name"].to_string()).collect();
        names.sort();
        assert_eq!(names, ["bar", "foo"]);
        assert_eq!(ash::read(Category, ()).unwrap().into_records().len(), 2);
        assert_eq!(ash::read(PostCategory, ()).unwrap().into_records().len(), 2);
    }

    #[test]
    fn many_to_many() {
        create_with(Category, map! { name: "foo" });
        let opts = ManageOpts {
            use_identities: Some(vec![atom!("unique_name")]),
            join_keys: vec![atom!("priority")],
            ..create_and_lookup()
        };
        let input = vec![map! { name: "foo", priority: 0 }, map! { name: "bar", priority: 1 }];
        let post =
            create(Changeset::new(Post).manage_relationship("categories", input, opts.clone()));
        let mut names: Vec<String> =
            post.related_list("categories").iter().map(|c| c["name"].to_string()).collect();
        names.sort();
        assert_eq!(names, ["bar", "foo"]);
        assert_eq!(ash::read(Category, ()).unwrap().into_records().len(), 2);

        let opts = ManageOpts {
            on_match: OnMatch::UpdateJoin,
            on_lookup: OnLookup::Ignore,
            on_no_match: OnNoMatch::Ignore,
            ..opts
        };
        let input = vec![map! { name: "foo", priority: 2 }];
        update(Changeset::new(&post).manage_relationship("categories", input, opts));
        let joins = ash::read(PostCategory, ()).unwrap().into_records();
        let mut priorities: Vec<i64> =
            joins.iter().map(|j| j.get_as("priority").unwrap()).collect();
        priorities.sort();
        assert_eq!(priorities, [1, 2]);
    }

    #[test]
    fn unrelating_by_identity() {
        let identity = Some(vec![atom!("unique_name_per_author")]);
        let input = vec![map! { title: "title" }, map! { title: "title1" }];
        let opts = ManageOpts { use_identities: identity.clone(), ..creating() };
        let author =
            create(Changeset::new(Author).manage_relationship("unique_posts", input, opts));
        let opts = ManageOpts {
            on_missing: OnMissing::Unrelate,
            use_identities: identity,
            ..Default::default()
        };
        let input = vec![map! { title: "title" }];
        let author =
            update(Changeset::new(&author).manage_relationship("unique_posts", input, opts));
        assert_eq!(titles(UniqueNamePerAuthor::resource()), ["title", "title1"]);
        let author = ash::load(author, "unique_posts", ()).unwrap();
        assert_eq!(author.related_list("unique_posts").len(), 1);
    }

    #[test]
    fn append_and_remove() {
        let opts = || ManageOpts::of_type(ManageType::AppendAndRemove);
        let [one, two] =
            [1, 2].map(|serial| create_with(CompositeKeyPost, map! { serial: serial }));
        let key = map! { id: one.value("id"), serial: 1 };
        let input: Vec<Value> = vec![key.into(), (&two).into()];
        let author = create(Changeset::new(Author).manage_relationship(
            "composite_key_posts",
            input,
            opts(),
        ));
        let related = |author: Record| {
            let author = ash::load(author, "composite_key_posts", ()).unwrap();
            let posts = author.related_list("composite_key_posts");
            let mut serials: Vec<i64> =
                posts.iter().map(|post| post.get_as("serial").unwrap()).collect();
            serials.sort();
            serials
        };
        assert_eq!(related(author.clone()), [1, 2]);
        let author = update(Changeset::new(&author).manage_relationship(
            "composite_key_posts",
            vec![two],
            opts(),
        ));
        assert_eq!(related(author.clone()), [2]);
        let changeset =
            Changeset::new(&author).manage_relationship("composite_key_posts", vec![one], opts());
        assert_eq!(related(update(changeset)), [1]);
    }
}
