//! Bulk destroys.

use crate::bulk_support::{
    ATOMIC, ATOMIC_BATCHES, AfterTitle, Answer, Around, Callbacks, Hooks, Impossible, NeedsRecords,
    NotFailing, Ran, STRATEGIES, STREAM, Subject, TitleRecorder, TwoHooks, assert_status,
    check_around, check_failures, check_fallback, check_impossible, check_manual, check_replacing,
    check_success, check_transactions, check_validations, count, title, titles_of,
};
use crate::support::{clear, see, seen, stored, stored_values};
use ash::data_layer::ets::Ets;
use ash::opts::StreamStrategy;
use ash::policy::{PolicyAuthorizer, PolicyState, SimpleCheck, simple_check};
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::manual::{ManualBulkResult, ManualContext, ManualDestroy, ManualResult};
use ash::value::RecordState;
use ash::{BulkResult, BulkStatus};

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :posts, Post, destination_attribute: :author_id, public?: true }
    aggregates { count :post_count, :posts }
    calculations { calculate :has_posts?, :boolean, expr(post_count > 0) }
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
resource! {
    pub Post, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_before_action {
            pagination keyset?: true, required?: false
            prepare |query, _context| query.before_action(|query| query)
        }
        destroy :note { change Hooks::NOTE }
        destroy :fail_action { change Hooks::FAIL_ACTION }
        destroy :fail_action_and_recover { change Hooks::FAIL_ACTION_AND_RECOVER }
        destroy :fail_transaction { change Hooks::FAIL_TRANSACTION }
        destroy :panic { change Hooks::PANIC }
        destroy :replace { change Hooks::REPLACE }
        destroy :two_hooks { change TwoHooks }
        destroy :after_batch { change AfterTitle }
        destroy :refused_and_recover {
            validate (NotFailing { atomic_only: false })
            change Hooks::RECOVER
        }
        destroy :refused_and_replace {
            validate (NotFailing { atomic_only: false })
            change Hooks::REPLACE
        }
        destroy :not_failing { validate (NotFailing { atomic_only: false })  change Hooks::NOTE }
        destroy :not_failing_atomically { validate (NotFailing { atomic_only: true })  change Hooks::NOTE }
        destroy :impossible { change (Impossible { validation: false }) }
        destroy :impossible_validation { change (Impossible { validation: true }) }
        destroy :not_atomic { require_atomic? false  change (NeedsRecords { hook: false }) }
        destroy :hook_before { require_atomic? false  change (NeedsRecords { hook: true }) }
        destroy :around {
            require_atomic? false
            change Around
            change Callbacks
        }
        destroy :soft { soft? true  change set_attribute(:title2, "archived")  change Hooks::NOTE }
        destroy :requiring_atomic { require_atomic? false  minimum_bulk_strategy :atomic }
        destroy :requiring_atomic_batches { require_atomic? false  minimum_bulk_strategy :atomic_batches }
        destroy :requiring_stream {
            require_atomic? false
            minimum_bulk_strategy :stream
            change |changeset, _context| changeset
        }
        destroy :with_change {
            require_atomic? false
            change |changeset, _context| {
                let title = format!("{}_stuff", changeset.get_attribute("title"));
                changeset.force_change_attribute("title", title)
            }
        }
        destroy :with_argument {
            require_atomic? false
            argument :a_title, :string, allow_nil?: false
            change set_attribute(:title2, ^arg(:a_title))
        }
        destroy :after_action {
            require_atomic? false
            change after_action(|_changeset, record, _context| {
                let title = format!("{}_after", title(&record));
                Ok(record.with("title", title))
            })
        }
        destroy :hook_requiring_atomic_batches {
            require_atomic? false
            minimum_bulk_strategy :atomic_batches
            change after_action(|_changeset, record, _context| Ok(record))
        }
        destroy :with_context {
            require_atomic? false
            change |changeset, _context| {
                for key in ["from_opts", "from_query"] {
                    if changeset.context.get_atom(key).is_some() {
                        see(key);
                    }
                }
                changeset
            }
        }
        destroy :callbacks { change Callbacks }
        destroy :unless_kept {
            argument :reason, :string
            validate attribute_does_not_equal(:title, "keep")
            validate argument_does_not_equal(:reason, "bad"), message: "not a good reason"
            change Hooks::NOTE
        }
        destroy :only_a { change filter(expr(title == "a")) }
        destroy :nested {
            require_atomic? false
            change after_action(|_changeset, record, _context| {
                let opts = || Opts::new().notify(true).strategy(STREAM);
                let created = ash::bulk_create([map! { title: "nested" }], Post, "create", opts());
                let others = || Query::new(Post).filter(expr!(title != "nested"));
                let updated = ash::bulk_update(others(), "update", map! { title2: "x" }, opts());
                let destroyed = ash::bulk_destroy(others(), "destroy", map! {}, opts());
                assert!(created.is_success() && updated.is_success() && destroyed.is_success());
                Ok(record)
            })
        }
        destroy :from_a_private_argument {
            require_atomic? false
            argument :reason, :string, public?: false
            change set_attribute(:title2, ^arg(:reason))
        }
    }
    preparations {
        // Values under `private` are not part of the context that calculations see.
        prepare |query, _context| {
            if let Some(marked) = query.private.extra.get_atom("marked?")
                && !query.calculations.is_empty()
            {
                see(format!("reload with {marked:?}"));
            }
            query
        }
    }
    calculations {
        calculate :reload_context, :term, |records, context| {
            Ok(vec![Value::from(context.source_context.clone()); records.len()])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :title2, :string, public?: true
        timestamps()
    }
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
    pub Order, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true  transaction_group :bulk_destroy_orders }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        destroy :fail_action { change Hooks::FAIL_ACTION }
        destroy :fail_transaction { change Hooks::FAIL_TRANSACTION }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}

pub const POSTS: Subject = Subject {
    resource: || Post.into(),
    run: |target, action, opts| ash::bulk_destroy(target, action, map! {}, opts),
    written: |before, stored| before - stored.len(),
    one_by_one: true,
};
const ORDERS: Subject = Subject { resource: || Order.into(), ..POSTS };

fn returning(strategy: &[BulkStrategy]) -> Opts {
    let opts = Opts::new().return_records(true).return_errors(true).stop_on_error(true);
    opts.strategy(strategy).sorted(true)
}
fn error(result: &BulkResult) -> &AshError {
    result.errors.as_ref().and_then(|errors| errors.first()).expect("an error")
}

// -------------------------------------------------------------------------------- With any strategy

#[test]
fn hooks_loads_and_notifications() {
    check_success(&POSTS);
}

#[test]
fn failures() {
    check_failures(&POSTS);
}

#[test]
fn hooks_replace_results() {
    check_replacing(&POSTS);
}

#[test]
fn validations_of_records() {
    check_validations(&POSTS);
    check_impossible(&POSTS);
}

#[test]
fn going_through_the_records() {
    check_fallback(&POSTS);
}

#[test]
fn hooks_around_the_action() {
    check_around(&POSTS);
}

#[test]
fn transactions() {
    check_transactions(&ORDERS);
}

#[test]
fn removes_the_records() {
    for strategy in STRATEGIES {
        let posts = POSTS.seed(&["a", "b", "c"]);
        let opts = returning(strategy).resource(Post::resource());
        let target = ash::BulkTarget::Stream(Box::new(posts.into_iter().take(2)));
        let result = ash::bulk_destroy(target, "destroy", map! {}, opts);
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(titles_of(&result), ["a", "b"]);
        for record in result.records.unwrap() {
            assert_eq!(record.state, RecordState::Deleted);
            // Private attributes are part of it.
            assert!(!record["inserted_at"].is_not_loaded() && !record["inserted_at"].is_nil());
        }
        assert_eq!(stored_values(Post::resource(), "title"), ["c".into()]);

        for (records, filter) in [(true, true), (false, true), (true, false), (false, false)] {
            let posts = POSTS.seed(&["a", "b"]);
            let target: ash::BulkTarget =
                if records { posts.into() } else { Query::new(Post).into() };
            let (action, opts) = if filter {
                ("destroy", returning(strategy).filter(expr!(title == "a")))
            } else {
                ("only_a", returning(strategy))
            };
            let result = ash::bulk_destroy(target, action, map! {}, opts);
            assert_status(&result, BulkStatus::Success, 0);
            assert_eq!(titles_of(&result), ["a"]);
            assert_eq!(stored_values(Post::resource(), "title"), ["b".into()], "{strategy:?}");
        }
    }
    // The value that is stored counts.
    let posts = POSTS.seed(&["a", "b"]);
    let changed = ash::update_input(&posts[1], map! { title: "c" }, ()).unwrap();
    let posts = vec![posts[0].clone(), changed.with("title", "a")];
    let opts = returning(STREAM).filter(expr!(title == "a"));
    let result = ash::bulk_destroy(posts, "destroy", map! {}, opts);
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(result.records.unwrap().len(), 1);
    assert_eq!(stored_values(Post::resource(), "title"), ["c".into()]);

    let nothing = ash::bulk_destroy(vec![], "destroy", map! {}, Opts::new().return_records(true));
    assert_eq!((nothing.status, nothing.records.unwrap().len()), (BulkStatus::Success, 0));
    let posts = POSTS.seed(&["a"]);
    let unknown = ash::bulk_destroy(posts, "nothing", map! {}, ());
    assert_eq!((unknown.status, stored(Post::resource()).len()), (BulkStatus::Error, 1));
}

#[test]
fn soft_destroys_update() {
    for strategy in STRATEGIES {
        let ran = POSTS.on(&["a", "b", "c"], "soft", returning(strategy).batch_size(2));
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!((titles_of(&ran.result).len(), ran.written), (3, 0));
        assert_eq!(count(&ran.seen, "transaction"), 3);
        assert_eq!(stored_values(Post::resource(), "title2"), vec![Value::from("archived"); 3]);
    }
}

#[test]
fn validations_run() {
    let run = |strategy, title: &str, input: Map| {
        let posts = POSTS.seed(&[title, "z"]);
        let result = ash::bulk_destroy(posts, "unless_kept", input, returning(strategy));
        (result, count(&seen(), "transaction error Invalid"), stored(Post::resource()).len())
    };
    for strategy in STRATEGIES {
        let (result, hooks, left) = run(strategy, "keep", map! {});
        assert_eq!((result.error_count, hooks, left), (1, 1, 2), "{strategy:?} {result:?}");
        assert!(error(&result).to_string().contains("must not equal"), "{:?}", error(&result));
        let (result, hooks, left) = run(strategy, "a", map! { reason: "bad" });
        assert_eq!((result.error_count, hooks, left), (1, 1, 2), "{strategy:?}");
        let refused = &error(&result).errors()[0];
        assert_eq!(refused.get_field(), Some(Atom::new("reason")));
        assert!(refused.to_string().contains("not a good reason"));
        let (result, hooks, left) = run(strategy, "a", map! { reason: map! { invalid: "value" } });
        assert_eq!((result.error_count, hooks, left), (1, 1, 2), "{strategy:?}");
        assert_eq!(error(&result).class(), ErrorClass::Invalid);
    }
}

#[test]
fn a_selection_only_applies_to_the_returned_records() {
    for strategy in STRATEGIES {
        let opts = returning(strategy).return_notifications(true).select(&["id"]);
        let result = POSTS.on(&["a", "b"], "destroy", opts).result;
        assert!(result.records.unwrap().iter().all(|record| record["title"].is_not_loaded()));
        if strategy == STREAM {
            for notification in result.notifications.unwrap() {
                let data = notification.data.unwrap();
                assert!(!data["title"].is_not_loaded() && !data["author_id"].is_not_loaded());
            }
        }
    }
}

// ----------------------------------------------------------------------------------------- Loading

#[test]
fn relationships_can_be_loaded() {
    let sorted = || Query::new(Post).sort("title").select(&["title"]);
    for strategy in STRATEGIES {
        let posts = POSTS.seed(&["Post 1", "Post 2", "main"]);
        for post in &posts[..2] {
            let input = map! { source_post_id: &posts[2]["id"], destination_post_id: &post["id"] };
            ash::create_input(PostLink, input, ()).unwrap();
        }
        let opts = returning(strategy).load(("related_posts", sorted()));
        let result = ash::bulk_destroy(vec![posts[2].clone()], "destroy", map! {}, opts);
        assert_status(&result, BulkStatus::Success, 0);
        let related = result.records.unwrap()[0]
            .related_list("related_posts")
            .iter()
            .map(title)
            .collect::<Vec<_>>();
        assert_eq!(related, ["Post 1", "Post 2"], "{strategy:?}");
        let opts = returning(strategy).load(("posts", sorted()));
        let result = ash::bulk_destroy(Author, "destroy", map! {}, opts);
        assert_status(&result, BulkStatus::Success, 0);
        let posts =
            result.records.unwrap()[0].related_list("posts").iter().map(title).collect::<Vec<_>>();
        assert_eq!(posts, ["Post 1", "Post 2"], "{strategy:?}");
        clear(PostLink::resource());
    }
}

#[test]
fn streams_load_aggregates_while_the_record_exists() {
    POSTS.seed(&["a"]);
    let opts = returning(STREAM).load(["post_count", "has_posts?"]);
    let result = ash::bulk_destroy(Author, "destroy", map! {}, opts);
    assert_status(&result, BulkStatus::Success, 0);
    let author = result.records.unwrap().remove(0);
    assert_eq!((&author["post_count"], &author["has_posts?"]), (&1.into(), &true.into()));
}

#[test]
fn reloads_see_the_context_of_the_action() {
    for strategy in STRATEGIES {
        let context = map! {
            caller: "value",
            shared: map! { tag: "shared" },
            private: map! { "marked?": true },
        };
        let opts = returning(strategy).context(context).load("reload_context");
        let Ran { result, seen, .. } = POSTS.on(&["a"], "destroy", opts);
        // A stream loads before it destroys, and again for what was not there yet.
        assert!(!seen.is_empty() && seen.iter().all(|s| s == "reload with true"), "{seen:?}");
        let seen = result.records.unwrap()[0]["reload_context"].clone();
        assert_eq!(seen.field("caller"), Value::from("value"));
        assert_eq!(seen.field("shared").field("tag"), Value::from("shared"));
        assert!(seen.field("bulk_destroy").is_nil());
    }
}

// ------------------------------------------------------------------------------ Choosing a strategy

#[test]
fn actions_can_require_a_strategy() {
    let every = [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream];
    let run = |action: &str, records: bool, strategy: &[BulkStrategy]| {
        let posts = POSTS.seed(&["a"]);
        let target: ash::BulkTarget = if records { posts.into() } else { Query::new(Post).into() };
        (POSTS.run)(target, action, returning(strategy))
    };
    for action in ["requiring_atomic", "requiring_atomic_batches"] {
        assert_status(&run(action, false, &every), BulkStatus::Success, 0);
        let result = run(action, false, STREAM);
        assert!(error(&result).has_kind(ErrorKind::NoMatchingBulkStrategy), "{result:?}");
    }
    let result = run("requiring_atomic", true, &every);
    assert!(error(&result).has_kind(ErrorKind::NoMatchingBulkStrategy), "{result:?}");
    let result = run("hook_requiring_atomic_batches", true, &every);
    assert!(error(&result).has_kind(ErrorKind::NoMatchingBulkStrategy), "{result:?}");
    assert_eq!(stored(Post::resource()).len(), 1);
    assert_status(&run("requiring_stream", true, &every), BulkStatus::Success, 0);
    assert!(stored(Post::resource()).is_empty());

    // Hooks of the read action need the records.
    for action in ["destroy", "soft"] {
        let opts =
            |strategy: &[BulkStrategy]| returning(strategy).read_action("with_before_action");
        assert_status(&POSTS.on(&["a"], action, opts(&every)).result, BulkStatus::Success, 0);
        let result = POSTS.on(&["a"], action, opts(&every[..2])).result;
        assert!(
            error(&result)
                .to_string()
                .contains("cannot atomically update a query if it has `before_action` hooks"),
            "{:?}",
            error(&result)
        );
    }
}

// ---------------------------------------------------------------------------- Changes and callbacks

#[test]
fn changes_run_for_each_record() {
    let ran = POSTS.on(&["a", "b"], "with_change", returning(STREAM));
    assert_eq!(
        (titles_of(&ran.result), ran.written),
        (["a_stuff", "b_stuff"].map(String::from).into(), 2)
    );
    let ran = POSTS.on(&["a", "b"], "after_action", returning(STREAM));
    assert_eq!(
        (titles_of(&ran.result), ran.written),
        (["a_after", "b_after"].map(String::from).into(), 2)
    );
    let posts = POSTS.seed(&["a"]);
    let with = |a_title: Value| {
        let input = map! { a_title: a_title };
        ash::bulk_destroy(posts.clone(), "with_argument", input, returning(STREAM))
    };
    let result = with(map! { invalid: "value" }.into());
    assert_status(&result, BulkStatus::Error, 1);
    assert_eq!(error(&result).class(), ErrorClass::Invalid);
    assert_eq!(stored(Post::resource()).len(), 1);
    assert_eq!(with("x".into()).records.unwrap()[0]["title2"], Value::from("x"));

    let posts = POSTS.seed(&["a"]);
    let input = map! { ("reason"): "attacker" };
    let run = |input: Map, opts: Opts| {
        let result = ash::bulk_destroy(posts.clone(), "from_a_private_argument", input, opts);
        result.records.and_then(|records| records.first().map(|record| record["title2"].clone()))
    };
    assert!(run(input, returning(STREAM)).is_none_or(|value| value.is_nil()));
    let opts = returning(STREAM).private_arguments(map! { reason: "server" });
    assert_eq!(run(map! {}, opts), Some("server".into()));
}

#[test]
fn batch_callbacks_depend_on_the_strategy() {
    let run = |strategy| {
        let opts = Opts::new().strategy(strategy).batch_size(2).actor("me");
        let ran = POSTS.on(&["a", "b", "c"], "callbacks", opts);
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!(ran.written, 3);
        ran.seen
    };
    let stream = |count: usize| {
        [
            format!("batch_change {count} \"me\""),
            format!("before_batch {count} \"me\" BeforeAction"),
            format!("after_batch {count} \"me\" AfterAction"),
        ]
    };
    let after = |count: usize| format!("after_batch {count} \"me\" AfterAction");
    // Data layers destroy one record at a time.
    assert_eq!(run(STREAM), [stream(1), stream(1), stream(1)].concat());
    assert_eq!(run(ATOMIC), ["atomic \"me\"".into(), after(3)]);
    assert_eq!(run(ATOMIC_BATCHES), ["atomic \"me\"".into(), after(2), after(1)]);
}

#[test]
fn only_the_context_of_the_options_is_used() {
    POSTS.seed(&["a"]);
    let query = Query::new(Post).set_context(map! { from_query: true });
    let opts = returning(STREAM).context(map! { from_opts: true });
    assert_status(&ash::bulk_destroy(query, "with_context", map! {}, opts), BulkStatus::Success, 0);
    assert_eq!(seen(), ["from_opts"]);
}

#[test]
fn bulk_actions_can_be_nested() {
    let posts = POSTS.seed(&["a", "b", "c"]);
    let opts = returning(STREAM).notify(true);
    let result = ash::bulk_destroy(vec![posts[0].clone()], "nested", map! {}, opts);
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(stored_values(Post::resource(), "title"), ["nested".into()]);
    assert_eq!(count(&seen(), "notified"), 6);
}

// ----------------------------------------------------------------------------------- Authorization

/// Needs the record.
struct TitleIsLocked;
impl SimpleCheck for TitleIsLocked {
    fn describe(&self) -> String {
        "the title is locked".into()
    }
    fn matches(&self, _: &Value, state: &PolicyState) -> ash::Result<bool> {
        let record = state.changeset().and_then(|changeset| changeset.data_record());
        Ok(record.is_some_and(|record| title(record) == "locked"))
    }
    fn requires_original_data(&self, _: &PolicyState) -> bool {
        true
    }
}
resource! {
    pub Secret, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :unhidden { pagination keyset?: true, required?: false }
        destroy :with_argument {
            argument :authorize?, :boolean, allow_nil?: false
            change set_context(%{authorize?: ^arg(:authorize?)})
            change Hooks::NOTE
        }
        destroy :unless_locked { }
        destroy :archive_unless_locked { soft? true  change set_attribute(:title2, "archived") }
        destroy :forbidden { }
    }
    policies {
        policy action(:with_argument) { authorize_if context_equals(:authorize?, true) }
        policy action([:unless_locked, :archive_unless_locked]) {
            forbid_if simple_check(TitleIsLocked)
            authorize_if always()
        }
        policy action(:unhidden) { authorize_if expr(title != "hidden") }
        policy action(:forbidden) { forbid_if always() }
        policy always() { authorize_if always() }
    }
    code_interface { define :with_argument }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :title2, :string, public?: true
    }
}
const SECRETS: Subject = Subject { resource: || Secret.into(), ..POSTS };

#[test]
fn destroys_are_authorized() {
    for strategy in STRATEGIES {
        for records in [true, false] {
            let run = |allowed: bool, opts: Opts| {
                let secrets = SECRETS.seed(&["a", "b", "c"]);
                let input = map! { "authorize?": allowed };
                let target: ash::BulkTarget =
                    if records { secrets.into() } else { Query::new(Secret).into() };
                ash::bulk_destroy(target, "with_argument", input, opts.authorize(true))
            };
            assert_status(&run(true, returning(strategy)), BulkStatus::Success, 0);
            seen();
            let result = run(false, returning(strategy));
            assert_status(&result, BulkStatus::Error, 1);
            assert_eq!(error(&result).class(), ErrorClass::Forbidden, "{strategy:?}");
            assert_eq!(count(&seen(), "transaction error Forbidden"), 1);
            let result = run(false, returning(strategy).stop_on_error(false));
            assert_status(&result, BulkStatus::Error, if strategy == STREAM { 3 } else { 1 });
            assert_eq!(stored(Secret::resource()).len(), 3);
        }
        let result = SECRETS.on(&["a"], "forbidden", returning(strategy).authorize(false)).result;
        assert_status(&result, BulkStatus::Success, 0);
    }
    let id = SECRETS.seed(&["a"])[0]["id"].clone();
    let destroy = |allowed: bool| Secret::with_argument(&id, map! { "authorize?": allowed }, ());
    assert_eq!(destroy(false).unwrap_err().class(), ErrorClass::Forbidden);
    assert_eq!(stored(Secret::resource()).len(), 1);
    destroy(true).unwrap();
    assert!(stored(Secret::resource()).is_empty());
}

#[test]
fn global_validations_see_the_changes() {
    use crate::bulk_update::Checked;
    let run = |title: &str, action: &str, input: Map| {
        let record = ash::create_input(Checked, map! { title: title }, ()).unwrap();
        ash::bulk_destroy(vec![record], action, input, returning(STREAM))
    };
    let result = run("good", "destroy", map! {});
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(result.records.unwrap()[0]["status"], Value::from("good"));
    let result = run("bad", "destroy", map! {});
    assert_status(&result, BulkStatus::Error, 1);
    assert_eq!(error(&result).errors()[0].get_field(), Some(Atom::new("status")));
    assert!(error(&result).to_string().contains("status cannot be bad"));
    let result = run("good", "destroy_with_code", map! { code: "bad" });
    assert_eq!(error(&result).errors()[0].kind(), ErrorKind::InvalidArgument);
}

#[test]
fn policies_can_need_the_original_data() {
    let every = &[BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream];
    // Destroys go through the records whenever that is needed.
    for strategy in [ATOMIC, every] {
        for records in [true, false] {
            let secrets = SECRETS.seed(&["locked", "unlocked"]);
            let run = |at: usize| {
                let title = secrets[at]["title"].clone();
                let target: ash::BulkTarget = if records {
                    secrets[at].clone().into()
                } else {
                    Query::new(Secret).filter(expr!(title == ^title)).into()
                };
                (SECRETS.run)(target, "unless_locked", returning(strategy).authorize(true))
            };
            assert_eq!(error(&run(0)).class(), ErrorClass::Forbidden);
            assert_status(&run(1), BulkStatus::Success, 0);
            assert_eq!(stored_values(Secret::resource(), "title"), ["locked".into()]);
        }
    }
    let ran = SECRETS.on(&["unlocked"], "archive_unless_locked", returning(every).authorize(true));
    assert_status(&ran.result, BulkStatus::Success, 0);
    assert_eq!(ran.result.records.unwrap()[0]["title2"], Value::from("archived"));

    // The policies of the read action still apply.
    let opts = returning(&[BulkStrategy::Atomic, BulkStrategy::Stream]).authorize(true);
    let opts = opts.read_action("unhidden").allow_stream_with(StreamStrategy::FullRead);
    let ran = SECRETS.on(&["hidden", "visible"], "archive_unless_locked", opts);
    assert_eq!(titles_of(&ran.result), ["visible"]);
}

resource! {
    pub Strict, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read, :destroy, create: [:title]]
        read :for_destroy { pagination keyset?: true, required?: false }
        destroy :unless_stream { require_atomic? false  change |changeset, _context| changeset }
    }
    policies {
        policy action(:read) { access_type :strict  authorize_if actor_present() }
        policy action(:for_destroy) { authorize_if always() }
        policy action_type([:create, :destroy]) { authorize_if always() }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}

#[test]
fn the_read_action_is_authorized() {
    let run = |action: &str, strategy: &[BulkStrategy], opts: Opts| {
        clear(Strict::resource());
        ash::create_input(Strict, map! { title: "a" }, Opts::new().authorize(false)).unwrap();
        ash::bulk_destroy(Strict, action, map! {}, opts.strategy(strategy).return_errors(true))
    };
    for (action, strategy) in [("destroy", ATOMIC), ("unless_stream", STREAM)] {
        let result = run(action, strategy, Opts::new());
        assert_status(&result, BulkStatus::Error, 1);
        assert_eq!(error(&result).class(), ErrorClass::Forbidden);
        let result = run(action, strategy, Opts::new().read_action("for_destroy"));
        assert_status(&result, BulkStatus::Success, 0);
        assert_status(&run(action, strategy, Opts::new().actor("me")), BulkStatus::Success, 0);
    }
}

// ---------------------------------------------------------------------------------- Manual actions

struct ManualRemoval {
    bulk: bool,
    answer: Answer,
}
impl ManualDestroy for ManualRemoval {
    fn destroy(&self, changeset: &Changeset, _: &ManualContext) -> ash::Result<ManualResult> {
        let record = changeset.data_record().unwrap();
        if title(record).contains("fail") {
            return Err("intentional manual error".into());
        }
        let opts = Opts::new().return_destroyed(true).return_notifications(true);
        let (record, notifications) = ash::destroy_returning_notifications(record, opts)?;
        Ok(ManualResult { record: record.unwrap(), notifications })
    }
    fn has_bulk_destroy(&self) -> bool {
        self.bulk
    }
    fn bulk_destroy(
        &self,
        batch: Vec<Changeset>,
        context: &ManualContext,
    ) -> Vec<ManualBulkResult> {
        see(format!("manual {}", batch.len()));
        let destroy = |changeset: &Changeset| match self.destroy(changeset, context) {
            Err(error) => ManualBulkResult::Error(error),
            Ok(result) => {
                let index = changeset.private.bulk_destroy.unwrap().index;
                self.answer.of(result, ("bulk_destroy_index", index))
            }
        };
        batch.iter().rev().map(destroy).collect()
    }
}
resource! {
    pub Note, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        destroy :one_by_one { manual (ManualRemoval { bulk: false, answer: Answer::Records }) }
        destroy :batches { manual (ManualRemoval { bulk: true, answer: Answer::Records }) }
        destroy :only_records { manual (ManualRemoval { bulk: true, answer: Answer::OnlyRecords }) }
        destroy :only_notifications { manual (ManualRemoval { bulk: true, answer: Answer::Notifications }) }
        destroy :nothing { manual (ManualRemoval { bulk: true, answer: Answer::Ok }) }
        destroy :with_hooks {
            manual (ManualRemoval { bulk: false, answer: Answer::Records })
            change Hooks::RECOVER
        }
        destroy :soft {
            soft? true
            manual |changeset, _context| {
                see(format!("archive {}", title(changeset.data_record().unwrap())));
                Ok(changeset.data_record().unwrap().clone())
            }
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}
pub const NOTES: Subject = Subject { resource: || Note.into(), ..POSTS };

#[test]
fn manual_actions_replace_the_data_layer() {
    check_manual(&NOTES);
    let ran = NOTES.on(&["a"], "soft", returning(STREAM));
    assert_status(&ran.result, BulkStatus::Success, 0);
    assert_eq!((ran.seen, ran.written), (vec!["archive a".to_owned()], 0));
    let note = NOTES.seed(&["b"]).remove(0);
    ash::destroy(Changeset::for_destroy(note, "soft", map! {}, ()), ()).unwrap();
    assert_eq!((seen()[0].as_str(), stored(Note::resource()).len()), ("archive b", 1));
}
