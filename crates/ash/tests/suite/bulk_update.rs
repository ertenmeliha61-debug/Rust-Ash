//! Bulk updates.

use crate::bulk_create::BatchTitle;
use crate::bulk_support::{
    ATOMIC, ATOMIC_BATCHES, AfterTitle, Answer, Around, Callbacks, Hooks, Impossible, NeedsRecords,
    NotFailing, NotifyOncePerBatch, STRATEGIES, STREAM, Subject, TitleRecorder, TwoHooks,
    assert_status, check_around, check_failures, check_fallback, check_impossible, check_manual,
    check_replacing, check_success, check_transactions, check_validations, count, title, titles_of,
};
use crate::support::{clear, see, seen, stored, stored_values};
use ash::data_layer::ets::Ets;
use ash::opts::{BulkTransaction, StreamStrategy};
use ash::page::{Page, PageOpts};
use ash::policy::{PolicyAuthorizer, PolicyState, SimpleCheck, simple_check};
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::change::{AtomicChange, BatchItem, Change};
use ash::resource::manual::{ManualBulkResult, ManualContext, ManualResult, ManualUpdate};
use ash::types::Atomic;
use ash::{BulkResult, BulkStatus, Context};

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}

struct ManualChange {
    bulk: bool,
    answer: Answer,
}
impl ManualUpdate for ManualChange {
    fn update(&self, changeset: &Changeset, _: &ManualContext) -> ash::Result<ManualResult> {
        let record = changeset.data_record().unwrap();
        if title(record).contains("fail") {
            return Err("intentional manual error".into());
        }
        let input = map! { title2: changeset.get_attribute("title2") };
        let opts = Opts::new().return_notifications(true);
        let nested = Changeset::for_update(record, "update", input, ());
        let (record, notifications) = ash::update_returning_notifications(nested, opts)?;
        Ok(ManualResult { record, notifications })
    }
    fn has_bulk_update(&self) -> bool {
        self.bulk
    }
    fn bulk_update(&self, batch: Vec<Changeset>, context: &ManualContext) -> Vec<ManualBulkResult> {
        see(format!("manual {}", batch.len()));
        let update = |changeset: &Changeset| match self.update(changeset, context) {
            Err(error) => ManualBulkResult::Error(error),
            Ok(result) => {
                let index = changeset.private.bulk_update.unwrap().index;
                self.answer.of(result, ("bulk_update_index", index))
            }
        };
        batch.iter().rev().map(update).collect()
    }
}

/// Stores the number of changesets that each callback gets.
struct BatchSizes;
impl Change for BatchSizes {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        let count = changesets.len();
        changesets.into_iter().map(|c| c.force_change_attribute("changed", count)).collect()
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        let count = changesets.len();
        let note = |c: Changeset| BatchItem::Ok(c.force_change_attribute("before", count));
        changesets.into_iter().map(note).collect()
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        let count = results.len();
        results.into_iter().map(|(_, r)| BatchItem::Ok(r.with("after", count))).collect()
    }
}
/// Updates all posts but one.
fn update_others(record: Record) -> ash::Result<Record> {
    let posts = ash::read(Post, ())?.into_iter();
    let others: Vec<Record> = posts.filter(|post| post["id"] != record["id"]).collect();
    let opts = Opts::new().notify(true).strategy(STREAM);
    let updated = ash::bulk_update(others, "update", map! { title3: "nested" }, opts);
    assert!(updated.is_success());
    Ok(record)
}
struct RequireActor;
impl Change for RequireActor {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        match context.actor() {
            Value::Nil => changeset.add_error("actor is required"),
            _ => changeset,
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
    }
}

resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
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
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_after_action {
            pagination keyset?: true, required?: false
            prepare |query, _context| query.after_action(|_, records| Ok(records))
        }
        update :note { change Hooks::NOTE }
        update :fail_action { change Hooks::FAIL_ACTION }
        update :fail_action_and_recover { change Hooks::FAIL_ACTION_AND_RECOVER }
        update :fail_transaction { change Hooks::FAIL_TRANSACTION }
        update :panic { change Hooks::PANIC }
        update :replace { change Hooks::REPLACE }
        update :two_hooks { change TwoHooks }
        update :note_atomically { change Callbacks  change Hooks::NOTE }
        update :after_batch { change AfterTitle }
        update :refused_and_recover {
            validate (NotFailing { atomic_only: false })
            change Hooks::RECOVER
        }
        update :refused_and_replace {
            validate (NotFailing { atomic_only: false })
            change Hooks::REPLACE
        }
        update :not_failing { validate (NotFailing { atomic_only: false })  change Hooks::NOTE }
        update :not_failing_atomically { validate (NotFailing { atomic_only: true })  change Hooks::NOTE }
        update :impossible { change (Impossible { validation: false }) }
        update :impossible_validation { change (Impossible { validation: true }) }
        update :not_atomic { require_atomic? false  change (NeedsRecords { hook: false }) }
        update :hook_before { require_atomic? false  change (NeedsRecords { hook: true }) }
        update :around {
            require_atomic? false
            change Around
            change Callbacks
        }
        update :recover { change Hooks::RECOVER }
        update :requiring_atomic { require_atomic? false  minimum_bulk_strategy :atomic }
        update :requiring_atomic_batches { require_atomic? false  minimum_bulk_strategy :atomic_batches }
        update :requiring_stream {
            require_atomic? false
            minimum_bulk_strategy :stream
            change |changeset, _context| changeset
        }
        update :manual { manual |changeset, _context| Ok(changeset.data_record().unwrap().clone()) }
        update :one_by_one { manual (ManualChange { bulk: false, answer: Answer::Records }) }
        update :batches { manual (ManualChange { bulk: true, answer: Answer::Records }) }
        update :only_records { manual (ManualChange { bulk: true, answer: Answer::OnlyRecords }) }
        update :only_notifications { manual (ManualChange { bulk: true, answer: Answer::Notifications }) }
        update :nothing { manual (ManualChange { bulk: true, answer: Answer::Ok }) }
        update :with_hooks {
            manual (ManualChange { bulk: false, answer: Answer::Records })
            change Hooks::RECOVER
        }
        update :validate_batch { require_atomic? false  validate (BatchTitle { batch: true }) }
        update :with_change {
            require_atomic? false
            change |changeset, _context| {
                let title = format!("{}_stuff", changeset.get_attribute("title"));
                changeset.force_change_attribute("title", title)
            }
        }
        update :with_argument {
            require_atomic? false
            argument :a_title, :string, allow_nil?: false
            change set_attribute(:title2, ^arg(:a_title))
        }
        update :with_context {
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
        update :before_action {
            require_atomic? false
            change before_action(|changeset, _context| {
                let title = format!("before_{}", changeset.get_attribute("title"));
                changeset.force_change_attribute("title", title)
            })
        }
        update :after_action {
            require_atomic? false
            change after_action(|_changeset, record, _context| {
                let title = format!("{}_after", title(&record));
                Ok(record.with("title", title))
            })
        }
        update :hook_requiring_atomic_batches {
            require_atomic? false
            minimum_bulk_strategy :atomic_batches
            change after_action(|_changeset, record, _context| Ok(record))
        }
        update :before_transaction {
            require_atomic? false
            change before_transaction(|changeset, _context| {
                let title = format!("before_{}", changeset.get_attribute("title"));
                Ok(changeset.force_change_attribute("title", title))
            })
        }
        update :batch_sizes { require_atomic? false  change BatchSizes }
        update :callbacks { change Callbacks }
        update :once_per_batch { require_atomic? false  change NotifyOncePerBatch }
        update :once_per_batch_where {
            require_atomic? false
            change NotifyOncePerBatch { where attribute_equals(:title, "b") }
        }
        update :only_letters { validate match(:title2, "^[a-z]+$"), message: "must be lowercase" }
        update :only_a { change filter(expr(title == "a")) }
        update :not_b {
            require_atomic? false
            change |changeset, _context| match changeset.data_record().map(title).as_deref() {
                Some("b") => changeset.add_error("b is not allowed"),
                _ => changeset,
            }
        }
        update :remove_related {
            require_atomic? false
            argument :related_posts, {:array, :uuid}, allow_nil?: false
            change manage_relationship(:related_posts, type: :remove)
        }
        update :ignored_relationship {
            argument :related_posts, {:array, :uuid}
            change manage_relationship(:related_posts, type: :append, ignore?: true)
        }
        update :nested {
            require_atomic? false
            change after_action(|_changeset, record, _context| update_others(record))
        }
        update :nested_atomically {
            change after_action(|_changeset, record, _context| update_others(record))
        }
        update :from_a_private_argument {
            require_atomic? false
            argument :reason, :string, public?: false
            change set_attribute(:title3, ^arg(:reason))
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
        attribute :title3, :string, public?: true
        attribute :score, :integer, public?: true, constraints: [min: 0]
        attribute :changed, :integer
        attribute :before, :integer
        attribute :after, :integer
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
    ets { private? true  transaction_group :bulk_update_orders }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        update :note { change Hooks::NOTE }
        update :fail_action { change Hooks::FAIL_ACTION }
        update :fail_transaction { change Hooks::FAIL_TRANSACTION }
        update :fail_before {
            atomic_upgrade? false
            require_atomic? false
            change before_action(|changeset, _context| match changeset.data_record().map(title) {
                Some(title) if title == "fail" => changeset.add_error("not good"),
                _ => changeset,
            })
        }
        update :other { }
        update :updates_itself {
            atomic_upgrade? false
            require_atomic? false
            change after_action(|_changeset, record, _context| {
                ash::update(Changeset::for_update(&record, "other", map! {}, ()), ())
            })
        }
        update :add_notes {
            require_atomic? false
            argument :notes, {:array, :map}, allow_nil?: false
            change manage_relationship(:notes, :notes, type: :create)
            change after_action(|_changeset, record, _context| {
                if title(&record) == "fail" { Err("boom".into()) } else { Ok(record) }
            })
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :title2, :string, public?: true
    }
    relationships { has_many :notes, Note, public?: true }
    code_interface { define :add_notes, args: [:notes] }
}
resource! {
    pub Note, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true  transaction_group :bulk_update_orders }
    actions { defaults [:read, create: [:title, :order_id]] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships { belongs_to :order, Order, public?: true }
}

fn updated(_: usize, stored: Vec<Record>) -> usize {
    stored.iter().filter(|record| record["title2"] == Value::from("new")).count()
}
pub const POSTS: Subject = Subject {
    resource: || Post.into(),
    run: |target, action, opts| ash::bulk_update(target, action, map! { title2: "new" }, opts),
    written: updated,
    one_by_one: false,
};
const ORDERS: Subject = Subject { resource: || Order.into(), ..POSTS };

fn returning(strategy: &[BulkStrategy]) -> Opts {
    let opts = Opts::new().return_records(true).return_errors(true).stop_on_error(true);
    opts.strategy(strategy).sorted(true)
}
fn error(result: &BulkResult) -> &AshError {
    result.errors.as_ref().and_then(|errors| errors.first()).expect("an error")
}
fn message(result: &BulkResult) -> String {
    error(result).to_string()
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
fn manual_actions() {
    check_manual(&POSTS);
}

#[test]
fn whole_batches_are_validated() {
    let ran = POSTS.on(&["a", "b", "c"], "validate_batch", returning(STREAM).batch_size(2));
    assert_status(&ran.result, BulkStatus::Success, 0);
    assert_eq!(ran.seen, ["batch_validate 2", "batch_validate 1"]);
    let opts = returning(STREAM).stop_on_error(false);
    let ran = POSTS.on(&["a", "invalid", "z"], "validate_batch", opts);
    assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
    assert_eq!((message(&ran.result).contains("title is invalid"), ran.written), (true, 2));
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
fn every_kind_of_target() {
    for strategy in STRATEGIES {
        let opts = || returning(strategy).resource(Post::resource());
        let run = |target: ash::BulkTarget, expected: &[&str]| {
            // These are found with a query, which has no order of its own.
            let unsorted = matches!(target, ash::BulkTarget::Identifiers(_));
            let result = ash::bulk_update(target, "update", map! { title2: "new" }, opts());
            assert_status(&result, BulkStatus::Success, 0);
            let mut titles = titles_of(&result);
            if unsorted {
                titles.sort();
            }
            assert_eq!(titles, expected, "{strategy:?}");
            assert_eq!(updated(3, stored(Post::resource())), expected.len());
        };
        let posts = POSTS.seed(&["a", "b", "c"]);
        run(posts.clone().into(), &["a", "b", "c"]);
        let posts = POSTS.seed(&["a", "b", "c"]);
        run(ash::BulkTarget::Stream(Box::new(posts.into_iter())), &["a", "b", "c"]);
        let ids = POSTS.seed(&["a", "b", "c"]).iter().map(|post| post["id"].clone()).collect();
        run(ash::BulkTarget::Identifiers(ids), &["a", "b", "c"]);
        POSTS.seed(&["a", "b", "c"]);
        run(Query::new(Post).filter(expr!(title != "b")).sort("title").into(), &["a", "c"]);
        POSTS.seed(&["a", "b", "c"]);
        run(Query::new(Post).sort("title").limit(2).into(), &["a", "b"]);
    }
    let nothing = ash::bulk_update(vec![], "update", map! {}, Opts::new().return_records(true));
    assert_status(&nothing, BulkStatus::Success, 0);
    assert!(nothing.records.unwrap().is_empty());
}

#[test]
fn the_filter_option_applies_to_every_record() {
    for strategy in STRATEGIES {
        let posts = POSTS.seed(&["a", "b"]);
        let changed = ash::update_input(&posts[1], map! { title: "c" }, ()).unwrap();
        // The value that is stored counts.
        let posts = vec![posts[0].clone(), changed.with("title", "a")];
        let opts = returning(strategy).filter(expr!(title == "a"));
        let result = ash::bulk_update(posts, "update", map! { title2: "new" }, opts);
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(titles_of(&result), ["a"], "{strategy:?}");
        assert_eq!(updated(2, stored(Post::resource())), 1);

        // The same goes for filters of changes.
        let ran = POSTS.on(&["a", "b"], "only_a", returning(strategy));
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!((titles_of(&ran.result), ran.written), (vec!["a".into()], 1));
    }
}

#[test]
fn invalid_input_is_one_error_per_changeset() {
    let run = |strategy, input: Map, action: &str, opts: fn(Opts) -> Opts| {
        let posts = POSTS.seed(&["a", "b", "c"]);
        let result = ash::bulk_update(posts, action, input, opts(returning(strategy)));
        assert_eq!(stored_values(Post::resource(), "title2"), [Value::Nil, Value::Nil, Value::Nil]);
        result
    };
    let invalid = || map! { title2: map! { invalid: "value" } };
    for (strategy, errors) in [(ATOMIC, 1), (ATOMIC_BATCHES, 1), (STREAM, 3)] {
        let result = run(strategy, invalid(), "note", |opts| opts.stop_on_error(false));
        assert_status(&result, BulkStatus::Error, errors);
        assert_eq!(error(&result).class(), ErrorClass::Invalid);
        assert_eq!(count(&seen(), "transaction error Invalid"), errors);
        let result = run(strategy, invalid(), "note", |opts| opts);
        assert_status(&result, BulkStatus::Error, 1);
        assert_eq!(count(&seen(), "transaction error Invalid"), 1);
        assert!(result.records.unwrap_or_default().is_empty());

        // The hooks can turn the error into records.
        let result = run(strategy, map! { title: () }, "recover", |opts| opts);
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(result.records.unwrap().len(), errors);
        let result = run(strategy, map! { title: () }, "replace", |opts| opts);
        assert_status(&result, BulkStatus::Error, 1);
        assert!(message(&result).contains("custom error from hook"), "{}", message(&result));
    }
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        for sorted in [true, false] {
            let posts = POSTS.seed(&["a", "b", "c"]);
            let opts = returning(STREAM).transaction(transaction).sorted(sorted).load("author");
            let result = ash::bulk_update(posts, "recover", map! { title: () }, opts);
            assert_status(&result, BulkStatus::Success, 0);
            let records = result.records.unwrap().into_iter().map(|record| {
                assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
                record.get_metadata("was").unwrap().to_string()
            });
            let mut records: Vec<String> = records.collect();
            if !sorted {
                records.sort();
            }
            assert_eq!(records, ["a", "b", "c"]);
        }
    }
    let result = run(ATOMIC, map! { title2: "INVALID" }, "only_letters", |opts| opts);
    assert_status(&result, BulkStatus::Error, 1);
    let error = &error(&result).errors()[0];
    assert_eq!(error.get_field(), Some(Atom::new("title2")));
    assert!(error.to_string().contains("must be lowercase"));

    let result = ash::bulk_update(Post, "update", map! { score: 3 }, returning(ATOMIC));
    assert_status(&result, BulkStatus::Success, 0);
    let records = result.records.unwrap();
    assert!(records.len() == 3 && records.iter().all(|record| record["score"] == 3.into()));
    let result = ash::bulk_update(Post, "update", map! { score: -3 }, returning(ATOMIC));
    assert_status(&result, BulkStatus::Error, 1);
}

#[test]
fn stops_at_the_first_invalid_changeset() {
    let opts = returning(STREAM).return_notifications(true);
    let ran = POSTS.on(&["a", "b", "c"], "not_b", opts);
    assert_eq!((ran.result.error_count, ran.written), (1, 0));
    assert!(ran.result.records.unwrap().is_empty());
    assert!(ran.result.notifications.unwrap_or_default().is_empty());
    let opts = returning(STREAM).stop_on_error(false);
    let ran = POSTS.on(&["a", "b", "c"], "not_b", opts);
    assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
    assert_eq!((titles_of(&ran.result), ran.written), (vec!["a".into(), "c".into()], 2));
}

#[test]
fn reloads_see_the_context_of_the_action() {
    for strategy in STRATEGIES {
        POSTS.seed(&["a"]);
        let context = map! {
            caller: "value",
            shared: map! { tag: "shared" },
            private: map! { "marked?": true },
            data_layer: map! { table: "other" },
        };
        let opts = returning(strategy).context(context).load("reload_context");
        let result = ash::bulk_update(Post, "update", map! { title2: "new" }, opts);
        assert_eq!(seen(), ["reload with true"], "{strategy:?}");
        assert_status(&result, BulkStatus::Success, 0);
        let seen = result.records.unwrap()[0]["reload_context"].clone();
        assert_eq!(seen.field("caller"), Value::from("value"));
        assert_eq!(seen.field("shared").field("tag"), Value::from("shared"));
        // What a bulk action keeps for itself is left out.
        assert_eq!(seen.field("data_layer"), map! { table: "other" }.into());
        assert!(seen.field("bulk_update").is_nil());
    }
}

#[test]
fn relationships_can_be_loaded() {
    let as_page = |value: &Value| {
        let Value::Opaque(page) = value else { panic!("not a page: {value:?}") };
        page.downcast_ref::<Page>().expect("a page").clone()
    };
    for strategy in STRATEGIES {
        let posts = POSTS.seed(&["Post 1", "Post 2", "main"]);
        let related = list![&posts[1], &posts[0]];
        let opts = ash::changeset::ManageOpts::of_type(ash::changeset::ManageType::Append);
        let main = Changeset::new(&posts[2]).manage_relationship("related_posts", related, opts);
        let main = ash::update(main, ()).unwrap();
        let author = ash::read_one(Author, ()).unwrap().unwrap();
        ash::update_input(&main, map! { author_id: () }, ()).unwrap();

        for (record, relationship, input) in
            [(author, "posts", map! { name: "new" }), (main, "related_posts", map! { title2: "x" })]
        {
            let run = |page: Option<PageOpts>| {
                let mut query = Query::new(Post).sort("title").select(&["title"]);
                query.page = page;
                let opts = returning(strategy).load((relationship, query));
                let result = ash::bulk_update(vec![record.clone()], "update", input.clone(), opts);
                assert_status(&result, BulkStatus::Success, 0);
                result.records.unwrap()[0][relationship].clone()
            };
            let all = run(None).into_list().unwrap();
            assert_eq!(
                all.iter().map(|p| p.field("title")).collect::<Vec<_>>(),
                ["Post 1", "Post 2"].map(Value::from)
            );
            let first = as_page(&run(Some(PageOpts::new().limit(1).count(true))));
            assert_eq!(
                (title(&first.results[0]).as_str(), first.count, first.more),
                ("Post 1", Some(2), true)
            );
            let keyset = Page::keyset_of(&first.results[0]).unwrap().to_owned();
            let second = as_page(&run(Some(PageOpts::new().limit(1).count(true).after(keyset))));
            assert_eq!(
                (title(&second.results[0]).as_str(), second.count, second.more),
                ("Post 2", Some(2), false)
            );
        }
    }
}

// ------------------------------------------------------------------------------ Choosing a strategy

#[test]
fn actions_can_require_a_strategy() {
    let every = [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream];
    let run = |action: &str, records: bool, strategy: &[BulkStrategy]| {
        let posts = POSTS.seed(&["a"]);
        let target = if records { posts.into() } else { Query::new(Post).into() };
        (POSTS.run)(target, action, returning(strategy))
    };
    for action in ["requiring_atomic", "requiring_atomic_batches"] {
        let result = run(action, false, &every);
        assert_status(&result, BulkStatus::Success, 0);
        let result = run(action, false, STREAM);
        assert!(error(&result).has_kind(ErrorKind::NoMatchingBulkStrategy), "{result:?}");
    }
    let result = run("requiring_atomic", true, &every);
    assert!(error(&result).has_kind(ErrorKind::NoMatchingBulkStrategy), "{result:?}");
    let result = run("hook_requiring_atomic_batches", true, &every);
    assert!(error(&result).has_kind(ErrorKind::NoMatchingBulkStrategy), "{result:?}");
    let result = run("requiring_stream", true, &every);
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(updated(1, stored(Post::resource())), 1);
}

#[test]
fn explains_why_no_strategy_works() {
    let run = |action: &str, strategy: &[BulkStrategy], opts: fn(Opts) -> Opts| {
        POSTS.on(&["a"], action, opts(returning(strategy))).result
    };
    let result = run("with_change", &[BulkStrategy::Atomic, BulkStrategy::AtomicBatches], |o| o);
    let text = message(&result);
    for part in [
        "had no matching bulk strategy that could be used",
        "Could not use `:atomic`:",
        "Could not use `:atomic_batches`:",
        "Could not use `:stream`: Not in requested strategies",
    ] {
        assert!(text.contains(part), "{part:?} is missing in {text}");
    }
    // Hooks of the read action need the records.
    let hooks = |opts: Opts| opts.read_action("with_after_action");
    let result = run("update", &[BulkStrategy::Atomic, BulkStrategy::AtomicBatches], hooks);
    let expected = "Could not use `:atomic_batches`: cannot atomically update a query if it has `after_action` hooks";
    assert!(message(&result).contains(expected), "{}", message(&result));
    let every = [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream];
    assert_status(&run("update", &every, hooks), BulkStatus::Success, 0);
    // Without another choice, an atomic update of records falls back to batches.
    let posts = POSTS.seed(&["a"]);
    assert_status(&(POSTS.run)(posts.into(), "update", returning(ATOMIC)), BulkStatus::Success, 0);
}

// ---------------------------------------------------------------------------- Changes and callbacks

#[test]
fn changes_and_hooks_run_for_each_record() {
    let run = |action: &str| {
        let ran = POSTS.on(&["a", "b"], action, returning(STREAM));
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!(ran.written, if action == "manual" { 0 } else { 2 });
        titles_of(&ran.result)
    };
    assert_eq!(run("with_change"), ["a_stuff", "b_stuff"]);
    assert_eq!(run("before_action"), ["before_a", "before_b"]);
    assert_eq!(run("before_transaction"), ["before_a", "before_b"]);
    assert_eq!(run("after_action"), ["a_after", "b_after"]);
    assert_eq!(run("manual"), ["a", "b"]);

    let posts = POSTS.seed(&["a", "b"]);
    let input = map! { a_title: "new" };
    let result = ash::bulk_update(posts, "with_argument", input, returning(STREAM));
    assert_eq!((result.error_count, updated(2, stored(Post::resource()))), (0, 2));
}

#[test]
fn single_records_are_updated_atomically() {
    let post = POSTS.seed(&["a"]).remove(0);
    let changeset = Changeset::for_update(&post, "note_atomically", map! { title2: "new" }, ());
    assert_eq!(ash::update(changeset, ()).unwrap()["title2"], Value::from("new"));
    let seen = seen();
    let ran = ["atomic", "action a", "transaction a", "notified a"].map(|what| count(&seen, what));
    assert_eq!(ran, [1; 4], "{seen:?}");
}

#[test]
fn manual_updates_of_single_records() {
    for action in ["one_by_one", "batches"] {
        let post = POSTS.seed(&["a"]).remove(0);
        let changeset = Changeset::for_update(&post, action, map! { title2: "new" }, ());
        let opts = Opts::new().return_notifications(true);
        let (post, notifications) = ash::update_returning_notifications(changeset, opts).unwrap();
        assert_eq!(post["title2"], Value::from("new"));
        assert_eq!((updated(1, stored(Post::resource())), notifications.len()), (1, 2), "{action}");
    }
}

#[test]
fn private_arguments_are_not_input() {
    let posts = POSTS.seed(&["a"]);
    let input = map! { ("reason"): "attacker" };
    ash::bulk_update(posts, "from_a_private_argument", input, returning(STREAM));
    assert_eq!(stored_values(Post::resource(), "title3"), [Value::Nil]);
}

#[test]
fn batches_have_the_requested_size() {
    let run = |count: usize, batch_size: Option<usize>| {
        let titles: Vec<String> = (0..count).map(|i| format!("title{i:03}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let opts = Opts { batch_size, ..returning(STREAM) };
        let result = POSTS.on(&titles, "batch_sizes", opts).result;
        let sizes = |record: &Record| {
            ["changed", "before", "after"].map(|name| record[name].as_int().unwrap())
        };
        result.records.unwrap().iter().map(sizes).collect::<Vec<_>>()
    };
    assert_eq!(run(101, None), [vec![[100; 3]; 100], vec![[1; 3]]].concat());
    assert_eq!(run(10, Some(3)), [vec![[3; 3]; 9], vec![[1; 3]]].concat());
}

#[test]
fn batch_callbacks_depend_on_the_strategy() {
    let run = |strategy, titles: &[&str]| {
        let opts = Opts::new().strategy(strategy).batch_size(2).actor("me");
        let ran = POSTS.on(titles, "callbacks", opts);
        assert_status(&ran.result, BulkStatus::Success, 0);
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
    assert_eq!(run(STREAM, &["a", "b", "c"]), [stream(2), stream(1)].concat());
    assert_eq!(run(ATOMIC, &["a", "b", "c"]), ["atomic \"me\"".into(), after(3)]);
    assert_eq!(run(ATOMIC_BATCHES, &["a", "b", "c"]), ["atomic \"me\"".into(), after(2), after(1)]);
}

#[test]
fn a_batch_can_have_a_notification() {
    for (action, batch) in [("once_per_batch", "batch a,b,c"), ("once_per_batch_where", "batch b")]
    {
        let ran = POSTS.on(&["a", "b", "c"], action, returning(STREAM).notify(true));
        assert_eq!(ran.result.records.unwrap().len(), 3);
        assert!(ran.seen.contains(&batch.to_owned()), "{:?}", ran.seen);
        assert_eq!(count(&ran.seen, "notified"), 3);
    }
}

#[test]
fn a_finished_action_leaves_nothing_to_the_next_one() {
    for strategy in STRATEGIES {
        let posts = POSTS.seed(&["a", "b"]);
        for opts in [returning(strategy), returning(strategy).return_notifications(true)] {
            let result = ash::bulk_update(Post, "update", map! { title2: "new" }, opts);
            assert_status(&result, BulkStatus::Success, 0);
        }
        assert!(seen().is_empty());
        // Nothing is held back, and nothing is counted twice.
        ash::update_input(&posts[0], map! { title2: "newer" }, ()).unwrap();
        assert_eq!(seen(), ["notified a"], "{strategy:?}");
        let opts = returning(strategy).filter(expr!(title == "a")).return_notifications(true);
        let result = ash::bulk_destroy(Post, "destroy", map! {}, opts);
        assert_eq!(result.notifications.unwrap().len(), 1);
        let result = ash::bulk_destroy(Post, "destroy", map! {}, returning(strategy).notify(true));
        assert_eq!((result.records.unwrap().len(), result.notifications.is_none()), (1, true));
        assert_eq!(seen(), ["notified b"], "{strategy:?}");
    }
}

#[test]
fn only_the_context_of_the_options_is_used() {
    POSTS.seed(&["a"]);
    let query = Query::new(Post).set_context(map! { from_query: true });
    let opts = returning(STREAM).context(map! { from_opts: true });
    assert_status(&ash::bulk_update(query, "with_context", map! {}, opts), BulkStatus::Success, 0);
    assert_eq!(seen(), ["from_opts"]);
}

resource! {
    pub Checked, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept [:title]
        defaults [:read, create: :*]
        update :update { primary? true  require_atomic? false }
        update :update_with_code {
            require_atomic? false
            argument :code, :string
            validate argument_does_not_equal(:code, "bad")
        }
        destroy :destroy { primary? true  require_atomic? false }
        destroy :destroy_with_code {
            require_atomic? false
            argument :code, :string
            validate argument_does_not_equal(:code, "bad")
        }
    }
    changes {
        change |changeset, _context| {
            let title = changeset.get_attribute("title");
            changeset.force_change_attribute("status", title)
        } { on [:update, :destroy] }
    }
    validations {
        validate attribute_does_not_equal(:status, "bad") {
            on [:update, :destroy]
            message "status cannot be bad"
        }
        validate attribute_does_not_equal(:status, "ugly") {
            on [:update]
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
    let run = |action: &str, input: Map, strategy: &[BulkStrategy]| {
        let record = ash::create_input(Checked, map! { title: "initial" }, ()).unwrap();
        ash::bulk_update(vec![record], action, input, returning(strategy))
    };
    // A validation before the action is not possible with an atomic update.
    for strategy in [STREAM, &[BulkStrategy::Atomic, BulkStrategy::Stream]] {
        let result = run("update", map! { title: "good" }, strategy);
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(result.records.unwrap()[0]["status"], Value::from("good"));
        for title in ["bad", "ugly"] {
            let result = run("update", map! { title: title }, strategy);
            assert_status(&result, BulkStatus::Error, 1);
            assert_eq!(error(&result).errors()[0].get_field(), Some(Atom::new("status")));
            assert!(message(&result).contains(&format!("status cannot be {title}")));
        }
    }
    let result = run("update_with_code", map! { title: "good", code: "bad" }, STREAM);
    assert_eq!(error(&result).errors()[0].kind(), ErrorKind::InvalidArgument);
}

resource! {
    pub Address, embedded: true;
    attributes {
        attribute :city, :string, allow_nil?: false, public?: true
        attribute :street, :string, public?: true
    }
}
resource! {
    pub Contact, embedded: true;
    attributes {
        attribute :email, :string, allow_nil?: false, public?: true
        attribute :address, Address, allow_nil?: false, public?: true
    }
}
resource! {
    pub Person, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes { uuid_primary_key :id  attribute :contact, Contact, public?: true }
}
#[test]
fn embedded_resources_can_be_updated_in_part() {
    let contact = map! { email: "a@example.com", address: map! { city: "Springfield" } };
    let person = ash::create_input(Person, map! { contact: contact }, ()).unwrap();
    let input = map! { contact: map! { email: "b@example.com" } };
    let result = ash::bulk_update(vec![person], "update", input, returning(STREAM));
    assert_status(&result, BulkStatus::Success, 0);
    let contact = &result.records.unwrap()[0]["contact"];
    assert_eq!(contact.field("email"), Value::from("b@example.com"));
    assert_eq!(contact.field("address").field("city"), Value::from("Springfield"));
}

// ------------------------------------------------------------------- Notifications and transactions

#[test]
fn nested_actions_notify_once() {
    let opts = || returning(STREAM).notify(true);
    let ran = ORDERS.on(&["a", "b"], "updates_itself", opts());
    assert_status(&ran.result, BulkStatus::Success, 0);
    assert_eq!(count(&ran.seen, "notified"), 4);
    for strategy in STRATEGIES {
        let opts = returning(strategy).return_notifications(true);
        let notifications = ORDERS.on(&["a", "b"], "update", opts).result.notifications.unwrap();
        assert_eq!(notifications.len(), 2);
        for notification in notifications {
            assert_eq!(notification.data.unwrap()["title2"], Value::from("new"), "{strategy:?}");
            let changeset = notification.changeset.unwrap();
            assert_eq!(changeset.get_attribute("title2"), Value::from("new"), "{strategy:?}");
        }
    }
    for (action, strategy) in [("nested", STREAM), ("nested_atomically", ATOMIC_BATCHES)] {
        let ran = POSTS.on(&["a", "b", "c"], action, opts().strategy(strategy));
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!(count(&ran.seen, "notified"), 9, "{strategy:?}");
    }
    // The nested action sends its own notifications.
    let ran = POSTS.on(&["a", "b", "c"], "nested", opts().return_notifications(true));
    let returned = ran.result.notifications.unwrap().len();
    assert_eq!((returned, count(&ran.seen, "notified")), (3, 6));

    // The same goes for the update of a single record.
    let order = ORDERS.seed(&["a"]).remove(0);
    let changeset = Changeset::for_update(&order, "updates_itself", map! { title2: "new" }, ());
    let opts_returning = Opts::new().return_notifications(true);
    let (_, notifications) =
        ash::update_returning_notifications(changeset, opts_returning).unwrap();
    let described = notifications.iter().map(|notification| {
        let changed = notification.changeset.as_ref().unwrap().fetch_change("title2");
        (notification.action.as_ref().unwrap().name.to_string(), changed)
    });
    let mut described: Vec<_> = described.collect();
    described.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(described, [("other".into(), None), ("updates_itself".into(), Some("new".into()))]);

    ORDERS.seed(&["a", "b"]);
    let changeset = Changeset::for_create(Order, "create", map! { title: "outer" }, ())
        .before_action(move |changeset| {
            let orders = ash::read(Order, ()).unwrap().into_records();
            let updated = ash::bulk_update(orders, "update", map! { title2: "new" }, opts());
            assert!(updated.is_success());
            changeset
        });
    ash::create(changeset, ()).unwrap();
    let mut notified = seen();
    notified.sort();
    assert_eq!(notified, ["notified a", "notified b", "notified outer"]);
}

#[test]
fn before_action_errors_roll_back() {
    let ran = ORDERS.on(&["a", "fail"], "fail_before", returning(STREAM).notify(true));
    assert_eq!((ran.result.status, ran.written), (BulkStatus::Error, 0));
    assert!(message(&ran.result).contains("not good") && ran.seen.is_empty());
}

#[test]
fn notifications_of_managed_relationships_follow_the_transaction() {
    let run = |titles: &[&str], opts: Opts| {
        clear(Note::resource());
        let orders = ORDERS.seed(titles);
        let input = map! { notes: [map! { title: "note" }] };
        let opts = opts.strategy(STREAM).stop_on_error(false).return_errors(true);
        let result = ash::bulk_update(orders, "add_notes", input, opts);
        let sent = count(&seen(), "notified note");
        let returned = result.notifications.as_ref().map(|notifications| {
            let notes = notifications.iter().filter(|n| n.resource == Some(Note::resource()));
            notes.count()
        });
        (result.error_count, stored(Note::resource()).len(), sent, returned)
    };
    let notify = || Opts::new().notify(true);
    let returned = || Opts::new().return_notifications(true);
    assert_eq!(run(&["ok"], notify()), (0, 1, 1, None));
    assert_eq!(run(&["fail"], notify()), (1, 0, 0, None));
    assert_eq!(run(&["fail"], returned()), (1, 0, 0, Some(0)));
    assert_eq!(run(&["ok", "fail"], returned().batch_size(1)), (1, 1, 0, Some(1)));
    assert_eq!(run(&["ok", "fail"], notify().batch_size(2)), (2, 0, 0, None));
    assert_eq!(run(&["fail"], notify().rollback_on_error(false)), (1, 1, 1, None));

    clear(Note::resource());
    let order = ORDERS.seed(&["fail"]).remove(0);
    let notes = || list![map! { title: "note" }];
    assert!(Order::add_notes(&order, notes(), (), ()).is_err());
    assert!(Order::add_notes(&order["id"], notes(), (), ()).is_err());
    assert!(seen().is_empty() && stored(Note::resource()).is_empty());
    let order = ORDERS.seed(&["ok"]).remove(0);
    Order::add_notes(&order["id"], notes(), (), ()).unwrap();
    assert_eq!((count(&seen(), "notified note"), stored(Note::resource()).len()), (1, 1));
}

// ---------------------------------------------------------------------------------- Relationships

#[test]
fn relationships_can_be_managed() {
    let run = |action: &str, strategy: &[BulkStrategy]| {
        clear(PostLink::resource());
        let posts = POSTS.seed(&["a", "b", "main"]);
        for post in &posts[..2] {
            let input = map! { source_post_id: &posts[2]["id"], destination_post_id: &post["id"] };
            ash::create_input(PostLink, input, ()).unwrap();
        }
        let input = map! { title2: "new", related_posts: [posts[0]["id"].clone()] };
        let result = ash::bulk_update(vec![posts[2].clone()], action, input, returning(strategy));
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(result.records.unwrap()[0]["title2"], Value::from("new"));
        let main = ash::load(posts[2].clone(), "related_posts", ()).unwrap();
        let mut related: Vec<String> =
            main.related_list("related_posts").iter().map(title).collect();
        related.sort();
        related
    };
    assert_eq!(run("remove_related", STREAM), ["b"]);
    assert_eq!(run("remove_related", &[BulkStrategy::AtomicBatches, BulkStrategy::Stream]), ["b"]);
    assert_eq!(run("ignored_relationship", ATOMIC), ["a", "b"]);
}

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
        update :relate {
            require_atomic? false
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
    let tenant = |tenant: &str| Opts::new().tenant(tenant);
    let create =
        |name: &str, org: &str| ash::create_input(Tag, map! { name: name }, tenant(org)).unwrap();
    for strategy in STRATEGIES {
        clear(Tag::resource());
        let (tag, _) = (create("a", "acme"), create("a", "other"));
        let run = |target: ash::BulkTarget, opts: Opts| {
            ash::bulk_update(target, "update", map! { name: "b" }, opts)
        };
        let result = run(Query::new(Tag).into(), returning(strategy).tenant("acme"));
        assert_status(&result, BulkStatus::Success, 0);
        let record = &result.records.as_ref().unwrap()[0];
        assert_eq!(record.get_metadata("tenant"), Some(&Value::from("acme")), "{strategy:?}");
        assert_eq!(stored_values(Tag::resource(), "name"), ["a", "b"].map(Value::from));
        // Without a tenant, nothing can be found.
        let result = run(Query::new(Tag).into(), returning(strategy));
        assert_status(&result, BulkStatus::Error, 1);
        assert!(message(&result).contains("tenant"));
        let result = run(tag.into(), returning(strategy).tenant("other"));
        assert!(result.records.clone().unwrap_or_default().is_empty(), "{strategy:?} {result:?}");
    }
    clear(Tag::resource());
    let tag = create("main", "acme");
    create("related", "acme");
    let input = map! { related_tags: ["related", "new"] };
    let opts = returning(STREAM).tenant("acme").load("related_tags");
    let result = ash::bulk_update(vec![tag], "relate", input, opts);
    assert_status(&result, BulkStatus::Success, 0);
    let tag = result.records.unwrap().remove(0);
    let related: Vec<Value> =
        tag.related_list("related_tags").iter().map(|tag| tag["name"].clone()).collect();
    assert!(related.len() == 2 && related.contains(&"related".into()), "{related:?}");
    assert_eq!(stored(Tag::resource()).len(), 3);

    let first_page = |input: Value, page: PageOpts| {
        let query = Query::new(Tag).sort("name").select(&["name"]).page(page.limit(1).count(true));
        let opts = returning(STREAM).tenant("acme").load(("related_tags", query));
        let input = map! { related_tags: input };
        let result = ash::bulk_update(vec![tag.clone()], "relate", input, opts);
        assert_status(&result, BulkStatus::Success, 0);
        let Value::Opaque(page) = result.records.unwrap()[0]["related_tags"].clone() else {
            panic!("not a page")
        };
        page.downcast_ref::<Page>().expect("a page").clone()
    };
    let first = first_page(list!["related"], PageOpts::new());
    assert_eq!((&first[0]["name"], first.count, first.more), (&"new".into(), Some(2), true));
    let keyset = Page::keyset_of(&first[0]).unwrap().to_owned();
    let last = first_page(list!["third"], PageOpts::new().after(keyset.clone()));
    assert_eq!((&last[0]["name"], last.count, last.more), (&"related".into(), Some(3), true));
    assert_eq!((last.after, last.before), (Some(keyset), None));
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
        read :forbidden
        update :with_argument {
            argument :authorize?, :boolean, allow_nil?: false
            change set_context(%{authorize?: ^arg(:authorize?)})
            change RequireActor
            change Hooks::NOTE
        }
        update :with_context { change RequireActor }
        update :unless_locked { }
        update :as_actor { }
        update :set_parent {
            require_atomic? false
            argument :parent_id, :uuid, allow_nil?: false
            change manage_relationship(:parent_id, :parent, type: :append)
        }
    }
    policies {
        policy action(:forbidden) { access_type :strict  forbid_if always() }
        policy action([:with_argument, :with_context]) { authorize_if context_equals(:authorize?, true) }
        policy action(:unless_locked) { forbid_if simple_check(TitleIsLocked)  authorize_if always() }
        policy action(:unhidden) { authorize_if expr(title != "hidden") }
        policy action(:as_actor) { authorize_if actor_present() }
        policy always() { authorize_if always() }
    }
    field_policies {
        field_policy [:hidden, :hidden_calc] { forbid_if always() }
        field_policy :* { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :title2, :string, public?: true
        attribute :hidden, :string, public?: true
    }
    calculations { calculate :hidden_calc, :string, expr("something"), public?: true }
    relationships { belongs_to :parent, Secret, read_action: :forbidden, attribute_public?: false }
    code_interface { define :with_argument }
}
const SECRETS: Subject = Subject { resource: || Secret.into(), ..POSTS };
const EVERY: &[BulkStrategy] =
    &[BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream];

#[test]
fn updates_are_authorized() {
    for strategy in STRATEGIES {
        let run = |allowed: bool, opts: Opts| {
            let secrets = SECRETS.seed(&["a", "b", "c"]);
            let input = map! { title2: "new", "authorize?": allowed };
            let opts = opts.authorize(true).actor(map! { id: 1 }).load("hidden_calc");
            ash::bulk_update(secrets, "with_argument", input, opts)
        };
        let result = run(true, returning(strategy));
        assert_status(&result, BulkStatus::Success, 0);
        for record in result.records.unwrap() {
            assert_eq!(record["title2"], Value::from("new"));
            assert!(record["hidden"].is_forbidden_field(), "{strategy:?}");
            assert!(record["hidden_calc"].is_forbidden_field(), "{strategy:?}");
        }
        seen();
        let result = run(false, returning(strategy));
        assert_status(&result, BulkStatus::Error, 1);
        assert_eq!(error(&result).class(), ErrorClass::Forbidden, "{strategy:?}");
        assert_eq!(count(&seen(), "transaction error Forbidden"), 1);
        let result = run(false, returning(strategy).stop_on_error(false));
        let errors = if strategy == STREAM { 3 } else { 1 };
        assert_status(&result, BulkStatus::Error, errors);
        assert_eq!(updated(3, stored(Secret::resource())), 0);

        let opts = returning(strategy).authorize(true).actor("me");
        let opts = opts.context(map! { "authorize?": true });
        assert_status(
            &SECRETS.on(&["a", "b"], "with_context", opts).result,
            BulkStatus::Success,
            0,
        );
    }
    let id = SECRETS.seed(&["a"])[0]["id"].clone();
    let update = |allowed: bool| {
        let input = map! { title2: "new", "authorize?": allowed };
        Secret::with_argument(&id, input, Opts::new().actor("me"))
    };
    assert_eq!(update(false).unwrap_err().class(), ErrorClass::Forbidden);
    assert_eq!(updated(1, stored(Secret::resource())), 0);
    assert_eq!(update(true).unwrap()["title2"], Value::from("new"));
}

#[test]
fn policies_can_need_the_original_data() {
    let run = |target: ash::BulkTarget, strategy: &[BulkStrategy]| {
        let result = (SECRETS.run)(target, "unless_locked", returning(strategy).authorize(true));
        (updated(2, stored(Secret::resource())), result)
    };
    let query = |title: &str| Query::new(Secret).filter(expr!(title == ^title));
    let secrets = SECRETS.seed(&["locked", "unlocked"]);
    let (written, result) = run(query("locked").into(), EVERY);
    assert_status(&result, BulkStatus::Error, 1);
    assert_eq!((written, error(&result).class()), (0, ErrorClass::Forbidden));
    let (written, result) = run(secrets[0].clone().into(), EVERY);
    assert_eq!((written, error(&result).class()), (0, ErrorClass::Forbidden));
    for (target, strategy) in [
        (query("unlocked").into(), &EVERY[..2]),
        (Query::new(Secret).into(), ATOMIC),
        (secrets[1].clone().into(), ATOMIC),
    ] {
        let (written, result) = run(target, strategy);
        assert_eq!((written, result.status), (0, BulkStatus::Error));
        let text = message(&result);
        assert!(text.contains("had no matching bulk strategy that could be used"), "{text}");
        assert!(text.contains("Could not use `:stream`: Not in requested strategies"), "{text}");
    }
    for target in [query("unlocked").into(), secrets[1].clone().into()] {
        let (written, result) = run(target, EVERY);
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!((written, titles_of(&result)), (1, vec!["unlocked".into()]));
    }
}

#[test]
fn the_query_is_authorized_too() {
    let opts = || returning(&[BulkStrategy::Atomic, BulkStrategy::Stream]).authorize(true);
    let run = |target: Query, action: &str, opts: Opts| {
        SECRETS.seed(&["hidden", "visible"]);
        let opts = opts.read_action("unhidden").allow_stream_with(StreamStrategy::FullRead);
        let result = (SECRETS.run)(target.into(), action, opts);
        assert_status(&result, BulkStatus::Success, 0);
        // The others are neither returned nor written.
        let titles = titles_of(&result);
        assert_eq!(updated(2, stored(Secret::resource())), titles.len());
        titles
    };
    for action in ["update", "unless_locked"] {
        let query = || Query::new(Secret).sort("title");
        assert_eq!(run(query(), action, opts()), ["visible"]);
        let all = opts().authorize_query(false);
        assert_eq!(run(query(), action, all), ["hidden", "visible"]);
    }
    // A query is read and written as the actor it was built for, unless another one is given.
    let built =
        || Query::new(Secret).for_read("unhidden", map! {}, Opts::new().actor(map! { id: "user" }));
    for strategy in [ATOMIC, STREAM] {
        assert_eq!(run(built(), "as_actor", returning(strategy).authorize(true)), ["visible"]);
    }
    SECRETS.seed(&["visible"]);
    let opts = returning(STREAM).actor(()).allow_stream_with(StreamStrategy::FullRead);
    let result = (SECRETS.run)(built().into(), "as_actor", opts);
    assert!(result.records.unwrap_or_default().is_empty());
    assert_eq!(updated(1, stored(Secret::resource())), 0);
}

#[test]
fn errors_of_managed_belongs_to_relationships_are_returned() {
    let parent = SECRETS.seed(&["parent"]).remove(0);
    // Loading the current parent fails, as its read action is forbidden.
    let opts = Opts::new().authorize(false);
    let changeset = Changeset::for_create(Secret, "create", map! { title: "a" }, opts)
        .force_change_attribute("parent_id", parent["id"].clone());
    let secret = ash::create(changeset, ()).unwrap();
    let query = Query::new(Secret).filter(expr!(title == "a"));
    let opts = returning(STREAM).notify(true).authorize(true);
    let input = map! { parent_id: &secret["id"] };
    let result = ash::bulk_update(query, "set_parent", input, opts);
    assert_status(&result, BulkStatus::Error, 1);
    assert_eq!(error(&result).class(), ErrorClass::Forbidden);
}

resource! {
    pub Gated, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read, create: []]
        update :cancel {
            require_atomic? false
            change |changeset, _context| changeset
            change set_attribute(:state, :cancelled)
        }
        destroy :delete { require_atomic? false  change |changeset, _context| changeset }
    }
    policies {
        policy action_type(:read) { access_type :strict  authorize_if actor_present() }
        policy action_type([:create, :update, :destroy]) { authorize_if always() }
    }
    code_interface {
        define :cancel_by_id, action: :cancel, get_by: [:id]
        define :delete_by_id, action: :delete, get_by: [:id]
    }
    attributes {
        uuid_primary_key :id
        attribute :state, :atom, allow_nil?: false, default: :pending, public?: true
    }
}

#[test]
fn a_failing_read_is_an_error() {
    let pending = ash::create_input(Gated, map! {}, Opts::new().authorize(false)).unwrap();
    let strategy = &[BulkStrategy::Atomic, BulkStrategy::Stream];
    type Run = fn(Opts) -> BulkResult;
    let update: Run = |opts| ash::bulk_update(Gated, "cancel", map! {}, opts);
    let destroy: Run = |opts| ash::bulk_destroy(Gated, "delete", map! {}, opts);
    for run in [update, destroy] {
        let run = |opts: Opts| run(opts.strategy(strategy));
        for stop in [true, false] {
            let result = run(Opts::new().return_errors(true).stop_on_error(stop));
            assert_status(&result, BulkStatus::Error, 1);
            assert_eq!(error(&result).class(), ErrorClass::Forbidden);
            let result = run(Opts::new().stop_on_error(stop));
            assert_eq!((result.status, result.error_count), (BulkStatus::Error, 1));
        }
    }
    let id = &pending["id"];
    assert_eq!(Gated::cancel_by_id(id, (), ()).unwrap_err().class(), ErrorClass::Forbidden);
    assert_eq!(Gated::delete_by_id(id, (), ()).unwrap_err().class(), ErrorClass::Forbidden);

    let me = || Opts::new().actor("me");
    assert_status(&update(me().strategy(strategy)), BulkStatus::Success, 0);
    assert_eq!(stored_values(Gated::resource(), "state"), [Value::atom("cancelled")]);
    assert_eq!(Gated::cancel_by_id(id, (), me()).unwrap()["state"], Value::atom("cancelled"));
    Gated::delete_by_id(id, (), me()).unwrap();
    assert!(stored(Gated::resource()).is_empty());
}
