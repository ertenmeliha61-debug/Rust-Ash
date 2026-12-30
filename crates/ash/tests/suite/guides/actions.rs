//! `documentation/topics/actions/actions.md`

use super::*;
use crate::support::{see, seen};
use ash::changeset::AfterAction;
use ash::notifier::{Notification, Notifier};

mod inputs {
    use super::*;

    const SHARED: [&str; 3] = ["name", "description", "foo"];

    resource! {
        pub Thing, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string
            attribute :description, :string
            attribute :something_else, :string
            attribute :foo, :string
            attribute :bar, :string
        }
        actions {
            default_accept [:name, :description]

            read :action_name { primary? true }
            create :create
            update :update
            update :special_update {
                accept [:something_else]
            }
            update :shared {
                accept SHARED
            }
            update :composed {
                accept [SHARED, :something_else, :bar]
            }
        }
    }

    #[test]
    fn primary_actions_are_the_default() {
        let input = map! { name: "a name", description: "a description" };
        let thing = ash::create_input(Thing, input, opts! { action: "create" }).unwrap();
        // No action is specified, so we look for a primary read.
        assert_eq!(ash::get(Thing, thing["id"].clone(), ()).unwrap()["name"], "a name".into());
        let error = ash::update_input(&thing, map! { name: "b" }, ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::NoPrimaryAction), "{error}");
    }
    #[test]
    fn accept_lists() {
        let input = || map! { name: "a name", description: "a description" };
        let changeset = Changeset::for_create(Thing, "create", input(), ());
        let thing = ash::create(changeset, ()).unwrap();
        let valid = |action, input| Changeset::for_update(&thing, action, input, ()).valid;
        assert!(valid("update", input()));
        assert!(valid("special_update", map! { something_else: "some_value" }));
        assert!(!valid("special_update", input()));
        assert!(valid("shared", map! { name: "x", foo: "y" }));
        assert!(!valid("shared", map! { bar: "x" }));
        assert!(valid("composed", map! { name: "x", something_else: "y", bar: "z" }));
    }
}

mod context {
    use super::*;

    resource! {
        pub Post, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
        relationships { has_many :comments, Comment { public? true } }
        preparations {
            prepare |query, _context| {
                see(format!("post {:?}", query.context.get_name("query_for")));
                query
            }
        }
        actions {
            defaults [:read, create: :*]
            update :remove_comment {
                require_atomic? false
                argument :comments, {:array, :map}
                change manage_relationship(:comments, on_missing: :unrelate, on_lookup: :ignore)
            }
            update :hide {
                accept []
                require_atomic? false
                change cascade_update(:comments, action: :hide)
            }
            create :with_other {
                accept [:title]
                change |changeset, context| {
                    let context = context.clone();
                    changeset.after_action(move |_, result| {
                        // automatically passes the `shared` context to the nested action
                        ash::create_input(Other, (), opts! { scope: context.clone() })?;
                        ash::create_input(Other, (), &context)?;
                        ash::create_input(Other, (), Opts::from(&context).authorize(false))?;
                        Ok(result)
                    })
                }
            }
        }
    }
    resource! {
        pub Comment, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :spam?, :boolean, default: false, public?: true
            attribute :hidden, :boolean, default: false
        }
        relationships { belongs_to :post, Post { public? true  attribute_public? true } }
        preparations {
            prepare |query, _context| {
                if query.accessing_from() == Some((Post::resource(), atom!("comments"))) {
                    query.filter(expr!(spam? == false))
                } else {
                    query
                }
            }
            prepare |query, _context| {
                see(format!("comment {:?}", query.context.get_name("query_for")));
                query
            }
        }
        actions {
            defaults [:read, create: :*]
            update :update {
                primary? true
                require_atomic? false
                accept [:post_id]
                change |changeset, _context| {
                    if let Some(relationship) = changeset.accessing_from() {
                        see(format!("{relationship:?} {}", changeset.is_unrelating()));
                    }
                    changeset
                }
            }
            update :hide {
                accept []
                change set_attribute(:hidden, true)
                change |changeset, _context| {
                    match changeset.accessing_from() {
                        Some(relationship) => see(format!("{relationship:?}")),
                        None => see(changeset.bulk_index().unwrap().to_string()),
                    }
                    changeset
                }
                require_atomic? false
            }
        }
    }
    resource! {
        pub Other, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions {
            create :create {
                primary? true
                change |changeset, context| {
                    see(format!(
                        "{} {} {:?}",
                        changeset.context.get_name("locale").cloned().unwrap_or_default(),
                        changeset.context.get_name("own").is_some(),
                        context.actor,
                    ));
                    changeset
                }
            }
        }
    }

    #[test]
    fn is_merged_deeply() {
        let changeset = Changeset::new(Post)
            .set_context(map! { a: map! { b: 1 } })
            .set_context(map! { a: map! { c: 2 } });
        assert_eq!(changeset.context, map! { a: map! { b: 1, c: 2 } });
        // Structs are not merged
        let post = |title: &str| Record::build(Post::resource(), map! { title: title });
        let query = Query::new(Post)
            .set_context(map! { post: post("a") })
            .set_context(map! { post: post("b") });
        assert_eq!(query.context, map! { post: post("b") });
    }
    #[test]
    fn shared_context_is_passed_on() {
        let shared = || map! { shared: map! { locale: "en" } };
        let changeset = Changeset::new(Post).set_context(shared());
        assert_eq!(changeset.context, shared().with("locale", "en"));

        let context = shared().with("own", 1);
        let opts = opts! { action: "with_other", actor: "me", context: context };
        ash::create_input(Post, (), opts).unwrap();
        let expected = r#"en false Some("me")"#;
        assert_eq!(seen(), [expected; 3]);
    }
    #[test]
    fn accessing_from() {
        let post = ash::create_input(Post, map! { title: "x" }, ()).unwrap();
        for spam in [true, false, false] {
            let input = map! { post_id: post["id"].clone(), "spam?": spam };
            ash::create_input(Comment, input, ()).unwrap();
        }
        assert_eq!(ash::read(Comment, ()).unwrap().len(), 3);
        assert_eq!(seen(), ["comment None"]);
        let post = ash::load(post, "comments", ()).unwrap();
        let comments = post.related_list("comments");
        assert_eq!(comments.len(), 2);
        assert!(comments.iter().all(|comment| comment["spam?"] == false.into()));
        assert_eq!(seen(), ["post Some(:load)", "comment None"]);

        ash::update_input(&post, (), opts! { action: "hide" }).unwrap();
        let from = format!("({:?}, :comments)", Post::resource());
        let called = seen();
        assert!(called.contains(&from), "{called:?}");

        let opts = opts! { action: "remove_comment" };
        ash::update_input(&post, map! { comments: Vec::<Value>::new() }, opts).unwrap();
        let called = seen();
        assert!(called.contains(&format!("{from} true")), "{called:?}");
    }
    #[test]
    fn query_for_and_index() {
        for _ in 0..2 {
            ash::create_input(Comment, (), ()).unwrap();
        }
        let opts = || opts! { strategy: &[ash::resource::BulkStrategy::Stream] };
        let result = ash::bulk_update(Comment, "hide", (), opts());
        assert!(result.is_success(), "{:?}", result.errors);
        assert_eq!(seen(), ["comment Some(:bulk_update)", "0", "1"]);
    }
}

/// The read that loads what an action returns is part of the action.
mod returned_records {
    use super::*;
    use ash::resource::BulkStrategy::{self, *};

    resource! {
        pub Note, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
        calculations { calculate :shout, :string, expr(text <> "!") }
        preparations {
            prepare |query, _context| {
                see(format!("{:?}", query.context.get_name("own")));
                query
            }
        }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            update :slow {
                accept [:text]
                require_atomic? false
                change |changeset, _| changeset
            }
        }
    }

    #[test]
    fn are_loaded_with_the_whole_context() {
        let opts = |action: &str| {
            opts! { action: action, context: map! { own: 1 }, load: "shout", return_destroyed: true }
        };
        let expected = |text: &str| Value::from(format!("{text}!"));
        let all_have_it = || {
            let seen = seen();
            assert!(!seen.is_empty() && seen.iter().all(|own| own == "Some(1)"), "{seen:?}");
        };
        let note = ash::create_input(Note, map! { text: "a" }, opts("create")).unwrap();
        assert_eq!(note["shout"], expected("a"));
        all_have_it();
        for action in ["update", "slow"] {
            let note = ash::update_input(&note, map! { text: action }, opts(action)).unwrap();
            assert_eq!(note["shout"], expected(action));
            all_have_it();
        }

        let bulk = |action: &str, strategy: BulkStrategy| {
            opts(action).return_records(true).return_errors(true).strategy(&[strategy])
        };
        let shouts = |result: ash::BulkResult| -> Vec<Value> {
            let result = result.into_result().unwrap();
            result.records.unwrap().iter().map(|note| note["shout"].clone()).collect()
        };
        let result = ash::bulk_create([map! { text: "b" }], Note, "create", bulk("create", Stream));
        assert_eq!(shouts(result), [expected("b")]);
        all_have_it();
        for strategy in [Atomic, AtomicBatches, Stream] {
            let opts = bulk("update", strategy);
            let result = ash::bulk_update(vec![note.clone()], "update", map! { text: "c" }, opts);
            assert_eq!(shouts(result), [expected("c")]);
            all_have_it();
        }
        ash::destroy(&note, opts("destroy")).unwrap();
        all_have_it();
        for strategy in [Atomic, AtomicBatches, Stream] {
            let note = create(Note, map! { text: "d" });
            let opts = bulk("destroy", strategy);
            let result = ash::bulk_destroy(vec![note], "destroy", (), opts);
            assert_eq!(shouts(result), [expected("d")], "{strategy:?}");
            all_have_it();
        }
    }
}

mod templates {
    use super::*;

    resource! {
        pub Song, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer],
            primary_read_warning?: false;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :position, :integer
            attribute :live, :boolean, default: false, public?: true
        }
        relationships { belongs_to :album, Album { public? true  attribute_public? true } }
        actions {
            create :create {
                primary? true
                accept [:live, :album_id]
                change set_attribute(:position, context([:bulk_create, :index]))
            }
            read :read {
                primary? true
                filter expr(is_nil(^context([:accessing_from, :name])) or not live)
            }
        }
        policies {
            policy context_equals([:accessing_from, :name], :songs) { authorize_if actor_present() }
            policy always() { authorize_if always() }
        }
    }
    resource! {
        pub Album, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        relationships { has_many :songs, Song { public? true } }
        actions { defaults [:read, create: :*] }
    }

    #[test]
    fn know_what_ash_sets() {
        let album = ash::create_input(Album, (), ()).unwrap();
        let inputs = [true, false].map(|live| map! { live: live, album_id: album["id"].clone() });
        let result = ash::bulk_create(inputs, Song, "create", opts! { return_records: true });
        let songs = result.into_result().unwrap().records.unwrap();
        assert_eq!([&songs[0]["position"], &songs[1]["position"]], [&0.into(), &1.into()]);
        assert_eq!(ash::count(Song, ()).unwrap(), 2);
        let songs = |opts| ash::load(album.clone(), "songs", opts);
        assert_eq!(songs(opts! { actor: "me" }).unwrap().related_list("songs").len(), 1);
        assert_eq!(songs(Opts::new()).unwrap_err().class(), ErrorClass::Forbidden);
    }
}

mod through_relationships {
    use super::*;

    fn see_relationship(from: Option<(Resource, Atom)>) {
        see(from.map(|(_, name)| name.to_string()).unwrap_or_else(|| "none".into()));
    }
    resource! {
        pub Post, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        relationships {
            many_to_many :tags, Tag {
                through PostTag
                join_relationship :post_tags
                source_attribute_on_join_resource :post_id
                destination_attribute_on_join_resource :tag_id
            }
            has_many :post_tags, PostTag
        }
        actions {
            defaults [:read, create: :*]
            destroy :destroy {
                primary? true
                require_atomic? false
                change cascade_destroy(:post_tags, after_action?: false)
            }
        }
    }
    resource! {
        pub Tag, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
        preparations { prepare |query, _| { see_relationship(query.accessing_from()); query } }
    }
    resource! {
        pub PostTag, domain: Guides, data_layer: Ets;
        ets { private? true }
        relationships {
            belongs_to :post, Post { primary_key? true  allow_nil? false }
            belongs_to :tag, Tag { primary_key? true  allow_nil? false }
        }
        actions {
            defaults [:read]
            destroy :destroy {
                primary? true
                require_atomic? false
                change |changeset, _| { see_relationship(changeset.accessing_from()); changeset }
            }
        }
        preparations { prepare |query, _| { see_relationship(query.accessing_from()); query } }
    }

    #[test]
    fn join_resources_and_cascades() {
        let (post, tag) = (create(Post, map! {}), create(Tag, map! {}));
        create(PostTag, map! { post_id: post["id"].clone(), tag_id: tag["id"].clone() });
        let post = ash::load(post, "tags", ()).unwrap();
        assert_eq!(post.related_list("tags").len(), 1);
        let mut called = seen();
        called.sort();
        assert_eq!(called, ["post_tags", "tags"]);
        ash::destroy(&post, ()).unwrap();
        let called = seen();
        assert!(!called.is_empty() && called.iter().all(|name| name == "post_tags"), "{called:?}");
        assert_eq!(ash::count(PostTag, ()).unwrap(), 0);
    }
}

mod idiomatic {
    use super::*;

    resource! {
        pub Ticket, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :subject, :string
            attribute :priority, :atom { constraints [one_of: [:low, :medium, :high]] }
            attribute :status, :atom, default: :open
            attribute :representative_id, :uuid
            attribute :opened_at, :utc_datetime_usec, default: Value::now
        }
        code_interface { define :top, args: [:user_id] }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            read :top {
                argument :user_id, :uuid {
                    allow_nil? false
                }
                prepare build(limit: 10, sort: [opened_at: :desc])
                filter expr(
                    priority in [:medium, :high] and representative_id == ^arg(:user_id)
                        and status == :open
                )
            }
        }
    }

    fn top_tickets(user_id: &str) -> Vec<Record> {
        let query = Query::new(Ticket)
            .for_read("read", (), ())
            .filter(expr!(priority in [:medium, :high]))
            .filter(expr!(representative_id == ^user_id))
            .filter(expr!(status == :open))
            .sort([("opened_at", ash::sort::SortOrder::Desc)])
            .limit(10);
        ash::read(query, ()).unwrap().into_records()
    }

    #[test]
    fn everything_inside_of_the_action() {
        let user = ash::uuid::generate();
        let hours_ago = |hours| ash::UtcDateTime::now() - jiff::SignedDuration::from_hours(hours);
        for (subject, priority, status, hours) in [
            ("old", "high", "open", 2),
            ("new", "medium", "open", 0),
            ("low", "low", "open", 0),
            ("closed", "high", "closed", 0),
        ] {
            let input = map! {
                subject: subject,
                priority: Atom::new(priority),
                status: Atom::new(status),
                representative_id: user.clone(),
                opened_at: hours_ago(hours),
            };
            create(Ticket, input);
        }
        let subjects = |tickets: &[Record]| -> Vec<Value> {
            tickets.iter().map(|ticket| ticket["subject"].clone()).collect()
        };
        assert_eq!(subjects(&top_tickets(&user)), texts(["new", "old"]));
        assert_eq!(subjects(&Ticket::top(user.clone(), (), ()).unwrap()), texts(["new", "old"]));
        assert!(Ticket::top(Value::Nil, (), ()).is_err());

        let recent = Query::new(Ticket)
            .for_read("top", map! { user_id: user.clone() }, ())
            .filter(expr!(opened_at > ago(10, :minute)));
        assert_eq!(read(recent, "subject"), texts(["new"]));
    }
}

mod pipelines {
    use super::*;

    resource! {
        pub Member, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :email, :string, public?: true
            attribute :state, :atom
            attribute :role, :atom, public?: true
            attribute :perk, :string
            attribute :updated_by, :string
        }
        pipelines {
            pipeline :audited {
                change set_attribute(:updated_by, actor(:id))
                validate present(:updated_by)
            }
            pipeline :sorted_by_name {
                prepare build(sort: [:name])
            }
            pipeline :everything {
                validate present(:name)
                change set_attribute(:state, :during)
                prepare build(limit: 1)
            }
            pipeline :premium_features {
                change set_attribute(:perk, "lounge")
                change set_attribute(:perk, "spa") { where [attribute_equals(:name, "Ada")] }
            }
            pipeline :audit { change set_attribute(:updated_by, "audit") }
            pipeline :guard { validate string_length(:name, min: 3) }
        }
        actions {
            create :create {
                accept [:name, :email]
                pipe_through [:audited]
            }
            update :update {
                accept [:name, :email]
                pipe_through [:audited]
            }
            read :read { primary? true }
            read :list {
                pipe_through [:sorted_by_name]
            }
            create :ordered {
                accept [:name]
                change set_attribute(:state, :before)   // runs first
                pipe_through [:everything]              // pipeline entities run second
                change set_attribute(:name, "after")    // runs third
            }
            read :first {
                argument :name, :string
                pipe_through [:sorted_by_name, :everything]
            }
            create :guarded {
                pipe_through [:audit]
                pipe_through [:guard], where: present(:name)
                accept [:name]
            }
            create :premium {
                accept [:name, :role]
                pipe_through [:premium_features], where: attribute_equals(:role, :premium)
            }
        }
    }

    fn create(action: &str, input: Map) -> Result<Record> {
        ash::create_input(Member, input, opts! { action: action, actor: map! { id: "me" } })
    }

    #[test]
    fn are_shared_by_actions() {
        let member = create("create", map! { name: "b" }).unwrap();
        assert_eq!(member["updated_by"], "me".into());
        assert!(ash::create_input(Member, map! { name: "x" }, opts! { action: "create" }).is_err());
        let member = ash::update_input(
            &member,
            map! { name: "c" },
            opts! { action: "update", actor: map! { id: "you" } },
        );
        assert_eq!(member.unwrap()["updated_by"], "you".into());
        create("create", map! { name: "a" }).unwrap();
        let sorted = Query::new(Member).for_read("list", (), ());
        assert_eq!(read(sorted, "name"), texts(["a", "c"]));
    }
    #[test]
    fn only_what_applies_is_included() {
        let member = create("ordered", map! { name: "b" }).unwrap();
        assert_eq!(member["state"], atom!("during").into());
        assert_eq!(member["name"], "after".into());
        assert!(create("ordered", map! {}).is_err());
        create("ordered", map! { name: "b" }).unwrap();
        let first = |input: Map| {
            ash::read(Query::new(Member).for_read("first", input, ()), ()).map(|r| r.len())
        };
        assert_eq!(first(map! { name: "x" }).unwrap(), 1);
        assert!(first(map! {}).is_err());
    }
    #[test]
    fn conditions() {
        assert_eq!(create("guarded", map! {}).unwrap()["updated_by"], "audit".into());
        assert!(create("guarded", map! { name: "ab" }).is_err());
        let perk = |name: &str, role: &str| {
            create("premium", map! { name: name, role: Atom::new(role) }).unwrap()["perk"].clone()
        };
        assert_eq!(perk("Ada", "premium"), "spa".into());
        assert_eq!(perk("Bob", "premium"), "lounge".into());
        assert_eq!(perk("Ada", "basic"), Value::Nil);
    }
    #[test]
    fn introspection() {
        let names: Vec<_> = Member::resource().pipelines().iter().map(|p| p.name).collect();
        assert_eq!(
            names,
            ["audited", "sorted_by_name", "everything", "premium_features", "audit", "guard"]
        );
        assert_eq!(Member::resource().pipeline("audited").unwrap().steps.len(), 2);
    }
}

mod private_inputs {
    use super::*;

    resource! {
        pub Visit, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :address, :string }
        actions {
            create :create {
                argument :ip_address, :string, allow_nil?: false, public?: false
                change set_attribute(:address, arg(:ip_address))
            }
            create :from_context {
                change |changeset, _| {
                    let address = changeset.context["ip_address"].clone();
                    changeset.force_change_attribute("address", address)
                }
            }
            create :from_template {
                change set_attribute(:address, context(:ip_address))
            }
        }
    }

    #[test]
    fn private_arguments() {
        let address = "127.0.0.1";
        let opts = opts! { private_arguments: map! { ip_address: address } };
        let changeset = Changeset::for_create(Visit, "create", (), opts);
        assert_eq!(ash::create(changeset, ()).unwrap()["address"], address.into());
        let given = Changeset::for_create(Visit, "create", map! { ip_address: address }, ());
        assert!(!given.valid);
        assert!(!Changeset::for_create(Visit, "create", (), ()).valid);
    }
    #[test]
    fn context() {
        let address = "127.0.0.1";
        for action in ["from_context", "from_template"] {
            let opts = opts! { context: map! { ip_address: address } };
            let visit = ash::create(Changeset::for_create(Visit, action, (), opts), ()).unwrap();
            assert_eq!(visit["address"], address.into());
        }
    }
}

mod lifecycle {
    use super::*;

    struct Seen;
    impl Notifier for Seen {
        fn notify(&self, notification: &Notification) {
            match notification.metadata.get_name("event") {
                Some(event) => see(format!("custom notification {event}")),
                None => see("notification"),
            }
        }
    }
    /// Remembers whether it happens in the transaction.
    fn step(name: &str) {
        let place = if ash::process::in_transaction() { "inside" } else { "outside" };
        see(format!("{name} {place}"));
    }

    resource! {
        pub User, domain: Guides, data_layer: ash::data_layer::mnesia::Mnesia, simple_notifiers: [Seen];
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :email, :string, public?: true
            attribute :created_at, :utc_datetime_usec
        }
        actions {
            defaults [:read]
            create :create {
                accept [:name, :email]
                argument :fail, :boolean, default: false

                change |changeset, _| {
                    step("change");
                    changeset
                        .around_transaction(|changeset, run| {
                            step("around_transaction start");
                            let result = run(changeset);
                            step("around_transaction end");
                            result
                        })
                        .around_action(|changeset, run| {
                            step("around_action start");
                            let result = run(changeset)?;
                            step("around_action end");
                            Ok(result)
                        })
                }
                change before_transaction(|changeset, _context| {
                    step("before_transaction");
                    Ok(changeset)
                })
                validate |_, _| { step("validation"); Ok(()) }
                validate |_, _| { step("late validation"); Ok(()) }, before_action?: true
                change before_action(|changeset, _context| {
                    step("before_action");
                    changeset.force_change_attribute("created_at", Value::now())
                })
                change after_action(|changeset, result, _context| {
                    step("after_action");
                    if changeset.get_argument("fail").is_truthy() {
                        return Err("failed".into());
                    }
                    let mut notification = Notification::new(changeset.resource);
                    notification.metadata = map! { event: "created" };
                    Ok(AfterAction::with_notifications(result, vec![notification]))
                })
                change after_transaction(|_changeset, result, _context| {
                    step("after_transaction");
                    result
                })
            }
        }
    }

    #[test]
    fn hooks_run_in_order() {
        let _store = crate::support::start_mnesia(&[User::resource()]);
        let create = |input: Map| ash::create_input(User, input, opts! { action: "create" });
        let user = create(map! { name: "Ada" }).unwrap();
        assert!(!user["created_at"].is_nil());
        let before = [
            "change outside",
            "validation outside",
            "around_transaction start outside",
            "before_transaction outside",
            "around_action start inside",
            "late validation inside",
            "before_action inside",
            "after_action inside",
        ];
        let after = ["after_transaction outside", "around_transaction end outside"];
        let seen_in_success = seen();
        assert_eq!(seen_in_success[..before.len()], before);
        assert_eq!(seen_in_success[before.len()], "around_action end inside");
        assert_eq!(seen_in_success[before.len() + 1..][..2], after);
        let mut notifications = seen_in_success[before.len() + 3..].to_vec();
        notifications.sort();
        assert_eq!(notifications, ["custom notification created", "notification"]);

        create(map! { fail: true }).unwrap_err();
        assert_eq!(seen(), [&before[..], &after].concat());
        assert_eq!(ash::count(User, ()).unwrap(), 1);
    }

    mod transactions {
        use super::*;

        fn place() -> &'static str {
            if ash::process::in_transaction() { "inside" } else { "outside" }
        }
        resource! {
            pub Job, domain: Guides, data_layer: Ets;
            ets { private? true  transaction_group :guides_actions }
            attributes { uuid_primary_key :id }
            changes { change after_action(|_, record, _| { see(place()); Ok(record) }) }
            actions {
                create :create
                create :create_outside { transaction? false }
                read :read { prepare after_action(|_, records, _| { see(place()); Ok(records) }) }
                read :read_inside {
                    transaction? true
                    prepare after_action(|_, records, _| { see(place()); Ok(records) })
                }
                action :run, :string { run |_, _| Ok(place()) }
                action :run_inside, :string { transaction? true  run |_, _| Ok(place()) }
            }
        }

        #[test]
        fn are_the_default_of_writes_only() {
            for action in ["create", "create_outside"] {
                ash::create_input(Job, (), opts! { action: action }).unwrap();
            }
            for action in ["read", "read_inside"] {
                ash::read(Job, opts! { action: action }).unwrap();
            }
            assert_eq!(seen(), ["inside", "outside", "outside", "inside"]);
            let run = |action: &str| {
                ash::run_action(ActionInput::for_action(Job, action, (), ()), ()).unwrap()
            };
            assert_eq!([run("run"), run("run_inside")], ["outside".into(), "inside".into()]);
        }
    }

    mod retries {
        use super::*;
        use std::cell::Cell;

        thread_local! { static FAILURES: Cell<i32> = const { Cell::new(0) }; }

        fn validate_email(email: &Value) -> std::result::Result<(), &'static str> {
            if email.to_string().contains('@') { Ok(()) } else { Err("is not an email") }
        }

        resource! {
            pub Account, domain: Guides, data_layer: Ets;
            ets { private? true }
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
                attribute :email, :string, public?: true
                attribute :created_at, :utc_datetime_usec
            }
            actions {
                create :create {
                    accept [:name, :email]
                    argument :retries, :integer, default: 3, allow_nil?: false

                    change before_transaction(|changeset, _context| {
                        // External API call before transaction
                        Ok(match validate_email(&changeset.attributes["email"]) {
                            Ok(()) => changeset,
                            Err(reason) => changeset.add_error(reason),
                        })
                    })
                    change before_action(|changeset, _context| {
                        // Final modifications before database
                        changeset.change_attribute("created_at", ash::UtcDateTime::now())
                    })
                    change after_action(|_changeset, result, _context| {
                        // Success-only operations within transaction
                        if FAILURES.get() > 0 {
                            FAILURES.set(FAILURES.get() - 1);
                            see("failed");
                            return Err("try again".into());
                        }
                        Ok(result)
                    })
                    change |changeset, context| {
                        // Retry mechanism using after_transaction
                        let retries = changeset.get_argument("retries").as_int().unwrap_or(0);
                        let context = context.clone();
                        changeset.after_transaction(move |changeset, result| match result {
                            Ok(result) => {
                                see("welcome");
                                Ok(result)
                            }
                            Err(_) if retries > 0 => {
                                let params = changeset.params.clone().with("retries", retries - 1);
                                let action = changeset.action.as_ref().unwrap().name;
                                let opts = opts! { scope: context.clone() };
                                ash::create(Changeset::for_create(Account, action, params, opts), ())
                            }
                            Err(error) => {
                                see("failed after all retries");
                                Err(error)
                            }
                        })
                    }
                }
            }
        }

        #[test]
        fn after_transaction_can_retry() {
            let create = |email: &str| {
                ash::create_input(Account, map! { email: email }, opts! { action: "create" })
            };
            FAILURES.set(2);
            assert!(!create("ada@example.com").unwrap()["created_at"].is_nil());
            assert_eq!(seen(), ["failed", "failed", "welcome"]);
            FAILURES.set(4);
            let error = create("ada@example.com").unwrap_err();
            assert!(error.to_string().contains("try again"), "{error}");
            assert_eq!(seen().last().unwrap(), "failed after all retries");
            let error = create("ada").unwrap_err();
            assert!(error.to_string().contains("is not an email"), "{error}");
        }
    }
}
