//! Changes, validations and preparations have to declare that they work on temporal resources.

use ash::SubjectRef;
use ash::prelude::*;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::preparation::Preparation;
use ash::resource::validation::{SubjectKind, Validation};
use ash::types::Atomic;
use ash::value::iso8601;

struct UnsafeChange;
impl Change for UnsafeChange {}
struct SafeChange;
impl Change for SafeChange {
    fn temporal_safe(&self) -> bool {
        true
    }
}
/// Safe because the configuration says so.
struct ConfiguredSafeChange;
impl Change for ConfiguredSafeChange {
    fn name(&self) -> Atom {
        atom!("TemporalSafeTest.ConfiguredSafeChange")
    }
}
struct AtomicOnly {
    safe: bool,
}
impl Change for AtomicOnly {
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
    fn temporal_safe(&self) -> bool {
        self.safe
    }
}
#[derive(Clone)]
struct TestValidation {
    safe: bool,
}
impl Validation for TestValidation {
    fn name(&self) -> Atom {
        Atom::new(if self.safe { "SafeValidation" } else { "UnsafeValidation" })
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset, SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn describe(&self) -> (String, Keyword) {
        ("test validation".into(), Keyword::new())
    }
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
        Ok(())
    }
    fn temporal_safe(&self) -> bool {
        self.safe
    }
}
struct TestPreparation {
    safe: bool,
}
impl Preparation for TestPreparation {
    fn name(&self) -> Atom {
        Atom::new(if self.safe { "SafePreparation" } else { "UnsafePreparation" })
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn temporal_safe(&self) -> bool {
        self.safe
    }
}

domain! {
    pub TestDomain, name: "TemporalSafeTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

resource! {
    pub Versioned, name: "TemporalSafeTest.Versioned", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, :destroy]
        default_accept [:id, :name]
        create :create { primary? true }
        create :create_unsafe_change { change UnsafeChange }
        create :create_configured_safe_change { change ConfiguredSafeChange }
        create :create_safe_change { change SafeChange }
        create :create_anonymous_change { change |changeset, _context| changeset }
        create :create_before_action { change before_action(|changeset, _context| changeset) }
        create :create_unsafe_validation { validate (TestValidation { safe: false }) }
        create :create_safe_validation { validate (TestValidation { safe: true }) }
        create :create_unsafe_where { change SafeChange, where: [(TestValidation { safe: false })] }
        create :create_anonymous_validation { validate |_changeset, _context| Ok(()) }
        create :create_with_builtins {
            change set_attribute(:name, "builtin")
            change set_attribute(:stamped_at, Value::now)
            validate present(:id)
            validate string_length(:name, min: 1)
            validate one_of(:name, ["builtin"])
            validate negate(absent(:name))
            validate all([present(:name), compare(:id, greater_than: 0)])
            validate any([absent(:name), present(:name)])
        }
        create :create_negated_unsafe { validate negate((TestValidation { safe: false })) }
        create :create_all_unsafe { validate all([present(:name), (TestValidation { safe: false })]) }
        update :update { primary? true  accept [:name] }
        update :update_unsafe_atomic { accept [:name]  change (AtomicOnly { safe: false }) }
        update :update_safe_atomic { accept [:name]  change (AtomicOnly { safe: true }) }
        read :read_unsafe_preparation { prepare (TestPreparation { safe: false }) }
        read :read_safe_preparation { prepare (TestPreparation { safe: true }) }
        read :read_anonymous_preparation { prepare |query, _context| query }
        read :read_before_action { prepare before_action(|query, _context| query) }
        read :read_with_builtins {
            prepare build(sort: [:id])
            validate (TestValidation { safe: true })
        }
        read :read_unsafe_validation { validate (TestValidation { safe: false }) }
        action :generic_unsafe_preparation, :atom {
            prepare (TestPreparation { safe: false })
            run |_input, _context| Ok(atom!("ran"))
        }
        action :generic_safe_preparation, :atom {
            prepare (TestPreparation { safe: true })
            validate (TestValidation { safe: true })
            run |_input, _context| Ok(atom!("ran"))
        }
        action :generic_unsafe_validation, :atom {
            validate (TestValidation { safe: false })
            run |_input, _context| Ok(atom!("ran"))
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :stamped_at, :utc_datetime_usec, public?: true
    }
}
resource! {
    pub Plain, name: "TemporalSafeTest.Plain", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [:id, :name]
            change UnsafeChange
            change |changeset, _context| changeset
            validate (TestValidation { safe: false })
        }
        read :read_unsafe {
            prepare (TestPreparation { safe: false })
            prepare |query, _context| query
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
    }
}

fn create_with(action: &str, opts: Opts) -> Result<Record> {
    let params = map! { id: 1, name: "a" };
    ash::create(Changeset::for_create(Versioned, action, params, opts), ())
}
fn create(action: &str) -> Result<Record> {
    create_with(action, ().into())
}
fn read(action: &str) -> Result<Vec<Record>> {
    ash::read(Query::new(Versioned).for_read(action, (), ()), ()).map(|r| r.into_records())
}
fn run(action: &str) -> Result<Value> {
    ash::run_action(ActionInput::for_action(Versioned, action, (), ()), ())
}

#[track_caller]
fn assert_not_safe<T: std::fmt::Debug>(result: Result<T>, module: &str, type_: &str) {
    let error = result.expect_err("the action must fail");
    assert_eq!(error.class(), ErrorClass::Framework, "{error}");
    let [inner] = error.errors() else { panic!("{error}") };
    assert_eq!(inner.kind(), ErrorKind::NotTemporalSafe);
    assert_eq!(inner.get("type").and_then(Value::as_text), Some(type_));
    let message = inner.to_string();
    assert!(message.contains(module) && message.contains("is not temporal safe"), "{message}");
    assert!(message.contains("fn temporal_safe(&self) -> bool {\n        true"), "{message}");
    assert_eq!(inner.get("resource"), Some(&Versioned::resource().into()));
}

mod changes {
    use super::*;

    #[test]
    fn have_to_declare_it() {
        assert_not_safe(create("create_unsafe_change"), "UnsafeChange", "change");
        let error = create("create_unsafe_change").unwrap_err();
        assert!(error.to_string().contains("Versioned.create_unsafe_change"), "{error}");
        assert_eq!(create("create_safe_change").unwrap().value("name"), Value::from("a"));
    }

    #[test]
    fn can_be_configured_to_be_safe() {
        let name = atom!("TemporalSafeTest.ConfiguredSafeChange");
        ash::config::update(|config| config.temporal_safe.push(name));
        assert!(create("create_configured_safe_change").is_ok());
    }

    #[test]
    fn functions_are_never_safe() {
        let function = "Ash.Resource.Change.Function";
        assert_not_safe(create("create_anonymous_change"), function, "change");
        let hook = "Ash.Resource.Change.BeforeAction";
        assert_not_safe(create("create_before_action"), hook, "change");
    }

    #[test]
    fn atomic_ones_are_checked() {
        let record = create("create").unwrap();
        let fully_atomic = |action: &str| {
            let resource = Versioned::resource();
            let action = resource.action(action).unwrap();
            let params = map! { name: "b" };
            match Changeset::fully_atomic(resource, action, params, ()).unwrap() {
                Atomic::Atomic(changeset) => changeset.to_error().map_or(Ok(()), Err),
                Atomic::NotAtomic(reason) => panic!("{reason}"),
            }
        };
        assert_not_safe(fully_atomic("update_unsafe_atomic"), "AtomicOnly", "change");
        fully_atomic("update_safe_atomic").unwrap();
        let changeset =
            Changeset::for_update(&record, "update_safe_atomic", map! { name: "b" }, ());
        assert_eq!(ash::update(changeset, ()).unwrap().value("name"), Value::from("b"));
    }
}

mod validations {
    use super::*;

    #[test]
    fn have_to_declare_it() {
        assert_not_safe(create("create_unsafe_validation"), "UnsafeValidation", "validation");
        assert!(create("create_safe_validation").is_ok());
    }

    #[test]
    fn conditions_are_checked() {
        assert_not_safe(create("create_unsafe_where"), "UnsafeValidation", "validation");
    }

    #[test]
    fn functions_are_never_safe() {
        let function = "Ash.Resource.Validation.Function";
        assert_not_safe(create("create_anonymous_validation"), function, "validation");
    }

    #[test]
    fn composed_ones_are_as_safe_as_their_parts() {
        let negate = "Ash.Resource.Validation.Negate";
        assert_not_safe(create("create_negated_unsafe"), negate, "validation");
        assert_not_safe(create("create_all_unsafe"), "Ash.Resource.Validation.All", "validation");
    }

    #[test]
    fn of_reads() {
        assert_not_safe(read("read_unsafe_validation"), "UnsafeValidation", "validation");
    }
}

mod preparations {
    use super::*;

    #[test]
    fn have_to_declare_it() {
        assert_not_safe(read("read_unsafe_preparation"), "UnsafePreparation", "preparation");
        create("create").unwrap();
        assert_eq!(read("read_safe_preparation").unwrap().len(), 1);
    }

    #[test]
    fn functions_are_never_safe() {
        let function = "Ash.Resource.Preparation.Function";
        assert_not_safe(read("read_anonymous_preparation"), function, "preparation");
        let hook = "Ash.Resource.Preparation.BeforeAction";
        assert_not_safe(read("read_before_action"), hook, "preparation");
    }

    #[test]
    fn of_generic_actions() {
        assert_not_safe(run("generic_unsafe_preparation"), "UnsafePreparation", "preparation");
        assert_not_safe(run("generic_unsafe_validation"), "UnsafeValidation", "validation");
        assert_eq!(run("generic_safe_preparation").unwrap(), Value::from(atom!("ran")));
    }
}

#[test]
fn built_ins_are_safe() {
    let as_of = iso8601::parse_datetime("2020-06-15T12:00:00.000000Z").unwrap();
    let record = create_with("create_with_builtins", opts! { as_of: as_of }).unwrap();
    assert_eq!(record.value("name"), Value::from("builtin"));
    assert_eq!(record.value("stamped_at"), Value::from(as_of));
    assert_eq!(read("read_with_builtins").unwrap().len(), 1);
}

#[test]
fn other_resources_are_not_checked() {
    let params = map! { id: 1, name: "a" };
    ash::create(Changeset::for_create(Plain, "create", params, ()), ()).unwrap();
    let query = Query::new(Plain).for_read("read_unsafe", (), ());
    assert_eq!(ash::read(query, ()).unwrap().into_records().len(), 1);
}
