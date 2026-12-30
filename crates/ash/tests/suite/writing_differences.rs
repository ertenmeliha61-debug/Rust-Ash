//! What writing does better than the original, see `docs/porting.md`. The comparison in
//! `tests/differential/writes` leaves it out.

use ash::prelude::*;
use ash::resource::change::{AtomicChange, BatchItem, Change};
use ash::resource::{BulkStrategy, UpsertFields};
use ash::types::Atomic;
use ash::{BulkResult, callbacks};
use parking_lot::Mutex;

static BATCHES: Mutex<Vec<&str>> = Mutex::new(vec![]);

struct Logged(&'static str);
#[callbacks]
impl Change for Logged {
    fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        BATCHES.lock().push(self.0);
        results.into_iter().map(|(_, record)| BatchItem::Ok(record)).collect()
    }
}

domain! {
    pub Library;
    resources { allow_unregistered? true }
}
resource! {
    pub Book, domain: Library, data_layer: Ets;
    ets { private? true  transaction_group :books }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        attribute :pages, :integer, public?: true, default: 0
        attribute :state, :string, update_default: "changed"
    }
    identities { identity :title, [:title], eager_check_with: Library }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        create :import { skip_unknown_inputs [:isbn] }
        update :logged { change Logged("first")  change Logged("second") }
        update :short {
            accept [:pages]
            validate attribute_does_not_equal(:pages, 5)
            validate attribute_does_not_equal(:title, "a"), only_when_valid?: true
        }
        destroy :discard { soft? true  change set_attribute(:pages, 1) }
    }
}
resource! {
    pub Loan, domain: Library, data_layer: Ets;
    ets { private? true  transaction_group :loans }
    multitenancy { strategy :attribute  attribute :branch }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :branch, :string, public?: true
        attribute :days, :integer, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :everywhere { multitenancy :bypass_all }
    }
}

fn book(id: i64, title: &str) -> Record {
    ash::seed::seed(Book, map! { id: id, title: title }, ()).unwrap()
}
fn states(result: BulkResult) -> Vec<Value> {
    assert_eq!(result.error_count, 0, "{:?}", result.errors);
    result.records.unwrap().iter().map(|book| book["state"].clone()).collect()
}

#[test]
fn update_defaults_that_are_values_also_count_in_atomics() {
    book(1, "a");
    let opts = || opts! { return_records: true, strategy: &[BulkStrategy::Atomic] };
    let updated = ash::bulk_update(Query::new(Book), "update", map! { pages: 3 }, opts());
    assert_eq!(states(updated), ["changed".into()]);

    book(2, "b");
    let query = Query::new(Book).filter(expr!(id == 2));
    let discarded = ash::bulk_destroy(query, "discard", map! {}, opts());
    assert_eq!(states(discarded), ["changed".into()]);
}

#[test]
fn after_batch_callbacks_of_atomic_updates_run_in_order() {
    book(1, "a");
    let opts = opts! { strategy: &[BulkStrategy::Atomic] };
    let result = ash::bulk_update(Query::new(Book), "logged", map! { pages: 3 }, opts);
    assert_eq!(result.error_count, 0);
    assert_eq!(*BATCHES.lock(), ["first", "second"]);
}

#[test]
fn unknown_inputs_are_skipped_by_name() {
    let import = |id: i64, isbn: Value| {
        let mut input = map! { id: id };
        input.insert(isbn, 1);
        ash::create(Changeset::for_create(Book, "import", input, ()), ())
    };
    assert!(import(1, Value::atom("isbn")).is_ok());
    assert!(import(2, "isbn".into()).is_ok());
    assert!(import(3, "other".into()).is_err());
}

#[test]
fn an_upsert_does_not_check_its_own_identity() {
    book(1, "a");
    let input = || map! { id: 2, title: "a", pages: 7 };
    assert!(!Changeset::for_create(Book, "create", input(), ()).valid);
    let fields = UpsertFields::Fields(vec![atom!("pages")]);
    let opts = opts! { upsert: true, upsert_identity: "title", upsert_fields: fields };
    let changeset = Changeset::for_create(Book, "create", input(), opts.clone());
    let upserted = ash::create(changeset, opts).unwrap();
    assert_eq!([&upserted["id"], &upserted["pages"]], [&1.into(), &7.into()]);
}

#[test]
fn validations_that_need_valid_input_do_not_run_without_it() {
    let books = vec![book(1, "a")];
    let opts = opts! { return_errors: true, strategy: &[BulkStrategy::Stream] };
    let errors = ash::bulk_update(books, "short", map! { pages: 5 }, opts).errors.unwrap();
    assert_eq!(errors[0].errors().len(), 1, "{errors:?}");
}

#[test]
fn records_of_other_tenants_stay_as_they_are() {
    for (id, branch) in [(1, "north"), (2, "south")] {
        ash::seed::seed(Loan, map! { id: id, branch: branch, days: 1 }, ()).unwrap();
    }
    let all = || {
        let query = Query::for_read(Query::new(Loan), "everywhere", (), ()).sort("id");
        ash::read(query, ()).unwrap().into_records()
    };
    let opts = opts! { tenant: "north", strategy: &[BulkStrategy::Stream] };
    let result = ash::bulk_update(all(), "update", map! { days: 9 }, opts);
    assert_eq!(result.error_count, 0, "{:?}", result.errors);
    let days: Vec<Value> = all().iter().map(|loan| loan["days"].clone()).collect();
    assert_eq!(days, [9.into(), 1.into()]);

    // These were read without a tenant.
    let [north, south] = all().try_into().unwrap();
    let destroy = |loan: Record| {
        let opts = opts! { tenant: "north" };
        ash::destroy(Changeset::for_destroy(loan, "destroy", (), opts), ())
    };
    assert!(destroy(south).unwrap_err().find(ErrorKind::StaleRecord).is_some());
    destroy(north).unwrap();
    assert_eq!(all().len(), 1);
}
