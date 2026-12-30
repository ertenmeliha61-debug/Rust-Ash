//! Updates and destroys are authorized for the record as it is when it is written, also when it
//! changes after the policies were evaluated.

use crate::database::{Database, Moment, during, statements};
use crate::support::stored;
use ash::opts::BulkTransaction;
use ash::policy::{Check, CheckOutcome, PolicyState};
use ash::prelude::*;
use ash::resource::change::{BatchItem, Change};
use ash::resource::{ActionType, BulkStrategy};
use ash::{BulkResult, ErrorClass, ErrorKind};

domain! {
    pub Office;
    authorization { authorize :by_default }
    resources { allow_unregistered? true }
}

/// A check that needs the record.
struct Owns;
impl Check for Owns {
    fn describe(&self) -> String {
        "the actor owns the record".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> ash::Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(
        &self,
        actor: &Value,
        records: Vec<Record>,
        _: &Map,
        _: &PolicyState,
    ) -> ash::Result<Vec<Record>> {
        Ok(records.into_iter().filter(|record| record["owner"] == actor.field("name")).collect())
    }
}
/// Something that runs before each batch.
struct BeforeBatch;
impl Change for BeforeBatch {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(&self, batch: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        batch.into_iter().map(BatchItem::Ok).collect()
    }
}
/// Gives the record of a changeset to somebody else, as a part of the action.
fn hand_over(changeset: Changeset) -> Changeset {
    let record = changeset.data_record().unwrap().clone();
    give(&record).unwrap();
    changeset
}
fn give(record: &Record) -> ash::Result<Record> {
    ash::update_input(record, map! { owner: "bob" }, opts! { action: "give", authorize: false })
}

macro_rules! notes {
    ($name:ident, $group:ident, $data_layer:ident, { $($policy:tt)* }) => {
        resource! {
            pub $name, domain: Office, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
            ets { transaction_group :$group }
            attributes {
                uuid_primary_key :id
                attribute :owner, :string, public?: true
                attribute :text, :string, public?: true
            }
            relationships {
                belongs_to :folder, Folder { public? true  attribute_writable? true }
                has_many :remarks, Remark { public? true  destination_attribute :note_id }
            }
            calculations { calculate :belongs_to_actor, :boolean, expr(owner == ^actor(:name)) }
            actions {
                default_accept [:text]
                defaults [:read, :destroy, create: :*, update: :*]
                update :give { accept [:owner]  require_atomic? false  atomic_upgrade? false }
                update :atomic
                update :plain { require_atomic? false  atomic_upgrade? false }
                update :outside {
                    require_atomic? false  atomic_upgrade? false  transaction? false
                }
                update :hooked {
                    require_atomic? false
                    change before_action(|changeset, _| changeset)
                }
                update :around {
                    require_atomic? false
                    change |changeset, _context| {
                        changeset.around_action(|changeset, next| next(changeset))
                    }
                }
                update :hooked_outside {
                    require_atomic? false
                    transaction? false
                    change before_action(|changeset, _| changeset)
                }
                update :batched { require_atomic? false  atomic_upgrade? false  change BeforeBatch }
                update :manual {
                    require_atomic? false
                    manual |changeset, _| {
                        let written = ash::data_layer::update(changeset.resource, changeset);
                        written.map_err(|failed| failed.error)
                    }
                }
                update :manual_outside {
                    require_atomic? false
                    transaction? false
                    manual |changeset, _| {
                        let written = ash::data_layer::update(changeset.resource, changeset);
                        written.map_err(|failed| failed.error)
                    }
                }
                update :remark {
                    require_atomic? false
                    argument :remarks, {:array, :map}
                    change manage_relationship(:remarks, type: :create)
                }
                update :remark_after {
                    require_atomic? false
                    atomic_upgrade? false
                    change after_action(|_, note, _| {
                        ash::create_input(Remark, map! { note_id: note["id"].clone() }, ())?;
                        Ok(note)
                    })
                }
                update :hand_over_before {
                    require_atomic? false
                    change |changeset, _| changeset.before_transaction(|c| Ok(hand_over(c)))
                }
                update :hand_over_around {
                    require_atomic? false
                    change |changeset, _| {
                        changeset.around_transaction(|changeset, next| next(hand_over(changeset)))
                    }
                }
                update :hand_over {
                    require_atomic? false
                    change before_action(|changeset, _| hand_over(changeset))
                }
                update :hand_over_outside {
                    require_atomic? false
                    transaction? false
                    change before_action(|changeset, _| hand_over(changeset))
                }
                destroy :hooked_destroy {
                    require_atomic? false
                    change before_action(|changeset, _| changeset)
                }
                destroy :destroy_outside { transaction? false }
                destroy :manual_destroy {
                    require_atomic? false
                    transaction? false
                    manual |changeset, _| {
                        let destroyed = ash::data_layer::destroy(changeset.resource, changeset);
                        destroyed.map_err(|failed| failed.error)?;
                        Ok(changeset.data_record().unwrap().clone())
                    }
                }
                destroy :hand_over_destroy {
                    require_atomic? false
                    change |changeset, _| changeset.before_transaction(|c| Ok(hand_over(c)))
                }
            }
            policies {
                policy action_type([:create, :read]) { authorize_if always() }
                policy action_type([:update, :destroy]) { $($policy)* }
            }
        }
    };
}
resource! {
    pub Folder, domain: Office, data_layer: Database;
    ets { transaction_group :folders }
    attributes {
        uuid_primary_key :id
        attribute :owner, :string, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}

resource! {
    pub Remark, domain: Office, data_layer: Database;
    ets { transaction_group :remarks }
    attributes { uuid_primary_key :id  attribute :note_id, :uuid, public?: true }
    actions { defaults [:read, create: :*] }
}

fn ada() -> Opts {
    opts! { actor: map! { name: "ada" } }
}
fn note(resource: Resource) -> Record {
    let own = ash::create_input(resource, map! { text: "old" }, ada()).unwrap();
    let opts = opts! { action: "give", authorize: false };
    ash::update_input(&own, map! { owner: "ada" }, opts).unwrap()
}
/// What the writer does to the record: a single action, or a bulk one.
type Write = Box<dyn Fn(&Record) -> ash::Result<()>>;
fn update(action: &'static str) -> Write {
    update_with(action, map! { text: "new" })
}
fn update_with(action: &'static str, input: Map) -> Write {
    Box::new(move |note| ash::update_input(note, input.clone(), ada().action(action)).map(|_| ()))
}
fn destroy(action: &'static str) -> Write {
    Box::new(move |note| ash::destroy(note, ada().action(action)).map(|_| ()))
}
fn bulk(action: &'static str, strategy: BulkStrategy, transaction: BulkTransaction) -> Write {
    bulk_with(action, map! { text: "new" }, strategy, transaction)
}
fn bulk_with(
    action: &'static str,
    input: Map,
    strategy: BulkStrategy,
    transaction: BulkTransaction,
) -> Write {
    Box::new(move |note| {
        let opts = ada()
            .strategy(&[strategy])
            .transaction(transaction)
            .return_errors(true)
            .return_records(true);
        let is_destroy = note.resource.action(action).unwrap().type_ == ActionType::Destroy;
        let result: BulkResult = match is_destroy {
            true => ash::bulk_destroy(vec![note.clone()], action, (), opts),
            false => ash::bulk_update(vec![note.clone()], action, input.clone(), opts),
        };
        match (result.errors.unwrap_or_default().pop(), result.records.unwrap_or_default()) {
            (Some(error), _) => Err(error),
            // Records that do not match any more are left out.
            (None, records) if records.is_empty() => {
                Err(AshError::new(ErrorKind::StaleRecord).resource(note.resource))
            }
            _ => Ok(()),
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Expected {
    /// The writer had a lock, so the others had to wait until it was done.
    First,
    /// The others were faster, so the writer may not write any more.
    Forbidden,
    Stale,
}
/// Somebody else takes the record away from its owner while the owner writes it.
#[track_caller]
fn race(resource: Resource, what: &str, write: &Write, moment: Moment, expected: Expected) {
    let note = note(resource);
    statements(resource);
    let taken = note.clone();
    let result = during(
        moment,
        move || {
            // The record may be gone.
            let _ = give(&taken);
        },
        || write(&note),
    );
    let mut writes = statements(resource);
    writes.retain(|statement| !statement.contains("read"));
    let context = format!("{what}, {moment:?}: {result:?}, {writes:?}");
    let left = stored(resource);
    let owners: Vec<Value> = left.iter().map(|note| note["owner"].clone()).collect();
    let outcome = match &result {
        Ok(()) => {
            assert!(!writes[0].contains("bob"), "the writer was not allowed to: {context}");
            assert!(owners.iter().all(|owner| *owner == "bob".into()), "{context}");
            Expected::First
        }
        Err(error) => {
            assert_eq!(writes, ["update bob old"], "{context}");
            assert_eq!(left[0]["text"], "old".into(), "{context}");
            assert!(!error.to_string().contains("bob"));
            match error.class() == ErrorClass::Forbidden {
                true => Expected::Forbidden,
                false => {
                    assert!(error.has_kind(ErrorKind::StaleRecord), "{context}");
                    Expected::Stale
                }
            }
        }
    };
    assert_eq!(outcome, expected, "{context}");
    for note in &left {
        ash::destroy(note, opts! { authorize: false }).unwrap();
    }
}
/// Runs [`race`] at both moments.
#[track_caller]
fn races(resource: Resource, what: &str, write: Write, after_read: Expected, at_write: Expected) {
    race(resource, what, &write, Moment::AfterRead, after_read);
    race(resource, what, &write, Moment::BeforeWrite, at_write);
}
use Expected::{First, Forbidden, Stale};
const BATCH: BulkTransaction = BulkTransaction::Batch;

notes!(ByFilter, by_filter, Database, { authorize_if expr(owner == ^actor(:name)) });
#[test]
fn policies_with_filters() {
    let notes = ByFilter::resource();
    // Without hooks, the filter is a part of the write.
    races(notes, "plain", update("plain"), Stale, Stale);
    races(notes, "outside", update("outside"), Stale, Stale);
    races(notes, "destroy", destroy("destroy"), Stale, Stale);
    races(notes, "destroy outside", destroy("destroy_outside"), Stale, Stale);
    // With hooks, the record is locked before they run.
    races(notes, "hooked", update("hooked"), Forbidden, First);
    races(notes, "around", update("around"), Forbidden, First);
    races(notes, "manual", update("manual"), Forbidden, First);
    races(notes, "hooked destroy", destroy("hooked_destroy"), Forbidden, First);
    // That needs a transaction.
    races(notes, "hooked outside", update("hooked_outside"), Stale, Stale);
    // Atomic updates read nothing before they write.
    race(notes, "atomic", &update("atomic"), Moment::BeforeWrite, Forbidden);
}
#[test]
fn bulk_actions_with_filters() {
    notes!(InBulk, in_bulk, Database, { authorize_if expr(owner == ^actor(:name)) });
    let notes = InBulk::resource();
    for transaction in [BATCH, BulkTransaction::All, BulkTransaction::None] {
        // Records are locked when there already is a transaction.
        let outer = transaction == BulkTransaction::All;
        let unhooked = if outer { First } else { Stale };
        let hooked = match transaction {
            BulkTransaction::Batch => (Forbidden, First),
            BulkTransaction::All => (First, First),
            BulkTransaction::None => (Stale, Stale),
        };
        let stream = |action| bulk(action, BulkStrategy::Stream, transaction);
        let what = |action: &str| format!("{action} {transaction:?}");
        races(notes, &what("update"), stream("update"), unhooked, unhooked);
        races(notes, &what("destroy"), stream("destroy"), unhooked, unhooked);
        races(notes, &what("hooked"), stream("hooked"), hooked.0, hooked.1);
        races(notes, &what("batched"), stream("batched"), hooked.0, hooked.1);
        races(notes, &what("hooked destroy"), stream("hooked_destroy"), hooked.0, hooked.1);
        let batches = bulk("atomic", BulkStrategy::AtomicBatches, transaction);
        race(notes, &what("atomic"), &batches, Moment::BeforeWrite, Stale);
    }
    let manual = || bulk("manual", BulkStrategy::Stream, BATCH);
    races(notes, "manual", manual(), Forbidden, First);
}

/// What an action does next to the write needs the permission as well.
#[test]
fn actions_that_change_nothing_on_the_record() {
    notes!(Remarked, remarked, Database, { authorize_if expr(owner == ^actor(:name)) });
    let notes = Remarked::resource();
    let stream =
        |action, input, transaction| bulk_with(action, input, BulkStrategy::Stream, transaction);
    let remarks = || map! { remarks: list![map! {}] };
    let same = || map! { text: "old" };
    for (what, write, expected) in [
        ("remark", update_with("remark", remarks()), Forbidden),
        ("remarks", stream("remark", remarks(), BATCH), Forbidden),
        ("remarks outside", stream("remark", remarks(), BulkTransaction::None), Stale),
        ("after", update_with("remark_after", same()), Stale),
        ("all after", stream("remark_after", same(), BATCH), Stale),
    ] {
        race(notes, what, &write, Moment::AfterRead, expected);
        assert!(stored(Remark::resource()).is_empty(), "{what}");
        write(&note(notes)).unwrap();
        for resource in [notes, Remark::resource()] {
            let left = stored(resource).pop().unwrap_or_else(|| panic!("{what}: {resource:?}"));
            ash::data_layer::destroy(resource, &Changeset::new(left)).map_err(|e| e.error).unwrap();
        }
    }
}
/// Nobody else can ask again for a manual action, which writes the record itself.
#[test]
fn manual_actions_without_a_transaction() {
    notes!(ByHand, by_hand, Database, { authorize_if expr(owner == ^actor(:name)) });
    for (what, write) in [
        ("update", update("manual_outside")),
        ("destroy", destroy("manual_destroy")),
        ("updates", bulk("manual", BulkStrategy::Stream, BulkTransaction::None)),
        ("destroys", bulk("manual_destroy", BulkStrategy::Stream, BulkTransaction::None)),
    ] {
        race(ByHand::resource(), what, &write, Moment::AfterRead, Forbidden);
        write(&note(ByHand::resource())).unwrap();
        for note in stored(ByHand::resource()) {
            ash::destroy(&note, opts! { authorize: false }).unwrap();
        }
    }
}

notes!(ByRuntime, by_runtime, Database, {
    access_type :runtime
    authorize_if expr(owner == ^actor(:name))
});
#[test]
fn policies_that_are_evaluated_at_runtime() {
    notes!(ByCheck, by_check, Database, { access_type :runtime  authorize_if Owns });
    for notes in [ByRuntime::resource(), ByCheck::resource()] {
        // The checks run in the transaction of the action, which locks the record.
        for action in ["plain", "hooked", "manual"] {
            races(notes, action, update(action), First, First);
        }
        races(notes, "destroy", destroy("destroy"), First, First);
        // Without one, they run before the action, and once more for the write.
        // Checks that are not filters refuse that.
        if notes == ByRuntime::resource() {
            for action in ["outside", "hooked_outside"] {
                races(notes, action, update(action), Forbidden, First);
            }
            races(notes, "destroy outside", destroy("destroy_outside"), Forbidden, First);
        } else {
            let error = update("outside")(&note(notes)).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Framework);
            ash::destroy(&stored(notes)[0], opts! { authorize: false }).unwrap();
        }
        for action in ["plain", "hooked"] {
            for transaction in [BATCH, BulkTransaction::All] {
                races(notes, action, bulk(action, BulkStrategy::Stream, transaction), First, First);
            }
            if notes == ByRuntime::resource() {
                let without = bulk(action, BulkStrategy::Stream, BulkTransaction::None);
                races(notes, action, without, Forbidden, First);
            }
        }
    }
}
/// Such a check runs on the records that the filters allow.
#[test]
fn manual_checks_of_filter_policies() {
    notes!(Checked, checked, Database, { authorize_if Owns });
    let notes = Checked::resource();
    races(notes, "plain", update("plain"), Forbidden, First);
    races(notes, "destroy", destroy("destroy"), Forbidden, First);
    races(notes, "outside", update("outside"), Forbidden, First);
    races(notes, "hooked", update("hooked"), Forbidden, First);
    races(notes, "hooked outside", update("hooked_outside"), Forbidden, First);
    // A single statement can not run the checks, so the records are read and locked before.
    races(notes, "atomic", update("atomic"), First, First);
    let batches = bulk("atomic", BulkStrategy::AtomicBatches, BATCH);
    races(notes, "atomic batches", batches, First, First);
}

/// Hooks may change what the policies look at. They are a part of what was authorized.
#[test]
fn hooks_that_change_the_record() {
    notes!(Given, given, Database, { authorize_if expr(owner == ^actor(:name)) });
    notes!(GivenAtRuntime, given_at_runtime, Database, { access_type :runtime  authorize_if Owns });
    notes!(InMemory, in_memory, Ets, { authorize_if expr(owner == ^actor(:name)) });
    for notes in [Given::resource(), GivenAtRuntime::resource(), InMemory::resource()] {
        update("hand_over")(&note(notes)).unwrap();
        let left = stored(notes).pop().unwrap();
        assert_eq!((left["owner"].clone(), left["text"].clone()), ("bob".into(), "new".into()));
        ash::destroy(&left, opts! { authorize: false }).unwrap();
        let write = bulk("hand_over", BulkStrategy::Stream, BATCH);
        write(&note(notes)).unwrap();
        assert_eq!(stored(notes)[0]["text"], "new".into());
    }
    // Without a transaction, nobody can tell whether the hook did it, or somebody else.
    let error = update("hand_over_outside")(&note(Given::resource())).unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    update("hand_over_outside")(&note(InMemory::resource())).unwrap();
}

/// Also when they do it before the transaction begins.
#[test]
fn hooks_outside_of_the_transaction_that_change_the_record() {
    notes!(Passed, passed, Database, { authorize_if expr(owner == ^actor(:name)) });
    notes!(PassedInMemory, passed_in_memory, Ets, { authorize_if expr(owner == ^actor(:name)) });
    for notes in [Passed::resource(), PassedInMemory::resource()] {
        for action in ["hand_over_before", "hand_over_around"] {
            for write in [update(action), bulk(action, BulkStrategy::Stream, BATCH)] {
                write(&note(notes)).unwrap();
                let left = stored(notes).pop().unwrap();
                assert_eq!((&left["owner"], &left["text"]), (&"bob".into(), &"new".into()));
                ash::destroy(&left, opts! { authorize: false }).unwrap();
            }
        }
        let action = "hand_over_destroy";
        for write in [destroy(action), bulk(action, BulkStrategy::Stream, BATCH)] {
            write(&note(notes)).unwrap();
            assert!(stored(notes).is_empty());
        }
    }
    // It is something else when others were faster than the first hook.
    for action in ["hand_over_before", "hand_over_around"] {
        for write in [update(action), bulk(action, BulkStrategy::Stream, BATCH)] {
            race(Passed::resource(), action, &write, Moment::AfterRead, Forbidden);
        }
    }
}

/// The filters of policies can be about more than the record and the actor.
#[test]
fn what_filters_can_refer_to() {
    macro_rules! check {
        ($name:ident, $group:ident, $($policy:tt)*) => {{
            notes!($name, $group, Database, { authorize_if $($policy)* });
            let folder = ash::create_input(Folder, map! { owner: "ada" }, ()).unwrap();
            let in_folder = |notes: Resource| {
                let note = note(notes);
                let changeset = Changeset::new(note).force_change_attribute(
                    "folder_id",
                    folder["id"].clone(),
                );
                ash::data_layer::update(notes, &changeset).map_err(|e| e.error).unwrap()
            };
            let notes = $name::resource();
            for action in ["plain", "hooked", "outside", "atomic"] {
                update(action)(&in_folder(notes)).unwrap();
            }
            for action in ["destroy", "hooked_destroy"] {
                destroy(action)(&in_folder(notes)).unwrap();
            }
            bulk("update", BulkStrategy::Stream, BATCH)(&in_folder(notes)).unwrap();
            stored(notes).iter().for_each(|note| {
                ash::destroy(note, opts! { authorize: false }).unwrap();
            });
            // Somebody else changes the related record.
            for action in ["plain", "hooked"] {
                let (note, folder) = (in_folder(notes), folder.clone());
                let take = move || {
                    ash::update_input(&folder, map! { owner: "bob" }, ()).unwrap();
                };
                let result = during(Moment::AfterRead, take, || update(action)(&note));
                assert_eq!(result.is_err(), stringify!($name) == "Related", "{action}: {result:?}");
                let folder = stored(Folder::resource()).pop().unwrap();
                ash::update_input(&folder, map! { owner: "ada" }, ()).unwrap();
            }
            let folder = stored(Folder::resource()).pop().unwrap();
            ash::data_layer::destroy(Folder::resource(), &Changeset::new(folder))
                .map_err(|e| e.error)
                .unwrap();
        }};
    }
    check!(Related, related, expr(folder.owner == ^actor(:name)));
    check!(Exists, exists, expr(exists(Folder, owner == "bob") or owner == ^actor(:name)));
    check!(Calculated, calculated, expr(belongs_to_actor));
    check!(Templates, templates, expr(owner == ^actor([:name]) and is_nil(^tenant())));
}

/// Policies see the changeset as it was when it was authorized, also when they are asked again.
#[test]
fn filters_with_arguments_and_changes() {
    resource! {
        pub Letter, domain: Office, data_layer: Database, authorizers: [PolicyAuthorizer];
        ets { transaction_group :letters }
        attributes {
            uuid_primary_key :id
            attribute :owner, :string, public?: true
            attribute :text, :string, public?: true
        }
        actions {
            defaults [:read, create: :*]
            update :sign {
                accept [:text]
                require_atomic? false
                atomic_upgrade? false
                argument :owner, :string
            }
            update :sign_with_hook {
                accept [:text]
                require_atomic? false
                argument :owner, :string
                change before_action(|changeset, _| {
                    changeset.force_set_argument("owner", "nobody").force_change_attribute("owner", "eve")
                })
            }
        }
        policies {
            policy action_type([:create, :read]) { authorize_if always() }
            policy action_type(:update) {
                authorize_if expr(owner == ^arg(:owner) and text != ^atomic_ref(:text))
            }
        }
    }
    for action in ["sign", "sign_with_hook"] {
        let letter = ash::create_input(Letter, map! { owner: "ada", text: "old" }, ada()).unwrap();
        let sign = |owner: &str| {
            let input = map! { text: "new", owner: owner };
            ash::update_input(&letter, input, ada().action(action))
        };
        assert_eq!(sign("bob").unwrap_err().class(), ErrorClass::Forbidden);
        assert_eq!(sign("ada").unwrap()["text"], "new".into());
    }
}
