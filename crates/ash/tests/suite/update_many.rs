//! `update_many`: many records, each with its own input.

use crate::bulk_support::{
    ATOMIC, ATOMIC_BATCHES, Callbacks, Hooks, STREAM, TitleRecorder, assert_status, count,
    titles_of,
};
use crate::support::{see, seen, stored, stored_values};
use ash::changeset::Changeset;
use ash::data_layer::ets::Ets;
use ash::data_layer::{BulkUpdateOptions, BulkWrite, DataLayer, DlQuery, DlResult, Feature};
use ash::expr::EvalOpts;
use ash::expr::function::Evaluated;
use ash::filter::runtime::filter_matches;
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::change::{AtomicChange, BatchItem, Change};
use ash::types::Atomic;
use ash::{BulkResult, BulkStatus};

domain! {
    pub Blog;
    resources { allow_unregistered? true }
}
domain! {
    pub AlwaysAuthorized;
    authorization { authorize :always }
    resources { allow_unregistered? true }
}

/// Only updates many records at once. The records are the ones that the caller has.
struct Recording;
impl DataLayer for Recording {
    fn name(&self) -> Atom {
        Atom::new("Recording")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        matches!(
            feature,
            Feature::UpdateMany
                | Feature::Update
                | Feature::AtomicUpdate
                | Feature::ChangesetFilter
                | Feature::Filter
                | Feature::BooleanFilter
                | Feature::NestedExpressions
                | Feature::FilterOperator(_)
                | Feature::FilterFunction(_)
                | Feature::Multitenancy
                | Feature::CompositePrimaryKey
        )
    }
    fn resource_to_query(&self, _: Resource, _: Option<Domain>) -> DlQuery {
        DlQuery::new(())
    }
    fn update_many(
        &self,
        _: Resource,
        changesets: Vec<Changeset>,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        let timeout = changesets[0].timeout;
        see(format!("update_many {} {timeout:?} {:?}", changesets.len(), options.tenant));
        let mut records = vec![];
        for changeset in changesets {
            let opts = EvalOpts { resource: Some(changeset.resource), ..Default::default() };
            let data = changeset.data_record().unwrap().clone();
            let filter = changeset.filter.as_ref().and_then(|f| f.expression.as_ref());
            if filter_matches(vec![data], filter, &opts)?.is_empty() {
                continue;
            }
            let mut updated = changeset.force_apply_attributes();
            for (name, value) in &changeset.atomics {
                let opts = EvalOpts { record: changeset.data_record().cloned(), ..opts.clone() };
                let Evaluated::Known(value) = ash::expr::eval(value, &opts).unwrap() else {
                    panic!("{value:?} can not be evaluated");
                };
                updated.put(*name, value);
            }
            records.push(updated);
        }
        Ok(BulkWrite { records: Some(records), failed: vec![] })
    }
}
static RECORDING: Recording = Recording;

resource! {
    pub Post, domain: Blog, data_layer: Ets, simple_notifiers: [TitleRecorder];
    ets { private? true }
    actions {
        default_accept [:title, :score]
        defaults [:read, :destroy, :create, :update]
        update :callbacks { change Callbacks }
        update :note { change Hooks::NOTE }
        update :fail_action { change Hooks::FAIL_ACTION }
        update :increment { accept []  argument :by, :integer  change atomic_update(:score, expr(score + ^arg(:by))) }
        update :not_atomic {
            require_atomic? false
            change |changeset, _context| changeset.force_change_attribute("score", 99)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :score, :integer, public?: true, constraints: [min: 0]
        update_timestamp :updated_at
    }
}
/// Notes the changes of the changeset that each record comes with.
struct NoteChanges;
impl Change for NoteChanges {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, changeset: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(changeset.clone())))
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        for (changeset, record) in &results {
            let value = |name: &str| changeset.fetch_change(name).unwrap_or_default();
            see(format!("{:?}: {:?} {:?}", record["id"], value("title"), value("score")));
        }
        vec![]
    }
}
resource! {
    pub Entry, domain: Blog, data_layer: RECORDING;
    actions {
        defaults [:read, update: [:title, :at, :score]]
        update :note_changes { accept [:title, :score]  change NoteChanges }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true, constraints: [match: "^[a-z ]*$"]
        attribute :at, :utc_datetime_usec, public?: true
        attribute :score, :integer, public?: true, constraints: [min: 0]
    }
}

fn posts(titles: &[&str]) -> Vec<Record> {
    let create =
        |title: &&str| ash::create_input(Post, map! { title: *title, score: 1 }, ()).unwrap();
    let created = titles.iter().map(create).collect();
    seen();
    created
}
fn returning() -> Opts {
    Opts::new().return_records(true).return_errors(true)
}
fn many(targets: Vec<(Value, Map)>, action: &str, opts: Opts) -> BulkResult {
    ash::update_many(targets, Post, action, opts)
}
fn scores() -> Vec<i128> {
    stored_values(Post::resource(), "score").iter().map(|score| score.as_int().unwrap()).collect()
}

#[test]
fn every_record_gets_its_own_input() {
    for strategy in [None, Some(ATOMIC), Some(ATOMIC_BATCHES), Some(STREAM)] {
        crate::support::clear(Post::resource());
        let posts = posts(&["a", "b", "c"]);
        let targets = vec![
            (Value::from(&posts[0]), map! { title: "a2" }),
            (posts[1]["id"].clone(), map! { score: "20" }),
            (map! { id: &posts[2]["id"] }.into(), map! { title: "c2", score: 30 }),
        ];
        let opts = Opts { strategy: strategy.map(<[_]>::to_vec), ..returning() };
        let result = many(targets, "update", opts.notify(true));
        assert_status(&result, BulkStatus::Success, 0);
        let mut titles = titles_of(&result);
        titles.sort();
        assert_eq!(titles, ["a2", "b", "c2"], "{strategy:?}");
        assert_eq!(stored_values(Post::resource(), "title"), ["a2", "b", "c2"].map(Value::from));
        assert_eq!(scores(), [1, 20, 30]);
        assert_eq!(count(&seen(), "notified"), 3);
        let updated = result.records.unwrap();
        assert!(updated.iter().all(|record| record["updated_at"] > posts[0]["updated_at"]));
    }
}

#[test]
fn returns_what_was_asked_for() {
    let posts = posts(&["a", "b"]);
    let targets = |score: i64| {
        posts.iter().map(|post| (Value::from(post), map! { score: score })).collect::<Vec<_>>()
    };
    let result = many(targets(2), "update", Opts::new());
    assert_status(&result, BulkStatus::Success, 0);
    assert!(result.records.is_none() && result.errors.is_none() && result.notifications.is_none());
    for strategy in [ATOMIC_BATCHES, STREAM] {
        let opts = Opts::new().strategy(strategy).return_notifications(true).timeout(500);
        let result = many(targets(3), "update", opts);
        let notifications = result.notifications.unwrap();
        assert_eq!(notifications.len(), 2);
        assert!(notifications.iter().all(|n| n.changeset.as_ref().unwrap().timeout == Some(500)));
    }
    let nothing = many(vec![], "update", returning());
    assert_eq!((nothing.status, nothing.records.unwrap().len()), (BulkStatus::Success, 0));
    assert!(seen().is_empty());
}

#[test]
fn expressions_use_the_arguments_of_each_record() {
    let posts = posts(&["a", "b"]);
    let targets =
        vec![(Value::from(&posts[0]), map! { by: 1 }), (Value::from(&posts[1]), map! { by: 10 })];
    let result = many(targets, "increment", returning());
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(scores(), [2, 11]);
}

#[test]
fn records_that_do_not_exist_are_errors() {
    let posts = posts(&["a", "b"]);
    ash::destroy(&posts[1], ()).unwrap();
    for strategy in [ATOMIC_BATCHES, STREAM] {
        let targets = vec![
            (Value::from(&posts[0]), map! { score: 5 }),
            (Value::from(&posts[1]), map! { score: 5 }),
            (posts[1]["id"].clone(), map! { score: 5 }),
        ];
        let result = many(targets, "update", returning().strategy(strategy));
        assert_status(&result, BulkStatus::PartialSuccess, 2);
        assert_eq!(titles_of(&result), ["a"]);
        let errors = result.errors.unwrap();
        assert!(errors.iter().any(|error| error.has_kind(ErrorKind::StaleRecord)));
        assert!(errors.iter().any(|error| error.has_kind(ErrorKind::NotFound)), "{errors:?}");
    }
    let result = many(vec![(Value::from([1, 2]), map! {})], "update", returning());
    assert_eq!(result.status, BulkStatus::Error);
}

#[test]
fn invalid_input_only_affects_its_record() {
    let posts = posts(&["a", "b", "c"]);
    let targets = vec![
        (Value::from(&posts[0]), map! { score: 5 }),
        (Value::from(&posts[1]), map! { score: -1 }),
        (Value::from(&posts[2]), map! { title: () }),
    ];
    for strategy in [ATOMIC_BATCHES, STREAM] {
        let result = many(targets.clone(), "update", returning().strategy(strategy));
        assert_status(&result, BulkStatus::PartialSuccess, 2);
        let errors = result.errors.unwrap();
        assert!(errors.iter().all(|error| error.class() == ErrorClass::Invalid));
        assert_eq!(scores(), [1, 1, 5]);
    }
}

#[test]
fn hooks_run_for_each_record() {
    let targets = |titles: &[&str]| {
        let posts = posts(titles);
        posts.iter().map(|post| (Value::from(post), map! { score: 2 })).collect::<Vec<_>>()
    };
    let result = many(targets(&["a", "b"]), "callbacks", returning().actor("me"));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(count(&seen(), "after_batch"), 2);
    // Hooks after the transaction need one for each record.
    for strategy in [ATOMIC_BATCHES, STREAM] {
        let result = many(targets(&["a", "b"]), "note", returning().strategy(strategy));
        assert_status(&result, BulkStatus::Success, 0);
        assert_eq!(count(&seen(), "transaction"), 2, "{strategy:?}");
        let result = many(targets(&["a", "fail"]), "fail_action", returning().strategy(strategy));
        assert_status(&result, BulkStatus::PartialSuccess, 1);
        assert_eq!(titles_of(&result), ["a"]);
        seen();
    }
}

#[test]
fn not_everything_is_atomic() {
    let targets =
        || posts(&["a", "b"]).iter().map(|post| (Value::from(post), map! {})).collect::<Vec<_>>();
    let result = many(targets(), "not_atomic", returning());
    assert_status(&result, BulkStatus::Error, 1);
    assert!(result.errors.unwrap()[0].has_kind(ErrorKind::NoMatchingBulkStrategy));
    let strategy = [BulkStrategy::AtomicBatches, BulkStrategy::Stream];
    let result = many(targets(), "not_atomic", returning().strategy(&strategy));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(scores(), [1, 1, 99, 99]);
}

// ---------------------------------------------------------------------------------- One statement

fn entry(id: i64) -> Record {
    Record::build(Entry::resource(), map! { id: id, title: "old", score: 0 })
}

#[test]
fn literals_share_a_statement() {
    let at = |minute: i64| format!("2026-01-01T00:{minute:02}:00.000007Z");
    let targets: Vec<_> =
        (1..=3).map(|id| (entry(id), map! { at: at(id), title: "new", score: "4" })).collect();
    let result = ash::update_many(targets, Entry, "update", returning().timeout(500));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(seen(), ["update_many 3 Some(500) None"]);
    for record in result.records.unwrap() {
        let minute = record["id"].as_int().unwrap() as i64;
        assert!(format!("{:?}", record["at"]).contains(&format!("00:{minute:02}:00.000007")));
        assert_eq!((&record["title"], &record["score"]), (&"new".into(), &4.into()));
    }
    for input in [map! { title: "NEW" }, map! { score: -1 }] {
        let result = ash::update_many([(entry(1), input)], Entry, "update", returning());
        assert_eq!(result.status, BulkStatus::Error);
    }
    assert!(seen().is_empty());
}

#[test]
fn callbacks_get_the_changeset_of_each_record() {
    let targets = ["a", "b", "c"].into_iter().zip(1i64..);
    let targets = targets.map(|(title, id)| (entry(id), map! { title: title, score: id }));
    let result = ash::update_many(targets, Entry, "note_changes", returning());
    assert_status(&result, BulkStatus::Success, 0);
    let notes = [r#"1: "a" 1"#, r#"2: "b" 2"#, r#"3: "c" 3"#];
    assert_eq!(seen(), [&["update_many 3 None None"][..], &notes].concat());
}

#[test]
fn batches_have_the_requested_size() {
    let run = |opts: Opts| {
        let targets = (1..=5).map(|id| (entry(id), map! { score: id }));
        assert_status(&ash::update_many(targets, Entry, "update", opts), BulkStatus::Success, 0);
        seen()
    };
    let sizes = |sizes: &[usize]| {
        sizes.iter().map(|size| format!("update_many {size} None None")).collect::<Vec<_>>()
    };
    assert_eq!(run(Opts::new()), sizes(&[5]));
    assert_eq!(run(Opts::new().batch_size(2)), sizes(&[2, 2, 1]));
    assert_eq!(run(Opts::new().batch_size(2).strategy(ATOMIC)), sizes(&[5]));
}

resource! {
    pub Invoice, domain: Blog, data_layer: RECORDING;
    multitenancy { strategy :attribute  attribute :tenant_id }
    actions { defaults [:read, update: [:amount]] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :tenant_id, :string, allow_nil?: false, public?: true
        attribute :amount, :integer, allow_nil?: false, public?: true
    }
}

#[test]
fn tenants_only_reach_their_own_records() {
    let run = |tenant: &str, opts: Opts| {
        let fields = map! { id: 9, tenant_id: tenant, amount: 500 };
        let invoice = Record::build(Invoice::resource(), fields);
        ash::update_many([(invoice, map! { amount: 0 })], Invoice, "update", opts)
    };
    let result = run("victim", returning());
    assert_status(&result, BulkStatus::Error, 1);
    assert!(result.errors.unwrap()[0].has_kind(ErrorKind::TenantRequired));
    assert!(seen().is_empty());
    let result = run("acme", returning().tenant("acme"));
    assert_status(&result, BulkStatus::Success, 0);
    assert_eq!(seen(), ["update_many 1 None Some(\"acme\")"]);
    let result = run("victim", returning().tenant("acme"));
    assert!(result.records.unwrap().is_empty());
}

// ----------------------------------------------------------------------------------- Authorization

macro_rules! owned {
    ($name:ident, $domain:ident, { $($policies:tt)* }) => {
        resource! {
            pub $name, domain: $domain, data_layer: RECORDING, authorizers: [PolicyAuthorizer];
            actions {
                defaults [:read, update: [:body]]
                update :as_owner { accept [:body]  argument :owner, :string, allow_nil?: false }
            }
            attributes {
                attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
                attribute :owner_id, :string, allow_nil?: false, public?: true
                attribute :body, :string, public?: true
                attribute :secret, :string, public?: true
                attribute :notes, :string, public?: true
            }
            $($policies)*
        }
    };
}
owned!(OwnerOnly, Blog, {
    policies {
        policy action(:update) { authorize_if expr(owner_id == ^actor(:id)) }
        policy action(:as_owner) { authorize_if expr(owner_id == ^arg(:owner)) }
    }
});
owned!(AlwaysOwnerOnly, AlwaysAuthorized, {
    policies { policy action_type(:update) { authorize_if expr(owner_id == ^actor(:id)) } }
});
owned!(ReadableByOwner, Blog, {
    policies {
        policy action_type(:read) { authorize_if expr(owner_id == ^actor(:id)) }
        policy action_type(:update) { authorize_if always() }
    }
});
owned!(PartlyHidden, Blog, {
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :secret { authorize_if actor_attribute_equals(:admin, true) }
        field_policy :notes { authorize_if expr(owner_id == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
});

fn owned(resource: Resource, id: i64, owner: &str) -> Record {
    let fields = map! { id: id, owner_id: owner, body: "before", secret: "s3cret", notes: "notes" };
    Record::build(resource, fields)
}
fn write_as(actor: &str, record: Record, opts: Opts) -> usize {
    let resource = record.resource;
    let opts = opts.actor(map! { id: actor }).return_records(true);
    let updated = ash::update_many([(record, map! { body: "after" })], resource, "update", opts);
    updated.records.unwrap_or_default().len()
}

#[test]
fn policies_filter_each_record() {
    // This is also the default of the domain.
    for opts in [Opts::new().authorize(true), Opts::new(), Opts::new().strategy(ATOMIC)] {
        assert_eq!(write_as("me", owned(OwnerOnly::resource(), 1, "me"), opts.clone()), 1);
        assert_eq!(write_as("other", owned(OwnerOnly::resource(), 1, "me"), opts), 0);
    }
    assert_eq!(
        write_as("other", owned(OwnerOnly::resource(), 1, "me"), Opts::new().authorize(false)),
        1
    );
    assert_eq!(write_as("me", owned(AlwaysOwnerOnly::resource(), 1, "me"), Opts::new()), 1);
    assert_eq!(write_as("other", owned(AlwaysOwnerOnly::resource(), 1, "me"), Opts::new()), 0);

    // Records with the same changes can still have different filters.
    let run = |owners: [&str; 2], arguments: [&str; 2]| {
        let resource = OwnerOnly::resource();
        let targets = [
            (owned(resource, 1, owners[0]), map! { body: "after", owner: arguments[0] }),
            (owned(resource, 2, owners[1]), map! { body: "after", owner: arguments[1] }),
        ];
        let result = ash::update_many(targets, resource, "as_owner", returning().authorize(true));
        result.records.unwrap().iter().map(|r| r["id"].as_int().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(run(["alice", "bob"], ["alice", "bob"]), [1, 2]);
    assert_eq!(run(["alice", "bob"], ["alice", "alice"]), [1]);
    assert_eq!(run(["alice", "alice"], ["alice", "bob"]), [1]);
}

#[test]
fn identifiers_need_permission_to_read() {
    let resource = ReadableByOwner::resource();
    let run = |target: Value| {
        let opts = returning().actor(map! { id: "other" });
        let targets = [(target, map! { body: "after" })];
        ash::update_many(targets, resource, "update", opts).records.unwrap().len()
    };
    assert_eq!(run(1.into()), 0);
    assert_eq!(run(owned(resource, 1, "me").into()), 1);
}

#[test]
fn field_policies_apply_to_the_results() {
    let run = |actor: Map, strategy: &[BulkStrategy], authorize: bool| {
        let resource = PartlyHidden::resource();
        let targets = [(owned(resource, 1, "owner"), map! { body: "after" })];
        let opts = returning().actor(actor).authorize(authorize).strategy(strategy);
        let record = ash::update_many(targets, resource, "update", opts).records.unwrap().remove(0);
        assert_eq!(record["body"], Value::from("after"));
        ["secret", "notes"].map(|field| record[field].is_forbidden_field())
    };
    for strategy in [ATOMIC, ATOMIC_BATCHES] {
        assert_eq!(run(map! { id: "other", admin: false }, strategy, true), [true, true]);
        assert_eq!(run(map! { id: "owner", admin: true }, strategy, true), [false, false]);
        assert_eq!(run(map! { id: "other", admin: false }, strategy, false), [false, false]);
    }
    assert!(stored(Post::resource()).is_empty());
}
