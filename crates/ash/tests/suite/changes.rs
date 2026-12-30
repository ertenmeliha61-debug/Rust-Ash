//! The built in changes and preparations.

use ash::changeset::Phase;
use ash::prelude::*;
use ash::resource::ActionType;
use ash::resource::change::builtins;
use ash::types::Atomic;
use std::cell::RefCell;

domain! {
    pub TestDomain, name: "ChangesTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

thread_local! {
    /// What the actions of a test did, in this thread.
    static LOG: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
fn log(entry: impl Into<String>) {
    LOG.with_borrow_mut(|log| log.push(entry.into()));
}
fn logged() -> Vec<String> {
    LOG.take()
}
fn create(resource: impl ResourceModule, action: &str, params: impl Into<Map>) -> Record {
    ash::create(Changeset::for_create(resource, action, params, ()), ()).unwrap()
}
fn all(resource: impl ResourceModule) -> Vec<Record> {
    ash::read(Resource::from(resource_ref(resource)), ()).unwrap().into_records()
}
fn resource_ref<R: ResourceModule>(_: R) -> ash::ResourceRef {
    ash::ResourceRef::of::<R>()
}
fn fully_atomic(resource: Resource, action: &str) -> Atomic<Changeset> {
    let action = resource.action(action).unwrap();
    Changeset::fully_atomic(resource, action, (), ()).unwrap()
}

mod attributes {
    use super::*;

    resource! {
        pub Post, name: "ChangesTest.Post", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :nickname, :string, public?: true
            attribute :count, :integer, default: 0, public?: true
            attribute :version, :integer, allow_nil?: false, default: 1
            attribute :at, :utc_datetime_usec, public?: true
        }
        actions {
            default_accept [:name, :nickname, :count]
            defaults [:read, create: :*]
            create :named { change set_new_attribute(:name, "default_name") }
            create :from_argument {
                argument :other, :string
                change set_attribute(:name, ^arg(:other))
                change set_attribute(:nickname, ^arg(:other), set_when_nil?: false)
                change set_attribute(:at, Value::now)
            }
            create :prevented { change prevent_change(:name) }
            create :shouting { change update_change(:name, |name| name.to_string().to_uppercase()) }
            update :increment { change increment(:count) }
            update :increment_up_to {
                change increment(:count, amount: 2, overflow_limit: 5)
            }
            update :increment_in_memory { require_atomic? false  change increment(:count, amount: 2, overflow_limit: 5)
                change |changeset, _context| changeset }
            update :lock { change optimistic_lock(:version) }
            update :lock_in_memory {
                require_atomic? false
                change optimistic_lock(:version)
                change |changeset, _context| changeset
            }
            update :expression { change atomic_update(:count, expr(count * 10)) }
            update :twice {
                change atomic_update(:count, expr(count + 1))
                change atomic_update(:count, expr(^atomic_ref(:count) * 2))
            }
            create :computed { change atomic_set(:count, expr(1 + 2)) }
            update :get_and_lock_for_update {
                change get_and_lock_for_update()
                change atomic_update(:count, expr(count + 1))
            }
            update :get_and_lock_for_update_skip_atomic {
                change get_and_lock_for_update(skip_atomic?: true)
                change atomic_update(:count, expr(count + 1))
            }
            update :get_and_lock {
                change get_and_lock(:for_update)
                change atomic_update(:count, expr(count + 1))
            }
            update :get_and_lock_skip_atomic {
                change get_and_lock(:for_update, skip_atomic?: true)
                change atomic_update(:count, expr(count + 1))
            }
        }
    }
    fn update(record: &Record, action: &str, params: impl Into<Map>) -> Result<Record> {
        ash::update(Changeset::for_update(record, action, params, ()), ())
    }

    #[test]
    fn setting() {
        assert_eq!(create(Post, "named", ())["name"], Value::str("default_name"));
        let post = create(Post, "named", map! { name: "specific_name" });
        assert_eq!(post["name"], Value::str("specific_name"));

        let post = create(Post, "from_argument", map! { other: "x" });
        assert_eq!((&post["name"], &post["nickname"]), (&Value::str("x"), &Value::str("x")));
        assert!(matches!(post["at"], Value::DateTime(_)));
        let post = create(Post, "from_argument", map! { name: "a", nickname: "b" });
        assert_eq!((&post["name"], &post["nickname"]), (&Value::Nil, &Value::str("b")));
    }

    #[test]
    fn changing_changes() {
        assert!(create(Post, "prevented", map! { name: "x" })["name"].is_nil());
        assert_eq!(create(Post, "shouting", map! { name: "x" })["name"], Value::str("X"));
        assert!(create(Post, "shouting", ())["name"].is_nil());
    }

    #[test]
    fn incrementing() {
        let post = create(Post, "create", ());
        let post = update(&post, "increment", ()).unwrap();
        assert_eq!(post["count"], Value::from(1));
        for action in ["increment_up_to", "increment_in_memory"] {
            let post = create(Post, "create", map! { count: 1 });
            let post = update(&post, action, ()).unwrap();
            assert_eq!(post["count"], Value::from(3), "{action}");
            let post = update(&post, action, ()).unwrap();
            assert_eq!(post["count"], Value::from(5), "{action}");
            let post = update(&post, action, ()).unwrap();
            assert_eq!(post["count"], Value::from(2), "{action}");
        }
    }

    #[test]
    fn expressions() {
        let post = create(Post, "computed", ());
        assert_eq!(post["count"], Value::from(3));
        let post = update(&post, "expression", ()).unwrap();
        assert_eq!(post["count"], Value::from(30));
        let post = update(&post, "twice", ()).unwrap();
        assert_eq!(post["count"], Value::from(62));
    }

    #[test]
    fn stale_records() {
        for action in ["lock", "lock_in_memory"] {
            let post = create(Post, "create", map! { name: "Hello World!" });
            let updated = update(&post, action, map! { name: "Goodbye World!" }).unwrap();
            assert_eq!(updated["version"], Value::from(2), "{action}");
            let error = update(&post, action, map! { name: "Goodbye World!" }).unwrap_err();
            assert!(error.has_kind(ErrorKind::StaleRecord), "{action}: {error}");
            update(&updated, action, map! { name: "again" }).unwrap();
        }
    }

    #[test]
    fn locks_are_not_atomic() {
        for action in ["get_and_lock_for_update", "get_and_lock"] {
            let Atomic::NotAtomic(reason) = fully_atomic(Post::resource(), action) else {
                panic!("{action}")
            };
            assert!(reason.contains("Cannot lock during an atomic update"), "{reason}");
            let action = format!("{action}_skip_atomic");
            let Atomic::Atomic(changeset) = fully_atomic(Post::resource(), &action) else {
                panic!("{action}")
            };
            assert!(changeset.before_action.is_empty());
        }
    }

    #[test]
    fn wrong_options_are_found_when_the_resource_is_built() {
        for (change, message) in [
            (
                builtins::set_attribute("name", 1, kw! { "nope?": true }),
                "unknown options [:nope?], valid options are: [:set_when_nil?, :new?]",
            ),
            (
                builtins::increment("count", kw! { by: 1 }),
                "unknown options [:by], valid options are: [:amount, :overflow_limit]",
            ),
            (
                builtins::relate_actor("author", kw! { "allow_nil?": 1 }),
                "invalid value for :allow_nil? option: expected boolean, got: 1",
            ),
        ] {
            let error = change.init().unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
    }
}

mod settings {
    use super::*;

    resource! {
        pub Post, name: "ChangesTest.SettingsPost", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :text, :string, public?: true
            attribute :second_text, :string, public?: true
        }
        calculations {
            calculate :full_text, :string, expr(text <> second_text) { public? true }
        }
        actions {
            default_accept :*
            defaults [:read, :destroy, update: :*]
            create :create { change load(:full_text) }
            create :selecting { change select([:text]) }
            create :ensuring { change ensure_selected(:text) }
            create :with_context {
                argument :key, :string
                change set_context(%{key: ^arg(:key), who: ^actor(:name)})
                change debug_log("debugging")
            }
            update :only_foo { change filter(expr(text == "foo")) }
        }
    }

    #[test]
    fn loading_and_selecting() {
        let params = map! { text: "foo", second_text: "bar" };
        let post = create(Post, "create", params.clone());
        assert_eq!(post["full_text"], Value::str("foobar"));
        let post = create(Post, "selecting", params.clone());
        assert_eq!(post["text"], Value::str("foo"));
        assert!(post["second_text"].is_not_loaded());
        let post = create(Post, "ensuring", params);
        assert_eq!(post["second_text"], Value::str("bar"));
    }

    #[test]
    fn contexts_can_have_templates() {
        let opts = opts! { actor: map! { name: "fred" } };
        let changeset = Changeset::for_create(Post, "with_context", map! { key: "value" }, opts);
        assert!(changeset.valid, "{:?}", changeset.errors);
        assert_eq!(changeset.context.get_atom("key"), Some(&Value::str("value")));
        assert_eq!(changeset.context.get_atom("who"), Some(&Value::str("fred")));
    }

    #[test]
    fn filters_have_to_match() {
        let update = |text: &str| {
            let post = create(Post, "create", map! { text: text });
            let params = map! { second_text: "x" };
            ash::update(Changeset::for_update(&post, "only_foo", params, ()), ())
        };
        assert_eq!(update("foo").unwrap()["second_text"], Value::str("x"));
        assert!(update("bar").unwrap_err().has_kind(ErrorKind::StaleRecord));
    }
}

mod hooks {
    use super::*;

    fn note(name: &str, phase: Phase) {
        log(format!("{name}: {phase:?}"));
    }
    resource! {
        pub TimeMachine, name: "ChangesTest.TimeMachine", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
        actions {
            default_accept :*
            defaults [:destroy, update: :*]
            create :create {
                change before_action(|changeset, _context| {
                    note("before_action", changeset.phase);
                    changeset
                })
                change before_action(|changeset, _context| {
                    note("prepended", changeset.phase);
                    changeset
                }, prepend?: true)
                change before_transaction(|changeset, _context| {
                    note("before_transaction", changeset.phase);
                    Ok(changeset)
                })
                change after_action(|changeset, record, context| {
                    note("after_action", changeset.phase);
                    Ok(record.with("name", context.actor()))
                })
                change after_transaction(|changeset, result, _context| {
                    note("after_transaction", changeset.phase);
                    result
                })
            }
            create :refused {
                change before_transaction(|_changeset, _context| Err("refused".into()))
                change after_transaction(|_changeset, result, _context| {
                    log(format!("after_transaction: {}", result.is_err()));
                    result
                })
            }
            read :read {
                primary? true
                prepare before_action(|query, _context| {
                    log(format!("before read: {:?}", query.phase));
                    query
                })
                prepare before_action(|query, _context| {
                    log(format!("then: {:?}", query.phase));
                    query
                })
                prepare after_action(|query, records, context| {
                    log(format!("read {} as {}: {:?}", records.len(), context.actor(), query.phase));
                    Ok(records)
                })
                prepare after_action(|query, records, _context| {
                    log(format!("then: {:?}", query.phase));
                    Ok(records)
                })
                prepare build(sort: [name: :asc], limit: 1)
            }
            action :travel, :string {
                argument :to, :string
                prepare set_context(%{to: ^arg(:to)})
                prepare before_action(|input, _context| { log("before travel"); input })
                prepare after_action(|_input, result, _context| {
                    Ok(Value::from(format!("{result}!")))
                })
                run |input, _context| Ok(input.context.get_atom("to").cloned().unwrap_or_default())
            }
        }
    }

    #[test]
    fn run_in_their_phase() {
        let changeset = Changeset::for_create(TimeMachine, "create", (), opts! { actor: "fred" });
        assert!(logged().is_empty());
        let record = ash::create(changeset, ()).unwrap();
        assert_eq!(record["name"], Value::str("fred"));
        assert_eq!(
            logged(),
            [
                "before_transaction: BeforeTransaction",
                "prepended: BeforeAction",
                "before_action: BeforeAction",
                "after_action: AfterAction",
                "after_transaction: AfterTransaction",
            ]
        );
    }

    #[test]
    fn errors_before_the_transaction() {
        let changeset = Changeset::for_create(TimeMachine, "refused", map! { name: "x" }, ());
        let error = ash::create(changeset, ()).unwrap_err();
        assert!(error.to_string().contains("refused"), "{error}");
        assert_eq!(logged(), ["after_transaction: true"]);

        let opts = opts! { return_errors: true };
        let result =
            ash::bulk_create([map! { name: "x" }], TimeMachine::resource(), "refused", opts);
        assert_eq!(result.status, ash::BulkStatus::Error);
        let errors = result.errors.unwrap();
        assert!(errors[0].to_string().contains("refused"), "{errors:?}");
    }

    #[test]
    fn of_reads() {
        for name in ["b", "a"] {
            ash::create(
                Changeset::for_create(TimeMachine, "create", (), opts! { actor: name }),
                (),
            )
            .unwrap();
        }
        logged();
        let records = ash::read(TimeMachine, opts! { actor: "fred" }).unwrap().into_records();
        assert_eq!(records.len(), 1);
        // The last `after_action` hook of a read is the first to run, unless the config says otherwise
        assert_eq!(
            logged(),
            [
                "before read: BeforeAction",
                "then: BeforeAction",
                "then: AfterAction",
                "read 1 as fred: AfterAction",
            ]
        );
    }

    #[test]
    fn of_generic_actions() {
        let input =
            ActionInput::for_action(TimeMachine::resource(), "travel", map! { to: "1955" }, ());
        assert_eq!(ash::run_action(input, ()).unwrap(), Value::str("1955!"));
        assert_eq!(logged(), ["before travel"]);
    }
}

mod relating_the_actor {
    use super::*;

    resource! {
        pub Account, name: "ChangesTest.Account", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { defaults [:read, create: :*] }
    }
    resource! {
        pub Author, name: "ChangesTest.Author", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            create :create_with_account {
                argument :account, :map
                change manage_relationship(:account, type: :append_and_remove)
            }
        }
        relationships { belongs_to :account, Account { public? true } }
    }
    resource! {
        pub Post, name: "ChangesTest.ActorPost", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :text, :string, public?: true
        }
        relationships {
            belongs_to :author, Author { public? true  allow_nil? true }
            belongs_to :account, Account { public? true  allow_nil? true }
            has_many :authors, Author { no_attributes? true }
        }
        actions {
            default_accept :*
            defaults [:read]
            create :with_actor { change relate_actor(:author) }
            create :with_field { change relate_actor(:account, field: :account) }
            create :possibly_without_actor { change relate_actor(:author, allow_nil?: true) }
            create :with_scalar_field { change relate_actor(:author, field: :author_id) }
            create :wrong { change relate_actor(:authors) }
        }
    }
    resource! {
        pub AuthoredPost, name: "ChangesTest.AuthoredPost", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :text, :string, public?: true
        }
        relationships { belongs_to :author, Author { public? true  allow_nil? false } }
        actions {
            default_accept :*
            defaults [:read]
            create :with_actor { change relate_actor(:author) }
        }
    }
    fn create_as(action: &str, actor: impl Into<Value>) -> Result<Record> {
        let opts = opts! { actor: actor };
        ash::create(Changeset::for_create(Post, action, map! { text: "foo" }, opts), ())
    }

    #[test]
    fn as_a_whole() {
        let author = create(Author, "create", ());
        let post = create_as("with_actor", &author).unwrap();
        assert_eq!(post["author_id"], author["id"]);
        assert_eq!(post.related("author").unwrap()["id"], author["id"]);
        let error = create_as("with_actor", Value::Nil).unwrap_err();
        assert_eq!(error.errors().len(), 1);
        assert!(error.has_kind(ErrorKind::InvalidRelationship));
    }

    #[test]
    fn by_a_field() {
        let account = create(Account, "create", ());
        let author = create(Author, "create_with_account", map! { account: &account });
        let post = create_as("with_field", &author).unwrap();
        assert_eq!(post["account_id"], account["id"]);

        // A plain value is the foreign key itself
        let actor = Value::map(map! { author_id: author.value("id") });
        let post = create_as("with_scalar_field", actor).unwrap();
        assert_eq!(post["author_id"], author["id"]);

        let author = ash::load(create(Author, "create", ()), "account", ()).unwrap();
        assert_eq!(create_as("with_field", &author).unwrap_err().errors().len(), 1);
    }

    #[test]
    fn optionally() {
        let author = create(Author, "create", ());
        let post = create_as("possibly_without_actor", &author).unwrap();
        assert_eq!(post["author_id"], author["id"]);
        let post = create_as("possibly_without_actor", Value::Nil).unwrap();
        assert!(post["author_id"].is_nil());
    }

    #[test]
    fn only_with_a_single_related_record() {
        let author = create(Author, "create", ());
        let error = create_as("wrong", &author).unwrap_err().to_string();
        assert!(
            error.contains("Cannot use `relate_actor` change with relationship of type :has_many"),
            "{error}"
        );
    }

    #[test]
    fn in_bulk() {
        let author = create(Author, "create", ());
        // The relationship can be required
        for resource in [Post::resource(), AuthoredPost::resource()] {
            let opts = opts! { actor: &author, return_errors: true, return_records: true };
            let result = ash::bulk_create([map! { text: "a" }], resource, "with_actor", opts);
            assert!(result.is_success(), "{:?}", result.errors);
            assert_eq!(result.records.unwrap()[0]["author_id"], author["id"]);
        }
    }
}

mod cascades {
    use super::*;
    use ash::notifier::{Notification, Notifier};

    struct Log;
    impl Notifier for Log {
        fn notify(&self, notification: &Notification) {
            let action = notification.action.as_ref().unwrap().name;
            log(format!("notified of {action}"));
        }
    }

    resource! {
        pub Author, name: "ChangesTest.CascadeAuthor", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            destroy :destroy {
                primary? true
                change cascade_destroy(:posts, return_notifications?: true)
            }
            destroy :with_atomic_upgrade {
                change cascade_destroy(:posts, action: :with_atomic_upgrade, return_notifications?: true)
            }
            destroy :posts_before {
                require_atomic? false
                change cascade_destroy(:posts, after_action?: false)
            }
            destroy :tags_with_read_action {
                require_atomic? false
                change cascade_destroy(:tags, read_action: :custom_read, after_action?: false)
            }
            update :update {
                primary? true
                require_atomic? false
                skip_unknown_inputs [:content]
                change cascade_update(:posts, copy_inputs: [:name, :content], return_notifications?: true)
            }
            update :update_with_atomic_upgrade {
                require_atomic? false
                skip_unknown_inputs [:content]
                change cascade_update(:posts, action: :update_with_atomic_upgrade,
                    copy_inputs: [:name, :content], return_notifications?: true)
            }
            update :tags {
                require_atomic? false
                change cascade_update(:tags, read_action: :custom_read, copy_inputs: [:name])
            }
            update :wrong_relationship { change cascade_update(:postssss, copy_inputs: [:name]) }
            update :wrong_action { change cascade_update(:posts, action: :destroy) }
        }
        relationships {
            has_many :posts, Post { destination_attribute :author_id  public? true }
            many_to_many :tags, Tag {
                through AuthorTag
                source_attribute_on_join_resource :author_id
                destination_attribute_on_join_resource :tag_id
                public? true
            }
        }
    }
    resource! {
        pub Post, name: "ChangesTest.CascadePost", domain: TestDomain, data_layer: Ets,
            notifiers: [Log];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :locked, :boolean, default: false, public?: true
        }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            read :custom_read {
                pagination keyset?: true, required?: false
                prepare |query, _context| { log("custom read"); query }
            }
            destroy :destroy {
                primary? true
                require_atomic? false
                validate attribute_equals(:locked, false), message: "is locked"
                change before_action(|changeset, _context| { log("destroying"); changeset })
            }
            destroy :with_atomic_upgrade {
                atomic_upgrade_with :custom_read
                require_atomic? false
                change before_action(|changeset, _context| { log("destroying"); changeset })
            }
            update :update {
                primary? true
                require_atomic? false
                skip_unknown_inputs [:content]
                validate compare(:name, is_not_equal: "invalid"), message: "name cannot be invalid"
            }
            update :update_with_atomic_upgrade {
                atomic_upgrade_with :custom_read
                require_atomic? false
                skip_unknown_inputs [:content]
            }
        }
        relationships {
            belongs_to :author, Author { public? true  attribute_writable? true }
        }
    }
    resource! {
        pub Tag, name: "ChangesTest.CascadeTag", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*]
            read :custom_read { prepare |query, _context| { log("custom read"); query } }
            update :update {
                primary? true
                validate compare(:name, is_not_equal: "invalid"), message: "name cannot be invalid"
            }
        }
    }
    resource! {
        pub AuthorTag, name: "ChangesTest.CascadeAuthorTag", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { default_accept :*  defaults [:read, create: :*] }
        relationships {
            belongs_to :author, Author { public? true  attribute_writable? true }
            belongs_to :tag, Tag { public? true  attribute_writable? true }
        }
    }

    fn author_with_posts(count: usize) -> Record {
        let author = create(Author, "create", ());
        for _ in 0..count {
            create(Post, "create", map! { author_id: author.value("id") });
        }
        logged();
        author
    }
    fn author_with_tags(count: usize) -> Record {
        let author = create(Author, "create", ());
        for _ in 0..count {
            let tag = create(Tag, "create", ());
            let ids = map! { author_id: author.value("id"), tag_id: tag.value("id") };
            create(AuthorTag, "create", ids);
        }
        author
    }
    fn destroy(record: &Record, action: &str) -> Result<()> {
        ash::destroy(Changeset::for_destroy(record, action, (), ()), ()).map(|_| ())
    }
    fn update(record: &Record, action: &str, params: impl Into<Map>) -> Result<Record> {
        ash::update(Changeset::for_update(record, action, params, ()), ())
    }
    fn count(entry: &str) -> usize {
        LOG.with_borrow(|log| log.iter().filter(|e| *e == entry).count())
    }

    #[test]
    fn destroying() {
        // Notifications have to be asked for.
        for (action, notifications) in [("destroy", 3), ("posts_before", 0)] {
            let author = author_with_posts(3);
            destroy(&author, action).unwrap();
            assert_eq!(count("destroying"), 3);
            assert_eq!(count("notified of destroy"), notifications);
            assert!(all(Post).is_empty() && all(Author).is_empty());
        }
        // Nothing related
        destroy(&author_with_posts(0), "destroy").unwrap();
        assert!(all(Author).is_empty());
    }

    #[test]
    fn errors_of_related_records() {
        let author = author_with_posts(0);
        create(Post, "create", map! { author_id: author.value("id"), locked: true });
        let error = destroy(&author, "posts_before").unwrap_err();
        assert!(error.to_string().contains("is locked"), "{error}");
        assert_eq!(all(Author).len(), 1);
        let error = destroy(&author, "destroy").unwrap_err();
        assert!(error.to_string().contains("is locked"), "{error}");
    }

    #[test]
    fn destroying_in_bulk() {
        let author = author_with_posts(3);
        let opts = opts! { return_errors: true };
        let result = ash::bulk_destroy(vec![author], "destroy", (), opts.clone());
        assert!(result.is_success(), "{:?}", result.errors);
        assert!(all(Post).is_empty() && all(Author).is_empty());

        let author = author_with_posts(0);
        create(Post, "create", map! { author_id: author.value("id"), locked: true });
        let result = ash::bulk_destroy(vec![author], "destroy", (), opts);
        assert_eq!(result.status, ash::BulkStatus::Error);
        assert!(result.errors.unwrap()[0].to_string().contains("is locked"));
    }

    #[test]
    fn read_actions() {
        let author = author_with_posts(3);
        destroy(&author, "with_atomic_upgrade").unwrap();
        assert!(count("custom read") > 0);
        assert_eq!(count("destroying"), 3);
        let author = author_with_posts(2);
        let input = map! { name: "Ash", content: "Is great!" };
        update(&author, "update_with_atomic_upgrade", input).unwrap();
        assert!(count("custom read") > 0);
        assert!(all(Post).iter().all(|post| post["name"] == Value::str("Ash")));

        // Many to many relationships are loaded
        let author = author_with_tags(2);
        logged();
        destroy(&author, "tags_with_read_action").unwrap();
        assert!(count("custom read") > 0);
        assert!(all(Tag).is_empty());
    }

    #[test]
    fn updating() {
        let author = author_with_posts(3);
        let params = map! { name: "Ash", content: "Is great!" };
        let author = update(&author, "update", params).unwrap();
        assert_eq!(author["name"], Value::str("Ash"));
        assert!(all(Post).iter().all(|post| post["name"] == Value::str("Ash")));
        assert_eq!(count("notified of update"), 3);
        let error = update(&author, "update", map! { name: "invalid" }).unwrap_err();
        assert!(error.to_string().contains("name cannot be invalid"), "{error}");

        // Nothing related
        let author = author_with_posts(0);
        let author = update(&author, "update", map! { name: "Ash" }).unwrap();
        assert_eq!(author["name"], Value::str("Ash"));

        let author = author_with_tags(2);
        update(&author, "tags", map! { name: "Ash" }).unwrap();
        assert!(count("custom read") > 0);
        assert!(all(Tag).iter().all(|tag| tag["name"] == Value::str("Ash")));
        let error = update(&author, "tags", map! { name: "invalid" }).unwrap_err();
        assert!(error.to_string().contains("name cannot be invalid"), "{error}");
    }

    #[test]
    fn mistakes() {
        let author = author_with_posts(1);
        let error = update(&author, "wrong_relationship", ()).unwrap_err();
        assert!(error.to_string().contains("Relationship doesn't exist."), "{error}");
        let error = update(&author, "wrong_action", ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::NoSuchAction), "{error}");
    }
}

mod cascades_with_parent_filters {
    use super::*;

    resource! {
        pub Task, name: "ChangesTest.Task", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            defaults [:read, :destroy, create: [:id, :org_id, :project_id, :reviewer_id]]
            update :archive { require_atomic? false  change set_attribute(:archived?, true) }
        }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :org_id, :integer, allow_nil?: false, public?: true
            attribute :project_id, :integer, public?: true
            attribute :reviewer_id, :integer, public?: true
            attribute :archived?, :boolean, default: false, public?: true
        }
    }
    resource! {
        pub Project, name: "ChangesTest.Project", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            defaults [:read, create: [:id, :org_id, :reviewer_id]]
            destroy :destroy {
                primary? true
                change cascade_destroy(:tasks, action: :destroy)
            }
            destroy :destroy_reviewed { change cascade_destroy(:reviewed_tasks, action: :destroy) }
            destroy :destroy_latest { change cascade_destroy(:latest_tasks, action: :destroy) }
            update :archive {
                require_atomic? false
                change cascade_update(:tasks, action: :archive)
            }
        }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :org_id, :integer, allow_nil?: false, public?: true
            attribute :reviewer_id, :integer, public?: true
        }
        relationships {
            has_many :tasks, Task {
                destination_attribute :project_id
                filter expr(org_id == parent(org_id))
                public? true
            }
            has_many :reviewed_tasks, Task {
                destination_attribute :project_id
                filter expr(reviewer_id == parent(reviewer.id))
                public? true
            }
            has_many :latest_tasks, Task {
                destination_attribute :project_id
                filter expr(org_id == parent(org_id))
                sort id: :desc
                limit 1
                public? true
            }
            belongs_to :reviewer, Task {
                allow_nil? true
                attribute_type :integer
                define_attribute? false
                source_attribute :reviewer_id
                public? true
            }
        }
    }

    fn setup() -> [Record; 2] {
        let projects = [(1, 10), (2, 20)]
            .map(|(id, org_id)| create(Project, "create", map! { id: id, org_id: org_id }));
        for (id, org_id, project_id) in [(1, 10, 1), (2, 20, 1), (3, 20, 2)] {
            let task = map! { id: id, org_id: org_id, project_id: project_id };
            create(Task, "create", task);
        }
        projects
    }
    fn task_ids() -> Vec<i64> {
        let mut ids: Vec<i64> = all(Task).iter().map(|task| task.get_as("id").unwrap()).collect();
        ids.sort();
        ids
    }
    fn destroy(record: &Record, action: &str) -> Result<()> {
        ash::destroy(Changeset::for_destroy(record, action, (), ()), ()).map(|_| ())
    }

    #[test]
    fn only_related_records_are_destroyed() {
        let [project, _] = setup();
        destroy(&project, "destroy").unwrap();
        assert_eq!(task_ids(), [2, 3]);
    }

    #[test]
    fn each_record_has_its_own_parent_in_bulk() {
        let projects = setup().to_vec();
        let opts = opts! {
            strategy: &[ash::resource::BulkStrategy::Stream],
            return_errors: true,
        };
        let result = ash::bulk_destroy(projects, "destroy", (), opts);
        assert!(result.is_success(), "{:?}", result.errors);
        assert_eq!(task_ids(), [2]);
    }

    #[test]
    fn parents_that_can_not_be_resolved() {
        let [project, _] = setup();
        let error = destroy(&project, "destroy_reviewed").unwrap_err();
        assert!(error.to_string().contains("parent"), "{error}");
    }

    #[test]
    fn limits_apply_to_a_single_source_record() {
        let [project, _] = setup();
        create(Task, "create", map! { id: 4, org_id: 10, project_id: 1 });
        destroy(&project, "destroy_latest").unwrap();
        assert_eq!(task_ids(), [1, 2, 3]);
    }

    #[test]
    fn limits_do_not_apply_to_several_source_records() {
        setup();
        create(Task, "create", map! { id: 4, org_id: 10, project_id: 1 });
        let opts = opts! {
            strategy: &[ash::resource::BulkStrategy::Atomic],
            return_errors: true,
        };
        let result = ash::bulk_destroy(Project::resource(), "destroy_latest", (), opts);
        assert_eq!(result.status, ash::BulkStatus::Error);
        let error = result.errors.unwrap()[0].to_string();
        assert!(error.contains("limit"), "{error}");
        assert_eq!(task_ids(), [1, 2, 3, 4]);
    }

    #[test]
    fn only_related_records_are_updated() {
        let [project, _] = setup();
        ash::update(Changeset::for_update(&project, "archive", (), ()), ()).unwrap();
        let archived: Vec<Value> = all(Task)
            .iter()
            .filter(|task| task["archived?"].is_truthy())
            .map(|task| task.value("id"))
            .collect();
        assert_eq!(archived, [Value::from(1)]);
    }
}

mod cascades_through_several_levels {
    use super::*;

    resource! {
        pub Writer, name: "ChangesTest.Writer", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            update :update {
                primary? true
                require_atomic? false
                skip_unknown_inputs [:content]
                change cascade_update(:books, copy_inputs: [:name, :content],
                    return_notifications?: true)
            }
            update :without_notifications {
                change cascade_update(:books, return_notifications?: true,
                    action: :without_notifications)
            }
            update :validated {
                require_atomic? false
                change cascade_update(:books, action: :validated, copy_inputs: [:name])
            }
            destroy :destroy {
                primary? true
                change cascade_destroy(:books, action: :destroy, return_notifications?: true)
            }
        }
        relationships { has_many :books, Book { destination_attribute :writer_id } }
        code_interface { define :destroy }
    }
    resource! {
        pub Book, name: "ChangesTest.Book", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*]
            update :update {
                primary? true
                require_atomic? false
                skip_unknown_inputs [:content]
                change cascade_update(:chapters, copy_inputs: [:name])
                change cascade_update(:summary, copy_inputs: [:name, :content])
            }
            update :without_notifications {}
            update :validated {
                require_atomic? false
                validate compare(:name, is_not_equal: "invalid"), message: "name cannot be invalid"
            }
        }
        relationships {
            belongs_to :writer, Writer, public?: true
            has_many :chapters, Chapter { destination_attribute :book_id }
            has_one :summary, Summary { destination_attribute :book_id }
        }
    }
    resource! {
        pub Chapter, name: "ChangesTest.Chapter", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        actions { default_accept :*  defaults [:read, create: :*, update: :*] }
        relationships { belongs_to :book, Book, public?: true }
    }
    resource! {
        pub Summary, name: "ChangesTest.Summary", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :content, :string, public?: true
        }
        actions { default_accept :*  defaults [:read, create: :*, update: :*] }
        relationships { belongs_to :book, Book, public?: true }
    }

    fn writer(books: usize) -> (Record, Vec<Record>) {
        let writer = create(Writer, "create", ());
        let book = |_| create(Book, "create", map! { writer_id: writer.value("id") });
        let books = (0..books).map(book).collect();
        (writer, books)
    }
    fn names(resource: impl ResourceModule) -> Vec<Value> {
        all(resource).iter().map(|record| record.value("name")).collect()
    }

    #[test]
    fn inputs_are_passed_on() {
        let (writer, books) = writer(2);
        for _ in 0..2 {
            create(Chapter, "create", map! { book_id: books[0].value("id") });
        }
        create(Summary, "create", map! { book_id: books[0].value("id") });
        let input = map! { name: "Ash", content: "Is great!" };
        ash::update_input(&writer, input, ()).unwrap();
        let name = Value::str("Ash");
        assert_eq!(names(Writer), vec![name.clone(); 1]);
        assert_eq!(names(Book), vec![name.clone(); 2]);
        assert_eq!(names(Chapter), vec![name.clone(); 2]);
        assert_eq!(names(Summary), vec![name; 1]);
        assert_eq!(all(Summary)[0]["content"], Value::str("Is great!"));
    }

    #[test]
    fn notifications_that_do_not_exist_can_be_asked_for() {
        let (writer, _) = writer(3);
        let input = map! { name: "Ash" };
        let opts = opts! { action: "without_notifications" };
        let writer = ash::update_input(&writer, input.clone(), opts).unwrap();
        let opts = opts! { return_errors: true };
        let result = ash::bulk_update(vec![writer], "without_notifications", input, opts);
        assert!(result.is_success(), "{:?}", result.errors);
        assert_eq!(names(Book), vec![Value::Nil; 3]);
        assert_eq!(names(Writer), [Value::str("Ash")]);

        ash::destroy(&all(Writer)[0], ()).unwrap();
        assert!(all(Writer).is_empty() && all(Book).is_empty());
        let (writer, _) = self::writer(3);
        let opts = opts! { return_errors: true };
        let result = ash::bulk_destroy(vec![writer], "destroy", (), opts);
        assert!(result.is_success(), "{:?}", result.errors);
        assert!(all(Writer).is_empty() && all(Book).is_empty());
    }

    #[test]
    fn errors_are_returned() {
        let (writer, _) = writer(1);
        let input = map! { name: "invalid" };
        let changeset = Changeset::for_update(&writer, "validated", input.clone(), ());
        crate::support::assert_error(ash::update(changeset, ()), "name cannot be invalid");
        let opts = opts! { return_errors: true };
        let result = ash::bulk_update(vec![writer], "validated", input, opts);
        let error = result.errors.unwrap().remove(0);
        assert!(error.to_string().contains("name cannot be invalid"), "{error}");
    }

    #[test]
    fn records_can_be_destroyed_by_their_id() {
        for books in [2, 0] {
            let (writer, _) = writer(books);
            let id = writer.value("id");
            Writer::destroy(&id, (), ()).unwrap();
            assert!(all(Writer).is_empty() && all(Book).is_empty());
        }
    }
}

mod cascades_in_time {
    use super::*;
    use ash::AsOf;
    use ash::value::Range;
    use chrono::{DateTime, Utc};

    resource! {
        pub Parent, name: "ChangesTest.TemporalParent", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        temporal { strategy :context  attribute :valid_at }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        }
        relationships {
            has_many :children, Child {
                no_attributes? true
                filter expr(parent_id == parent(id))
                temporal_keys {:valid_at, :valid_at}
            }
        }
        actions {
            defaults [:read, create: [:id]]
            destroy :destroy {
                primary? true
                change cascade_destroy(:children, after_action?: false)
            }
        }
    }
    resource! {
        pub Child, name: "ChangesTest.TemporalChild", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        temporal { strategy :context  attribute :valid_at }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :parent_id, :integer, public?: true
        }
        actions { defaults [:read, :destroy, create: [:id, :parent_id]] }
    }

    fn at(date: &str) -> DateTime<Utc> {
        format!("{date}T00:00:00Z").parse().unwrap()
    }
    /// How many records there were in the middle of each of the first months.
    fn timeline(resource: Resource) -> [usize; 4] {
        ["2026-01-15", "2026-02-15", "2026-03-15", "2026-04-15"]
            .map(|date| ash::read(resource, opts! { as_of: at(date) }).unwrap().len())
    }
    fn current(resource: Resource) -> Record {
        ash::read(resource, opts! { as_of: at("2026-03-15") }).unwrap().into_records().remove(0)
    }
    fn setup() {
        for resource in [Parent::resource(), Child::resource()] {
            ash::data_layer::ets::Ets::stop(resource).unwrap();
        }
        let opts = opts! { as_of: at("2026-01-01") };
        ash::create_input(Parent, map! { id: 1 }, opts).unwrap();
        let opts = opts! { as_of: at("2026-02-01") };
        ash::create_input(Child, map! { id: 2, parent_id: 1 }, opts).unwrap();
    }
    /// The `as_of` can be an option, or be set on the changeset afterwards.
    fn both_ways(as_of: impl Into<AsOf>, check: impl Fn(&dyn Fn())) {
        let as_of = as_of.into();
        for as_option in [true, false] {
            setup();
            check(&|| {
                let parent = current(Parent::resource());
                let changeset = if as_option {
                    let opts = opts! { as_of: as_of.clone() };
                    Changeset::for_destroy(&parent, "destroy", (), opts)
                } else {
                    Changeset::for_destroy(&parent, "destroy", (), ()).as_of(as_of.clone())
                };
                ash::destroy(changeset, ()).unwrap();
            });
        }
    }

    #[test]
    fn related_records_end_with_the_parent() {
        both_ways(at("2026-03-01"), |destroy| {
            destroy();
            assert_eq!(timeline(Parent::resource()), [1, 1, 0, 0]);
            assert_eq!(timeline(Child::resource()), [0, 1, 0, 0]);
        });
    }

    #[test]
    fn ranges_are_taken_out_of_both() {
        let range = Range::new(at("2026-03-01"), at("2026-04-01"));
        both_ways(range, |destroy| {
            destroy();
            assert_eq!(timeline(Parent::resource()), [1, 1, 0, 1]);
            assert_eq!(timeline(Child::resource()), [0, 1, 0, 1]);
        });
    }

    #[test]
    fn records_that_have_ended_by_now_are_destroyed_too() {
        both_ways(at("2026-03-01"), |destroy| {
            let opts = opts! { as_of: at("2026-04-01") };
            let child = current(Child::resource());
            ash::destroy(Changeset::for_destroy(&child, "destroy", (), opts), ()).unwrap();
            assert_eq!(timeline(Child::resource()), [0, 1, 1, 0]);
            destroy();
            assert_eq!(timeline(Parent::resource()), [1, 1, 0, 0]);
            assert_eq!(timeline(Child::resource()), [0, 1, 0, 0]);
        });
    }
}

mod relating_the_actor_of_embedded_values {
    use super::*;

    resource! {
        pub User, name: "ChangesTest.EmbeddedUser", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { defaults [:read, create: :*] }
    }
    resource! {
        pub UserAuthor, name: "ChangesTest.UserAuthor", domain: TestDomain, data_layer: :embedded;
        actions {
            defaults [:read, :destroy]
            create :create { primary? true  change relate_actor(:user) }
        }
        relationships { belongs_to :user, User { allow_nil? false  attribute_type :uuid } }
    }
    new_type! {
        pub AuthorUnion, subtype_of: :union, constraints: [
            include_source?: true,
            storage: :map_with_tag,
            types: [
                user_author: [type: UserAuthor, tag: :__type__, tag_value: "user_author"]
            ]
        ]
    }
    resource! {
        pub CommentData, name: "ChangesTest.CommentData", domain: TestDomain, data_layer: :embedded;
        actions { defaults [:read, create: [:text, :author]] }
        attributes {
            attribute :text, :string, allow_nil?: false, public?: true
            attribute :author, AuthorUnion, allow_nil?: false, public?: true
        }
    }
    new_type! {
        pub EntryData, subtype_of: :union, constraints: [
            include_source?: true,
            storage: :map_with_tag,
            types: [comment: [type: CommentData, tag: :__type__, tag_value: "comment"]]
        ]
    }
    resource! {
        pub Entry, name: "ChangesTest.Entry", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :data, EntryData, allow_nil?: false, public?: true
        }
        actions { defaults [:read, create: [:data, :journal_id]] }
        relationships { belongs_to :journal, Journal { allow_nil? false  public? true } }
    }
    resource! {
        pub Journal, name: "ChangesTest.Journal", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions {
            defaults [:read, create: []]
            update :add_entry {
                require_atomic? false
                argument :entries, {:array, :map}
                change manage_relationship(:entries, type: :create)
            }
        }
        relationships { has_many :entries, Entry { destination_attribute :journal_id } }
    }

    fn data() -> Map {
        let author = map! { __type__: "user_author" };
        map! { __type__: "comment", text: "hello", author: author }
    }
    #[track_caller]
    fn assert_related(entry: &Record, user: &Record) {
        let Value::Union(data) = &entry["data"] else { panic!("{entry:?}") };
        let comment = data.value.as_record().unwrap();
        assert_eq!(comment["text"], Value::str("hello"));
        let Value::Union(author) = &comment["author"] else { panic!("{comment:?}") };
        assert_eq!(author.type_name, "user_author");
        assert_eq!(author.value.as_record().unwrap()["user_id"], user["id"]);
    }

    #[test]
    fn directly() {
        let (user, journal) = (create(User, "create", ()), create(Journal, "create", ()));
        let input = map! { journal_id: journal.value("id"), data: data() };
        let entry = ash::create_input(Entry, input, opts! { actor: &user }).unwrap();
        assert_related(&entry, &user);
    }

    #[test]
    fn through_a_managed_relationship() {
        let (user, journal) = (create(User, "create", ()), create(Journal, "create", ()));
        let input = map! { entries: list![map! { data: data() }] };
        let changeset = Changeset::for_update(&journal, "add_entry", input, opts! { actor: &user });
        let journal = ash::update(changeset, ()).unwrap();
        let journal = ash::load(journal, "entries", ()).unwrap();
        assert_related(&journal.related_list("entries")[0], &user);
    }
}

mod updating_changes {
    use super::*;

    fn double(age: Value) -> Value {
        let age = i64::from_value(age).expect("a valid number");
        assert!((0..200).contains(&age) && age != 42, "boom");
        (age * 2).into()
    }
    use ash::FromValue;
    resource! {
        pub Aging, name: "ChangesTest.Aging", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            create :double_age {
                accept [:name, :age]
                change update_change(:age, double)
                validate numericality(:age, less_than: 200)
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true, allow_nil?: false
            attribute :age, :integer, public?: true, allow_nil?: false, constraints: [min: 0]
        }
    }

    #[test]
    fn functions_only_see_valid_values() {
        let run =
            |input: Map| ash::create(Changeset::for_create(Aging, "double_age", input, ()), ());
        for age in [Value::from(20), "20".into()] {
            assert_eq!(run(map! { name: "foo", age: age }).unwrap()["age"], Value::from(40));
        }
        // The function runs before the action, and so after the validation.
        assert_eq!(run(map! { name: "foo", age: 150 }).unwrap()["age"], Value::from(300));
        run(map! { name: "foo", age: 200 }).unwrap_err();
        run(map! { name: "foo", age: -5 }).unwrap_err();
        run(map! { name: "foo" }).unwrap_err();
        run(map! { age: 42 }).unwrap_err();
    }
}

#[test]
fn changes_apply_to_their_action_types() {
    let change = ash::resource::ChangeDef::new(builtins::prevent_change("x"));
    assert_eq!(change.on, [ActionType::Create, ActionType::Update]);
}
