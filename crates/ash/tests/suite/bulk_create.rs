//! Bulk creates.

use crate::bulk_support::{
    Answer, Around, CREATE_ONLY, Callbacks, Hooks, INDEX_ONLY, PARTIAL_SUCCESS, TitleRecorder,
    check_answers, title,
};
use crate::support::{assert_error, clear, see, seen, stored, stored_values};
use ash::bulk::BulkStatus;
use ash::data_layer::ets::Ets;
use ash::notifier::Notification;
use ash::opts::BulkTransaction;
use ash::page::{Page, PageOpts};
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::resource::UpsertFields;
use ash::resource::change::{AtomicChange, AtomicValidation, BatchItem, Change};
use ash::resource::manual::{ManualBulkResult, ManualContext, ManualCreate, ManualResult};
use ash::resource::validation::Validation;
use ash::types::Atomic;
use ash::{BulkResult, Context, SubjectRef};

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

/// Adds texts to the title before and after the batch is written.
struct Surround;
impl Change for Surround {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        changesets
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        let change = |changeset: Changeset| {
            let title = format!("before_{}", changeset.get_attribute("title"));
            BatchItem::Ok(changeset.force_change_attribute("title", title))
        };
        changesets.into_iter().map(change).collect()
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        let change = |(_, record): (Changeset, Record)| {
            let title = format!("{}_after", title(&record));
            BatchItem::Ok(record.with("title", title))
        };
        results.into_iter().map(change).collect()
    }
}
/// Sets the second title atomically, which is the only way it can.
struct AtomicOnly;
impl Change for AtomicOnly {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        let suffix = changeset.get_argument("suffix");
        Ok(Atomic::Atomic(AtomicChange::set_on_create("title2", expr!(^suffix <> "_atomic"))))
    }
}
struct NotAtomic;
impl Change for NotAtomic {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::NotAtomic("this change cannot run atomically".into()))
    }
}
/// Validates whole batches, unless that is switched off.
pub struct BatchTitle {
    pub batch: bool,
}
/// Can only validate whole batches.
struct OnlyBatches;
impl Validation for OnlyBatches {
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        unreachable!()
    }
    fn has_validate(&self) -> bool {
        false
    }
    fn has_batch_validate(&self) -> bool {
        true
    }
    fn batch_validate(&self, changesets: Vec<Changeset>, context: &Context) -> Vec<Changeset> {
        BatchTitle { batch: true }.batch_validate(changesets, context)
    }
}
/// Can only validate updates.
struct AtomicOnlyValidation;
impl Validation for AtomicOnlyValidation {
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        unreachable!()
    }
    fn has_validate(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<Atomic<Vec<AtomicValidation>>> {
        Ok(Atomic::Atomic(vec![]))
    }
}
/// Has nothing to say about the records after a batch.
struct SilentAfterBatch;
impl Change for SilentAfterBatch {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        see(format!("after {}", results.len()));
        vec![]
    }
}
impl Validation for BatchTitle {
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        let SubjectRef::Changeset(changeset) = subject else { unreachable!() };
        see("validate");
        if changeset.get_attribute("title").to_string().contains("invalid") {
            return Err(AshError::invalid_attribute("title", "title is invalid"));
        }
        Ok(())
    }
    fn has_batch_validate(&self) -> bool {
        true
    }
    fn batch_callbacks(&self, _: &[Changeset], _: &Context) -> bool {
        self.batch
    }
    fn batch_validate(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        see(format!("batch_validate {}", changesets.len()));
        let validate = |changeset: Changeset| {
            if changeset.get_attribute("title").to_string().contains("invalid") {
                changeset.add_error(AshError::invalid_attribute("title", "title is invalid"))
            } else {
                changeset
            }
        };
        changesets.into_iter().map(validate).collect()
    }
}

resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :with_posts {
            argument :post_ids, {:array, :uuid}, allow_nil?: false, constraints: [min_length: 1]
            change manage_relationship(:post_ids, :posts, type: :append)
        }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :posts, Post, destination_attribute: :author_id, public?: true }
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
    multitenancy { strategy :attribute  attribute :org  global? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :before_action {
            change |changeset, _context| changeset.before_action(|changeset| {
                let title = format!("before_{}", changeset.get_attribute("title"));
                changeset.force_change_attribute("title", title)
            })
        }
        create :phase {
            change before_action(|changeset, _context| {
                let phase = format!("{:?}", changeset.phase);
                changeset.force_change_attribute("title", phase)
            })
        }
        create :before_transaction {
            change before_transaction(|changeset, _context| {
                let title = format!("before_{}", changeset.get_attribute("title"));
                Ok(changeset.force_change_attribute("title", title))
            })
        }
        create :after_action {
            change after_action(|_changeset, record, _context| {
                let title = format!("{}_after", title(&record));
                Ok(record.with("title", title))
            })
        }
        create :when_valid {
            change |changeset, _context| {
                let title = format!("{}_stuff", changeset.get_attribute("title"));
                changeset.force_change_attribute("title", title)
            } { only_when_valid? true }
        }
        create :with_argument {
            accept []
            argument :a_title, :string, allow_nil?: false
            change set_attribute(:title, ^arg(:a_title))
        }
        create :surround { change Surround }
        create :callbacks { change Callbacks }
        create :callbacks_where { change Callbacks { where attribute_equals(:title, "b") } }
        create :hooks { change Hooks::NOTE }
        create :around { change Around  change Callbacks }
        create :two_hooks { change Hooks::NOTE  change after_transaction(|_changeset, result, _context| {
            see("second");
            result
        }) }
        create :fail_action { change Hooks::FAIL_ACTION }
        create :fail_action_and_recover { change Hooks::FAIL_ACTION_AND_RECOVER }
        create :fail_transaction { change Hooks::FAIL_TRANSACTION }
        create :panic { change Hooks::PANIC }
        create :recover { change Hooks::RECOVER }
        create :replace { change Hooks::REPLACE }
        create :refuse_fail { validate attribute_does_not_equal(:title, "fail")  change Hooks::NOTE }
        create :related {
            argument :related_post_ids, {:array, :uuid}, allow_nil?: false
            change manage_relationship(:related_post_ids, :related_posts, type: :append)
        }
        create :nested {
            change after_action(|_changeset, record, _context| {
                let opts = Opts::new().notify(true).return_errors(true);
                let created = ash::bulk_create([map! { title: "nested" }], Post, "create", opts);
                assert!(created.is_success());
                let others: Vec<Record> = ash::read(Post, ())?.into_iter()
                    .filter(|post| post["id"] != record["id"]).collect();
                let opts = Opts::new().notify(true).strategy(&[ash::resource::BulkStrategy::Stream]);
                let updated = ash::bulk_update(others, "update", map! { title2: "nested" }, opts);
                assert!(updated.is_success());
                Ok(record)
            })
        }
        create :atomic_set {
            accept [:title]
            argument :suffix, :string, allow_nil?: false
            change atomic_set(:title2, expr(^arg(:suffix) <> "_computed"))
        }
        create :atomic_only { argument :suffix, :string, allow_nil?: false  change AtomicOnly }
        create :not_atomic { change NotAtomic }
        create :validate_batch { validate (BatchTitle { batch: true }) }
        create :validate_only_batches { validate OnlyBatches }
        create :validate_atomically { validate AtomicOnlyValidation }
        create :silent { change SilentAfterBatch }
        create :validate_one_by_one { validate (BatchTitle { batch: false }) }
        create :validate_where { validate (BatchTitle { batch: true }) { where match(:title, "check") } }
        create :validate_when_valid {
            validate |changeset, _context| {
                let SubjectRef::Changeset(changeset) = changeset else { return Ok(()) };
                if changeset.get_attribute("title") == Value::from("forced") {
                    return Err(AshError::invalid_attribute("title", "forced"));
                }
                Ok(())
            }
            validate (BatchTitle { batch: true }) { only_when_valid? true }
        }
        create :upsert {
            upsert? true
            upsert_identity :unique_title
            upsert_fields [:title2]
            change Hooks::NOTE
        }
        create :upsert_never {
            upsert? true
            upsert_identity :unique_title
            upsert_fields [:title2]
            upsert_condition expr(false)
            change Hooks::NOTE
        }
        create :upsert_unless_actor {
            upsert? true
            upsert_condition expr(upsert_conflict(:title) != ^actor(:title))
        }
    }
    identities { identity :unique_title, [:title], pre_check_with: Blog }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :title2, :string, public?: true
        attribute :title3, :string, public?: true
        attribute :org, :string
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

fn titles<const N: usize>(titles: [&str; N]) -> Vec<Map> {
    titles.into_iter().map(|title| map! { title: title }).collect()
}
fn returning() -> Opts {
    Opts::new().return_records(true).return_errors(true).sorted(true).stop_on_error(true)
}
fn created_titles(result: &BulkResult) -> Vec<String> {
    result.records.as_ref().expect("records").iter().map(title).collect()
}
fn stored_titles() -> Vec<String> {
    stored_values(Post::resource(), "title").iter().map(|t| t.as_str().unwrap().into()).collect()
}
fn errors(result: &BulkResult) -> &[AshError] {
    result.errors.as_deref().expect("errors")
}
#[track_caller]
fn assert_status(result: &BulkResult, status: BulkStatus, error_count: usize) {
    assert_eq!((result.status, result.error_count), (status, error_count), "{result:?}");
}

// ----------------------------------------------------------------------------------------- Basics

#[test]
fn returns_what_was_asked_for() {
    let result = ash::bulk_create(titles(["a", "b"]), Post, "create", returning());
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(created_titles(&result), ["a", "b"]);
    assert_eq!(result.errors.unwrap(), []);
    assert!(result.notifications.is_none());
    for record in result.records.unwrap() {
        assert!(record.get_metadata("bulk_create_index").is_some());
        assert!(record.get_metadata("bulk_action_ref").is_none());
    }

    let result = ash::bulk_create(titles(["c"]), Post, "create", ());
    assert_status(&result, BulkStatus::Success, 0);
    assert!(result.records.is_none() && result.errors.is_none() && result.notifications.is_none());
    assert_eq!(stored_titles(), ["a", "b", "c"]);
    assert!(seen().is_empty());

    let result = ash::bulk_create(Vec::<Map>::new(), Post, "hooks", returning());
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(result.records.unwrap().len(), 0);
    assert!(seen().is_empty());
}

#[test]
fn accepts_any_iterator() {
    let inputs = (0..7).map(|i| map! { title: format!("t{i}") });
    let opts = returning().batch_size(3).max_concurrency(4);
    let result = ash::bulk_create(inputs, Post, "create", opts);
    assert_eq!(created_titles(&result), ["t0", "t1", "t2", "t3", "t4", "t5", "t6"]);
}

#[test]
fn hooks_and_changes_run() {
    let run = |action: &str| {
        let result = ash::bulk_create(titles(["a", "b"]), Post, action, returning());
        assert_status(&result, BulkStatus::Success, 0);
        created_titles(&result)
    };
    assert_eq!(run("before_action"), ["before_a", "before_b"]);
    assert_eq!(run("phase"), ["BeforeAction", "BeforeAction"]);
    assert_eq!(run("before_transaction"), ["before_a", "before_b"]);
    assert_eq!(run("after_action"), ["a_after", "b_after"]);
    assert_eq!(run("when_valid"), ["a_stuff", "b_stuff"]);
    assert_eq!(run("surround"), ["before_a_after", "before_b_after"]);
    assert_eq!(run("silent"), ["a", "b"]);
    assert_eq!(seen(), ["after 2"]);
    for (action, expected) in [("surround", "before_c_after"), ("silent", "c")] {
        let single = Changeset::for_create(Post, action, map! { title: "c" }, ());
        assert_eq!(title(&ash::create(single, ()).unwrap()), expected);
    }

    let inputs = [map! { a_title: "a" }, map! { a_title: "b" }];
    let result = ash::bulk_create(inputs, Post, "with_argument", returning());
    assert_eq!(created_titles(&result), ["a", "b"]);
}

#[test]
fn callbacks_run_once_per_batch() {
    let run = |action: &str| {
        let opts = Opts::new().batch_size(2).actor("me");
        let result = ash::bulk_create(titles(["a", "b", "c"]), Post, action, opts);
        assert_status(&result, BulkStatus::Success, 0);
        seen()
    };
    let callbacks = |count: usize| {
        [
            format!("batch_change {count} \"me\""),
            format!("before_batch {count} \"me\" BeforeAction"),
            format!("after_batch {count} \"me\" AfterAction"),
        ]
    };
    assert_eq!(run("callbacks"), [callbacks(2), callbacks(1)].concat());
    assert_eq!(run("callbacks_where"), callbacks(1));

    // Without another implementation, a single create is a batch of one.
    let changeset =
        Changeset::for_create(Post, "callbacks", map! { title: "d" }, Opts::new().actor("me"));
    ash::create(changeset, ()).unwrap();
    assert_eq!(seen()[..3], callbacks(1));
}

#[test]
fn hooks_around_the_action_run_for_each_record() {
    let result = ash::bulk_create(titles(["a", "b"]), Post, "around", returning().notify(true));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(created_titles(&result), ["a", "b"]);
    let seen = seen();
    for (what, times) in [
        ("batch_change 2", 1),
        ("transaction starts", 2),
        ("before_batch 1", 2),
        ("after_batch 1", 2),
        ("action ends true", 2),
        ("transaction ends true", 2),
        ("notified", 2),
    ] {
        assert_eq!(count(&seen, what), times, "{what}: {seen:?}");
    }
    let run = |opts: Opts| {
        let result = ash::bulk_create(titles(["a", "fail", "b"]), Post, "around", opts);
        (result.error_count, result.records.map(|records| records.len()))
    };
    assert_eq!(run(returning().stop_on_error(false)), (1, Some(2)));
    assert_eq!(run(returning()).0, 1);
}

#[test]
fn whole_batches_are_validated() {
    let run = |action: &str, inputs: Vec<Map>| {
        let result = ash::bulk_create(inputs, Post, action, returning().stop_on_error(false));
        (created_titles(&result), result.error_count, seen())
    };
    let created = |titles: &[&str]| titles.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(
        run("validate_batch", titles(["a", "invalid", "b"])),
        (created(&["a", "b"]), 1, created(&["batch_validate 3"]))
    );
    assert_eq!(
        run("validate_only_batches", titles(["a", "invalid"])),
        (created(&["a"]), 1, created(&["batch_validate 2"]))
    );
    assert_eq!(
        run("validate_one_by_one", titles(["a", "invalid"])),
        (created(&["a"]), 1, created(&["validate", "validate"]))
    );
    assert_eq!(
        run("validate_where", titles(["check", "invalid", "check too"])),
        (created(&["check", "invalid", "check too"]), 0, created(&["batch_validate 2"]))
    );
    assert_eq!(
        run("validate_when_valid", titles(["a", "forced", "b"])),
        (created(&["a", "b"]), 1, created(&["batch_validate 2"]))
    );
}

#[test]
fn atomics_are_applied_to_each_record() {
    for (action, end) in [("atomic_set", "computed"), ("atomic_only", "atomic")] {
        let inputs = [map! { title: "a", suffix: "x" }, map! { title: "b", suffix: "y" }];
        let result = ash::bulk_create(inputs, Post, action, returning());
        assert_status(&result, BulkStatus::Success, 0);
        let records = result.records.unwrap();
        assert_eq!(records[0]["title2"], Value::from(format!("x_{end}")));
        assert_eq!(records[1]["title2"], Value::from(format!("y_{end}")));
    }
    let result = ash::bulk_create(titles(["a"]), Post, "not_atomic", returning());
    assert_status(&result, BulkStatus::Error, 1);
    let result = ash::bulk_create(titles(["a", "b"]), Post, "validate_atomically", returning());
    assert_eq!(errors(&result)[0].class(), ErrorClass::Framework);
    assert!(errors(&result)[0].to_string().contains("Create actions cannot be made atomic"));
}

#[test]
fn the_context_reaches_reads_of_the_results() {
    let context = map! {
        caller: "value",
        shared: map! { tag: "shared" },
        private: map! { "marked?": true },
    };
    let result = ash::bulk_create(
        titles(["a"]),
        Watched,
        "create",
        Opts::new().return_records(true).context(context).load("own_title"),
    );
    assert_status(&result, BulkStatus::Success, 0);
    let seen = seen();
    let expected = "\"value\" \"shared\" true";
    assert!(!seen.is_empty() && seen.iter().all(|seen| seen == expected), "{seen:?}");
}
resource! {
    pub Watched, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    preparations {
        prepare |query, _context| {
            let value = |key: &str| query.context.get_atom(key).cloned().unwrap_or_default();
            let marked = query.private.extra.get_atom("marked?").cloned().unwrap_or_default();
            see(format!("{:?} {:?} {marked:?}", value("caller"), value("tag")));
            query
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    calculations { calculate :own_title, :string, expr(title) }
}

// ----------------------------------------------------------------------------------------- Errors

#[test]
fn errors_are_counted_and_returned_on_request() {
    let invalid = || [map! { title: "a" }, map! { title: map! { foo: "bar" } }];
    let opts = Opts::new().stop_on_error(false);
    let run = |opts: Opts| ash::bulk_create(invalid(), Post, "when_valid", opts);

    let result = run(opts.clone().return_records(true));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert!(result.errors.is_none());
    assert_eq!(created_titles(&result), ["a_stuff"]);

    let result = run(opts.clone().return_errors(true));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert!(result.records.is_none());
    let error = &errors(&result)[0];
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert_eq!(error.errors()[0].path(), [Value::from(1)], "{error:?}");

    let result = run(Opts::new().return_errors(true).stop_on_error(true));
    assert_status(&result, BulkStatus::Error, 1);
}

#[test]
fn results_can_be_turned_into_errors() {
    let run = |title: Value, return_errors: bool| {
        let opts = Opts::new().return_errors(return_errors);
        ash::bulk_create([map! { title: title }], Post, "create", opts).into_result()
    };
    assert!(run("a".into(), true).is_ok());
    assert_error(run(Value::Nil, true), "title is required");
    assert_error(run(Value::Nil, false), "due to `return_errors?` being set to `false`");
}

#[test]
fn unknown_and_unsuitable_actions_are_refused() {
    let result = ash::bulk_create(titles(["a"]), Post, "nothing", ());
    assert_eq!(result.status, BulkStatus::Error);
    let result = ash::bulk_create(titles(["a"]), Post, "update", ());
    assert_eq!(result.status, BulkStatus::Error);
}

// -------------------------------------------------------------------------- After transaction hooks

#[test]
fn hooks_run_after_each_batch() {
    let result = ash::bulk_create(
        titles(["a", "b", "c"]),
        Post,
        "two_hooks",
        returning().batch_size(2).notify(true),
    );
    assert_status(&result, BulkStatus::Success, 0);
    let batch = |titles: &[&str]| {
        let actions = titles.iter().map(|t| format!("action {t}"));
        let hooks = titles.iter().flat_map(|t| [format!("transaction {t}"), "second".into()]);
        actions.chain(hooks).collect::<Vec<_>>()
    };
    // The latest notification is sent first.
    let sent: Vec<String> = ["c", "b", "a"].iter().map(|t| format!("notified {t}")).collect();
    assert_eq!(seen(), [batch(&["a", "b"]), batch(&["c"]), sent].concat());
}

#[test]
fn hooks_run_with_all_options() {
    let author = ash::create_input(Author, map! { name: "fred" }, ()).unwrap();
    let inputs = ["a", "b", "c", "d", "e"].map(|t| map! { title: t, author_id: &author["id"] });
    let options: [fn(Opts) -> Opts; 5] = [
        |opts| opts,
        |opts| opts.return_records(true),
        |opts| opts.return_records(true).return_errors(true),
        |opts| opts.return_records(true).return_notifications(true),
        |opts| opts.return_records(true).notify(true),
    ];
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        for options in options {
            clear(Post::resource());
            seen();
            let opts = options(Opts::new().batch_size(2).transaction(transaction).load("author"));
            let result = ash::bulk_create(inputs.clone(), Post, "hooks", opts.clone());
            assert_status(&result, BulkStatus::Success, 0);
            let seen = seen();
            assert_eq!((count(&seen, "transaction"), stored_titles().len()), (5, 5));
            assert_eq!(count(&seen, "notified"), if opts.notify == Some(true) { 5 } else { 0 });
            assert_eq!(result.errors, opts.return_errors.map(|_| vec![]));
            let notifications = result.notifications.map(|notifications| notifications.len());
            assert_eq!(notifications, opts.return_notifications.map(|_| 5));
            let records = result.records.unwrap_or_default();
            assert_eq!(records.len(), if opts.return_records.is_some() { 5 } else { 0 });
            for record in records {
                assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
            }
        }
    }
    let result = ash::bulk_create(titles(["a", "b"]), Post, "replace", returning());
    assert_eq!(created_titles(&result), ["a replaced", "b replaced"]);
    let invalid = || (0..2).map(|_| map! { title: map! { foo: "bar" } });
    let result = ash::bulk_create(invalid(), Post, "replace", returning().stop_on_error(false));
    assert_status(&result, BulkStatus::Error, 2);
    assert!(errors(&result).iter().all(|e| e.to_string().contains("custom error from hook")));
    seen();
    ash::bulk_create(invalid(), Post, "hooks", Opts::new().stop_on_error(false));
    assert_eq!(seen(), ["transaction error Invalid"; 2]);
}

#[test]
fn hooks_run_for_refused_records() {
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let run = |opts: Opts| {
            run_five("refuse_fail", map! { title: "fail" }, opts.transaction(transaction))
        };
        // The third record is refused together with its batch.
        let (result, seen, stored) = run(returning());
        assert_status(&result, BulkStatus::PartialSuccess, 1);
        assert_eq!(seen[2..], ["transaction a", "transaction b", "transaction error Invalid"]);
        assert_eq!(stored, ["a", "b"]);

        let (result, seen, stored) = run(returning().stop_on_error(false));
        assert_status(&result, BulkStatus::PartialSuccess, 1);
        assert_eq!(created_titles(&result), ["a", "b", "c", "e"]);
        assert_eq!((count(&seen, "transaction"), count(&seen, "transaction error")), (5, 1));
        assert_eq!(stored, ["a", "b", "c", "e"]);
    }
}

/// Runs an action on five records in batches of two, the fourth one of which has a problem.
fn run_five(action: &str, fourth: Map, opts: Opts) -> (BulkResult, Vec<String>, Vec<String>) {
    let mut inputs = titles(["a", "b", "c", "?", "e"]);
    inputs[3] = fourth;
    clear(Post::resource());
    seen();
    let result = ash::bulk_create(inputs, Post, action, opts.batch_size(2));
    (result, seen(), stored_titles())
}
fn count(seen: &[String], what: &str) -> usize {
    seen.iter().filter(|seen| seen.starts_with(what)).count()
}

#[test]
fn hooks_can_fail_after_the_transaction() {
    for action in ["fail_transaction", "panic"] {
        let fail = || map! { title: "fail" };
        let (result, seen, stored) = run_five(action, fail(), returning());
        assert_status(&result, BulkStatus::PartialSuccess, 1);
        assert_eq!(errors(&result).len(), 1);
        assert_eq!(count(&seen, "transaction failed"), 1);
        assert_eq!(count(&seen, "transaction"), 4);
        // The record is there already.
        assert_eq!(stored, ["a", "b", "c", "fail"]);

        let (result, _, stored) = run_five(action, fail(), returning().stop_on_error(false));
        assert_status(&result, BulkStatus::PartialSuccess, 1);
        assert_eq!(result.records.unwrap().len(), 4);
        assert_eq!(stored.len(), 5);

        let all = titles(["fail", "fail", "fail"]);
        let result = ash::bulk_create(all, Post, action, returning().stop_on_error(false));
        assert_status(&result, BulkStatus::Error, 3);
    }
    let result = ash::bulk_create(titles(["fail"]), Post, "panic", returning());
    assert!(errors(&result)[0].to_string().contains("Hook intentionally raised exception"));

    // The hooks of the records that follow do not run anymore.
    seen();
    ash::bulk_create(titles(["a", "fail", "b"]), Post, "fail_transaction", returning());
    assert_eq!(count(&seen(), "transaction"), 2);
}

#[test]
fn hooks_can_turn_errors_into_records() {
    let author = ash::create_input(Author, map! { name: "fred" }, ()).unwrap();
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        for sorted in [true, false] {
            let opts = returning().transaction(transaction).sorted(sorted).load("author");
            let before = stored_titles().len();
            let inputs = ["a", "b", "c", "", "e"]
                .map(|title| map! { title: title, author_id: &author["id"] });
            let result = ash::bulk_create(inputs, Post, "recover", opts.batch_size(2));
            assert_status(&result, BulkStatus::Success, 0);
            let mut created = created_titles(&result);
            if !sorted {
                created.sort();
                assert_eq!(created, ["a", "b", "c", "e", "recovered"]);
            } else {
                assert_eq!(created, ["a", "b", "c", "recovered", "e"]);
            }
            for record in result.records.unwrap() {
                assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
            }
            assert_eq!(stored_titles().len(), before + 4);
        }
    }
}

#[test]
fn hooks_run_after_failures_of_actions() {
    let fail = || map! { title: "fail" };
    let (result, seen, stored) = run_five("fail_action", fail(), returning());
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert_eq!(count(&seen, "transaction error Invalid"), 1);
    // This data layer has no transactions.
    assert_eq!(stored, ["a", "b", "c", "fail"]);

    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let opts = returning().transaction(transaction);
        let (result, _, stored) = run_five("fail_action_and_recover", fail(), opts);
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(created_titles(&result), ["a", "b", "c", "recovered", "e"]);
        assert_eq!(stored, ["a", "b", "c", "e", "fail"]);
    }
}

// ------------------------------------------------------------------------------------ Transactions

resource! {
    pub Order, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true  transaction_group :bulk_create_orders }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :hooks { change Hooks::NOTE }
        create :fail_action { change Hooks::FAIL_ACTION }
        create :fail_transaction { change Hooks::FAIL_TRANSACTION }
        create :in_transaction {
            change after_action(|_changeset, record, _context| {
                see(format!("inside {}", ash::data_layer::in_transaction(record.resource)));
                Ok(record)
            })
            change after_transaction(|changeset, result, _context| {
                see(format!("after {}", ash::data_layer::in_transaction(changeset.resource)));
                result
            })
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}
fn orders() -> Vec<String> {
    stored_values(Order::resource(), "title").iter().map(|t| t.as_str().unwrap().into()).collect()
}

#[test]
fn batches_and_all_records_can_have_a_transaction() {
    let run = |transaction: Option<BulkTransaction>| {
        let opts = Opts { transaction, ..Opts::new().batch_size(1) };
        assert!(ash::bulk_create(titles(["a"]), Order, "in_transaction", opts).is_success());
        seen()
    };
    assert_eq!(run(None), ["inside true", "after false"]);
    assert_eq!(run(Some(BulkTransaction::Batch)), ["inside true", "after false"]);
    assert_eq!(run(Some(BulkTransaction::All)), ["inside true", "after true"]);
    assert_eq!(run(Some(BulkTransaction::None)), ["inside false", "after false"]);
}

#[test]
fn failed_batches_are_rolled_back() {
    let inputs = || titles(["a", "b", "c", "fail", "e"]);
    let opts = |transaction| returning().batch_size(2).transaction(transaction).notify(true);
    let run = |action: &str, opts: Opts| {
        let before = orders().len();
        let result = ash::bulk_create(inputs(), Order, action, opts);
        let created = orders().len() - before;
        (result, seen(), created)
    };

    let (result, seen, created) = run("fail_action", opts(BulkTransaction::Batch));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert_eq!(created, 2);
    // The hooks run for the two records of the first batch, and for the one that failed.
    assert_eq!((count(&seen, "transaction"), count(&seen, "transaction error")), (3, 1));
    assert_eq!(count(&seen, "notified"), 2);
    let all_fail = titles(["fail 1", "fail 2", "fail 3", "fail 4"]);
    let result = ash::bulk_create(all_fail, Order, "fail_action", opts(BulkTransaction::Batch));
    assert_status(&result, BulkStatus::Error, 1);
    assert_eq!((orders().len(), count(&crate::support::seen(), "transaction error")), (2, 1));

    // All records of the failed batch count as failed when the others go on.
    let (result, seen, created) =
        run("fail_action", opts(BulkTransaction::Batch).stop_on_error(false));
    assert_status(&result, BulkStatus::PartialSuccess, 2);
    assert_eq!(created_titles(&result), ["a", "b", "e"]);
    assert_eq!((created, count(&seen, "transaction error")), (3, 2));

    for action in ["fail_action", "fail_transaction"] {
        let (result, seen, created) = run(action, opts(BulkTransaction::All));
        assert_status(&result, BulkStatus::Error, 1);
        assert_eq!(errors(&result).len(), 1);
        assert_eq!((created, count(&seen, "notified")), (0, 0), "{action}");
        let hooks = if action == "fail_action" { 2 } else { 4 };
        assert_eq!(count(&seen, "transaction"), hooks, "{action}");
    }

    // The hooks after the transaction can not undo it.
    let (result, seen, created) = run("fail_transaction", opts(BulkTransaction::Batch));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert_eq!((created, count(&seen, "transaction")), (4, 4));
}

// ------------------------------------------------------------------------------------- Concurrency

resource! {
    pub Shared, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :nested {
            change after_action(|_changeset, record, _context| {
                let input = map! { title: "nested", text: format!("by {}", title(&record)) };
                ash::create_input(Shared, input, ())?;
                Ok(record)
            })
        }
        update :slow {
            require_atomic? false
            change |changeset, _context| {
                let thread = format!("{:?}", std::thread::current().id());
                std::thread::sleep(std::time::Duration::from_millis(5));
                changeset.force_change_attribute("text", thread)
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :text, :string, public?: true
    }
}

#[test]
fn batches_can_run_at_the_same_time() {
    let expected: Vec<String> = (10..30).map(|i| format!("t{i}")).collect();
    let opts = || returning().batch_size(3).max_concurrency(4).return_notifications(true);
    let inputs = expected.iter().map(|title| map! { title: &**title });
    let result = ash::bulk_create(inputs, Shared, "nested", opts());
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(created_titles(&result), expected);
    // Notifications of nested actions arrive here as well.
    assert_eq!(result.notifications.unwrap().len(), 40);
    assert_eq!(stored(Shared::resource()).len(), 40);

    let stream = [ash::resource::BulkStrategy::Stream];
    let records = result.records.unwrap();
    let result = ash::bulk_update(records, "slow", map! {}, opts().strategy(&stream));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(created_titles(&result), expected);
    let threads: std::collections::HashSet<String> =
        result.records.as_ref().unwrap().iter().map(|r| r["text"].to_string()).collect();
    assert!(threads.len() > 1, "{threads:?}");

    let result = ash::bulk_destroy(Shared, "destroy", map! {}, opts().strategy(&stream));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!((result.records.unwrap().len(), stored(Shared::resource()).len()), (40, 0));
    assert!(seen().is_empty());
}

// ----------------------------------------------------------------------------------------- Upserts

fn versions(title2: &str, title3: &str) -> Vec<Map> {
    let input = |title: &str| map! { title: title, title2: title2, title3: title3 };
    ["a", "b", "c"].map(input).into()
}
fn upsert_opts(fields: UpsertFields) -> Opts {
    returning().upsert(true).upsert_identity("unique_title").upsert_fields(fields)
}
/// The second and third titles of the records of a result.
fn seconds_and_thirds(result: &BulkResult) -> Vec<(Value, Value)> {
    let records = result.records.as_ref().unwrap().iter();
    records.map(|r| (r["title2"].clone(), r["title3"].clone())).collect()
}

#[test]
fn upserts_only_replace_the_given_fields() {
    let names = |names: &[&str]| names.iter().map(|n| Atom::new(n)).collect::<Vec<_>>();
    let both = ("changed", "changed");
    let second = ("changed", "old");
    let cases = [
        (UpsertFields::Fields(names(&["title2"])), second),
        (UpsertFields::Replace(names(&["title2"])), second),
        (UpsertFields::ReplaceAll, both),
        (UpsertFields::ReplaceAllExcept(names(&["title", "title3"])), second),
    ];
    for (fields, (title2, title3)) in cases {
        clear(Post::resource());
        let first = ash::bulk_create(versions("old", "old"), Post, "create", returning());
        assert_status(&first, BulkStatus::Success, 0);
        let opts = upsert_opts(fields.clone());
        let result = ash::bulk_create(versions("changed", "changed"), Post, "create", opts);
        assert_status(&result, BulkStatus::Success, 0);
        let expected = vec![(Value::from(title2), Value::from(title3)); 3];
        assert_eq!(seconds_and_thirds(&result), expected, "{fields:?}");
        assert_eq!(stored(Post::resource()).len(), 3);
    }
    let result = ash::bulk_create(versions("x", "x"), Post, "create", returning().upsert(true));
    assert!(errors(&result)[0].to_string().contains("`upsert_fields` must be specified"));

    // Neither the fields of the identity nor the tenant are replaced.
    let opts = upsert_opts(UpsertFields::ReplaceAll).tenant("acme");
    let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, opts);
    let replaced = changeset.private.upsert_fields.unwrap();
    assert!(replaced.contains(&atom!("title2")), "{replaced:?}");
    assert!(!replaced.contains(&atom!("title")) && !replaced.contains(&atom!("org")));

    // Each tenant has its own records, and keeps them.
    clear(Post::resource());
    for title2 in ["old", "new"] {
        for tenant in ["acme", "other"] {
            let opts = upsert_opts(UpsertFields::ReplaceAll).tenant(tenant);
            let result = ash::bulk_create(versions(title2, title2), Post, "create", opts);
            assert_status(&result, BulkStatus::Success, 0);
            let records = result.records.unwrap();
            assert!(records.iter().all(|record| record["org"] == Value::from(tenant)));
        }
        let found = stored(Post::resource());
        assert_eq!(found.len(), 6);
        assert!(found.iter().all(|record| record["title2"] == Value::from(title2)));
    }
}

#[test]
fn upsert_conditions_skip_records() {
    ash::bulk_create(versions("old", "old"), Post, "create", ());
    let fields = || upsert_opts(UpsertFields::Fields(vec![Atom::new("title2")]));
    let condition = || expr!(upsert_conflict(:title) != "c");
    let run = |action: &str, opts: Opts| {
        let result = ash::bulk_create(versions("new", "new"), Post, action, opts);
        assert_status(&result, BulkStatus::Success, 0);
        result
    };
    assert_eq!(created_titles(&run("create", fields().upsert_condition(condition()))), ["a", "b"]);
    let actor = map! { title: "a" };
    let result = run("upsert_unless_actor", fields().actor(actor));
    assert_eq!(created_titles(&result), ["b", "c"]);

    let never = || fields().upsert_condition(expr!(false));
    assert!(run("create", never()).records.unwrap().is_empty());
    let result = run("create", never().return_skipped_upsert(true));
    assert_eq!(created_titles(&result), ["a", "b", "c"]);
    // They are returned as they are stored.
    let opts = never().return_skipped_upsert(true);
    let result = ash::bulk_create(versions("newest", "newest"), Post, "create", opts);
    let seconds: Vec<Value> = seconds_and_thirds(&result).into_iter().map(|(v, _)| v).collect();
    assert_eq!(seconds, ["new", "new", "new"].map(Value::from));
    assert_eq!(stored(Post::resource()).len(), 3);
}

#[test]
fn hooks_run_for_upserts() {
    let run = |action: &str, titles: &[&str], opts: Opts| {
        let inputs: Vec<Map> = titles.iter().map(|t| map! { title: *t, title2: "new" }).collect();
        let result = ash::bulk_create(inputs, Post, action, opts.batch_size(2));
        assert_status(&result, BulkStatus::Success, 0);
        let hooks = count(&seen(), "transaction");
        for record in result.records.as_ref().unwrap() {
            let skipped = action == "upsert_never" && ["a", "b", "c"].contains(&&*title(record));
            assert_eq!(record["title2"], Value::from(if skipped { "old" } else { "new" }));
        }
        (created_titles(&result), hooks)
    };
    let created = |titles: &[&str]| titles.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(run("upsert", &["a", "b", "c"], returning()), (created(&["a", "b", "c"]), 3));
    let ids = stored_values(Post::resource(), "id");
    let forget_changes = || {
        let opts = Opts::new().strategy(&[ash::resource::BulkStrategy::Atomic]);
        assert!(ash::bulk_update(Post, "update", map! { title2: "old" }, opts).is_success());
    };
    forget_changes();
    assert_eq!(
        run("upsert", &["a", "x", "b", "y", "c"], returning()),
        (created(&["a", "x", "b", "y", "c"]), 5)
    );
    let after = stored_values(Post::resource(), "id");
    assert!(after.len() == 5 && ids.iter().all(|id| after.contains(id)));
    forget_changes();

    // Skipped records are not returned, and no hooks run for them.
    assert_eq!(run("upsert_never", &["a", "z", "b"], returning()), (created(&["z"]), 1));
    let opts = returning().return_skipped_upsert(true);
    assert_eq!(run("upsert_never", &["a", "w", "b"], opts), (created(&["a", "w", "b"]), 3));
    let old = stored_values(Post::resource(), "title2");
    assert_eq!(old.iter().filter(|title2| **title2 == Value::from("old")).count(), 5);
}

resource! {
    pub Product, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept [:gtin, :title]
        defaults [:read]
        create :create {
            primary? true
            argument :price, :map
            change manage_relationship(:price, type: :create)
            upsert? true
            upsert_fields {:replace_all_except, [:gtin, :id, :inserted_at]}
            upsert_identity :unique_gtin
            upsert_condition expr(false)
        }
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :gtin, :string, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        timestamps()
    }
    relationships { has_one :price, Price, public?: true }
    identities { identity :unique_gtin, [:gtin], pre_check_with: Blog }
}
resource! {
    pub Price, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept [:max, :min]
        defaults [:read]
        create :create {
            primary? true
            upsert? true
            upsert_fields {:replace_all_except, [:inserted_at]}
        }
    }
    attributes {
        attribute :max, :integer, public?: true
        attribute :min, :integer, public?: true
        timestamps()
    }
    relationships { belongs_to :product, Product, allow_nil?: false, primary_key?: true }
}

#[test]
fn relationships_of_skipped_upserts_are_not_managed() {
    let run = |min: i64| {
        let input = map! { gtin: "123", title: "Gum", price: map! { min: min, max: 456 } };
        let result = ash::bulk_create([input], Product, "create", returning());
        assert_status(&result, BulkStatus::Success, 0);
        result.records.unwrap()
    };
    let product = run(123).remove(0);
    assert_eq!(product.related("price").unwrap()["min"], Value::from(123));
    assert!(run(234).is_empty());
    assert_eq!(stored_values(Price::resource(), "min"), [Value::from(123)]);
}

// ----------------------------------------------------------------------- Notifications and loading

#[test]
fn notifications_are_sent_or_returned() {
    let author = ash::create_input(Author, map! { name: "fred" }, ()).unwrap();
    let inputs = |titles: &[&str]| -> Vec<Map> {
        titles.iter().map(|t| map! { title: *t, author_id: &author["id"] }).collect()
    };
    let check = |notifications: &[Notification]| {
        for notification in notifications {
            let data = notification.data.as_ref().unwrap();
            assert_eq!(data.related("author").expect("loaded")["name"], Value::from("fred"));
        }
        notifications.len()
    };
    let all = inputs(&["a", "b", "c", "d", "e"]);
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let opts = || Opts::new().batch_size(2).transaction(transaction).load("author");
        let result = ash::bulk_create(all.clone(), Post, "create", opts().notify(true));
        assert!(result.notifications.is_none() && result.records.is_none());
        assert_eq!(seen(), ["e", "d", "c", "b", "a"].map(|t| format!("notified {t} by fred")));

        for returned in [true, false] {
            let opts = opts().return_notifications(true).return_records(returned);
            let result = ash::bulk_create(all.clone(), Post, "create", opts);
            assert_eq!(check(&result.notifications.unwrap()), 5);
            assert_eq!(result.records.is_some(), returned);
            assert!(seen().is_empty());
        }
    }
    let some = inputs(&["a", "b", "c", "fail", "e"]);
    let opts = || Opts::new().batch_size(2).load("author").stop_on_error(true);
    let result = ash::bulk_create(some.clone(), Post, "fail_action", opts().notify(true));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    let notified = seen();
    assert_eq!(count(&notified, "notified"), 2);
    assert_eq!(notified.iter().filter(|seen| seen.ends_with(" by fred")).count(), 2);
    let result = ash::bulk_create(some, Post, "fail_action", opts().return_notifications(true));
    assert_eq!(check(&result.notifications.unwrap()), 2);
}

#[test]
fn bulk_actions_can_be_nested() {
    ash::bulk_create(titles(["x", "y"]), Post, "create", ());
    let opts = Opts::new().notify(true).return_errors(true);
    let result = ash::bulk_create(titles(["outer"]), Post, "nested", opts);
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(stored_titles(), ["nested", "outer", "x", "y"]);
    assert_eq!(count(&seen(), "notified"), 5);
}

fn as_page(value: &Value) -> &Page {
    let Value::Opaque(page) = value else { panic!("not a page: {value:?}") };
    page.downcast_ref().expect("a page")
}

#[test]
fn relationships_can_be_loaded() {
    let post = |title: &str| ash::create_input(Post, map! { title: title }, ()).unwrap();
    let (first, second) = (post("Post 1"), post("Post 2"));
    let ids = || list![&second["id"], &first["id"]];
    let sorted = || Query::new(Post).sort("title").select(&["title"]);

    let author = |load: Query| {
        let input = map! { name: "Author", post_ids: ids() };
        let opts = returning().load(("posts", load));
        let result = ash::bulk_create([input], Author, "with_posts", opts);
        assert_status(&result, BulkStatus::Success, 0);
        result.records.unwrap()[0]["posts"].clone()
    };
    let related = |load: Query| {
        let input = map! { title: "Title", related_post_ids: ids() };
        let opts = returning().load(("related_posts", load));
        let result = ash::bulk_create([input], Post, "related", opts);
        assert_status(&result, BulkStatus::Success, 0);
        result.records.unwrap()[0]["related_posts"].clone()
    };
    let loads: [&dyn Fn(Query) -> Value; 2] = [&author, &related];
    for load in loads {
        let found: Vec<Record> = load(sorted())
            .into_list()
            .unwrap()
            .into_iter()
            .filter_map(Value::into_record)
            .collect();
        assert_eq!(found.iter().map(title).collect::<Vec<_>>(), ["Post 1", "Post 2"]);

        let page = load(sorted().page(PageOpts::new().limit(1).count(true)));
        let page = as_page(&page);
        assert_eq!((title(&page.results[0]), page.count), ("Post 1".into(), Some(2)));
        assert!(page.more);
        let keyset = page.results[0].get_metadata("keyset").unwrap().clone();
        let next = PageOpts::new().limit(1).count(true).after(keyset.as_str().unwrap());
        let page = load(sorted().page(next));
        let page = as_page(&page);
        assert_eq!((title(&page.results[0]), page.count), ("Post 2".into(), Some(2)));
        assert!(!page.more);
        assert_eq!((page.after.as_deref(), page.before.as_deref()), (keyset.as_str(), None));
    }
}

// ------------------------------------------------------------------------------------ Multitenancy

resource! {
    pub TagLink, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { attribute :org, :string, allow_nil?: false, primary_key?: true }
    relationships {
        belongs_to :source_tag, Tag, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_tag, Tag, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub Tag, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :related {
            argument :related_tags, {:array, :string}, allow_nil?: false
            change manage_relationship(:related_tags,
                on_lookup: :relate, on_no_match: :create, value_is_key: :name, use_identities: [:name])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :org, :string, allow_nil?: false
    }
    identities { identity :name, [:name], pre_check_with: Blog }
    relationships {
        many_to_many :related_tags, Tag,
            through: TagLink,
            source_attribute_on_join_resource: :source_tag_id,
            destination_attribute_on_join_resource: :destination_tag_id,
            public?: true
    }
}

#[test]
fn tenants_are_applied() {
    let result = ash::bulk_create(titles(["a"]), Post, "create", returning().tenant("acme"));
    let record = &result.records.as_ref().unwrap()[0];
    assert_eq!(record["org"], Value::from("acme"));
    assert_eq!(record.get_metadata("tenant"), Some(&Value::from("acme")));

    let result = ash::bulk_create([map! { name: "a" }], Tag, "create", returning());
    assert_status(&result, BulkStatus::Error, 1);
    assert!(errors(&result)[0].to_string().contains("tenant"));

    let tenant = || Opts::new().tenant("acme");
    ash::create_input(Tag, map! { name: "foo" }, tenant()).unwrap();
    ash::create_input(Tag, map! { name: "foo" }, Opts::new().tenant("other")).unwrap();
    for name in ["tag 1", "tag 2"] {
        let input = map! { name: name, related_tags: ["foo", "bar"] };
        let load = ("related_tags", Query::new(Tag).sort("name"));
        let opts = returning().tenant("acme").load(load);
        let result = ash::bulk_create([input], Tag, "related", opts);
        assert_status(&result, BulkStatus::Success, 0);
        let names: Vec<Value> = result.records.unwrap()[0]
            .related_list("related_tags")
            .iter()
            .map(|t| t["name"].clone())
            .collect();
        assert_eq!(names, ["bar", "foo"].map(Value::from));
    }
    assert_eq!(stored(Tag::resource()).len(), 5);

    let related = |name: &str, page: PageOpts| {
        let input = map! { name: name, related_tags: ["foo", "bar"] };
        let query = Query::new(Tag).sort("name").select(&["name"]).page(page.limit(1).count(true));
        let opts = returning().tenant("acme").load(("related_tags", query));
        let result = ash::bulk_create([input], Tag, "related", opts);
        assert_status(&result, BulkStatus::Success, 0);
        as_page(&result.records.unwrap()[0]["related_tags"]).clone()
    };
    let first = related("tag 3", PageOpts::new());
    assert_eq!((&first[0]["name"], first.count, first.more), (&"bar".into(), Some(2), true));
    let keyset = Page::keyset_of(&first[0]).unwrap().to_owned();
    let second = related("tag 4", PageOpts::new().after(keyset.clone()));
    assert_eq!((&second[0]["name"], second.count, second.more), (&"foo".into(), Some(2), false));
    assert_eq!((second.after, second.before), (Some(keyset), None));
}

// ----------------------------------------------------------------------------------- Authorization

resource! {
    pub Secret, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept [:title]
        defaults [:read]
        create :allowed {
            argument :authorize?, :boolean, allow_nil?: false
            change set_context(%{authorize?: ^arg(:authorize?)})
            change Hooks::NOTE
        }
        create :deferred {
            argument :refuse?, :boolean, default: false
            argument :authorize?, :boolean, default: true
            change set_context(%{authorize?: ^arg(:authorize?)})
            change before_transaction(|changeset, _context| {
                if changeset.get_argument("refuse?").is_truthy() {
                    Err("transaction guard rejected".into())
                } else {
                    Ok(changeset.force_change_attribute("status", "admitted"))
                }
            })
            validate attribute_equals(:status, "admitted") { before_action? true }
        }
    }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy action_type(:create) { authorize_if context_equals(:authorize?, true) }
    }
    field_policies {
        field_policy [:hidden, :hidden_calc] { forbid_if always() }
        field_policy :* { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :status, :string, public?: true
        attribute :hidden, :string, public?: true
    }
    calculations { calculate :hidden_calc, :string, expr("something"), public?: true }
}

#[test]
fn every_record_is_authorized() {
    let run = |allowed: [bool; 3], opts: Opts| {
        let inputs = allowed.map(|allowed| map! { title: "a", "authorize?": allowed });
        ash::bulk_create(inputs, Secret, "allowed", opts.authorize(true).batch_size(2))
    };
    let result = run([true; 3], returning().load("hidden_calc"));
    assert_status(&result, BulkStatus::Success, 0);
    for record in result.records.unwrap() {
        assert!(
            record["hidden"].is_forbidden_field() && record["hidden_calc"].is_forbidden_field()
        );
    }
    seen();
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let result = run([false; 3], returning().transaction(transaction));
        assert_status(&result, BulkStatus::Error, 1);
        assert_eq!(errors(&result)[0].class(), ErrorClass::Forbidden);
        assert_eq!(seen(), ["transaction error Forbidden"]);
    }
    let result = run([true, false, false], returning().stop_on_error(false));
    assert_status(&result, BulkStatus::PartialSuccess, 2);
    assert!(errors(&result).iter().all(|error| error.class() == ErrorClass::Forbidden));
}

#[test]
fn deferred_validations_run_after_authorization() {
    let run = |input: Map| {
        let result = ash::bulk_create([input], Secret, "deferred", returning().authorize(true));
        let error = result.errors.as_ref().and_then(|errors| errors.first()).cloned();
        (result, error)
    };
    let (result, _) = run(map! { title: "a" });
    assert_eq!(result.records.unwrap()[0]["status"], Value::from("admitted"));
    let (_, error) = run(map! { title: "a", "authorize?": false });
    assert_eq!(error.unwrap().class(), ErrorClass::Forbidden);
    let (_, error) = run(map! { title: "a", "refuse?": true });
    let message = error.unwrap().to_string();
    assert!(message.contains("transaction guard rejected") && !message.contains("must equal"));
}

resource! {
    pub Checked, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept [:title]
        defaults [:create]
        create :ugly {
            change before_action(|changeset, _context| changeset.force_change_attribute("status", "ugly"))
        }
        create :with_code {
            argument :code, :string
            validate argument_does_not_equal(:code, "bad")
        }
        create :with_code_message {
            argument :code, :string
            validate argument_does_not_equal(:code, "bad"), message: "code is overridden"
        }
    }
    changes {
        change |changeset, _context| {
            let title = changeset.get_attribute("title");
            changeset.force_change_attribute("status", title)
        }
    }
    validations {
        validate attribute_does_not_equal(:status, "bad"), message: "status cannot be bad"
        validate attribute_does_not_equal(:status, "ugly") {
            before_action? true
            message "status cannot be ugly"
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :status, :string, public?: true
    }
}

#[test]
fn global_validations_see_the_changes() {
    let run = |action: &str, input: Map| {
        let single = Changeset::for_create(Checked, action, input.clone(), ());
        let single = ash::create(single, ()).map(|_| ()).map_err(|error| error.errors().to_vec());
        let bulk = ash::bulk_create([input], Checked, action, returning());
        let bulk = match bulk.errors.unwrap().pop() {
            None => Ok(()),
            Some(error) => Err(error.errors().to_vec()),
        };
        let describe = |errors: &Vec<AshError>| {
            let fields = |e: &AshError| (e.kind(), e.get_field(), e.message_text());
            errors.iter().map(fields).collect::<Vec<_>>()
        };
        assert_eq!(single.as_ref().map_err(describe), bulk.as_ref().map_err(describe));
        bulk
    };
    assert!(run("create", map! { title: "good" }).is_ok());
    let bad = run("create", map! { title: "bad" }).unwrap_err();
    assert!(bad[0].to_string().contains("status cannot be bad"));
    let ugly = run("create", map! { title: "ugly" }).unwrap_err();
    assert!(ugly[0].to_string().contains("status cannot be ugly"));
    let ugly = run("ugly", map! { title: "good" }).unwrap_err();
    assert!(ugly[0].to_string().contains("status cannot be ugly"));
    let code = run("with_code", map! { title: "good", code: "bad" }).unwrap_err();
    assert_eq!(code[0].kind(), ErrorKind::InvalidArgument);
    let code = run("with_code_message", map! { title: "good", code: "bad" }).unwrap_err();
    assert!(code[0].to_string().contains("code is overridden"));
}

// ----------------------------------------------------------------------------------- Data layers

resource! {
    pub Batched, domain: Blog, data_layer: CREATE_ONLY;
    actions {
        default_accept :*
        defaults [:read, :create]
        create :create_small {}
        create :surround { change Surround { only_when_valid? true } }
        create :surround_where { change Surround { where attribute_equals(:title, "keep") } }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}
resource! {
    pub Indexed, domain: Blog, data_layer: INDEX_ONLY;
    actions { default_accept :*  defaults [:read]  create :surround { change Surround } }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}
resource! {
    pub Partial, domain: Blog, data_layer: PARTIAL_SUCCESS, simple_notifiers: [TitleRecorder];
    actions { default_accept :*  defaults [:read, :create] }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}

#[test]
fn data_layers_choose_the_batch_size() {
    let run = |action: &str, opts: Opts| {
        ash::bulk_create(titles(["a", "b", "c", "d", "e"]), Batched, action, opts);
        seen()
    };
    assert_eq!(run("create", Opts::new()), ["write 2", "write 2", "write 1"]);
    assert_eq!(run("create", Opts::new().batch_size(3)), ["write 3", "write 2"]);
    assert_eq!(run("create_small", Opts::new()), ["write 4", "write 1"]);
    let preferred = |resource: Resource| {
        ash::data_layer::default_bulk_batch_size(resource, resource.action("create").unwrap())
    };
    assert_eq!(preferred(Batched::resource()), Some(2));
    assert_eq!(preferred(Post::resource()), None);
}

#[test]
fn records_are_matched_to_their_changesets() {
    let run = |action: &str, inputs| {
        created_titles(&ash::bulk_create(inputs, Batched, action, returning().batch_size(9)))
    };
    assert_eq!(run("create", titles(["a", "b", "c"])), ["a", "b", "c"]);
    assert_eq!(run("surround", titles(["a", "b"])), ["before_a_after", "before_b_after"]);
    let some = run("surround_where", titles(["keep", "skip"]));
    assert_eq!(some, ["before_keep_after", "skip"]);

    let result = ash::bulk_create(titles(["a", "b"]), Indexed, "surround", returning());
    assert_eq!(created_titles(&result), ["before_a_after", "before_b_after"]);
    let single = Changeset::for_create(Indexed, "surround", map! { title: "c" }, ());
    assert_eq!(title(&ash::create(single, ()).unwrap()), "before_c_after");
}

#[test]
fn data_layers_can_write_a_part_of_a_batch() {
    let run = |inputs: Vec<Map>, opts: Opts| {
        let result = ash::bulk_create(inputs, Partial, "create", opts.sorted(true));
        seen();
        result
    };
    let mixed = || titles(["a", "fail", "b", "fail 2"]);
    let one_batch = || returning().batch_size(9);
    let result = run(mixed(), one_batch());
    assert_status(&result, BulkStatus::PartialSuccess, 2);
    assert_eq!(created_titles(&result), ["a", "b"]);
    assert!(errors(&result).iter().all(|e| e.to_string().contains("Partial failure")));
    let result = run(mixed(), one_batch().return_records(false).return_errors(false));
    assert_status(&result, BulkStatus::PartialSuccess, 2);
    assert!(result.records.is_none() && result.errors.is_none());
    let result = run(titles(["a", "fail", "b", ""]), one_batch().stop_on_error(false));
    assert_status(&result, BulkStatus::PartialSuccess, 2);
    let classes: Vec<ErrorClass> = errors(&result).iter().map(AshError::class).collect();
    assert!(classes.contains(&ErrorClass::Invalid) && classes.contains(&ErrorClass::Unknown));

    // Stopping happens after the batch.
    let result = run(titles(["a", "fail", "b", "c"]), returning().batch_size(2));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert_eq!(created_titles(&result), ["a"]);
    let result = run(titles(["a", "b", "fail", "c", "d"]), returning().batch_size(2));
    assert_eq!(created_titles(&result), ["a", "b", "c"]);
    let result = run(titles(["a", "b", "c", "d"]), returning().batch_size(2));
    assert_status(&result, BulkStatus::Success, 0);
    let result = run(
        titles(["a", "b", "fail", "c", "fail", "d"]),
        returning().batch_size(2).stop_on_error(false),
    );
    assert_status(&result, BulkStatus::PartialSuccess, 2);
    assert_eq!(created_titles(&result).len(), 4);
}

#[test]
fn notifications_of_partial_success() {
    let run = |opts: Opts| {
        let inputs = titles(["a", "fail", "b", "c"]);
        ash::bulk_create(inputs, Partial, "create", opts.batch_size(2).stop_on_error(true))
    };
    let result = run(Opts::new().return_notifications(true));
    assert_eq!(result.notifications.unwrap().len(), 1);
    assert_eq!(count(&seen(), "notified"), 0);
    let result = run(Opts::new().notify(true));
    assert!(result.notifications.is_none());
    assert_eq!(count(&seen(), "notified"), 1);
}

// ---------------------------------------------------------------------------------- Manual actions

struct ManualTitles {
    bulk: bool,
    answer: Answer,
}
fn create_for_real(changeset: &Changeset) -> ash::Result<ManualResult> {
    if changeset.get_attribute("title").to_string().contains("fail") {
        return Err("intentional manual create error".into());
    }
    let input = map! { title: changeset.get_attribute("title") };
    let nested = Changeset::for_create(changeset.resource, "create", input, ());
    let opts = Opts::new().return_notifications(true);
    let (record, notifications) = ash::create_returning_notifications(nested, opts)?;
    Ok(ManualResult { record, notifications })
}
impl ManualCreate for ManualTitles {
    fn create(&self, changeset: &Changeset, _: &ManualContext) -> ash::Result<ManualResult> {
        create_for_real(changeset)
    }
    fn has_bulk_create(&self) -> bool {
        self.bulk
    }
    fn bulk_create(&self, changesets: Vec<Changeset>, _: &ManualContext) -> Vec<ManualBulkResult> {
        see(format!("manual {}", changesets.len()));
        let create = |changeset: &Changeset| {
            let nested = ash::bulk_create(titles(["nested"]), Note, "create", ());
            assert!(nested.is_success());
            let index = changeset.private.bulk_create.unwrap().index;
            match create_for_real(changeset) {
                Err(error) => ManualBulkResult::Error(error),
                Ok(result) => self.answer.of(result, ("bulk_create_index", index)),
            }
        };
        changesets.iter().rev().map(create).collect()
    }
}
resource! {
    pub Note, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :one_by_one { manual (ManualTitles { bulk: false, answer: Answer::Records }) }
        create :batches { manual (ManualTitles { bulk: true, answer: Answer::Records }) }
        create :only_records { manual (ManualTitles { bulk: true, answer: Answer::OnlyRecords }) }
        create :only_notifications { manual (ManualTitles { bulk: true, answer: Answer::Notifications }) }
        create :nothing { manual (ManualTitles { bulk: true, answer: Answer::Ok }) }
        create :with_hooks {
            manual (ManualTitles { bulk: false, answer: Answer::Records })
            change Hooks::RECOVER
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
}

#[test]
fn manual_actions_create_records() {
    check_answers(["a", "b", "c"], |action, opts| {
        clear(Note::resource());
        seen();
        let result = ash::bulk_create(titles(["a", "b", "c"]), Note, action, opts.sorted(true));
        // Every record of a batch comes with another one, that is created by a nested bulk action.
        let (calls, created) = if action == "one_by_one" { (0, 3) } else { (1, 6) };
        assert_eq!(count(&seen(), "manual"), calls);
        assert_eq!(stored(Note::resource()).len(), created, "{action}");
        result
    });
    for action in ["one_by_one", "batches"] {
        let single = Changeset::for_create(Note, action, map! { title: "d" }, ());
        assert_eq!(title(&ash::create(single, ()).unwrap()), "d");
    }
}

#[test]
fn errors_of_manual_actions() {
    let inputs = [map! { title: "a" }, map! {}, map! { title: "c" }];
    let result = ash::bulk_create(inputs, Note, "batches", returning().return_notifications(true));
    assert_status(&result, BulkStatus::Error, 1);
    assert_eq!((result.records.unwrap().len(), stored(Note::resource()).len()), (0, 0));
    assert!(result.notifications.unwrap_or_default().is_empty() && seen().is_empty());

    let run = |opts: Opts| {
        let inputs = titles(["a", "b", "c", "fail", "e"]);
        ash::bulk_create(inputs, Note, "with_hooks", opts.batch_size(2))
    };
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let result = run(returning().transaction(transaction));
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(created_titles(&result), ["a", "b", "c", "recovered", "e"]);
        assert_eq!(count(&seen(), "transaction"), 4);
    }
}

#[test]
fn atomic_changes_of_single_creates() {
    let input = map! { title: "a", suffix: "x" };
    let changeset = Changeset::for_create(Post, "atomic_only", input, ());
    assert_eq!(ash::create(changeset, ()).unwrap()["title2"], Value::from("x_atomic"));
    let changeset = Changeset::for_create(Post, "not_atomic", map! { title: "x" }, ());
    assert_error(ash::create(changeset, ()), "must be atomic, but could not be done atomically");
}

resource! {
    Prepared, name: "BulkCreate.Prepared", domain: Blog, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    calculations { calculate :label, :string, expr(title <> "!"), public?: true }
    actions {
        defaults [create: :*, update: :*]
        read :read {
            primary? true
            prepare build(load: [:label])
            prepare |query, context| match context.source_context.get_atom("refuse") {
                Some(_) => query.add_error("refused"),
                None => query,
            }
        }
    }
}

/// Written records are loaded with the primary read action.
#[test]
fn preparations_apply_to_the_results() {
    let create = |opts: Opts| ash::bulk_create(titles(["a"]), Prepared, "create", opts);
    let label = |result: BulkResult| result.records.unwrap()[0]["label"].clone();
    assert_eq!(label(create(returning())), "a!".into());
    let single = ash::create_input(Prepared, map! { title: "b" }, ()).unwrap();
    assert!(!single.is_loaded("label"));
    let updated = ash::update_input(&single, map! { title: "c" }, ()).unwrap();
    assert!(!updated.is_loaded("label"));
    let opts = returning().strategy(&[ash::resource::BulkStrategy::Stream]);
    let updated = ash::bulk_update(vec![single], "update", map! { title: "d" }, opts);
    assert_eq!(label(updated), "d!".into());

    let result = create(returning().context(map! { refuse: true }));
    assert_status(&result, BulkStatus::PartialSuccess, 1);
    assert!(errors(&result)[0].to_string().contains("refused"));
}
