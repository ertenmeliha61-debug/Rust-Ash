//! `documentation/topics/actions/create-actions.md`, `update-actions.md` and `destroy-actions.md`

use super::*;
use crate::support::{see, seen};
use ash::bulk::{BatchItem, BulkStatus};
use ash::resource::BulkStrategy::{self, *};
use ash::resource::UpsertFields;

const ALL: [BulkStrategy; 3] = [Atomic, AtomicBatches, Stream];

mod tickets {
    use super::*;

    domain! {
        pub Support;
        resources {
            resource Ticket {
                define :open_ticket, action: :open, type: :create, args: [:title]
                define :close_ticket, action: :close, type: :update, args: [:close_reason]
            }
            resource Note
        }
    }
    resource! {
        pub Ticket, domain: Support, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :status, :atom, public?: true
            attribute :close_reason, :string
            attribute :priority, :atom, public?: true
            attribute :snooze_until, :utc_datetime_usec, public?: true
            attribute :archived_at, :utc_datetime_usec
        }
        calculations { calculate :loud_title, :string, expr(title <> "!") }
        aggregates { count :notes_count, :notes }
        relationships { has_many :notes, Note }
        actions {
            // Can be added with the defaults
            defaults [:read, :destroy, update: :*]
            create :open {
                accept [:title]
                change set_attribute(:status, :open)
            }
            update :close {
                accept [:close_reason]
                change set_attribute(:status, :closed)
            }
            update :fast_update {
                accept [:title]
                minimum_bulk_strategy :atomic
            }
            update :slow_update {
                accept [:title]
                require_atomic? false
                change |changeset, _| changeset
            }
            update :contradictory {
                accept [:title]
                require_atomic? false
                minimum_bulk_strategy :atomic
                change |changeset, _| changeset
            }
            destroy :archive {
                soft? true
                change set_attribute(:archived_at, Value::now)
            }
            destroy :remove { argument :reason, :string  change filter(expr(status == :open)) }
            destroy :fast_destroy { minimum_bulk_strategy :atomic }
        }
    }
    resource! {
        pub Note, domain: Support, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :ticket, Ticket }
        actions { defaults [:read] }
    }

    fn open(title: &str) -> Record {
        ash::create(Changeset::for_create(Ticket, "open", map! { title: title }, ()), ()).unwrap()
    }
    fn open_tickets() -> Query {
        Query::new(Ticket).filter(expr!(status == :open))
    }
    fn closed() -> usize {
        ash::count(Query::new(Ticket).filter(expr!(status == :closed)), ()).unwrap()
    }
    fn strategy(strategy: BulkStrategy) -> Opts {
        opts! { strategy: &[strategy], return_errors: true }
    }

    #[test]
    fn opening_and_closing() {
        let ticket = open("Need help!");
        assert_eq!(ticket["status"], atom!("open").into());
        let input = map! { close_reason: "I figured it out." };
        let ticket = ash::update(Changeset::for_update(ticket, "close", input, ()), ()).unwrap();
        assert_eq!(ticket["status"], atom!("closed").into());
        assert_eq!(ticket["close_reason"], "I figured it out.".into());

        let ticket = Support::open_ticket("Need help!", (), ()).unwrap();
        assert_eq!(ticket["status"], atom!("open").into());
        let reason = "I figured it out.";
        let closed = Support::close_ticket(&ticket, reason, (), ()).unwrap();
        assert_eq!(closed["status"], atom!("closed").into());
        // You can also provide an id
        let ticket = open("Need help!");
        let closed = Support::close_ticket(ticket["id"].clone(), reason, (), ()).unwrap();
        assert_eq!(closed["close_reason"], reason.into());
    }

    #[test]
    fn bulk_creates_return_nothing_by_default() {
        let result =
            ash::bulk_create([map! { title: "Foo" }, map! { title: "Bar" }], Ticket, "open", ());
        assert!(result.is_success());
        assert!(result.records.is_none() && result.errors.is_none());
        assert!(result.notifications.is_none());
        assert_eq!(read_sorted(Ticket, "title"), texts(["Bar", "Foo"]));
    }
    #[test]
    fn streams_of_results() {
        let opts = || opts! { return_records: true };
        let inputs = [map! { title: "a" }, map! { title: vec![1] }, map! { title: "b" }];
        let created = ash::bulk_create_stream(inputs, Ticket, "open", opts()).unwrap();
        let (mut titles, mut errors) = (vec![], 0);
        for item in created {
            match item {
                BatchItem::Ok(ticket) => titles.push(ticket["title"].clone()),
                BatchItem::Error(_) => errors += 1,
                BatchItem::Notification(_) => unreachable!(),
            }
        }
        assert_eq!((titles, errors), (texts(["a", "b"]), 1));

        // The stream has 300, but we only take 150: two batches of 100 are inserted.
        let before = ash::count(Ticket, ()).unwrap();
        let inputs = (0..300).map(|i| map! { title: i.to_string() });
        let opts = opts().batch_size(100);
        let created = ash::bulk_create_stream(inputs, Ticket, "open", opts).unwrap();
        assert_eq!(created.records().take(150).filter(Result::is_ok).count(), 150);
        assert_eq!(ash::count(Ticket, ()).unwrap() - before, 200);
    }

    #[test]
    fn bulk_updates() {
        for strategy in ALL {
            for title in ["a", "b", "c"] {
                open(title);
            }
            let before = closed();
            let input = map! { close_reason: "Closing all open tickets." };
            let opts = super::tickets::strategy(strategy);
            let result = ash::bulk_update(open_tickets(), "close", input.clone(), opts);
            result.into_result().unwrap();
            assert_eq!(closed() - before, 3, "{strategy:?}");
            assert_eq!(read(open_tickets(), "id").len(), 0);

            let tickets: Vec<_> = (0..25).map(|i| open(&i.to_string())).collect();
            let opts = super::tickets::strategy(strategy).batch_size(10);
            ash::bulk_update(tickets, "close", input, opts).into_result().unwrap();
            assert_eq!(closed() - before, 28, "{strategy:?}");
        }
    }
    #[test]
    fn minimum_strategies() {
        let ticket = open("a");
        for action in ["fast_update", "contradictory"] {
            let opts = opts! { strategy: &[Stream], return_errors: true };
            let result = ash::bulk_update(open_tickets(), action, map! { title: "b" }, opts);
            let error = result.into_result().unwrap_err();
            assert!(error.has_kind(ErrorKind::NoMatchingBulkStrategy), "{error}");
        }
        let opts = opts! { strategy: &ALL, return_errors: true };
        let result = ash::bulk_update(open_tickets(), "contradictory", map! { title: "b" }, opts);
        assert!(result.into_result().unwrap_err().has_kind(ErrorKind::NoMatchingBulkStrategy));
        // Without a minimum, the next best strategy is used.
        let opts = opts! { strategy: &ALL, return_errors: true };
        let result = ash::bulk_update(open_tickets(), "slow_update", map! { title: "b" }, opts);
        result.into_result().unwrap();
        assert_eq!(ash::reload(&ticket, ()).unwrap()["title"], "b".into());

        for (allowed, works) in [(Stream, false), (AtomicBatches, false), (Atomic, true)] {
            let result = ash::bulk_destroy(open_tickets(), "fast_destroy", (), strategy(allowed));
            assert_eq!(result.is_success(), works, "{allowed:?}: {:?}", result.errors);
        }
        assert_eq!(ash::count(Ticket, ()).unwrap(), 0);
    }

    #[test]
    fn updating_records_with_distinct_inputs() {
        let [first, second, third, gone, lost] = ["1", "2", "3", "4", "5"].map(open);
        let tomorrow = (ash::UtcDateTime::now() + jiff::SignedDuration::from_hours(24))
            .truncate_to_microseconds();
        let result = ash::update_many(
            [
                (Value::from(&first), map! { status: atom!("closed") }),
                ((&second).into(), map! { status: atom!("snoozed"), snooze_until: tomorrow }),
                // an identifier (primary key value or a map of the primary key) works too
                (third["id"].clone(), map! { priority: atom!("high") }),
            ],
            Ticket,
            "update",
            opts! { return_errors: true },
        );
        result.into_result().unwrap();
        let first = ash::reload(&first, ()).unwrap();
        assert_eq!(first["status"], atom!("closed").into());
        let second = ash::reload(&second, ()).unwrap();
        assert_eq!(second["status"], atom!("snoozed").into());
        assert_eq!(second["snooze_until"], tomorrow.into());
        assert_eq!(ash::reload(&third, ()).unwrap()["priority"], atom!("high").into());

        for ticket in [&gone, &lost] {
            ash::destroy(ticket, ()).unwrap();
        }
        let result = ash::update_many(
            [
                (Value::from(&first), map! { title: "x" }),
                ((&gone).into(), map! { title: "x" }),
                (Value::from(lost.primary_key()), map! { title: "x" }),
            ],
            Ticket,
            "update",
            opts! { return_errors: true, return_records: true },
        );
        assert_eq!(result.status, BulkStatus::PartialSuccess);
        assert_eq!(result.records.unwrap().len(), 1);
        let errors = result.errors.unwrap();
        assert_eq!(errors.len(), 2);
        assert!(errors.iter().any(|error| error.has_kind(ErrorKind::StaleRecord)));
        assert!(errors.iter().any(|error| error.has_kind(ErrorKind::NotFound)));

        // Fails, rather than silently falling back to streaming
        let update = |opts: Opts| {
            ash::update_many([(&first, map! { title: "y" })], Ticket, "slow_update", opts)
        };
        let result = update(opts! { return_errors: true });
        assert_eq!((result.status, result.error_count), (BulkStatus::Error, 1));
        assert!(update(opts! { strategy: &[AtomicBatches, Stream] }).is_success());
        let result = update(opts! { strategy: &[Stream], return_notifications: true });
        assert_eq!(result.notifications.unwrap().len(), 1);
    }

    #[test]
    fn destroying() {
        // The primary destroy action is used
        let ticket = open("a");
        assert_eq!(ash::destroy(&ticket, ()).unwrap(), None);
        let ticket = open("a");
        let destroyed = ash::destroy(&ticket, opts! { return_destroyed: true }).unwrap().unwrap();
        assert_eq!(destroyed["title"], "a".into());

        let ticket = open("a");
        let changeset = Changeset::for_destroy(&ticket, "remove", map! { reason: "old" }, ());
        assert_eq!(ash::destroy(changeset, ()).unwrap(), None);
        assert_eq!(ash::count(Ticket, ()).unwrap(), 0);
        let ticket = open("a");
        let archived =
            ash::destroy(&ticket, opts! { action: "archive", return_destroyed: true }).unwrap();
        assert!(!archived.unwrap()["archived_at"].is_nil());
        assert!(!ash::reload(&ticket, ()).unwrap()["archived_at"].is_nil());
    }
    #[test]
    fn bulk_destroys() {
        for strategy in ALL {
            for title in ["a", "b", "c"] {
                open(title);
            }
            ash::update_input(&open("closed"), map! { status: atom!("closed") }, ()).unwrap();
            let opts = super::tickets::strategy(strategy);
            ash::bulk_destroy(open_tickets(), "remove", (), opts).into_result().unwrap();
            assert_eq!(read(Ticket, "title"), texts(["closed"]), "{strategy:?}");
            let opts = super::tickets::strategy(strategy);
            ash::bulk_destroy(Ticket, "destroy", (), opts).into_result().unwrap();

            let tickets: Vec<_> = (0..25).map(|i| open(&i.to_string())).collect();
            let opts = super::tickets::strategy(strategy).batch_size(10);
            ash::bulk_destroy(tickets, "destroy", (), opts).into_result().unwrap();
            assert_eq!(ash::count(Ticket, ()).unwrap(), 0, "{strategy:?}");

            // Soft destroys follow the logic of updates.
            open("soft");
            let opts = super::tickets::strategy(strategy).return_records(true);
            let result = ash::bulk_destroy(open_tickets(), "archive", (), opts);
            let records = result.into_result().unwrap().records.unwrap();
            assert!(!records[0]["archived_at"].is_nil());
            ash::bulk_destroy(Ticket, "destroy", (), super::tickets::strategy(strategy));
        }
    }
    #[test]
    fn loading_on_destroyed_records() {
        let destroy = |strategy: BulkStrategy| {
            let ticket = open("a");
            create(Note, map! { ticket_id: ticket["id"].clone() });
            let opts = super::tickets::strategy(strategy)
                .return_records(true)
                .load(["loud_title", "notes_count"]);
            let result = ash::bulk_destroy(vec![ticket], "destroy", (), opts);
            result.into_result().unwrap().records.unwrap().remove(0)
        };
        let ticket = destroy(Stream);
        assert_eq!((&ticket["loud_title"], &ticket["notes_count"]), (&"a!".into(), &1.into()));
        let ticket = destroy(AtomicBatches);
        assert_eq!(ticket["loud_title"], "a!".into());
        let opts = opts! { load: ["loud_title", "notes_count"], return_destroyed: true };
        let ticket = open("b");
        create(Note, map! { ticket_id: ticket["id"].clone() });
        let ticket = ash::destroy(&ticket, opts).unwrap().unwrap();
        assert_eq!((&ticket["loud_title"], &ticket["notes_count"]), (&"b!".into(), &1.into()));
    }
}

mod atomics_on_create {
    use super::*;

    resource! {
        pub Post, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :created_at, :utc_datetime_usec
            attribute :uuid, :uuid
            attribute :copy, :string
            attribute :nothing, :string
        }
        relationships { has_many :replies, Post { destination_attribute :parent_id }  belongs_to :parent, Post }
        aggregates { count :reply_count, :replies }
        actions {
            defaults [:read, update: :*]
            create :create {
                accept [:title]
                change atomic_set(:created_at, expr(now()))
                change atomic_set(:uuid, expr(fragment(|_| ash::uuid::generate())))
                change atomic_set(:copy, expr(^atomic_ref(:title) <> "!"))
                change atomic_set(:nothing, atomic_ref(:nothing))
            }
            create :related_field { change atomic_set(:title, expr(parent.title)) }
            create :related_exists { change atomic_set(:title, expr(if exists(replies, true) { "a" } else { "b" })) }
            create :related_aggregate { change atomic_set(:title, expr(type(reply_count, :string))) }
            update :set { change atomic_set(:title, expr(title <> "?")) }
            update :update_atomic { change atomic_update(:title, expr(title <> "?")) }
        }
    }

    #[test]
    fn values_are_computed_by_the_data_layer() {
        let create = |action: &str| ash::create_input(Post, map! {}, opts! { action: action });
        let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, ());
        assert!(changeset.fetch_change("created_at").is_none());
        let post = ash::create(changeset, ()).unwrap();
        assert!(matches!(post["created_at"], Value::DateTime(_)));
        assert!(!post["uuid"].is_nil());
        assert_eq!(post["copy"], "a!".into());
        assert_eq!(post["nothing"], Value::Nil);
        let post = create("create").unwrap();
        assert_eq!(post["copy"], Value::Nil);
        for (action, message) in [
            ("related_field", "atomic_set cannot reference related fields"),
            ("related_exists", "atomic_set cannot use exists with relationships"),
            ("related_aggregate", "atomic_set cannot reference related aggregates"),
        ] {
            let error = create(action).unwrap_err();
            assert!(error.to_string().contains(message), "{action}: {error}");
        }
    }
    #[test]
    fn are_the_same_in_updates() {
        for action in ["set", "update_atomic"] {
            let post = super::super::create(Post, map! { title: "a" });
            let post = ash::update_input(&post, (), opts! { action: action }).unwrap();
            assert_eq!(post["title"], "a?".into());
        }
    }
}

mod upserts {
    use super::*;
    use ash::notifier::{Notification, Notifier};

    struct Seen;
    impl Notifier for Seen {
        fn notify(&self, notification: &Notification) {
            see(format!("{:?}", notification.action.as_ref().unwrap().type_));
        }
    }

    resource! {
        pub Article, domain: Guides, data_layer: Ets, simple_notifiers: [Seen];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :slug, :string, public?: true
            attribute :title, :string, public?: true
            attribute :body, :string, public?: true
            attribute :user_id, :integer, public?: true
        }
        identities { identity :unique_slug, [:slug], pre_check_with: Guides }
        changes {
            change |changeset, _| { see("update change"); changeset } { on [:update] }
        }
        actions {
            defaults [:read, create: :*, update: :*]
            create :upsert_article_by_slug {
                upsert? true
                accept [:slug, :title, :body]
                upsert_identity :unique_slug
                upsert_condition expr(user_id == ^actor(:id))
            }
            create :with_better_error {
                upsert? true
                accept [:slug, :title, :body]
                upsert_identity :unique_slug
                upsert_condition expr(user_id == ^actor(:id))
                error_handler |_changeset, error| match error.kind() {
                    ErrorKind::StaleRecord => AshError::new(ErrorKind::InvalidChanges)
                        .field("slug")
                        .message("has already been taken"),
                    // leave other errors untouched
                    _ => error,
                }
            }
            create :upsert_if_different {
                accept [:slug, :title]
                upsert? true
                upsert_identity :unique_slug
                upsert_fields [:title]
                // `title` is the existing value, `upsert_conflict(:title)` is the incoming value
                upsert_condition expr(title != upsert_conflict(:title))
            }
        }
    }

    fn upsert(action: &str, slug: &str, title: &str, user: i64) -> Result<Record> {
        let input = map! { slug: slug, title: title };
        let opts = opts! { actor: map! { id: user } };
        ash::create(Changeset::for_create(Article, action, input, opts), ())
    }

    #[test]
    fn target_the_records_of_the_user() {
        let created = upsert("upsert_article_by_slug", "foo", "title", 1).unwrap();
        assert_eq!(created["title"], "title".into());
        let error = upsert("upsert_article_by_slug", "foo", "new", 1).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
        ash::update_input(&created, map! { user_id: 1 }, ()).unwrap();
        seen();

        let updated = upsert("upsert_article_by_slug", "foo", "new title", 1).unwrap();
        assert_eq!((&updated["id"], &updated["title"]), (&created["id"], &"new title".into()));
        // Neither the global change for updates nor a notification for an update
        assert_eq!(seen(), ["Create"]);
        let error = upsert("upsert_article_by_slug", "foo", "mine", 2).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
        let error = upsert("with_better_error", "foo", "mine", 2).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert!(error.has_kind(ErrorKind::InvalidChanges), "{error}");
        assert!(error.to_string().contains("has already been taken"), "{error}");
        assert_eq!(ash::count(Article, ()).unwrap(), 1);
    }
    #[test]
    fn conflicting_values() {
        let created = upsert("upsert_if_different", "foo", "a", 1).unwrap();
        assert_eq!(created.get_metadata("upsert_action"), Some(&atom!("create").into()));
        let error = upsert("upsert_if_different", "foo", "a", 1).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
        let updated = upsert("upsert_if_different", "foo", "b", 1).unwrap();
        assert_eq!(updated.get_metadata("upsert_action"), Some(&atom!("update").into()));
        assert_eq!(updated["id"], created["id"]);

        // This can also be supplied as an option when calling the action
        let options = || {
            opts! {
                upsert: true,
                upsert_identity: "unique_slug",
                upsert_fields: UpsertFields::Fields(vec![atom!("title")]),
                upsert_condition: expr!(title != upsert_conflict(:title)),
            }
        };
        let create = |title: &str, opts: Opts| {
            let input = map! { slug: "foo", title: title, body: "not in upsert_fields" };
            ash::create(Changeset::for_create(Article, "create", input, ()), opts)
        };
        let updated = create("c", options()).unwrap();
        assert_eq!((&updated["title"], &updated["body"]), (&"c".into(), &Value::Nil));
        assert!(create("c", options()).unwrap_err().has_kind(ErrorKind::StaleRecord));
        let skipped = create("c", options().return_skipped_upsert(true)).unwrap();
        assert_eq!(skipped.get_metadata("upsert_skipped"), Some(&true.into()));
        assert_eq!(skipped["id"], created["id"]);
    }

    resource! {
        pub Game, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :identifier, :string, public?: true
            attribute :score, :integer
            attribute :access_count, :integer, default: 0
            attribute :created_at, :utc_datetime_usec
            attribute :updated_at, :utc_datetime_usec
        }
        identities { identity :identifier, [:identifier], pre_check_with: Guides }
        actions {
            defaults [:read]
            create :create_game {
                accept [:identifier]
                upsert? true
                upsert_identity :identifier
                change set_attribute(:score, 0)
                change atomic_update(:score, expr(score + 1))
            }
            create :upsert_with_timestamps {
                accept [:identifier]
                upsert? true
                upsert_identity :identifier
                // Set created_at only on insert
                change atomic_set(:created_at, expr(now()))
                // Update updated_at on both insert and update
                change set_attribute(:updated_at, Value::now)
                // Or use atomic_update for update-only behavior
                change atomic_update(:access_count, expr(access_count + 1))
            }
        }
    }

    #[test]
    fn atomics() {
        let upsert = |action: &str| {
            let input = map! { identifier: "chess" };
            ash::create_input(Game, input, opts! { action: action }).unwrap()
        };
        let scores = [(); 3].map(|_| upsert("create_game")["score"].clone());
        assert_eq!(scores, [0.into(), 1.into(), 2.into()]);

        crate::support::clear(Game::resource());
        let first = upsert("upsert_with_timestamps");
        assert_eq!(first["access_count"], 0.into());
        assert!(!first["created_at"].is_nil() && !first["updated_at"].is_nil());
        let second = upsert("upsert_with_timestamps");
        assert_eq!(second["access_count"], 1.into());
        assert_eq!(second["created_at"], first["created_at"]);
        assert!(second["updated_at"] > first["updated_at"]);
    }
}
