//! Tests of actions on temporal resources, with the ETS data layer.

use ash::UtcDateTime;
use ash::data_layer;
use ash::data_layer::ets::Ets;
use ash::prelude::*;
use ash::resource::BulkStrategy::{self, Atomic, AtomicBatches, Stream};
use ash::resource::calculation::Calculation;
use ash::value::{Bounds, Range};
use ash::{AsOf, CalculationContext};
use jiff::SignedDuration;
use jiff::civil::Date;
use parking_lot::Mutex;

domain! {
    pub TemporalEtsDomain;

    resources { allow_unregistered? true }
}

/// Has no `calculate`, so only the data layer can run it.
struct Whisper;
impl Calculation for Whisper {
    fn has_expression(&self) -> bool {
        true
    }
    fn has_calculate(&self) -> bool {
        false
    }
    fn expression(&self, _context: &CalculationContext) -> Expr {
        expr!(name <> "...")
    }
}

resource! {
    pub Versioned, domain: TemporalEtsDomain, data_layer: Ets;

    ets { private? true }
    temporal { attribute :valid_at }
    actions {
        defaults [:read, :destroy]
        create :create { primary? true  accept [:id, :name] }
        update :update { primary? true  accept [:name] }
        update :update_in_memory { accept [:name]  require_atomic? false  atomic_upgrade? false }
        update :update_and_load { accept [:name]  change load(:shout) }
        update :update_before_2021 { accept [:name]  change filter(expr(now() < ^at("2021-01-01"))) }
        create :upsert { accept [:id, :name]  upsert? true }
        destroy :cancel { soft? true  change set_attribute(:name, "cancelled") }
    }
    calculations {
        calculate :shout, :string, expr(name <> "!"), public?: true
        calculate :whisper, :string, Whisper, public?: true
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :valid_at, :range {
            allow_nil? false
            constraints [
                inner_type: :datetime,
                inner_constraints: [precision: :second],
                lower: [inclusive?: true],
                upper: [inclusive?: false]
            ]
        }
    }
}
// The period has the default precision, microseconds.
resource! {
    pub Precise, domain: TemporalEtsDomain, data_layer: Ets;

    ets { private? true }
    temporal { attribute :valid_at }
    actions {
        defaults [:read, :destroy, create: [:id, :name], update: [:name]]
        read :capture_as_of { prepare CaptureAsOf }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
    }
}
resource! {
    pub Thing, domain: TemporalEtsDomain, data_layer: Ets;

    ets { private? true }
    actions { defaults [:read, :destroy, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

static CAPTURED: Mutex<Vec<Option<AsOf>>> = Mutex::new(vec![]);
struct CaptureAsOf;
impl ash::resource::preparation::Preparation for CaptureAsOf {
    fn temporal_safe(&self) -> bool {
        true
    }
    fn prepare(&self, query: Query, _context: &Context) -> Query {
        CAPTURED.lock().push(query.as_of.clone());
        query
    }
}

fn at(date: &str) -> UtcDateTime {
    UtcDateTime::from_civil(date.parse::<Date>().unwrap().into())
}
fn period(lower: &str, upper: &str) -> Range {
    Range::new(at(lower), at(upper))
}
fn since(lower: &str) -> Range {
    Range::new(at(lower), ())
}
fn early() -> Range {
    period("2020-01-01", "2021-01-01")
}
fn open() -> Range {
    since("2021-01-01")
}
fn seed_as(resource: Resource, id: i64, name: &str, valid_at: Range) -> Record {
    let record = Record::build(resource, map! { id: id, name: name, valid_at: valid_at });
    ash::seed::seed_record(record, ()).unwrap()
}
fn seed(id: i64, name: &str, valid_at: Range) -> Record {
    seed_as(Versioned::resource(), id, name, valid_at)
}
fn seed_both() {
    seed(1, "early", early());
    seed(1, "open", open());
}
fn read(query: impl Into<Query>) -> Vec<Record> {
    ash::read(query, ()).unwrap().into_records()
}
fn names(records: &[Record]) -> Vec<String> {
    let mut names: Vec<String> = records.iter().map(|r| r["name"].to_string()).collect();
    names.sort();
    names
}
fn names_at(date: &str) -> Vec<String> {
    names(&read(Query::new(Versioned::resource()).as_of(at(date))))
}
fn held_at(date: &str) -> Record {
    let query = Query::new(Versioned::resource()).as_of(at(date));
    ash::read_one(query, ()).unwrap().unwrap()
}
fn range_of(record: &Record) -> &Range {
    match &record["valid_at"] {
        Value::Range(range) => range,
        other => panic!("not a period: {other:?}"),
    }
}
fn lower(record: &Record) -> UtcDateTime {
    <UtcDateTime as ash::FromValue>::from_value(range_of(record).lower.clone().unwrap()).unwrap()
}
fn written_as_of(record: &Record) -> UtcDateTime {
    match record.get_metadata("as_of") {
        Some(Value::DateTime(instant)) => *instant,
        other => panic!("the record does not know when it was written: {other:?}"),
    }
}
fn update_at(record: &Record, name: &str, as_of: impl Into<AsOf>) -> Result<Record> {
    let changeset = Changeset::for_update(record, "update", map! { name: name }, ());
    ash::update(changeset.as_of(as_of), ())
}
fn destroy_at(record: &Record, as_of: impl Into<AsOf>) -> Result<Option<Record>> {
    let opts = Opts::new().as_of(as_of);
    ash::destroy(Changeset::for_destroy(record, "destroy", (), opts), ())
}
fn create_at(id: i64, name: &str, as_of: impl Into<AsOf>) -> Result<Record> {
    let changeset = Changeset::for_create(Versioned, "create", map! { id: id, name: name }, ());
    ash::create(changeset.as_of(as_of), ())
}
/// The versions that are valid at each of these dates, without repetitions.
fn versions_at(dates: &[&str]) -> Vec<(String, Range)> {
    let mut versions: Vec<(String, Range)> = vec![];
    for date in dates {
        for record in read(Query::new(Versioned::resource()).as_of(at(date))) {
            let version = (record["name"].to_string(), range_of(&record).clone());
            if !versions.contains(&version) {
                versions.push(version);
            }
        }
    }
    versions
}
fn version(name: &str, valid_at: Range) -> (String, Range) {
    (name.to_owned(), valid_at)
}
fn bulk_opts(strategy: BulkStrategy) -> Opts {
    opts! { strategy: &[strategy], return_records: true, return_errors: true }
}
fn succeeded(result: BulkResult) -> Vec<Record> {
    assert!(result.is_success(), "{:?}", result.errors);
    result.records.unwrap_or_default()
}

mod reads {
    use super::*;

    fn seed_two_records() {
        seed(1, "early", early());
        seed(2, "open", open());
    }

    #[test]
    fn are_a_point_in_time() {
        seed_two_records();
        assert_eq!(names_at("2020-06-01"), ["early"]);
        assert_eq!(names_at("2026-06-01"), ["open"]);
        // A shared boundary belongs to the later period
        assert_eq!(names_at("2021-01-01"), ["open"]);
        assert_eq!(names_at("2019-01-01"), [""; 0]);
        // Without an instant, now
        assert_eq!(names(&read(Versioned)), ["open"]);
        let query = Query::new(Versioned::resource()).filter(expr!(name == "early"));
        assert_eq!(read(query.as_of(at("2026-06-01"))), vec![]);
    }

    #[test]
    fn aggregates_too() {
        seed_two_records();
        let past = || opts! { as_of: at("2020-06-01") };
        let before = || opts! { as_of: at("2019-01-01") };
        assert_eq!(ash::count(Versioned, past()).unwrap(), 1);
        assert_eq!(ash::count(Versioned, before()).unwrap(), 0);
        assert!(!ash::exists(Versioned, before()).unwrap());
        assert_eq!(ash::list(Versioned, "name", past()).unwrap(), ["early".into()]);
        assert_eq!(ash::list(Versioned, "name", ()).unwrap(), ["open".into()]);
        assert_eq!(ash::list(Versioned, "shout", past()).unwrap(), ["early!".into()]);
        let query = Query::new(Versioned::resource()).as_of(at("2020-06-01"));
        assert_eq!(ash::count(query, ()).unwrap(), 1);
        let query = || Query::new(Versioned::resource()).filter(expr!(now() < ^at("2021-01-01")));
        assert_eq!(ash::count(query(), past()).unwrap(), 1);
        assert_eq!(ash::count(query(), ()).unwrap(), 0);
    }

    #[test]
    fn need_an_instant() {
        seed(1, "first", early());
        for as_of in [
            AsOf::from(period("2020-06-01", "2020-09-01")),
            AsOf::from(Range::default()),
            AsOf::Value("the day before yesterday".into()),
            AsOf::Value(at("2020-06-01").date().into()),
        ] {
            let query = Query::new(Versioned::resource()).as_of(as_of);
            let error = ash::read(query, ()).unwrap_err();
            assert!(error.has_kind(ErrorKind::AsOfNotAnInstant), "{error}");
        }
        let summer = || opts! { as_of: period("2020-06-01", "2020-09-01") };
        assert!(ash::read(Versioned, summer()).is_err());
        assert!(ash::get(Versioned, 1, summer()).is_err());
        assert!(ash::count(Versioned, summer()).is_err());
    }

    #[test]
    fn of_other_resources_ignore_it() {
        let thing = ash::create_input(Thing, map! { name: "thing" }, ()).unwrap();
        let query = Query::new(Thing::resource()).as_of(at("2020-06-01"));
        assert_eq!(names(&read(query)), ["thing"]);
        ash::destroy(Changeset::for_destroy(&thing, "destroy", (), ()), ()).unwrap();
        assert_eq!(read(Thing), vec![]);
    }
}

mod creates {
    use super::*;

    #[test]
    fn establish_the_period() {
        let record = create_at(1, "a", at("2020-06-01")).unwrap();
        assert_eq!(range_of(&record), &since("2020-06-01"));
        assert_eq!(names_at("2020-06-01"), ["a"]);
        assert_eq!(names_at("2020-05-31"), [""; 0]);

        let before = UtcDateTime::now().truncate_to_seconds();
        let record = ash::create_input(Versioned, map! { id: 2, name: "b" }, ()).unwrap();
        assert!(lower(&record) >= before && range_of(&record).upper.is_none());
        assert_eq!(range_of(&seed(3, "c", early())), &early());
        let ranged = create_at(4, "d", period("2020-06-01", "2020-09-01")).unwrap();
        assert_eq!(range_of(&ranged), &period("2020-06-01", "2020-09-01"));

        let opts = bulk_opts(Stream);
        let created = ash::bulk_create([map! { id: 5, name: "e" }], Versioned, "create", opts);
        assert!(range_of(&succeeded(created)[0]).upper.is_none());
        assert_eq!(names(&read(Versioned)), ["a", "b", "e"]);
    }

    #[test]
    fn do_not_overlap_other_versions() {
        let refused = |error: &AshError| {
            let error = error.find(ErrorKind::InvalidAttribute).expect("a refused period");
            assert_eq!(error.get_field(), Some(atom!("valid_at")));
            assert!(error.get_message().unwrap().starts_with("overlaps the period of an existing"));
        };
        create_at(1, "first", at("2020-01-01")).unwrap();
        refused(&create_at(1, "second", at("2021-01-01")).unwrap_err());
        assert_eq!(names_at("2021-06-01"), ["first"]);
        create_at(2, "other", at("2020-01-01")).unwrap();
        seed(3, "early", early());
        create_at(3, "later", at("2021-01-01")).unwrap();
        assert_eq!(names_at("2020-06-01"), ["early", "first", "other"]);
        assert_eq!(names_at("2021-06-01"), ["first", "later", "other"]);

        let bulk = |ids: &[i64]| {
            let inputs = ids.iter().map(|id| map! { id: *id, name: "clash" }).collect::<Vec<_>>();
            let result = ash::bulk_create(inputs, Versioned, "create", bulk_opts(Stream));
            result.errors.unwrap_or_default()
        };
        refused(&bulk(&[1])[0]);
        refused(&bulk(&[9, 9])[0]);
    }

    #[test]
    fn a_period_without_an_instant_is_refused() {
        let nowhen = period("2020-01-01", "2020-01-01");
        let record = Record::build(Versioned::resource(), map! { id: 1, valid_at: nowhen.clone() });
        let error = ash::seed::seed_record(record, ()).unwrap_err();
        assert!(error.to_string().contains("range must not be empty"), "{error}");

        let mut changeset = Changeset::for_create(Versioned, "create", map! { id: 1 }, ());
        changeset.attributes.insert(atom!("valid_at"), nowhen.into());
        let error = data_layer::create(Versioned::resource(), &changeset).unwrap_err().error;
        assert_eq!(error.get_field(), Some(atom!("valid_at")));
    }
}

mod versions {
    use super::*;

    #[test]
    fn keep_their_own_values() {
        seed_both();
        assert_eq!(Ets::row_count(Versioned::resource(), None), Some(2));
        let versions: Vec<Record> =
            ["2020-06-01", "2021-06-01"].iter().map(|date| held_at(date)).collect();
        let reused = ash::load(versions.clone(), "name", opts! { reuse_values: true }).unwrap();
        assert_eq!(names(&reused), ["early", "open"]);
        let shouts = ash::load(versions.clone(), "shout", ()).unwrap();
        assert_eq!(shouts[0]["shout"], "early!".into());
        assert_eq!(shouts[1]["shout"], "open!".into());

        let selected: Vec<Record> = ["2020-06-01", "2021-06-01"]
            .iter()
            .flat_map(|date| {
                read(Query::new(Versioned::resource()).select(&["id"]).as_of(at(date)))
            })
            .collect();
        // The period is selected even when a select leaves it out
        assert_eq!((range_of(&selected[0]), range_of(&selected[1])), (&early(), &open()));
        let loaded = ash::load(selected, ["name", "whisper"], ()).unwrap();
        let whispers: Vec<Value> = loaded.iter().map(|r| r["whisper"].clone()).collect();
        assert_eq!(whispers, ["early...", "open..."].map(Value::from));
        assert_eq!(names(&loaded), ["early", "open"]);
        let one = ash::load(versions[1].clone(), "whisper", ()).unwrap();
        assert_eq!(one["whisper"], "open...".into());
    }

    #[test]
    fn loading_sees_the_version_that_a_later_write_opened() {
        create_at(1, "early", at("2020-01-01")).unwrap();
        let query = Query::new(Versioned::resource()).select(&["id"]).as_of(at("2026-06-01"));
        let held = ash::read_one(query, ()).unwrap().unwrap();
        update_at(&held, "open", at("2021-01-01")).unwrap();
        let loaded = ash::load(held, ["name", "shout", "whisper"], ()).unwrap();
        assert_eq!(loaded["name"], "open".into());
        assert_eq!(loaded["shout"], "open!".into());
        assert_eq!(loaded["whisper"], "open...".into());
        assert_eq!(range_of(&loaded), &open());
    }
}

mod updates {
    use super::*;

    #[test]
    fn supersede_the_version_they_act_on() {
        let record = seed(1, "first", open());
        let updated = update_at(&record, "second", at("2023-01-01")).unwrap();
        assert_eq!(range_of(&updated), &since("2023-01-01"));
        assert_eq!(names_at("2022-01-01"), ["first"]);
        assert_eq!(names_at("2023-01-01"), ["second"]);
        assert_eq!(names_at("2023-06-01"), ["second"]);
        // At the instant it began, a version is replaced
        let updated = update_at(&updated, "third", at("2023-01-01")).unwrap();
        assert_eq!(range_of(&updated), &since("2023-01-01"));
        assert_eq!(names_at("2023-01-01"), ["third"]);
    }

    #[test]
    fn keep_the_end_of_the_version() {
        let record = seed(1, "first", early());
        let updated = update_at(&record, "second", at("2020-06-01")).unwrap();
        assert_eq!(range_of(&updated), &period("2020-06-01", "2021-01-01"));
        assert_eq!(names_at("2020-03-01"), ["first"]);
        assert_eq!(names_at("2020-09-01"), ["second"]);
        assert_eq!(names_at("2021-06-01"), [""; 0]);
    }

    #[test]
    fn are_made_now_by_default() {
        let record = seed(1, "first", open());
        let before = UtcDateTime::now().truncate_to_seconds();
        let updated = ash::update_input(&record, map! { name: "second" }, ()).unwrap();
        assert!(lower(&updated) >= before && range_of(&updated).upper.is_none());
        assert_eq!(names_at("2021-06-01"), ["first"]);
        assert_eq!(names(&read(Versioned)), ["second"]);
    }

    #[test]
    fn need_a_version_that_holds_their_instant() {
        let stale = |result: Result<Record>| {
            let error = result.unwrap_err();
            assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
        };
        let now = || at("2026-06-01");
        let past = seed(1, "first", early());
        stale(update_at(&past, "second", now()));
        let changeset =
            Changeset::for_update(&past, "update", map! { name: "second" }, ()).as_of(now());
        let error = data_layer::update(Versioned::resource(), &changeset).unwrap_err().error;
        assert_eq!(error.get_field(), Some(atom!("valid_at")));
        assert_eq!(names_at("2020-06-01"), ["first"]);

        let future = seed(1, "soon", since("2027-01-01"));
        stale(update_at(&future, "second", now()));
        stale(update_at(&past, "second", now()));
        // A create would overlap the version that is already scheduled
        assert!(create_at(1, "new", now()).is_err());
        destroy_at(&future, at("2027-01-01")).unwrap();
        let current = create_at(1, "new", now()).unwrap();
        let scheduled = update_at(&current, "scheduled", at("2027-01-01")).unwrap();
        assert_eq!(range_of(&scheduled), &since("2027-01-01"));
        assert_eq!(
            versions_at(&["2020-06-01", "2026-06-01", "2027-06-01"]),
            [
                version("first", early()),
                version("new", period("2026-06-01", "2027-01-01")),
                version("scheduled", since("2027-01-01")),
            ]
        );
    }

    #[test]
    fn that_change_nothing_write_nothing() {
        seed_both();
        let record = ash::get(Versioned, 1, ()).unwrap();
        let changeset =
            Changeset::for_update(&record, "update_in_memory", map! { name: "open" }, ());
        let updated = ash::update(changeset.filter(expr!(not is_nil(name))), ()).unwrap();
        assert_eq!((&updated["name"], range_of(&updated)), (&"open".into(), &open()));
        assert_eq!(names_at("2020-06-01"), ["early"]);
        assert_eq!(names_at("2021-06-01"), ["open"]);
    }

    #[test]
    fn of_many_records() {
        for strategy in [Atomic, AtomicBatches, Stream] {
            Ets::stop(Versioned::resource()).unwrap();
            let as_of = at("2023-06-01");
            let inputs =
                [1, 2].map(|id| (seed(id, "first", open()), map! { name: format!("second-{id}") }));
            let opts = bulk_opts(strategy).as_of(as_of);
            let written = succeeded(ash::update_many(inputs, Versioned, "update", opts));
            assert_eq!(written.len(), 2);
            for record in &written {
                assert_eq!(range_of(record), &since("2023-06-01"));
                assert_eq!(written_as_of(record), as_of);
            }
            assert_eq!(names_at("2022-01-01"), ["first", "first"]);
            assert_eq!(names_at("2023-06-01"), ["second-1", "second-2"]);
        }
    }

    #[test]
    fn refuse_periods_that_are_not_valid() {
        let record = seed(1, "first", open());
        let refused = |as_of: AsOf, message: &str| {
            let error = update_at(&record, "second", as_of).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Invalid);
            assert!(error.to_string().contains(message), "{error}");
        };
        let inclusive = period("2021-03-01", "2021-04-01").with_bounds(Bounds::Inclusive);
        refused(inclusive.into(), "upper bound must be \"exclusive\"");
        let inverted = period("2021-04-01", "2021-03-01");
        refused(inverted.into(), "lower bound must not be greater than upper bound");
        refused(Range::empty().into(), "range must not be empty");
        assert_eq!(names_at("2021-03-15"), ["first"]);

        let error = create_at(2, "bad", AsOf::Value("banana".into())).unwrap_err();
        assert!(error.to_string().contains("banana"), "{error}");
        let error = create_at(2, "bad", AsOf::Value(Value::atom("manana"))).unwrap_err();
        assert!(error.to_string().contains(":manana"), "{error}");
        assert_eq!(names(&read(Versioned)), ["first"]);
    }
}

mod instants {
    use super::*;

    #[test]
    fn a_write_reports_when_it_was_made() {
        let record = seed(1, "first", open());
        seed(2, "first", open());
        let changeset = Changeset::for_destroy(&record, "cancel", (), ());
        let cancelled = ash::destroy(changeset, opts! { return_destroyed: true }).unwrap().unwrap();
        let as_of = written_as_of(&cancelled);
        let held = ash::get(Versioned, 1, opts! { as_of: as_of }).unwrap();
        assert_eq!(lower(&held), as_of);

        let changeset = Changeset::for_destroy(&held, "destroy", (), ());
        let destroyed = ash::destroy(changeset, opts! { return_destroyed: true }).unwrap().unwrap();
        assert!(ash::get(Versioned, 1, opts! { as_of: written_as_of(&destroyed) }).is_err());

        let other = ash::get(Versioned, 2, ()).unwrap();
        let changeset = Changeset::for_destroy(&other, "destroy", (), ());
        let destroyed = ash::destroy(changeset, opts! { return_destroyed: true }).unwrap().unwrap();
        let as_of = written_as_of(&destroyed);
        let before = opts! { as_of: as_of - SignedDuration::from_secs(1) };
        let ended = ash::get(Versioned, 2, before).unwrap();
        assert_eq!(range_of(&ended).upper, Some(as_of.into()));
    }

    #[test]
    fn a_bulk_write_has_one_instant() {
        let one_instant = |records: &[Record]| {
            let mut instants: Vec<_> = records.iter().map(written_as_of).collect();
            instants.dedup();
            assert_eq!(instants.len(), 1);
            instants[0]
        };
        let seed_five = || {
            Ets::stop(Precise::resource()).unwrap();
            (1..=5)
                .map(|id| seed_as(Precise::resource(), id, "first", open()))
                .collect::<Vec<Record>>()
        };
        for strategy in [Atomic, AtomicBatches, Stream] {
            let input = map! { name: "second" };
            let opts = || bulk_opts(strategy).resource(Precise::resource());
            let updated = succeeded(ash::bulk_update(seed_five(), "update", input.clone(), opts()));
            assert_eq!(updated.len(), 5);
            let as_of = one_instant(&updated);
            assert!(updated.iter().all(|record| lower(record) == as_of));
            let destroyed = succeeded(ash::bulk_destroy(seed_five(), "destroy", (), opts()));
            one_instant(&destroyed);
            let inputs: Vec<_> = seed_five().into_iter().map(|r| (r, input.clone())).collect();
            let updated = succeeded(ash::update_many(inputs, Precise, "update", opts()));
            let as_of = one_instant(&updated);
            assert!(updated.iter().all(|record| lower(record) == as_of));
        }
        for strategy in [Atomic, AtomicBatches, Stream] {
            Ets::stop(Versioned::resource()).unwrap();
            for id in [1, 2] {
                seed(id, "first", open());
            }
            let query = Query::new(Versioned::resource());
            let input = map! { name: "second" };
            let updated =
                succeeded(ash::bulk_update(query.clone(), "update", input, bulk_opts(strategy)));
            let as_of = one_instant(&updated);
            for id in [1, 2] {
                let held = ash::get(Versioned, id, opts! { as_of: as_of }).unwrap();
                assert_eq!((held["name"].clone(), lower(&held)), ("second".into(), as_of));
            }
            Ets::stop(Versioned::resource()).unwrap();
            for id in [1, 2] {
                seed(id, "first", open());
            }
            let destroyed = succeeded(ash::bulk_destroy(query, "destroy", (), bulk_opts(strategy)));
            let as_of = one_instant(&destroyed);
            let before = opts! { as_of: as_of - SignedDuration::from_secs(1) };
            for id in [1, 2] {
                let ended = ash::get(Versioned, id, before.clone()).unwrap();
                assert_eq!(range_of(&ended).upper, Some(as_of.truncate_to_seconds().into()));
            }
        }
    }

    #[test]
    fn an_atomic_bulk_write_reads_when_it_writes() {
        seed_as(Precise::resource(), 1, "first", open());
        let opts = || bulk_opts(Atomic).read_action("capture_as_of");
        let query = Query::new(Precise::resource());
        let updated =
            succeeded(ash::bulk_update(query.clone(), "update", map! { name: "second" }, opts()));
        let captured = CAPTURED.lock().pop().unwrap();
        assert_eq!(captured, Some(AsOf::Instant(written_as_of(&updated[0]))));
        let destroyed = succeeded(ash::bulk_destroy(query, "destroy", (), opts()));
        let captured = CAPTURED.lock().pop().unwrap();
        assert_eq!(captured, Some(AsOf::Instant(written_as_of(&destroyed[0]))));
    }

    fn precise_names_at(instant: UtcDateTime) -> Vec<String> {
        names(&read(Query::new(Precise::resource()).as_of(instant)))
    }
    fn rename(record: &Record, name: &str) -> Record {
        ash::update_input(record, map! { name: name }, ()).unwrap()
    }

    /// The instant that a record was read or written at is not when it is written to.
    #[test]
    fn writes_are_made_now_whatever_record_they_are_given() {
        let get = |as_of: Option<UtcDateTime>| {
            let opts = as_of.map_or(Opts::new(), |as_of| Opts::new().as_of(as_of));
            ash::get(Precise, 1, opts).unwrap()
        };
        let given: [fn(&dyn Fn(Option<UtcDateTime>) -> Record, Record) -> Record; 4] = [
            |_, created| created,
            |_, created| rename(&created, "b"),
            |get, _| {
                let read = get(None);
                rename(&get(None), "b");
                read
            },
            |get, created| {
                rename(&created, "b");
                get(Some(lower(&created)))
            },
        ];
        // With a changeset, and without one
        let writes: [(fn(&Record), &[&str]); 4] = [
            (|record| assert!(ash::destroy(record, ()).unwrap().is_none()), &[]),
            (
                |record| {
                    ash::destroy(Changeset::for_destroy(record, "destroy", (), ()), ()).unwrap();
                },
                &[],
            ),
            (|record| assert_eq!(rename(record, "c")["name"], "c".into()), &["c"]),
            (
                |record| {
                    let changeset = Changeset::for_update(record, "update", map! { name: "c" }, ());
                    ash::update(changeset, ()).unwrap();
                },
                &["c"],
            ),
        ];
        for prepare in given {
            for (write, now) in writes {
                Ets::stop(Precise::resource()).unwrap();
                let created = ash::create_input(Precise, map! { id: 1, name: "a" }, ()).unwrap();
                let began = lower(&created);
                let record = prepare(&get, created);
                let history = || (precise_names_at(began), precise_names_at(lower(&record)));
                let before = history();
                write(&record);
                assert_eq!(names(&read(Precise)), now);
                assert_eq!(history(), before);
            }
        }
    }

    #[test]
    fn a_record_without_a_current_version_is_stale() {
        let created = ash::create_input(Precise, map! { id: 1, name: "a" }, ()).unwrap();
        let destroy =
            |record: &Record| ash::destroy(Changeset::for_destroy(record, "destroy", (), ()), ());
        destroy(&ash::get(Precise, 1, ()).unwrap()).unwrap();
        assert!(destroy(&created).unwrap_err().has_kind(ErrorKind::StaleRecord));
        let error = ash::update_input(&created, map! { name: "c" }, ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
        assert_eq!(precise_names_at(lower(&created)), ["a"]);
    }

    #[test]
    fn a_written_record_is_reloaded_as_it_was_written() {
        let created = ash::create_input(Precise, map! { id: 1, name: "a" }, ()).unwrap();
        let updated = rename(&created, "b");
        assert_eq!(written_as_of(&updated), lower(&updated));
        assert_eq!(ash::reload(&updated, ()).unwrap()["name"], "b".into());
    }
}

mod destroys {
    use super::*;

    #[test]
    fn end_a_version() {
        seed_both();
        destroy_at(&held_at("2020-06-01"), at("2020-06-01")).unwrap();
        assert_eq!(range_of(&held_at("2020-03-01")), &period("2020-01-01", "2020-06-01"));
        assert_eq!(names_at("2020-09-01"), [""; 0]);
        assert_eq!(names_at("2026-06-01"), ["open"]);
        // Nothing survives the instant a version began
        destroy_at(&held_at("2020-03-01"), at("2020-01-01")).unwrap();
        assert_eq!(names_at("2020-03-01"), [""; 0]);
    }

    #[test]
    fn need_a_version_that_holds_their_instant() {
        let record = seed(1, "early", early());
        destroy_at(&record, at("2026-01-01")).unwrap_err();
        assert_eq!(names_at("2020-06-01"), ["early"]);
    }

    #[test]
    fn an_upsert_conflicts_with_the_version_that_holds_its_instant() {
        seed_both();
        let opts = opts! { action: "upsert", as_of: at("2026-06-01") };
        let upserted = ash::create_input(Versioned, map! { id: 1, name: "later" }, opts).unwrap();
        assert_eq!(upserted["name"], "later".into());
        assert_eq!(names_at("2020-06-01"), ["early"]);
        assert_eq!(names_at("2022-06-01"), ["open"]);
    }
}

/// An `as_of` that is a period names the portion of time that a write applies to.
mod portions {
    use super::*;

    fn summer() -> Range {
        period("2020-06-01", "2020-09-01")
    }
    /// Starts in the version `early`, and extends into `open`.
    fn spanning() -> Range {
        period("2020-09-01", "2021-06-01")
    }
    #[track_caller]
    fn assert_carved(name: &str) {
        assert_eq!(
            versions_at(&["2020-06-01", "2020-10-01", "2021-03-01", "2021-09-01"]),
            [
                version("early", period("2020-01-01", "2020-09-01")),
                version(name, period("2020-09-01", "2021-01-01")),
                version(name, period("2021-01-01", "2021-06-01")),
                version("open", since("2021-06-01")),
            ]
        );
    }
    #[track_caller]
    fn assert_removed() {
        assert_eq!(
            versions_at(&["2020-06-01", "2020-10-01", "2021-03-01", "2021-09-01"]),
            [
                version("early", period("2020-01-01", "2020-09-01")),
                version("open", since("2021-06-01")),
            ]
        );
    }
    fn seed_again() -> Record {
        Ets::stop(Versioned::resource()).unwrap();
        seed_both();
        held_at("2020-01-01")
    }

    #[test]
    fn are_carved_out_of_a_version() {
        let record = seed(1, "first", early());
        let updated = update_at(&record, "second", summer()).unwrap();
        assert_eq!(range_of(&updated), &summer());
        let dates = ["2020-03-01", "2020-07-01", "2020-10-01"];
        let before = version("first", period("2020-01-01", "2020-06-01"));
        let after = version("first", period("2020-09-01", "2021-01-01"));
        assert_eq!(
            versions_at(&dates),
            [before.clone(), version("second", summer()), after.clone()]
        );
        destroy_at(&record, summer()).unwrap();
        assert_eq!(versions_at(&dates), [before.clone(), after.clone()]);
        let error = destroy_at(&record, summer()).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
        assert_eq!(versions_at(&dates), [before, after]);
        let error = update_at(&record, "third", summer()).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    }

    #[test]
    fn can_span_several_versions() {
        // The first of the written versions is returned
        let updated = update_at(&seed_again(), "third", spanning()).unwrap();
        assert_eq!(range_of(&updated), &period("2020-09-01", "2021-01-01"));
        assert_carved("third");

        let cancel =
            Changeset::for_destroy(seed_again(), "cancel", (), opts! { as_of: spanning() });
        ash::destroy(cancel, ()).unwrap();
        assert_carved("cancelled");
        destroy_at(&seed_again(), spanning()).unwrap();
        assert_removed();

        // Of the versions of a record, those that the portion reaches are written to
        seed_again();
        update_at(&held_at("2022-01-01"), "third", period("2020-03-01", "2020-06-01")).unwrap();
        assert_eq!(
            versions_at(&["2020-02-01", "2020-04-01", "2020-09-01", "2022-01-01"]),
            [
                version("early", period("2020-01-01", "2020-03-01")),
                version("third", period("2020-03-01", "2020-06-01")),
                version("early", period("2020-06-01", "2021-01-01")),
                version("open", open()),
            ]
        );
    }

    #[test]
    fn the_written_version_is_returned() {
        // Not the earlier one, which is left alone
        seed(1, "first", period("2020-01-01", "2020-06-01"));
        let record = seed(1, "second", since("2020-06-01"));
        let portion = period("2020-09-01", "2021-01-01");
        let updated = update_at(&record, "third", portion.clone()).unwrap();
        assert_eq!((&updated["name"], range_of(&updated)), (&"third".into(), &portion));
        assert_eq!(names_at("2020-03-01"), ["first"]);
    }

    #[test]
    fn in_bulk() {
        let name = || map! { name: "third" };
        for strategy in [Atomic, AtomicBatches] {
            let opts = || bulk_opts(strategy).as_of(spanning());
            let first = period("2020-09-01", "2021-01-01");
            let written = succeeded(ash::bulk_update(vec![seed_again()], "update", name(), opts()));
            assert_eq!(written.iter().map(range_of).collect::<Vec<_>>(), [&first]);
            assert_carved("third");
            let inputs = [(seed_again(), name())];
            let written = succeeded(ash::update_many(inputs, Versioned, "update", opts()));
            assert_eq!(written.iter().map(range_of).collect::<Vec<_>>(), [&first]);
            assert_eq!(written_as_of(&written[0]), at("2020-09-01"));
            assert_carved("third");
            // The filter of the action uses the instant of the write
            let action = "update_before_2021";
            succeeded(ash::bulk_update(vec![seed_again()], action, name(), opts()));
            assert_carved("third");
            succeeded(ash::bulk_destroy(vec![seed_again()], "cancel", (), opts()));
            assert_carved("cancelled");

            let record = seed_again();
            let destroy = || ash::bulk_destroy(vec![record.clone()], "destroy", (), opts());
            assert_eq!(names(&succeeded(destroy())), ["early"]);
            assert_removed();
            assert_eq!(succeeded(destroy()), vec![]);
        }
        let query = || Query::new(Versioned::resource()).filter(expr!(id == 1));
        let opts = || bulk_opts(Atomic).as_of(spanning());
        for query in [query(), query().for_read("read", (), ())] {
            seed_again();
            succeeded(ash::bulk_update(query, "update", name(), opts()));
            assert_carved("third");
        }
        seed_again();
        succeeded(ash::bulk_destroy(query(), "destroy", (), opts()));
        assert_removed();
    }

    #[test]
    fn can_not_be_streamed_or_loaded_on() {
        let record = seed(1, "first", early());
        let has = |result: BulkResult, kind| {
            assert!(!result.is_success());
            let errors = result.errors.unwrap();
            assert!(errors[0].has_kind(kind), "{errors:?}");
        };
        let records = || vec![record.clone()];
        let name = || map! { name: "second" };
        let stream = || bulk_opts(Stream).as_of(spanning());
        has(ash::bulk_update(records(), "update", name(), stream()), ErrorKind::NotAtomicOverRange);
        for action in ["destroy", "cancel"] {
            has(ash::bulk_destroy(records(), action, (), stream()), ErrorKind::NotAtomicOverRange);
        }
        for strategy in [Atomic, AtomicBatches] {
            let opts = || bulk_opts(strategy).as_of(spanning());
            let result = ash::bulk_update(records(), "update", name(), opts().load("shout"));
            has(result, ErrorKind::LoadOverRange);
            let result = ash::bulk_update(records(), "update_and_load", name(), opts());
            has(result, ErrorKind::LoadOverRange);
        }
        let opts = |load: &str| opts! { as_of: spanning(), load: load };
        let update = |action: &str, given: Opts| {
            ash::update(Changeset::for_update(&record, action, name(), given), ())
        };
        let error = ash::update_input(&record, name(), opts("shout")).unwrap_err();
        assert!(error.has_kind(ErrorKind::LoadOverRange), "{error}");
        let error = update("update_and_load", opts! { as_of: spanning() }).unwrap_err();
        assert!(error.has_kind(ErrorKind::LoadOverRange), "{error}");
        let changeset = Changeset::for_destroy(&record, "destroy", (), opts! { as_of: spanning() });
        let error = ash::destroy(changeset, opts("shout").return_destroyed(true)).unwrap_err();
        assert!(error.has_kind(ErrorKind::LoadOverRange), "{error}");
        assert_eq!(versions_at(&["2020-10-01"]), [version("first", early())]);

        let updated = ash::update_input(&record, name(), opts("name")).unwrap();
        assert_eq!(updated["name"], "second".into());
        let at_instant = opts! { as_of: at("2020-06-01"), load: "shout" };
        let updated = ash::update_input(&record, name(), at_instant).unwrap();
        assert_eq!(updated["shout"], "second!".into());
    }

    #[test]
    fn of_all_time() {
        seed_both();
        let record = held_at("2020-06-01");
        let until = Range::new((), at("2021-06-01"));
        destroy_at(&record, until).unwrap();
        let dates = ["2020-06-01", "2021-03-01", "2021-09-01"];
        assert_eq!(versions_at(&dates), [version("open", since("2021-06-01"))]);
        destroy_at(&record, Range::default()).unwrap();
        assert_eq!(versions_at(&dates), []);
        let error = destroy_at(&record, Range::default()).unwrap_err();
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");

        let always = create_at(1, "always", Range::default()).unwrap();
        destroy_at(&always, Range::default()).unwrap();
        assert_eq!(versions_at(&dates), []);
    }
}
