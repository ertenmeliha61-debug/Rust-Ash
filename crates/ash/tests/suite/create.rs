//! Create actions.

use crate::support::{AtomicOnly, assert_error, see, seen, stored, stored_values};
use ash::changeset::{ManageOpts, ManageType, OnLookup, OnMatch, OnNoMatch};
use ash::data_layer::ets::Ets;
use ash::notifier::{Notification, Notifier};
use ash::page::{Page, PageOpts};
use ash::prelude::*;
use ash::resource::UpsertFields;

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

struct Recorder;
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        let name = notification.data.as_ref().map(|d| d.value("title").to_string());
        see(format!(
            "{}:{}",
            notification.action_name().map(|n| n.to_string()).unwrap_or_default(),
            name.unwrap_or_default()
        ));
    }
}

resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept [:bio, :name]
        defaults [:read, :destroy, :create, :update]
        create :only_allow_name { accept [:name] }
        create :duplicate_name {
            change |changeset, _context| match changeset.fetch_change("name") {
                Some(name) => changeset.change_attribute("name", format!("{name}{name}")),
                None => changeset,
            }
        }
        create :required_error_and_other_errors {
            argument :required, :string, allow_nil?: false
            change |changeset, _context| changeset.add_error(
                AshError::invalid_changes(&[Atom::new("required")], "Invalid for some other reason")
            )
        }
        create :manual_create {
            manual |_changeset, _context| ash::create_input(Author, map! { name: "manual" }, ())
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :bio, :string, public?: true
    }
    relationships {
        has_one :profile, Profile, destination_attribute: :author_id, public?: true
        has_many :posts, Post, destination_attribute: :author_id, public?: true
    }
}
resource! {
    pub Profile, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id  attribute :bio, :string, public?: true }
    relationships { belongs_to :author, Author, public?: true }
}
resource! {
    pub RequiredAuthor, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept [:bio]  defaults [:read, :destroy, :create, :update] }
    attributes { uuid_primary_key :id  attribute :bio, :string, public?: true }
    relationships { belongs_to :author, Author, allow_nil?: false, public?: true }
}
resource! {
    pub RequiredAuthorId, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept [:author_id, :title]  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships { belongs_to :author, Author, allow_nil?: false, public?: true }
}
resource! {
    pub RequiredId, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :manual_create {
            accept []
            manual |_changeset, _context| {
                let changeset = Changeset::for_create(RequiredId, "create", map! { name: "manual" }, ());
                ash::create(changeset.force_change_attribute("id", ash::uuid::generate()), ())
            }
        }
    }
    attributes {
        attribute :id, :uuid, primary_key?: true, allow_nil?: false
        attribute :name, :string, allow_nil?: false, public?: true
    }
}
resource! {
    pub PostLink, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        belongs_to :source_post, Post, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, Post, primary_key?: true, allow_nil?: false, public?: true
    }
}
fn garbage3() -> &'static str {
    "garbage3"
}
resource! {
    pub Post, domain: Blog, data_layer: Ets, simple_notifiers: [Recorder];
    ets { private? true }
    actions {
        default_accept [:title, :contents, :tag, :tag2, :binary, :list, :list_with_constraints, :required_with_default]
        defaults [:read, :destroy, :create, :update]
        create :create_with_required { require_attributes [:tag] }
        create :create_with_private_argument {
            argument :private_name, :string, allow_nil?: false, public?: false
            accept [:title]
            change set_attribute(:private_name, ^arg(:private_name))
        }
        create :create_with_set_attribute {
            accept [:title, :tag]
            change set_attribute(:tag, "not_default", new?: true)
        }
        create :create_with_nested_lists { argument :names, {:array, {:array, :string}} }
        create :with_atomic_only_validations { validate AtomicOnly }
        create :slow {
            change before_action(|changeset, _context| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                changeset
            })
        }
        create :hooks {
            change |changeset, _context| changeset
                .before_transaction(|changeset| { see("before_transaction"); Ok(changeset) })
                .after_transaction(|_, result| { see(format!("after_transaction {}", result.is_ok())); result })
                .around_transaction(|changeset, run| {
                    see("around_transaction start");
                    let result = run(changeset);
                    see("around_transaction end");
                    result
                })
                .around_action(|changeset, run| {
                    see("around_action start");
                    let result = run(changeset);
                    see("around_action end");
                    result
                })
                .before_action(|changeset| {
                    see("before_action");
                    changeset.force_change_attribute("contents", "from hook")
                })
                .after_action(|changeset, record| {
                    see("after_action");
                    if changeset.get_attribute("title") == Value::from("fail") {
                        return Err(AshError::invalid_attribute("title", "no"));
                    }
                    Ok(record)
                })
        }
    }
    changes {
        change |changeset, _context| changeset.after_transaction(|_, result| {
            if result.is_err() { see("failed") }
            result
        })
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :contents, :string, public?: true
        attribute :tag, :string, default: "garbage", public?: true
        attribute :tag2, :string, default: || "garbage2", public?: true
        attribute :tag3, :string, default: garbage3, public?: true
        attribute :binary, :binary, public?: true
        attribute :private_name, :string
        attribute :required_with_default, :string, allow_nil?: false, default: "string", public?: true
        attribute :list, {:array, :integer}, public?: true
        attribute :list_with_constraints, {:array, :integer}, public?: true,
            constraints: [min_length: 2, max_length: 10, items: [min: -10, max: 10]]
        timestamps()
    }
    identities { identity :unique_title, [:title] }
    relationships {
        belongs_to :author, Author, public?: true
        many_to_many :related_posts, Post,
            through: PostLink,
            source_attribute_on_join_resource: :source_post_id,
            destination_attribute_on_join_resource: :destination_post_id,
            public?: true
    }
}
resource! {
    pub GlobalValidation, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :skips { skip_global_validations? true }
    }
    validations {
        validate |subject, _context| match subject.fetch_argument_or_attribute("foo") {
            Some(Value::Int(foo)) if foo <= 10 => Err(AshError::invalid_attribute("foo", "must be greater than 10")),
            _ => Ok(()),
        }
    }
    attributes { uuid_primary_key :id  attribute :foo, :integer, public?: true, allow_nil?: false }
}

fn post(input: Map) -> Record {
    ash::create_input(Post, input, ()).unwrap()
}
fn append_and_remove() -> ManageOpts {
    ManageOpts::of_type(ManageType::AppendAndRemove)
}

// --------------------------------------------------------------------------------- Simple creates

#[test]
fn stores_and_returns_the_record() {
    let created = post(map! { title: "foo", contents: "bar" });
    assert_eq!(created["title"], Value::from("foo"));
    assert_eq!(created["contents"], Value::from("bar"));
    assert_eq!(created.state, ash::value::RecordState::Loaded);
    let stored = stored(Post::resource());
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].primary_key(), created.primary_key());
}

#[test]
fn defaults_are_applied_unless_a_value_was_given() {
    let created = post(map! { title: "foo" });
    assert_eq!(created["tag"], Value::from("garbage"));
    assert_eq!(created["tag2"], Value::from("garbage2"));
    assert_eq!(created["tag3"], Value::from("garbage3"));
    assert_eq!(created["inserted_at"], created["updated_at"]);
    assert!(post(map! { title: "bar", tag: () })["tag"].is_nil());
}

#[test]
fn values_keep_their_type() {
    let bytes = || Value::Binary(vec![0, 1, 2].into());
    let created = post(map! { title: "foo", binary: bytes() });
    assert_eq!(created["binary"], bytes());
    assert_eq!(stored_values(Post::resource(), "binary"), [bytes()]);
    let input = map! { title: "bar", names: list![list!["foo"], list!["bar", "baz"]] };
    let changeset = Changeset::for_create(Post, "create_with_nested_lists", input, ());
    assert_eq!(changeset.get_argument("names").as_list().unwrap()[1], list!["bar", "baz"]);
    assert!(ash::create(changeset, ()).is_ok());
}

#[test]
fn defaults_are_remembered_until_they_are_overridden() {
    let changeset = Changeset::new(Post).change_attribute("title", "foo");
    let changeset = Changeset::for_create(changeset, "create", map! {}, ());
    assert!(changeset.defaults.contains(&Atom::new("tag")));
    let changeset = changeset.force_change_attribute("tag", "foo");
    assert!(!changeset.defaults.contains(&Atom::new("tag")));
}

#[test]
fn new_attributes_do_not_override_input() {
    let input = map! { title: "a", tag: "existing" };
    let changeset = Changeset::for_create(Post, "create_with_set_attribute", input, ());
    assert_eq!(ash::create(changeset, ()).unwrap()["tag"], Value::from("existing"));
}

#[test]
fn private_arguments_come_from_options() {
    let opts = Opts::new().private_arguments(map! { private_name: "private" });
    let changeset =
        Changeset::for_create(Post, "create_with_private_argument", map! { title: "title" }, opts);
    assert_eq!(ash::create(changeset, ()).unwrap()["private_name"], Value::from("private"));
}

#[test]
fn missing_values_are_errors() {
    let error = assert_error(
        ash::create_input(Post, map! { contents: "bar" }, ()),
        "attribute title is required",
    );
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert_eq!(error.errors().len(), 1);
    assert!(error.has_kind(ErrorKind::Required));
    assert_error(ash::create_input(Post, map! { title: () }, ()), "title is required");
    assert_error(
        ash::create_input(Post, map! { title: "a", required_with_default: () }, ()),
        "required_with_default is required",
    );
    assert!(stored(Post::resource()).is_empty());
}

#[test]
fn required_errors_are_left_out_when_the_field_has_another_error() {
    let changeset = Changeset::for_create(Author, "required_error_and_other_errors", map! {}, ());
    let error = assert_error(ash::create(changeset, ()), "Invalid for some other reason");
    assert_eq!(error.errors().len(), 1);
}

#[test]
fn list_constraints_are_checked() {
    for (list, message) in [
        (vec![], "must have 2 or more items"),
        (vec![1; 15], "must have 10 or fewer items"),
        (vec![28, 2, 4], "must be less than or equal to 10"),
    ] {
        let input = map! { title: "a", list_with_constraints: list };
        assert_error(ash::create_input(Post, input, ()), message);
    }
    assert_eq!(post(map! { title: "a", list: list![1, 2, 3] })["list"], list![1, 2, 3]);
}

#[test]
fn require_attributes_ignores_defaults() {
    let create =
        |input| ash::create(Changeset::for_create(Post, "create_with_required", input, ()), ());
    assert_error(create(map! { title: "foo" }), "attribute tag is required");
    assert!(create(map! { title: "foo", tag: "foo" }).is_ok());
}

#[test]
fn only_accepted_attributes_can_be_set() {
    let opts = || Opts::new().action("only_allow_name");
    let changeset = |field: &str| Changeset::new(Author).change_attribute(field, "fred");
    assert!(ash::create(changeset("name"), opts()).is_ok());
    assert_error(
        ash::create(changeset("bio"), opts()),
        "Invalid value provided for bio: cannot be changed",
    );
}

#[test]
fn changes_run() {
    let changeset = Changeset::for_create(Author, "duplicate_name", map! { name: "fred" }, ());
    assert_eq!(ash::create(changeset, ()).unwrap()["name"], Value::from("fredfred"));
}

#[test]
fn unselected_attributes_are_not_loaded() {
    let changeset = Changeset::for_create(Author, "create", map! { name: "fred", bio: "b" }, ())
        .select(&["bio"]);
    let author = ash::create(changeset, ()).unwrap();
    assert!(author["name"].is_not_loaded());
    assert_eq!(author["bio"], Value::from("b"));
}

#[test]
fn global_validations_can_be_skipped() {
    let create =
        |action: &str| Changeset::for_create(GlobalValidation, action, map! { foo: 5 }, ());
    let errors = create("create").errors;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].get_field(), Some(Atom::new("foo")));
    assert!(create("skips").valid);
}

#[test]
fn atomic_only_validations_do_not_work_in_creates() {
    let changeset =
        Changeset::for_create(Post, "with_atomic_only_validations", map! { title: "foo" }, ());
    assert_error(ash::create(changeset, ()), "Create actions cannot be made atomic");
}

#[test]
fn a_params_option_is_refused_for_a_finished_changeset() {
    let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, ());
    assert_error(
        ash::create(changeset, Opts::new().params(map! { title: "b" })),
        "params should not be provided",
    );
}

#[test]
fn actions_of_another_type_are_refused() {
    let error =
        assert_error(ash::create_input(Post, map! {}, opts! { action: "update" }), "update");
    assert!(error.has_kind(ErrorKind::InvalidActionType));
    let error = ash::create_input(Post, map! {}, opts! { action: "nope" }).unwrap_err();
    assert!(error.has_kind(ErrorKind::NoSuchAction));
}

// ------------------------------------------------------------------------------------------ Hooks

#[test]
fn hooks_run_in_order() {
    let create = |title: &str| {
        ash::create(Changeset::for_create(Post, "hooks", map! { title: title }, ()), ())
    };
    assert_eq!(create("ok").unwrap()["contents"], Value::from("from hook"));
    let started = [
        "around_transaction start",
        "before_transaction",
        "around_action start",
        "before_action",
        "after_action",
        "around_action end",
    ];
    let mut expected = started.to_vec();
    expected.extend(["after_transaction true", "around_transaction end", "hooks:ok"]);
    assert_eq!(seen(), expected);

    assert_error(create("fail"), "no");
    let mut expected = started.to_vec();
    expected.extend(["after_transaction false", "failed", "around_transaction end"]);
    assert_eq!(seen(), expected);
}

#[test]
fn after_transaction_hooks_run_for_invalid_input() {
    assert!(ash::create_input(Post, map! { title: map! {} }, ()).is_err());
    assert_eq!(seen(), ["failed"]);
}

#[test]
fn after_transaction_hooks_can_turn_an_error_into_a_success() {
    let changeset =
        Changeset::for_create(Post, "create", map! {}, ()).after_transaction(|changeset, _| {
            Ok(Record::new(changeset.resource).with("title", "saved"))
        });
    assert_eq!(ash::create(changeset, ()).unwrap()["title"], Value::from("saved"));
    assert!(stored(Post::resource()).is_empty());
}

#[test]
fn set_result_skips_the_data_layer() {
    let changeset =
        Changeset::for_create(Post, "create", map! { title: "a" }, ()).before_action(|changeset| {
            let record = Record::new(changeset.resource).with("title", "given");
            changeset.set_result(Ok(record))
        });
    assert_eq!(ash::create(changeset, ()).unwrap()["title"], Value::from("given"));
    assert!(stored(Post::resource()).is_empty());
}

#[test]
fn notifications_are_sent_or_returned() {
    post(map! { title: "sent" });
    assert_eq!(seen(), ["create:sent"]);
    let changeset = Changeset::for_create(Post, "create", map! { title: "returned" }, ());
    let opts =
        Opts::new().return_notifications(true).notification_metadata(map! { reason: "because" });
    let (_, notifications) = ash::create_returning_notifications(changeset, opts).unwrap();
    assert!(seen().is_empty());
    let [notification] = &notifications[..] else { panic!("{notifications:?}") };
    assert_eq!(notification.metadata, map! { reason: "because" });
    assert_eq!(notification.data.as_ref().unwrap()["title"], Value::from("returned"));
    assert!(ash::notifier::notify(notifications).is_empty());
    assert_eq!(seen(), ["create:returned"]);
}

#[test]
fn nested_notifications_wait_for_the_outer_action() {
    let changeset = Changeset::for_create(Post, "create", map! { title: "outer" }, ())
        .after_action(|_, record| {
            post(map! { title: "inner" });
            see("inner done");
            Ok(record)
        });
    ash::create(changeset, ()).unwrap();
    // Without transactions there is nothing to wait for.
    assert_eq!(seen(), ["create:inner", "inner done", "create:outer"]);
}

// ----------------------------------------------------------------------------------------- Manual

#[test]
fn manual_creates_replace_the_data_layer() {
    let changeset = Changeset::for_create(Author, "manual_create", map! {}, ());
    assert_eq!(ash::create(changeset, ()).unwrap()["name"], Value::from("manual"));
    assert_eq!(stored_values(Author::resource(), "name"), [Value::from("manual")]);
    // What is not accepted is not required either.
    let changeset = Changeset::for_create(RequiredId, "manual_create", map! {}, ());
    assert!(ash::create(changeset, ()).is_ok());
    assert_eq!(stored_values(RequiredId::resource(), "name"), [Value::from("manual")]);
}

// ---------------------------------------------------------------------------------------- Upserts

fn upsert(fields: &[&str]) -> Opts {
    let fields = fields.iter().map(|f| Atom::new(f)).collect();
    Opts::new()
        .upsert(true)
        .upsert_identity("unique_title")
        .upsert_fields(UpsertFields::Fields(fields))
}

#[test]
fn upserts_update_the_given_fields() {
    let first = post(map! { title: "foo", contents: "bar", tag: "v1" });
    let input = map! { title: "foo", contents: "ignored" };
    let second = ash::create_input(Post, input, upsert(&["tag", "updated_at"])).unwrap();
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["contents"], Value::from("bar"));
    // Listed fields are written, also when their value is a default.
    assert_eq!(second["tag"], Value::from("garbage"));
    assert!(second["updated_at"] > first["updated_at"]);
    assert_eq!(stored(Post::resource()).len(), 1);
}

#[test]
fn upserts_of_changesets_without_an_action() {
    let new = |contents: Option<&str>, tag: Option<&str>| {
        let changes = map! { title: "foo", contents: contents };
        let changeset = Changeset::new(Post).change_attributes(changes);
        match tag {
            Some(tag) => changeset.change_attribute("tag", tag),
            None => changeset,
        }
    };
    let first = ash::create(new(None, Some("v1")), ()).unwrap();
    let opts = upsert(&["contents", "tag", "updated_at"]);
    let second = ash::create(new(Some("bar"), None), opts).unwrap();
    assert_eq!(second["id"], first["id"]);
    assert_eq!((&second["contents"], &second["tag"]), (&"bar".into(), &"garbage".into()));
    assert!(second["updated_at"] > first["updated_at"]);
}

#[test]
fn upserts_without_a_conflict_create() {
    let created = ash::create_input(Post, map! { title: "new" }, upsert(&["tag"])).unwrap();
    assert_eq!(created["title"], Value::from("new"));
    assert_eq!(stored(Post::resource()).len(), 1);
}

#[test]
fn upsert_conditions_skip_the_update() {
    let first = post(map! { title: "foo", contents: "bar", tag: "before" });
    let opts = || {
        upsert(&["contents", "updated_at"])
            .upsert_condition(expr!(contents != upsert_conflict(:contents)))
    };
    let input = || map! { title: "foo", contents: "bar", tag: "after" };

    let error = ash::create_input(Post, input(), opts()).unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    let skipped = ash::create_input(Post, input(), opts().return_skipped_upsert(true)).unwrap();
    assert_eq!(skipped["id"], first["id"]);
    assert_eq!(skipped["updated_at"], first["updated_at"]);
    assert!(skipped.get_metadata("upsert_skipped").is_some_and(Value::is_truthy));

    let changed = map! { title: "foo", contents: "other" };
    assert_eq!(ash::create_input(Post, changed, opts()).unwrap()["contents"], Value::from("other"));
}

#[test]
fn a_condition_given_when_running_the_action_is_applied() {
    post(map! { title: "foo", contents: "original" });
    let opts = || upsert(&["contents"]).upsert_condition(expr!(false));
    let input = || map! { title: "foo", contents: "overwritten" };
    assert!(ash::create_input(Post, input(), opts()).is_err());
    let changeset = Changeset::for_create(Post, "create", input(), ());
    assert!(ash::create(changeset, opts()).is_err());
    assert_eq!(stored_values(Post::resource(), "contents"), [Value::from("original")]);
}

#[test]
fn unknown_identities_are_errors() {
    let opts = upsert(&["tag"]).upsert_identity("nope");
    let error = ash::create_input(Post, map! { title: "foo" }, opts).unwrap_err();
    assert!(error.has_kind(ErrorKind::NoIdentityFound), "{error}");
}

// ---------------------------------------------------------------------------------- Relationships

#[test]
fn belongs_to_sets_the_foreign_key_and_the_related_record() {
    let author = ash::create_input(Author, map! { bio: "best dude" }, ()).unwrap();
    let changeset = Changeset::new(Post).change_attribute("title", "foobar").manage_relationship(
        "author",
        &author,
        append_and_remove(),
    );
    let post = ash::create(changeset, ()).unwrap();
    assert_eq!(post["author_id"], author["id"]);
    assert_eq!(post.related("author").unwrap()["id"], author["id"]);
    assert_eq!(stored_values(Post::resource(), "author_id"), [author["id"].clone()]);
}

#[test]
fn required_belongs_to_relationships() {
    assert_error(ash::create_input(RequiredAuthor, map! {}, ()), "relationship author is required");
    // The attribute is accepted, so it is what is missing.
    let error = ash::create_input(RequiredAuthorId, map! { title: "a" }, ()).unwrap_err();
    let [error] = error.errors() else { panic!("{error}") };
    assert_eq!((error.kind(), error.get_field()), (ErrorKind::Required, Some(atom!("author_id"))));

    let author = ash::create_input(Author, map! { bio: "best dude" }, ()).unwrap();
    let changeset =
        Changeset::new(RequiredAuthor).manage_relationship("author", &author, append_and_remove());
    assert!(ash::create(changeset.clone(), ()).is_ok());
    let changeset = Changeset::for_create(changeset, "create", map! {}, ());
    assert!(ash::create(changeset, ()).is_ok());
    let opts = ManageOpts {
        on_no_match: OnNoMatch::Create,
        on_lookup: OnLookup::Relate,
        on_match: OnMatch::Ignore,
        ..append_and_remove()
    };
    let changeset = Changeset::new(RequiredAuthor).manage_relationship(
        "author",
        map! { name: "author name" },
        opts,
    );
    assert!(ash::create(changeset, ()).is_ok());
    assert_eq!(stored(Author::resource()).len(), 2);
}

#[test]
fn has_one_and_has_many_set_the_foreign_key_of_the_related_records() {
    let profile = ash::create_input(Profile, map! { bio: "best dude" }, ()).unwrap();
    let posts = vec![post(map! { title: "a" }), post(map! { title: "b" })];
    let changeset = Changeset::new(Author)
        .change_attribute("name", "fred")
        .manage_relationship("profile", &profile, append_and_remove())
        .manage_relationship("posts", posts, append_and_remove());
    let author = ash::create(changeset, ()).unwrap();
    assert_eq!(author.related("profile").unwrap()["author_id"], author["id"]);
    let titles: Vec<Value> =
        author.related_list("posts").iter().map(|post| post["title"].clone()).collect();
    assert_eq!(titles, [Value::from("a"), Value::from("b")]);
    let expected = vec![author["id"].clone(); 2];
    assert_eq!(stored_values(Post::resource(), "author_id"), expected);
    assert_eq!(stored_values(Profile::resource(), "author_id"), expected[..1]);
}

#[test]
fn many_to_many_creates_join_records() {
    let (first, second) = (post(map! { title: "a" }), post(map! { title: "b" }));
    let changeset = Changeset::for_create(Post, "create", map! { title: "c" }, ())
        .manage_relationship(
            "related_posts",
            vec![first.clone(), second.clone()],
            append_and_remove(),
        );
    let created = ash::create(changeset, ()).unwrap();
    let related = created.related_list("related_posts");
    assert_eq!(related.len(), 2);
    let get = |record: &Record| ash::get(Post, record.value("id"), ()).unwrap();
    ash::assert_stripped_eq!(related, vec![get(&first), get(&second)]);
    assert_eq!(
        stored_values(PostLink::resource(), "source_post_id"),
        vec![created["id"].clone(); 2]
    );
}

// ----------------------------------------------------------------------------------------- Results

fn titles(records: &[Record]) -> Vec<String> {
    records.iter().map(|record| record["title"].to_string()).collect()
}

#[test]
fn relationships_can_be_loaded_on_the_result() {
    let related = || list![post(map! { title: "b" }), post(map! { title: "a" })];
    let run =
        |resource: Resource, name: &str, page: Option<PageOpts>, on_changeset: bool| {
            let mut query = Query::new(Post).sort("title").select(&["title"]);
            query.page = page;
            let load = (name, query);
            let input = if resource == Post::resource() {
                map! { title: "c" }
            } else {
                map! {}
            };
            let changeset = Changeset::for_create(resource, "create", input, ())
                .manage_relationship(name, related(), append_and_remove());
            let created = if on_changeset {
                ash::create(changeset.load(load), ())
            } else {
                ash::create(changeset, Opts::new().load(load))
            };
            created.unwrap()[name].clone()
        };
    for (resource, name) in [(Author::resource(), "posts"), (Post::resource(), "related_posts")] {
        for on_changeset in [true, false] {
            let all = run(resource, name, None, on_changeset).into_list().unwrap();
            let all: Vec<Record> = all.into_iter().filter_map(Value::into_record).collect();
            assert_eq!(titles(&all), ["a", "b"]);

            let page = PageOpts::new().limit(1).count(true);
            let Value::Opaque(page) = run(resource, name, Some(page), on_changeset) else {
                panic!("{name} is not a page")
            };
            let page: &Page = page.downcast_ref().unwrap();
            assert_eq!(
                (titles(&page.results), page.count, page.more),
                (vec!["a".into()], Some(2), true)
            );
        }
    }
}

resource! {
    pub Guarded, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :guarded_creates }
    actions { default_accept :*  defaults [:read, :create]  create :checked_afterwards }
    policies {
        policy action(:create) { authorize_if actor_attribute_equals(:admin, true) }
        policy action(:checked_afterwards) { authorize_if expr(name == ^actor(:name)) }
        policy action_type(:read) { authorize_if always() }
    }
    field_policies {
        field_policy :secret { authorize_if actor_attribute_equals(:admin, true) }
        field_policy :* { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :secret, :string, public?: true
    }
}

#[test]
fn creates_are_authorized() {
    let run = |action: &str, actor: Map| {
        let input = map! { name: "fred", secret: "s3cret" };
        let opts = Opts::new().actor(actor).authorize(true);
        ash::create(Changeset::for_create(Guarded, action, input, opts), ())
    };
    let error = run("create", map! { admin: false }).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);
    // Policies about the new record are checked before the transaction is committed.
    let error = run("checked_afterwards", map! { name: "george" }).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);
    assert!(stored(Guarded::resource()).is_empty());

    let created = run("create", map! { admin: true }).unwrap();
    assert_eq!(created["secret"], Value::from("s3cret"));
    let created = run("checked_afterwards", map! { name: "fred" }).unwrap();
    assert_eq!(created["name"], Value::from("fred"));
    assert!(created["secret"].is_forbidden_field());
}

#[test]
fn creates_can_time_out() {
    let changeset = Changeset::for_create(Post, "slow", map! { title: "a" }, ());
    let result = ash::create(changeset.clone(), Opts::new().timeout(20));
    let error = assert_error(result, "Post.slow timed out after 20ms");
    assert!(error.has_kind(ErrorKind::Timeout));
    assert!(ash::create(changeset, Opts::new().timeout(5000)).is_ok());
}
