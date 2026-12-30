//! Validations of the input of actions: what they report, in one go and atomically.

use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::validation::Validation;
use ash::{BulkStatus, SubjectRef};

domain! {
    pub TestDomain, name: "ValidationsOfInputTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

/// The errors of a result, without the class error that contains them.
#[track_caller]
fn errors<T: std::fmt::Debug>(result: Result<T>) -> Vec<AshError> {
    let error = result.expect_err("the action must fail");
    assert_eq!(error.class(), ErrorClass::Invalid, "{error}");
    error.errors().to_vec()
}
#[track_caller]
fn assert_error<T: std::fmt::Debug>(result: Result<T>, text: &str) {
    let error = result.expect_err("the action must fail");
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(error.to_string().contains(text), "expected {text:?} in: {error}");
}
fn create(resource: impl ResourceModule, input: Map) -> Result<Record> {
    ash::create_input(resource, input, ())
}
/// Runs an update of one record: on its own, and as a query.
fn update_both_ways(record: &Record, action: &str, input: Map) -> [Result<Record>; 2] {
    let changeset = Changeset::for_update(record, action, input.clone(), ());
    let query = Query::new(record.resource).filter(record.primary_key());
    let opts = opts! { return_errors: true, return_records: true };
    let result = ash::bulk_update(query, action, input, opts.strategy(&[BulkStrategy::Atomic]));
    let bulk = match result.status {
        BulkStatus::Success => Ok(result.records.unwrap().remove(0)),
        _ => Err(result.errors.unwrap().remove(0)),
    };
    [ash::update(changeset, ()), bulk]
}

mod of_resources {
    use super::*;

    resource! {
        pub Tag, name: "ValidationsOfInputTest.Tag", data_layer: :embedded;
        attributes { attribute :name, :string, public?: true }
        actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
        validations { validate present(:name) }
    }
    resource! {
        pub Profile, name: "ValidationsOfInputTest.Profile", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
        validations {
            validate absent([:bio, :date]), on: :create
            validate present(:bio), on: :update
            validate absent(:date), on: :destroy
            validate one_of(:status, ["foo", "bar"])
            validate attribute_equals(:status, "foo") { where [attribute_equals(:foo, true)] }
            validate attribute_does_not_equal(:status, "foo"), where: attribute_equals(:foo, false)
        }
        attributes {
            uuid_primary_key :id
            attribute :bio, :string, public?: true
            attribute :date, :date, public?: true
            attribute :status, :string, public?: true
            attribute :foo, :boolean, public?: true
            attribute :embedded, Tag, public?: true
            attribute :embedded_list, {:array, Tag}, public?: true
        }
    }

    #[test]
    fn depend_on_the_type_of_the_action() {
        assert_error(create(Profile, map! { bio: "foobar" }), "bio, date: must be absent");
        let profile = create(Profile, map! {}).unwrap();
        assert_error(ash::update_input(&profile, map! {}, ()), "bio: must be present");
        let input = map! { bio: "foo", date: "2024-01-01" };
        let profile = ash::update_input(&profile, input, ()).unwrap();
        assert_error(ash::destroy(&profile, ()), "date: must be absent");
        assert!(ash::get(Profile, profile.value("id"), ()).is_ok());
    }

    #[test]
    fn depend_on_conditions() {
        create(Profile, map! { foo: false, status: "bar" }).unwrap();
        create(Profile, map! { foo: true, status: "foo" }).unwrap();
        create(Profile, map! { status: "foo" }).unwrap();
        let result = create(Profile, map! { foo: false, status: "foo" });
        assert_error(result, "status: must not equal \"foo\"");
        let result = create(Profile, map! { foo: true, status: "bar" });
        assert_error(result, "status: must equal \"foo\"");
    }

    #[test]
    fn show_the_values() {
        let result = create(Profile, map! { status: "blart" });
        assert_error(result.clone(), "expected one of \"foo, bar\"");
        assert_eq!(errors(result)[0].get("value"), Some(&"blart".into()));
    }

    #[test]
    fn run_for_embedded_resources() {
        let missing = map! { name: Value::Nil };
        for input in [map! { embedded: missing.clone() }, map! { embedded_list: [missing.clone()] }]
        {
            assert_error(create(Profile, input), "name: must be present");
        }
        let input = map! { embedded: map! { name: "a" }, embedded_list: [map! { name: "b" }] };
        assert!(create(Profile, input).is_ok());
    }
}

mod expressions {
    use super::*;

    resource! {
        pub Person, name: "ValidationsOfInputTest.Person", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
        attributes { uuid_primary_key :id  attribute :age, :integer, public?: true }
        validations {
            validate expr(^atomic_ref(:age) < 18) {
                on :update
                error_expr expr(error("Ash.Error.Changes.InvalidAttribute", %{
                    field: :age,
                    value: ^atomic_ref(:age),
                    message: "must be at least 18",
                    vars: %{},
                }))
            }
        }
    }

    #[test]
    fn see_the_new_values() {
        let person = create(Person, map! { age: 18 }).unwrap();
        for result in update_both_ways(&person, "update", map! { age: 17 }) {
            assert_error(result, "must be at least 18");
        }
        for result in update_both_ways(&person, "update", map! { age: 19 }) {
            assert_eq!(result.unwrap()["age"], Value::from(19));
        }
    }
}

mod of_the_original_data {
    use super::*;

    resource! {
        pub Order, name: "ValidationsOfInputTest.Order", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*]
            update :update_non_atomic { require_atomic? false  change |changeset, _context| changeset }
            update :update_atomic { require_atomic? true }
        }
        validations { validate data_one_of(:status, ["allowed", "valid"]), on: :update }
        attributes { uuid_primary_key :id  attribute :status, :string, public?: true }
    }

    #[test]
    fn ignore_the_new_value() {
        let order = |status: &str| create(Order, map! { status: status }).unwrap();
        let input = map! { status: "different" };
        let message = "expected one of \"allowed, valid\"";
        let update = |order: &Record| {
            ash::update_input(order, input.clone(), opts! { action: "update_non_atomic" })
        };
        assert_eq!(update(&order("allowed")).unwrap()["status"], Value::from("different"));
        assert_error(update(&order("not_allowed")), message);
        let update_all = |order: Record| {
            let opts = opts! { return_errors: true, return_records: true };
            ash::bulk_update(vec![order], "update_atomic", input.clone(), opts).into_result()
        };
        let updated = update_all(order("valid")).unwrap().records.unwrap();
        assert_eq!(updated[0]["status"], Value::from("different"));
        assert_error(update_all(order("invalid")), message);
        for result in update_both_ways(&order("invalid"), "update_atomic", input.clone()) {
            assert_error(result, message);
        }
    }
}

/// Some validations only work in memory. An update of a query knows no values of attributes that it
/// does not change.
mod in_memory {
    use super::*;

    resource! {
        pub Text, name: "ValidationsOfInputTest.Text", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            update :byte_size { validate byte_size(:body, max: 3) }
            update :graphemes { validate string_length(:body, max: 3, count: :graphemes) }
            update :compare {
                argument :number, :integer
                validate compare(:number, less_than_or_equal_to: {:ref, :limit})
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :body, :string, public?: true
            attribute :limit, :integer, public?: true
            attribute :note, :string, public?: true
        }
    }

    #[test]
    fn need_the_values() {
        for action in ["byte_size", "graphemes", "compare"] {
            let run = |id: Value, input: Map, strategies: &[BulkStrategy]| {
                let query = Query::new(Text).filter(map! { id: id });
                let opts = opts! { return_errors: true, return_records: true };
                let result = ash::bulk_update(query, action, input, opts.strategy(strategies));
                match result.status {
                    BulkStatus::Success => Ok(result.records.unwrap().remove(0)),
                    _ => Err(result.errors.unwrap().remove(0)),
                }
            };
            let input = || {
                if action == "compare" {
                    map! { number: 3 }
                } else {
                    map! {}
                }
            };
            let text = |body: &str| {
                let input = map! { body: body, limit: 6 - body.len() };
                create(Text, input).unwrap().value("id")
            };
            let all = &[BulkStrategy::Atomic, BulkStrategy::Stream];
            let updated = run(text("abc"), input().with("note", "x"), all).unwrap();
            assert_eq!(updated["note"], Value::from("x"));
            let error = run(text("abcd"), input().with("note", "x"), all).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Invalid, "{action}: {error}");

            let error = run(text("abc"), input(), &[BulkStrategy::Atomic]).unwrap_err();
            assert!(error.to_string().contains("that is not changing"), "{action}: {error}");
            // Values that change are known.
            let changes = map! { body: "ab", limit: 3 };
            let updated = run(text("abcd"), input().merge(changes), &[BulkStrategy::Atomic]);
            assert_eq!(updated.unwrap()["body"], Value::from("ab"), "{action}");
        }
    }
}

mod presence {
    use super::*;

    resource! {
        pub Counter, name: "ValidationsOfInputTest.Counter", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            update :fill_bar {
                require_atomic? false
                argument :bar, :integer, allow_nil?: false
                validate attributes_absent(:bar)
                validate present(:bar)
                change |changeset, _context| {
                    let bar = changeset.get_argument("bar");
                    changeset.change_attribute("bar", bar)
                }
                validate attributes_present(:bar)
                validate present(:bar)
            }
        }
        attributes { uuid_primary_key :id  attribute :bar, :integer, public?: true }
    }
    resource! {
        pub Contact, name: "ValidationsOfInputTest.Contact", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*]
            update :at_least { validate present([:email, :phone], at_least: 1) }
            update :at_most { validate present([:email, :phone], at_most: 1) }
            update :with_message {
                validate present([:email, :phone], at_least: 1), message: "need a way to reach you"
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :email, :string, public?: true
            attribute :phone, :string, public?: true
        }
    }

    #[test]
    fn validations_and_changes_run_in_order() {
        let counter = create(Counter, map! {}).unwrap();
        let changeset = Changeset::for_update(&counter, "fill_bar", map! { bar: 1 }, ());
        assert_eq!(ash::update(changeset, ()).unwrap()["bar"], Value::from(1));
    }

    #[test]
    fn some_of_several_fields() {
        let contact = || create(Contact, map! { email: "a@b.c" }).unwrap();
        for (action, input) in
            [("at_least", map! { phone: "555" }), ("at_most", map! { email: "x@y.z" })]
        {
            for result in update_both_ways(&contact(), action, input) {
                result.unwrap();
            }
        }
        for (action, input, message) in [
            ("at_least", map! { email: Value::Nil }, "at least 1 of"),
            ("at_most", map! { phone: "555" }, "at most 1 of"),
            ("with_message", map! { email: Value::Nil }, "need a way to reach you"),
        ] {
            let [single, bulk] = update_both_ways(&contact(), action, input);
            assert_error(single, message);
            if action != "with_message" {
                assert_error(bulk.clone(), &format!("{message} \"email, phone\" must be present"));
            }
            assert_error(bulk, message);
        }
    }

    #[test]
    #[should_panic(expected = "unknown options [:where], valid options are: [:at_least, :at_most")]
    fn unknown_options() {
        resource! {
            pub Misspelled, name: "ValidationsOfInputTest.Misspelled", domain: TestDomain,
                data_layer: Ets;
            actions { default_accept :*  defaults [create: :*] }
            validations { validate present([:name], where: [1]) }
            attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        }
        let _ = create(Misspelled, map! { name: "John" });
    }
}

mod required {
    use super::*;

    resource! {
        pub Signup, name: "ValidationsOfInputTest.Signup", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :destroy]
            create :create { primary? true  validate required([:email, :phone]) }
            create :with_message { validate required([:email, :phone]), message: "please fill this in" }
            update :update { validate required([:email, :phone]) }
            update :update_with_message {
                validate required([:email, :phone]), message: "please fill this in"
            }
            action :invite, :boolean {
                argument :email, :string
                argument :name, :string
                validate required([:email, :name])
                run |_input, _context| Ok(true)
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :email, :string, public?: true
            attribute :phone, :string, public?: true
            attribute :age, :integer, public?: true
        }
    }

    /// The field and message of each error.
    fn found<T: std::fmt::Debug>(result: Result<T>) -> Vec<(String, String)> {
        let describe = |error: &AshError| {
            assert_eq!(error.kind(), ErrorKind::InvalidAttribute, "{error}");
            let message = error.get_message().unwrap().to_owned();
            (error.get_field().unwrap().to_string(), message)
        };
        let mut found: Vec<_> = errors(result).iter().map(describe).collect();
        found.sort();
        found
    }
    fn expected(fields: &[&str], message: &str) -> Vec<(String, String)> {
        fields.iter().map(|field| (field.to_string(), message.to_owned())).collect()
    }

    #[test]
    fn reports_each_missing_field() {
        let run = |input: Map| create(Signup, input);
        assert_eq!(found(run(map! { email: "a@b.c" })), expected(&["phone"], "is required"));
        assert_eq!(found(run(map! { age: 20 })), expected(&["email", "phone"], "is required"));
        assert!(run(map! { email: "a@b.c", phone: "555" }).is_ok());
        // What could not be cast is not missing.
        let invalid = errors(run(map! { email: "a@b.c", phone: map! { not: "a string" } }));
        assert_eq!(invalid.len(), 1);
        assert_ne!(invalid[0].get_message(), Some("is required"));

        let changeset = Changeset::for_create(Signup, "with_message", map! { age: 20 }, ());
        let message = "please fill this in";
        assert_eq!(found(ash::create(changeset, ())), expected(&["email", "phone"], message));
    }

    #[test]
    fn works_atomically_and_for_generic_actions() {
        let signup = create(Signup, map! { email: "a@b.c", phone: "555" }).unwrap();
        let actions = [("update", "is required"), ("update_with_message", "please fill this in")];
        for (action, message) in actions {
            for result in update_both_ways(&signup, action, map! { phone: Value::Nil }) {
                assert_eq!(found(result), expected(&["phone"], message), "{action}");
            }
        }
        let input = ActionInput::for_action(Signup, "invite", map! { email: "a@b.c" }, ());
        assert_eq!(found(ash::run_action(input, ())), expected(&["name"], "is required"));
    }
}

mod several_errors {
    use super::*;

    struct TwoErrors;
    impl Validation for TwoErrors {
        fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
            let errors = vec![AshError::from("first error"), AshError::from("second error")];
            Err(ash::error::to_error_class(errors))
        }
    }
    resource! {
        pub Item, name: "ValidationsOfInputTest.Item", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            create :create { validate TwoErrors }
            create :only_when_valid {
                validate TwoErrors
                validate |_subject, _context| { panic!("should have been skipped") } {
                    only_when_valid? true
                }
            }
        }
        attributes { uuid_primary_key :id }
    }

    #[test]
    fn of_one_validation() {
        for action in ["create", "only_when_valid"] {
            let changeset = Changeset::for_create(Item, action, (), ());
            let errors = errors(ash::create(changeset, ()));
            let messages: Vec<_> =
                errors.iter().map(|error| error.get_message().unwrap()).collect();
            assert_eq!(messages, ["first error", "second error"], "{action}");
            assert!(errors.iter().all(|error| error.kind() == ErrorKind::InvalidChanges));
        }
    }
}
