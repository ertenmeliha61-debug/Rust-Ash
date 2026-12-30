//! What the callbacks of changes get, on every way that an action can take.

use crate::bulk_support::STRATEGIES;
use crate::support::{see, seen};
use ash::changeset::Phase;
use ash::prelude::*;
use ash::resource::ActionType;
use ash::resource::change::{AtomicChange, BatchItem, Change};
use ash::types::Atomic;
use ash::{BulkStatus, SubjectRef};
use std::sync::atomic::{AtomicBool, Ordering};

/// Notes every callback: the type of the action, its phase, whether `init` ran before, and the value
/// of the template in its options.
struct Note {
    by: Expr,
    initialized: AtomicBool,
    /// Has a `change`, so that a single action does not need the callbacks for batches.
    single: bool,
}
impl Note {
    fn new(single: bool) -> Self {
        Note { by: expr!(^actor(:name)), initialized: AtomicBool::new(false), single }
    }
    fn note(&self, callback: &str, changeset: &Changeset, context: &Context) {
        let by = SubjectRef::Changeset(changeset).fill_value(&self.by).unwrap();
        assert_eq!(by, context.actor().field("name"), "{callback}");
        let initialized = self.initialized.load(Ordering::SeqCst);
        assert!(initialized, "`init` was not called before `{callback}`");
        let type_ = changeset.action_type;
        see(format!("{callback} {type_:?} {:?} {by}", changeset.phase));
    }
}
impl Change for Note {
    fn init(&self) -> ash::Result<()> {
        self.initialized.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        self.note("change", &changeset, context);
        changeset
    }
    fn has_change(&self) -> bool {
        self.single
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        self.note("atomic", changeset, context);
        Ok(Atomic::Atomic(AtomicChange::changeset(changeset.clone())))
    }
    fn batch_callbacks(&self, changesets: &[Changeset], context: &Context) -> bool {
        self.note("batch_callbacks", &changesets[0], context);
        true
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, context: &Context) -> Vec<Changeset> {
        self.note("batch_change", &changesets[0], context);
        changesets
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(
        &self,
        changesets: Vec<Changeset>,
        context: &Context,
    ) -> Vec<BatchItem<Changeset>> {
        self.note("before_batch", &changesets[0], context);
        changesets.into_iter().map(BatchItem::Ok).collect()
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        context: &Context,
    ) -> Vec<BatchItem<Record>> {
        self.note("after_batch", &results[0].0, context);
        results.into_iter().map(|(_, record)| BatchItem::Ok(record)).collect()
    }
}

domain! { CallbackDomain; resources { allow_unregistered? true } }
resource! {
    pub Post, domain: CallbackDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :create { primary? true  accept [:title]  change (Note::new(true)) }
        create :only_batches { accept [:title]  change (Note::new(false)) }
        update :update { accept [:title]  change (Note::new(true)) }
        update :only_batches_too { accept [:title]  change (Note::new(false)) }
        destroy :destroy { change (Note::new(true)) }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}

fn opts() -> Opts {
    Opts::new().actor(map! { name: "zach" }).return_errors(true)
}
/// The callbacks that ran in an action, with their phases, except for the ones that only ask.
#[track_caller]
fn assert_ran(type_: ActionType, expected: &[(&str, Phase)]) {
    let seen = seen();
    assert!(seen.iter().all(|seen| seen.ends_with(" zach")), "{seen:?}");
    let ran: Vec<&String> =
        seen.iter().filter(|seen| !seen.starts_with("batch_callbacks")).collect();
    let expected: Vec<String> = expected
        .iter()
        .map(|(callback, phase)| format!("{callback} {type_:?} {phase:?} zach"))
        .collect();
    assert_eq!(ran, expected.iter().collect::<Vec<_>>());
}
const IN_BATCHES: [(&str, Phase); 3] = [
    ("batch_change", Phase::Pending),
    ("before_batch", Phase::BeforeAction),
    ("after_batch", Phase::AfterAction),
];

#[test]
fn of_creates() {
    ash::create_input(Post, map! { title: "a" }, opts()).unwrap();
    assert_ran(ActionType::Create, &[("change", Phase::Validate)]);
    ash::create_input(Post, map! { title: "a" }, opts().action("only_batches")).unwrap();
    // Then the changes run while the changeset is made.
    let mut single = IN_BATCHES;
    single[0].1 = Phase::Validate;
    assert_ran(ActionType::Create, &single);
    for action in ["create", "only_batches"] {
        let inputs = [map! { title: "a" }, map! { title: "b" }];
        let result = ash::bulk_create(inputs, Post, action, opts());
        assert_eq!(result.status, BulkStatus::Success, "{result:?}");
        assert_ran(ActionType::Create, &IN_BATCHES);
    }
}

#[test]
fn of_updates_and_destroys() {
    for strategy in STRATEGIES {
        let expected: &[(&str, Phase)] = match strategy {
            crate::bulk_support::STREAM => &IN_BATCHES,
            // There is no changeset per record that could be changed before the action.
            _ => &[("atomic", Phase::Atomic), ("after_batch", Phase::AfterAction)],
        };
        ash::bulk_create([map! { title: "a" }, map! { title: "b" }], Post, "create", opts());
        seen();
        for action in ["update", "only_batches_too"] {
            let opts = opts().strategy(strategy);
            let result = ash::bulk_update(Post, action, map! { title: "c" }, opts);
            assert_eq!(result.status, BulkStatus::Success, "{result:?}");
            assert_ran(ActionType::Update, expected);
        }
        // One of them after the other, so that there is one batch.
        let query = Query::new(Post).limit(1);
        let result = ash::bulk_destroy(query, "destroy", map! {}, opts().strategy(strategy));
        assert_eq!(result.status, BulkStatus::Success, "{result:?}");
        assert_ran(ActionType::Destroy, expected);
        ash::bulk_destroy(Post, "destroy", map! {}, opts().strategy(strategy));
        seen();
    }
}
