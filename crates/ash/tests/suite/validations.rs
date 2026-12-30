//! The built in validations, on their own and in actions.

use ash::changeset::Phase;
use ash::prelude::*;
use ash::resource::validation::builtins::*;
use ash::resource::validation::{IntoValidation, SubjectKind, Validation, validation_fn};
use ash::types::Atomic;
use std::sync::Arc;

domain! {
    pub TestDomain, name: "ValidationsTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

resource! {
    pub Post, name: "ValidationsTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :with_argument { argument :foo, :integer }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :status, :atom, public?: true
        attribute :number_one, :integer, public?: true
        attribute :number_two, :integer, public?: true
        attribute :decimal, :decimal, public?: true
        attribute :float, :float, public?: true
        attribute :list, {:array, :integer}, public?: true
        attribute :map, :map, public?: true
        attribute :term, :term, public?: true
        attribute :flag, :boolean, public?: true
        attribute :secret, :string, public?: true, sensitive?: true
    }
}

fn creating(params: impl Into<Map>) -> Changeset {
    Changeset::for_create(Post, "create", params, ())
}
fn check(validation: &Arc<dyn Validation>, changeset: &Changeset) -> Result<()> {
    validation.init().unwrap();
    validation.validate(changeset.into(), &Context::default())
}
/// The message of the error, with its variables.
#[track_caller]
fn assert_fails(validation: &Arc<dyn Validation>, changeset: &Changeset, message: &str) {
    let error = check(validation, changeset).unwrap_err();
    let mut text = error.get_message().unwrap().to_owned();
    for (name, value) in &error.data().vars {
        text = text.replace(&format!("%{{{name}}}"), &value.to_string());
    }
    assert_eq!(text, message);
}
#[track_caller]
fn assert_passes(validation: &Arc<dyn Validation>, changeset: &Changeset) {
    check(validation, changeset).unwrap();
}
fn create(resource: impl ResourceModule, params: impl Into<Map>) -> Record {
    ash::create(Changeset::for_create(resource, "create", params, ()), ()).unwrap()
}
fn update(record: &Record, action: &str, params: impl Into<Map>) -> Result<Record> {
    ash::update(Changeset::for_update(record, action, params, ()), ())
}
/// Runs an update both as a single query, and on the loaded record.
fn update_both_ways(record: &Record, action: &str, params: Map) -> [Result<Record>; 2] {
    let id = map! { id: record.value("id") };
    let opts = opts! { return_errors: true, return_records: true };
    let query = Query::new(record.resource).filter(id);
    let result = ash::bulk_update(query, action, params.clone(), opts);
    let bulk = match (result.records, result.errors) {
        (_, Some(errors)) if !errors.is_empty() => Err(errors[0].clone()),
        (Some(mut records), _) if !records.is_empty() => Ok(records.remove(0)),
        other => panic!("neither records nor errors: {other:?}"),
    };
    let changeset = Changeset::for_update(record, action, params, ());
    [bulk, ash::update(changeset, opts! { atomic_upgrade: false })]
}

#[test]
fn action_is() {
    let validation = action_is_any(&["create", "update"]);
    let post = Record::new(Post::resource());
    assert_passes(&validation, &creating(()));
    assert_passes(&validation, &Changeset::for_update(&post, "update", (), ()));
    let changeset = Changeset::for_destroy(&post, "destroy", (), ());
    assert_fails(&validation, &changeset, "action must be one of create, update");
    let error = check(&validation, &changeset).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnknownError);

    let creating_only = action_is_any(&["create"]);
    assert_passes(&creating_only, &creating(()));
    let changeset = Changeset::for_update(&post, "update", (), ());
    assert_fails(&creating_only, &changeset, "action must be one of create");
}
fn action_is_any(names: &[&str]) -> Arc<dyn Validation> {
    ash::resource::validation::builtins::action_is(names.iter().map(|n| Atom::new(n)).collect())
}

mod comparing {
    use super::*;

    fn number(opts: Keyword) -> Arc<dyn Validation> {
        compare("number_one", opts)
    }
    fn one(value: i64) -> Changeset {
        creating(map! { number_one: value })
    }
    fn with_argument(foo: i64, number: i64) -> Changeset {
        let params = map! { foo: foo, number_one: number };
        Changeset::for_create(Post, "with_argument", params, ())
    }

    #[test]
    fn nil() {
        let is_nil = compare("term", kw! { is_nil: true });
        assert_passes(&is_nil, &creating(()));
        assert_fails(&is_nil, &creating(map! { term: "x" }), "must be nil");
        let not_nil = compare("term", kw! { is_nil: false });
        assert_passes(&not_nil, &creating(map! { term: "x" }));
        assert_fails(&not_nil, &creating(()), "must not be nil");
        assert_passes(&compare("term", kw! {}), &creating(()));
        assert_passes(&number(kw! { greater_than: 1 }), &creating(()));
        assert_passes(&compare("nope", kw! {}), &creating(()));
    }

    #[test]
    fn equality() {
        let equals = |value: Value| number(kw! { is_equal: value });
        assert_passes(&equals(100.into()), &one(100));
        assert_fails(&equals(100.into()), &one(1), "must be equal to 100");
        assert_passes(&equals(1.0.into()), &one(1));
        let decimal: ash::Value = Value::decimal(1);
        assert_passes(&equals(decimal.clone()), &one(1));
        let changeset = creating(map! { decimal: 1 });
        assert_passes(&compare("decimal", kw! { is_equal: decimal.clone() }), &changeset);

        let differs = |value: Value| number(kw! { is_not_equal: value });
        assert_passes(&differs(1.into()), &one(100));
        assert_fails(&differs(1.into()), &one(1), "must not be equal to 1");
        assert_fails(&differs(decimal), &one(1), "must not be equal to 1");

        let flag = compare("flag", kw! { is_not_equal: true });
        assert_passes(&flag, &creating(map! { flag: false }));
        assert_fails(&flag, &creating(map! { flag: true }), "must not be equal to true");
    }

    #[test]
    fn names_refer_to_arguments_and_attributes() {
        let validation = number(kw! { is_equal: atom!("foo") });
        assert_passes(&validation, &with_argument(100, 100));
        assert_fails(&validation, &with_argument(100, 1), "must be equal to foo");
        for reference in [Value::atom("number_two"), (atom!("ref"), atom!("number_two")).into()] {
            let validation = number(kw! { less_than_or_equal_to: reference });
            assert_passes(&validation, &creating(map! { number_one: 5, number_two: 10 }));
            assert_passes(&validation, &creating(map! { number_one: 10, number_two: 10 }));
            assert_fails(
                &validation,
                &creating(map! { number_one: 11, number_two: 10 }),
                "must be less than or equal to number_two",
            );
        }
        let status = compare("status", kw! { is_equal: (atom!("value"), atom!("foo")) });
        assert_passes(&status, &creating(map! { status: atom!("foo") }));
        assert_fails(&status, &creating(map! { status: atom!("bar") }), "must be equal to foo");
    }

    /// Every option with a value, and with an argument and an attribute for the value.
    #[test]
    fn every_option_with_every_kind_of_bound() {
        for (option, passes, fails, message) in [
            ("is_equal", 10, 11, "must be equal to"),
            ("is_not_equal", 11, 10, "must not be equal to"),
            ("greater_than", 11, 10, "must be greater than"),
            ("greater_than_or_equal_to", 10, 9, "must be greater than or equal to"),
            ("less_than", 9, 10, "must be less than"),
            ("less_than_or_equal_to", 10, 11, "must be less than or equal to"),
        ] {
            let attribute: Value = (atom!("ref"), atom!("number_two")).into();
            for (bound, shown) in [
                (Value::from(10), "10"),
                ((atom!("value"), 10).into(), "10"),
                (Value::atom("foo"), "foo"),
                (Value::atom("number_two"), "number_two"),
                (attribute, "number_two"),
            ] {
                let validation = number(Keyword::new().with(option, bound));
                let with = |number: i64| {
                    let params = map! { foo: 10, number_one: number, number_two: 10 };
                    Changeset::for_create(Post, "with_argument", params, ())
                };
                assert_passes(&validation, &with(passes));
                assert_fails(&validation, &with(fails), &format!("{message} {shown}"));
            }
        }
    }

    #[test]
    fn kinds_of_numbers() {
        let decimal = || Value::decimal(1);
        for (attribute, value, equal) in [
            ("decimal", decimal(), decimal()),
            ("number_one", 1.into(), decimal()),
            ("float", 1.0.into(), 1.0.into()),
            ("number_one", 1.into(), 1.0.into()),
            ("decimal", decimal(), 1.into()),
            ("float", 1.0.into(), 1.into()),
        ] {
            let changeset = creating(Map::new().with(attribute, value));
            assert_passes(&compare(attribute, kw! { is_equal: equal.clone() }), &changeset);
            let differs = compare(attribute, kw! { is_not_equal: equal.clone() });
            assert!(check(&differs, &changeset).is_err(), "{attribute} {equal:?}");
        }
        for zero in [Value::from(0), 0.0.into(), Value::decimal(0)] {
            for attribute in ["decimal", "number_one", "float"] {
                let changeset = creating(Map::new().with(attribute, 1));
                assert_passes(&compare(attribute, kw! { greater_than: zero.clone() }), &changeset);
            }
        }
    }

    #[test]
    fn order() {
        for (option, passes, fails, message) in [
            ("greater_than", 11, 10, "must be greater than 10"),
            ("greater_than_or_equal_to", 10, 9, "must be greater than or equal to 10"),
            ("less_than", 9, 10, "must be less than 10"),
            ("less_than_or_equal_to", 10, 11, "must be less than or equal to 10"),
        ] {
            let tagged: Value = (atom!("value"), 10).into();
            for bound in [Value::from(10), tagged] {
                let validation = number(Keyword::new().with(option, bound));
                assert_passes(&validation, &one(passes));
                assert_fails(&validation, &one(fails), message);
            }
        }
        let range = number(kw! { greater_than: 0, less_than_or_equal_to: 10 });
        let message = "must be greater than 0 and must be less than or equal to 10";
        assert_fails(&range, &one(-1), message);
        assert_passes(&range, &one(5));
        assert_fails(&range, &one(11), message);
    }

    #[test]
    fn functions() {
        let function = ash::value::FunctionValue::new("answer", 0, |_| Ok(42.into()));
        let validation = number(kw! { greater_than: function });
        assert_passes(&validation, &one(100));
        assert_fails(&validation, &one(10), "must be greater than 42");
    }

    #[test]
    fn structures() {
        for (attribute, value, other, text) in [
            ("list", list![1, 2, 3], list![4], "[1, 2, 3]"),
            ("list", Value::list(Vec::<Value>::new()), list![4], "[]"),
            ("map", map! { a: 1, b: 2 }.into(), map! { a: 3 }.into(), "%{a: 1, b: 2}"),
            (
                "map",
                map! { outer: map! { inner: 42 } }.into(),
                map! { outer: map! { inner: 43 } }.into(),
                "%{outer: %{inner: 42}}",
            ),
            ("map", map! {}.into(), map! { a: 1 }.into(), "%{}"),
            ("term", (1, (2, 3)).into(), (1, (2, 4)).into(), "{1, {2, 3}}"),
            ("title", "hello".into(), "world".into(), "hello"),
            ("flag", true.into(), false.into(), "true"),
        ] {
            let build = |value: &Value| creating(Map::new().with(attribute, value.clone()));
            let validation = compare(attribute, kw! { is_equal: value.clone() });
            assert_passes(&validation, &build(&value));
            assert_fails(&validation, &build(&other), &format!("must be equal to {text}"));
            let validation = compare(attribute, kw! { is_not_equal: value.clone() });
            assert_passes(&validation, &build(&other));
            assert_fails(&validation, &build(&value), &format!("must not be equal to {text}"));
        }
        // Atoms are names, unless they are marked as a value
        let foo: Value = (atom!("value"), atom!("foo")).into();
        let not_foo = compare("status", kw! { is_not_equal: foo });
        assert_passes(&not_foo, &creating(map! { status: atom!("bar") }));
        let changeset = creating(map! { status: atom!("foo") });
        assert_fails(&not_foo, &changeset, "must not be equal to foo");
        // An empty text is cast to nil, which nothing is compared with
        let empty = compare("title", kw! { is_equal: "" });
        assert_passes(&empty, &creating(map! { title: "" }));
        assert_fails(&empty, &creating(map! { title: "not empty" }), "must be equal to ");
    }

    #[test]
    fn wrong_options() {
        let error = number(kw! { bigger_than: 1 }).init().unwrap_err().to_string();
        assert!(error.contains("unknown options [:bigger_than]"), "{error}");
        assert!(number(kw! { is_nil: 1 }).init().is_err());
    }
}

mod text {
    use super::*;

    fn title(text: &str) -> Changeset {
        creating(map! { title: text })
    }

    #[test]
    fn sizes() {
        let limits = [
            (kw! { min: 3 }, "yes", &["no"][..], "at least 3"),
            (kw! { max: 3 }, "yes", &["invalid"], "no more than 3"),
            (kw! { exact: 3 }, "yes", &["no", "invalid"], "exactly 3"),
            (kw! { min: 2, max: 4 }, "yes", &["n", "invalid"], "between 2 and 4"),
        ];
        for (opts, passes, failing, message) in limits {
            let length = string_length("title", opts.clone());
            let size = byte_size("title", opts);
            assert_passes(&length, &title(passes));
            assert_passes(&size, &title(passes));
            for fails in failing {
                assert_fails(&length, &title(fails), &format!("must have length of {message}"));
                assert_fails(&size, &title(fails), &format!("must have byte size of {message}"));
            }
        }
        // One character of four bytes
        let fire = title("🔥");
        for opts in [kw! { min: 4 }, kw! { max: 4 }, kw! { min: 3, max: 4 }] {
            assert_passes(&byte_size("title", opts), &fire);
        }
        assert_fails(
            &byte_size("title", kw! { max: 3 }),
            &fire,
            "must have byte size of no more than 3",
        );
        assert_passes(&string_length("title", kw! { min: 3 }), &creating(()));
        assert_passes(&byte_size("title", kw! { exact: 4 }), &title("🔥"));
        assert!(string_length("title", kw! { min: -1 }).init().is_err());
    }

    #[test]
    fn byte_sizes_of_expressions_are_unknown() {
        let validation = byte_size("title", kw! { min: 4 });
        let post =
            Record::build(Post::resource(), map! { id: ash::uuid::generate(), title: "yes" });
        let atomic = |changeset: Changeset| {
            validation.atomic((&changeset).into(), &Context::default()).unwrap()
        };
        let known = Changeset::for_update(&post, "update", map! { title: "🔥" }, ());
        assert!(matches!(atomic(known), Atomic::Atomic(checks) if checks.is_empty()));
        let changeset = Changeset::for_update(&post, "update", (), ());
        let Atomic::NotAtomic(reason) =
            atomic(changeset.atomic_update("title", expr!(title <> "x")))
        else {
            panic!("the size is not known")
        };
        assert!(reason.contains("being atomically changed"), "{reason}");
    }

    #[test]
    fn units() {
        let count = |limits: Keyword, unit: &str| {
            string_length("title", limits.with("count", Atom::new(unit)))
        };
        let accents = title(&format!("a{}", "\u{301}".repeat(1000)));
        let message = "must have length of no more than 2";
        assert_passes(&count(kw! { max: 2 }, "graphemes"), &accents);
        assert_fails(&count(kw! { max: 2 }, "codepoints"), &accents, message);
        assert_fails(&string_length("title", kw! { max: 2 }), &accents, message);
        assert_passes(&count(kw! { exact: 5 }, "codepoints"), &title("héllo"));
        assert_passes(&count(kw! { exact: 6 }, "bytes"), &title("héllo"));
        let message = "must have length of no more than 5";
        assert_fails(&count(kw! { max: 5 }, "bytes"), &title("héllo"), message);
        assert!(count(kw! { max: 5 }, "words").init().is_err());
    }

    #[test]
    fn matching() {
        let validation = matches("title", "^[a-z]+$");
        assert_passes(&validation, &title("lowercase"));
        assert_passes(&validation, &creating(()));
        assert_fails(&validation, &title("UPPERCASE"), "must match ~r/^[a-z]+$/");
        assert_passes(&matches("number_one", "^1"), &creating(map! { number_one: 12 }));
        assert!(matches("title", "(").init().is_err());
    }

    #[test]
    fn sensitive_values_are_redacted_when_configured() {
        let validation = string_length("secret", kw! { max: 2 });
        let changeset = creating(map! { secret: "secret" });
        let value = || check(&validation, &changeset).unwrap_err().get("value").cloned();
        assert_eq!(value(), Some(Value::str("secret")));
    }
}

mod equality {
    use super::*;

    #[test]
    fn of_attributes() {
        let changeset = creating(map! { status: atom!("valid"), number_one: 1 });
        assert_passes(&attribute_equals("status", atom!("valid")), &changeset);
        assert_passes(&attribute_equals("number_two", ()), &changeset);
        let validation = attribute_equals("status", atom!("other"));
        assert_fails(&validation, &changeset, "must equal other");
        assert_passes(&attribute_does_not_equal("status", atom!("other")), &changeset);
        let validation = attribute_does_not_equal("status", atom!("valid"));
        assert_fails(&validation, &changeset, "must not equal valid");
    }

    #[test]
    fn of_arguments() {
        let changeset = Changeset::for_create(Post, "with_argument", map! { foo: 1 }, ());
        assert_passes(&argument_equals("foo", 1), &changeset);
        assert_fails(&argument_equals("foo", 2), &changeset, "must equal 2");
        assert_passes(&argument_does_not_equal("foo", 2), &changeset);
        assert_fails(&argument_does_not_equal("foo", 1), &changeset, "must not equal 1");
        assert_passes(&argument_in("foo", vec![1, 2]), &changeset);
        assert_fails(&argument_in("foo", vec![2, 3]), &changeset, "must be in [2, 3]");
        let error = check(&argument_equals("foo", 2), &changeset).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert_eq!(error.get("value"), Some(&Value::from(1)));
        // Templates
        assert_passes(&attribute_equals("number_one", ()), &changeset);
        let changeset =
            Changeset::for_create(Post, "with_argument", map! { foo: 1, number_one: 1 }, ());
        assert_passes(&attribute_equals("number_one", expr!(^arg(:foo))), &changeset);
        assert_passes(&one_of("number_one", expr!([^arg(:foo), 5])), &changeset);
    }

    #[test]
    fn with_lists() {
        let statuses = vec![atom!("open"), atom!("closed")];
        let status = |name: &str| creating(map! { status: Atom::new(name) });
        for validation in
            [one_of("status", statuses.clone()), attribute_in("status", statuses.clone())]
        {
            assert_passes(&validation, &status("open"));
            assert_passes(&validation, &creating(()));
            assert_fails(&validation, &status("other"), "expected one of open, closed");
        }

        let post = create(Post, map! { status: atom!("open") });
        let params = map! { status: atom!("other") };
        let changeset = Changeset::for_update(&post, "update", params, ());
        assert_passes(&data_one_of("status", statuses), &changeset);
        assert!(check(&data_one_of("status", vec![atom!("other")]), &changeset).is_err());
    }

    #[test]
    fn confirmations() {
        let changeset = creating(map! { number_one: 1, number_two: 1 });
        assert_passes(&confirm("number_one", "number_two"), &changeset);
        let changeset = creating(map! { number_one: 1, number_two: 2 });
        let validation = confirm("number_one", "number_two");
        assert_fails(&validation, &changeset, "confirmation did not match value");
        let error = check(&validation, &changeset).unwrap_err();
        assert_eq!(error.get_field(), Some(atom!("number_two")));
    }
}

mod presence {
    use super::*;

    fn names(names: &[&str]) -> Vec<Atom> {
        names.iter().map(|name| Atom::new(name)).collect()
    }

    #[test]
    fn of_single_values() {
        let changeset = creating(map! { title: "x" });
        assert_passes(&present(names(&["title"]), kw! {}), &changeset);
        assert_fails(&present(names(&["status"]), kw! {}), &changeset, "must be present");
        assert_passes(&absent(names(&["status"]), kw! {}), &changeset);
        assert_fails(&absent(names(&["title"]), kw! {}), &changeset, "must be absent");
        let error = check(&present(names(&["status"]), kw! {}), &changeset).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
        let error = check(&absent(names(&["title"]), kw! {}), &changeset).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidChanges);
    }

    #[test]
    fn of_several_values() {
        let one = creating(map! { title: "x" });
        let two = creating(map! { title: "x", flag: true });
        let fields = || names(&["title", "flag", "status"]);
        assert_fails(
            &present(fields(), kw! {}),
            &two,
            "exactly 3 of title,flag,status must be present",
        );
        let at_least = present(fields(), kw! { at_least: 2 });
        assert_passes(&at_least, &two);
        assert_fails(&at_least, &one, "at least 2 of title,flag,status must be present");
        let at_most = present(fields(), kw! { at_most: 1 });
        assert_passes(&at_most, &one);
        assert_fails(&at_most, &two, "at most 1 of title,flag,status must be present");
        let absent_two = absent(fields(), kw! { exactly: 2 });
        assert_passes(&absent_two, &one);
        assert!(check(&absent_two, &two).is_err());
        let one_absent = absent(fields(), kw! { at_most: 1 });
        assert_passes(&one_absent, &two);
        assert!(check(&one_absent, &one).is_err());
        let error = check(&at_most, &two).unwrap_err();
        assert_eq!(error.get("fields"), Some(&Value::from(fields())));
    }

    #[test]
    fn arguments_can_be_ignored() {
        let changeset = Changeset::for_create(Post, "with_argument", map! { foo: 1 }, ());
        assert_passes(&present(names(&["foo"]), kw! {}), &changeset);
        assert!(check(&attributes_present(names(&["foo"]), kw! {}), &changeset).is_err());
        assert_passes(&attributes_absent(names(&["foo"]), kw! {}), &changeset);
    }

    #[test]
    fn required_reports_each_missing_value() {
        let validation = required(names(&["title", "flag"]));
        assert_passes(&validation, &creating(map! { title: "x", flag: false }));
        let error = check(&validation, &creating(())).unwrap_err();
        assert_eq!(error.leaves().len(), 2);
        assert_eq!(error.leaves()[0].get_message(), Some("is required"));
    }
}

mod compositions {
    use super::*;

    struct Fixed(bool, &'static str);
    impl Validation for Fixed {
        fn validate(&self, _subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
            if self.0 { Ok(()) } else { Err("some error".into()) }
        }
        fn describe(&self) -> (String, Keyword) {
            (self.1.into(), kw! {})
        }
    }
    fn passing() -> Arc<dyn Validation> {
        Fixed(true, "Passing validation").into_validation()
    }
    fn failing() -> Arc<dyn Validation> {
        Fixed(false, "Failing validation").into_validation()
    }
    fn undescribed() -> Arc<dyn Validation> {
        Fixed(true, "").into_validation()
    }

    #[test]
    fn combine_results() {
        let changeset = creating(());
        assert_passes(&any(vec![failing(), passing(), failing()]), &changeset);
        assert_passes(&any(vec![passing(), passing()]), &changeset);
        assert_passes(&all(vec![passing(), passing()]), &changeset);
        assert_passes(&negate(failing()), &changeset);
        assert_fails(
            &any(vec![failing(), failing()]),
            &changeset,
            "must pass at least one of: Failing validation, Failing validation",
        );
        assert_fails(
            &all(vec![passing(), failing()]),
            &changeset,
            "must pass all of: Passing validation, Failing validation",
        );
        assert_fails(
            &negate(passing()),
            &changeset,
            "must not pass validation: Passing validation",
        );
        for failing in [
            negate(passing()),
            any(vec![failing(), failing()]),
            all(vec![passing(), failing(), passing()]),
            all(vec![failing(), failing()]),
        ] {
            let error = check(&failing, &changeset).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
        }
        let status = |name: &str| one_of("status", vec![Atom::new(name)]);
        let changeset = creating(map! { status: atom!("valid"), title: "lowercase" });
        let lowercase = || matches("title", "^[a-z]+$");
        assert_passes(&all(vec![status("valid"), lowercase()]), &changeset);
        assert_passes(&any(vec![status("canceled"), status("valid")]), &changeset);
        assert_passes(&negate(status("canceled")), &changeset);
        assert!(check(&negate(status("valid")), &changeset).is_err());
        assert!(check(&all(vec![status("other"), lowercase()]), &changeset).is_err());
        assert!(check(&any(vec![status("canceled"), status("other")]), &changeset).is_err());
    }

    #[test]
    fn need_descriptions() {
        for validation in
            [any(vec![undescribed()]), all(vec![undescribed()]), negate(undescribed())]
        {
            let error = validation.init().unwrap_err().to_string();
            assert!(
                error.contains("must implement `describe/1` function to be used in"),
                "{error}"
            );
        }
        assert!(all(vec![compare("title", kw! { nope: 1 })]).init().is_err());
    }

    #[test]
    fn support_what_their_parts_support() {
        let everything = compare("title", kw! {});
        let changesets = attribute_equals("title", 1);
        assert_eq!(all(vec![everything.clone(), changesets]).supports(), [SubjectKind::Changeset]);
        assert_eq!(negate(everything).supports().len(), 3);
    }

    resource! {
        pub Composed, name: "ValidationsTest.Composed", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*, update: :*]
            update :all { require_atomic? false  validate all([one_of(:status, [:valid]), match(:title, "^[a-z]+$")]) }
            update :any { require_atomic? false  validate any([one_of(:status, [:valid]), match(:title, "^[a-z]+$")]) }
            update :nested {
                require_atomic? false
                validate any([
                    all([one_of(:status, [:valid]), match(:title, "^[a-z]+$")]),
                    attribute_equals(:priority, 1)
                ])
            }
            update :several { require_atomic? false  validate negate(present([:title, :priority], at_least: 1, at_most: 1)) }
        }
        attributes {
            uuid_primary_key :id
            attribute :status, :atom, public?: true
            attribute :priority, :integer, public?: true
            attribute :title, :string, public?: true
        }
    }

    #[test]
    fn work_in_updates() {
        let post = create(Composed, map! { status: atom!("invalid"), title: "UPPERCASE" });
        let run = |action: &str, status: &str, title: &str, priority: i64| {
            let params = map! { status: Atom::new(status), title: title, priority: priority };
            update_both_ways(&post, action, params.clone()).map(|result| match result {
                Ok(updated) => {
                    for (field, value) in &params {
                        assert_eq!(updated.value(field.as_atom().unwrap()), *value);
                    }
                    true
                }
                Err(error) if error.class() == ErrorClass::Invalid => false,
                Err(error) => panic!("{error}"),
            })
        };
        assert_eq!(run("all", "valid", "lower", 1), [true; 2]);
        assert_eq!(run("all", "valid", "UPPER", 1), [false; 2]);
        assert_eq!(run("all", "other", "lower", 1), [false; 2]);
        assert_eq!(run("any", "valid", "UPPER", 1), [true; 2]);
        assert_eq!(run("any", "other", "lower", 1), [true; 2]);
        assert_eq!(run("any", "other", "UPPER", 1), [false; 2]);
        assert_eq!(run("nested", "valid", "lower", 2), [true; 2]);
        assert_eq!(run("nested", "other", "UPPER", 1), [true; 2]);
        assert_eq!(run("nested", "valid", "UPPER", 2), [false; 2]);
        assert_eq!(run("several", "valid", "x", 1), [true; 2]);
    }
}

mod changing_values {
    use super::*;

    resource! {
        pub Author, name: "ValidationsTest.Author", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*, update: :*] }
        attributes { uuid_primary_key :id }
    }
    resource! {
        pub Item, name: "ValidationsTest.Item", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*, update: :*]
            create :from_one { validate changing(:order, from: 1) }
            update :order { require_atomic? false  validate changing(:order) }
            update :author {
                require_atomic? false
                validate changing(:author), message: "change is inevitable!"
            }
            update :items { validate changing(:items) }
            update :to_two { require_atomic? false  validate changing(:order, to: 2) }
            update :from_one_update { require_atomic? false  validate changing(:order, from: 1) }
            update :from_one_to_two {
                require_atomic? false
                validate changing(:order, from: 1, to: 2)
            }
            update :from_nil_to_one {
                require_atomic? false
                validate changing(:order, from: nil, to: 1)
            }
            update :touching { require_atomic? false  validate changing(:order, touching?: true) }
            update :close {
                require_atomic? false
                validate absent(:outcome) {
                    where [changing(:outcome)]
                    message "Task already closed"
                }
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :order, :integer, public?: true
            attribute :outcome, :string, public?: true
        }
        relationships {
            belongs_to :author, Author { public? true }
            belongs_to :parent, Item { public? true }
            has_many :items, Item { destination_attribute :parent_id  public? true }
        }
    }

    #[track_caller]
    fn assert_invalid(params: Map, action: &str, changes: Map, message: &str) {
        let item = create(Item, params);
        for result in update_both_ways(&item, action, changes) {
            let error = result.unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
    }
    #[track_caller]
    fn assert_valid(params: Map, action: &str, changes: Map) {
        let item = create(Item, params);
        for result in update_both_ways(&item, action, changes) {
            result.unwrap();
        }
    }
    const MESSAGE: &str = "must be changing";

    #[test]
    fn attributes() {
        let one = || map! { order: 1 };
        assert_invalid(one(), "order", map! {}, MESSAGE);
        assert_invalid(one(), "order", map! { order: 1 }, MESSAGE);
        assert_valid(one(), "order", map! { order: 2 });
        assert_valid(map! {}, "order", map! { order: 42 });
        assert_valid(one(), "touching", map! { order: 1 });
        assert_invalid(one(), "touching", map! {}, MESSAGE);
    }

    #[test]
    fn relationships() {
        let [first, second] = [create(Author, ()), create(Author, ())].map(|a| a.value("id"));
        let message = "change is inevitable!";
        let by_first = || map! { author_id: first.clone() };
        assert_invalid(by_first(), "author", map! {}, message);
        assert_invalid(by_first(), "author", by_first(), message);
        assert_valid(by_first(), "author", map! { author_id: second });

        let item = create(Item, ());
        let query = Query::new(Item::resource()).filter(map! { id: item.value("id") });
        let result = ash::bulk_update(query, "items", (), opts! { return_errors: true });
        let error = result.errors.unwrap()[0].to_string();
        let message = "can't atomically check if items relationship is changing";
        assert!(error.contains(message), "{error}");
    }

    #[test]
    fn from_and_to() {
        let one = || map! { order: 1 };
        assert_valid(one(), "to_two", map! { order: 2 });
        assert_invalid(one(), "to_two", map! { order: 3 }, MESSAGE);
        assert_valid(one(), "from_one_update", map! { order: 2 });
        assert_invalid(map! { order: 3 }, "from_one_update", map! { order: 4 }, MESSAGE);
        assert_valid(one(), "from_one_to_two", map! { order: 2 });
        assert_invalid(one(), "from_one_to_two", map! { order: 3 }, MESSAGE);
        assert_valid(map! {}, "from_nil_to_one", map! { order: 1 });
        assert_invalid(map! {}, "from_nil_to_one", map! { order: 2 }, MESSAGE);
        let changeset = Changeset::for_create(Item, "from_one", map! { order: 1 }, ());
        assert_eq!(changeset.errors[0].get_message(), Some(MESSAGE));
    }

    #[test]
    fn as_a_condition() {
        let closing = || map! { outcome: "closed" };
        assert_invalid(map! {}, "close", closing(), "Task already closed");
        assert_valid(map! {}, "close", map! { order: 1 });
    }
}

mod in_actions {
    use super::*;

    resource! {
        pub Article, name: "ValidationsTest.Article", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :destroy, create: :*, update: :*]
            update :language {
                argument :alternative, :string
                validate match(:language, r"^[a-z]{2,3}$") { always_atomic? true }
                validate match(:alternative, r"^[a-z]{2,3}$") { always_atomic? true }
            }
            update :within_limit {
                accept [:amount]
                require_atomic? true
                validate compare(:amount, less_than_or_equal_to: {:ref, :limit})
            }
            update :graphemes {
                accept [:body]
                require_atomic? true
                validate string_length(:body, max: 2, count: :graphemes)
            }
            update :codepoints {
                accept [:body]
                require_atomic? true
                validate string_length(:body, max: 2, count: :codepoints)
            }
            update :expression {
                validate expr(amount > 10) {
                    error_expr expr(error("Ash.Error.Changes.InvalidAttribute", %{
                        field: :amount, message: "is %{amount}, which is too much", vars: %{amount: amount}
                    }))
                }
            }
            update :before_action {
                require_atomic? false
                validate present(:body), before_action?: true
            }
            update :only_when_valid {
                require_atomic? false
                validate present(:body)
                validate |_subject, _context| { panic!("only runs on valid changesets") } {
                    only_when_valid? true
                }
            }
            update :requires {
                require_atomic? false
                validate required([:body, :language])
                validate confirm(:body, :language), message: "%{not} the same"
                validate attribute_equals(:amount, 5)
                validate data_one_of(:amount, [1, 5])
            }
            action :shout, :string {
                argument :text, :string
                argument :limit, :integer, default: 3
                validate string_length(:text, max: 3), message: "too long"
                validate compare(:limit, greater_than: 1)
                run |input, _context| Ok(input.get_argument("text"))
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :language, :string, public?: true
            attribute :body, :string, public?: true
            attribute :amount, :integer, public?: true
            attribute :limit, :integer, public?: true
        }
        validations {
            validate one_of(:language, ["en", "it", "ab", "english"]) { on [:create, :update] }
            validate attribute_does_not_equal(:body, "locked"), on: :destroy
        }
    }
    fn article(params: Map) -> Record {
        create(Article, params)
    }
    fn message(result: Result<Record>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn matching_is_only_possible_for_known_values() {
        let post = article(map! { language: "en" });
        let params = map! { language: "it", alternative: "it" };
        update(&post, "language", params).unwrap();
        update(&post, "language", map! { language: "it" }).unwrap();
        let changeset = Changeset::new(&post).atomic_update("language", "it");
        let changeset = Changeset::for_update(changeset, "language", map! { language: "ab" }, ());
        ash::update(changeset, ()).unwrap();

        let error = message(update(&post, "language", map! { body: "foo" }));
        assert!(error.contains("not changing"), "{error}");
        let changeset = Changeset::new(&post).atomic_update("language", expr!(language <> "new"));
        let changeset = Changeset::for_update(changeset, "language", (), ());
        let error = message(ash::update(changeset, ()));
        assert!(error.contains("can't match on an atomic expression"), "{error}");
    }

    #[test]
    fn comparing_with_another_field_atomically() {
        let post = article(map! { amount: 1, limit: 10 });
        update(&post, "within_limit", map! { amount: 5 }).unwrap();
        let error = message(update(&post, "within_limit", map! { amount: 1_000 }));
        assert!(error.contains("must be less than or equal to"), "{error}");
    }

    #[test]
    fn lengths_of_expressions() {
        let marks = "\u{301}".repeat(10);
        let with = |action: &str, value: Expr| {
            let post = article(map! { body: "a" });
            let changeset = Changeset::for_update(&post, action, (), ());
            ash::update(changeset.atomic_update("body", value), ())
        };
        let error = message(with("graphemes", expr!(body <> ^marks.clone())));
        assert!(error.contains("can't atomically run string length validation"), "{error}");
        assert_eq!(with("graphemes", "ab".into()).unwrap()["body"], Value::str("ab"));
        let error = message(with("graphemes", "abc".into()));
        assert!(error.contains("must have length of no more than 2"), "{error}");
        let error = message(update(&article(map! {}), "graphemes", map! { body: "abc" }));
        assert!(error.contains("must have length of no more than 2"), "{error}");
        let error = message(with("codepoints", expr!(body <> ^marks)));
        assert!(error.contains("must have length of at most 2"), "{error}");
        assert_eq!(with("codepoints", expr!(body <> "b")).unwrap()["body"], Value::str("ab"));
    }

    #[test]
    fn expressions() {
        let post = article(map! { amount: 1 });
        update(&post, "expression", map! { body: "x" }).unwrap();
        let post = article(map! { amount: 11 });
        let error = message(update(&post, "expression", map! { body: "x" }));
        assert!(error.contains("is 11, which is too much"), "{error}");
    }

    #[test]
    fn messages_can_use_the_options() {
        resource! {
            Adult, name: "ValidationsTest.Adult", domain: TestDomain, data_layer: Ets;
            ets { private? true }
            actions { default_accept :*  defaults [:read, create: :*, update: :*] }
            attributes {
                uuid_primary_key :id
                attribute :age, :integer, public?: true
                attribute :name, :string, public?: true
            }
            validations {
                validate compare(:age, greater_than_or_equal_to: 18),
                    message: "must be over %{greater_than_or_equal_to}"
                validate string_length(:name, min: 2), message: "needs %{min} letters"
            }
        }
        let create = |input: Map| {
            message(ash::create(Changeset::for_create(Adult, "create", input, ()), ()))
        };
        let error = create(map! { age: 17 });
        assert!(error.contains("must be over 18"), "{error}");
        let error = create(map! { name: "a" });
        assert!(error.contains("needs 2 letters"), "{error}");
        let adult = super::create(Adult, map! { age: 20 });
        for result in update_both_ways(&adult, "update", map! { age: 17 }) {
            let error = message(result);
            assert!(error.contains("must be over 18"), "{error}");
        }
    }

    #[test]
    fn before_the_action() {
        let post = article(map! {});
        let changeset = Changeset::for_update(&post, "before_action", (), ());
        assert!(changeset.valid && changeset.before_action.len() == 1);
        assert_eq!(changeset.phase, Phase::Pending);
        assert!(message(ash::update(changeset, ())).contains("must be present"));
    }

    #[test]
    fn only_when_valid() {
        let post = article(map! {});
        let changeset = Changeset::for_update(&post, "only_when_valid", (), ());
        assert_eq!(changeset.errors.len(), 1);
    }

    #[test]
    fn atomic_forms_agree_with_the_ones_in_memory() {
        let post = article(map! { amount: 5, body: "en", language: "en" });
        for result in update_both_ways(&post, "requires", map! { body: "en" }) {
            result.unwrap();
        }
        for (params, expected) in [
            (map! { amount: 7, body: "en", language: "en" }, "must equal 5"),
            (map! { amount: 5, body: "it", language: "en" }, "the same"),
            (map! { amount: 5, language: "en" }, "is required"),
        ] {
            let post = article(params);
            for result in update_both_ways(&post, "requires", map! { limit: 1 }) {
                let error = message(result);
                assert!(error.contains(expected), "{expected}: {error}");
            }
        }
    }

    #[test]
    fn global_ones_depend_on_the_type_of_the_action() {
        let changeset = Changeset::for_create(Article, "create", map! { language: "xx" }, ());
        assert!(!changeset.valid);
        let post = article(map! { body: "locked" });
        let changeset = Changeset::for_destroy(&post, "destroy", (), ());
        assert_eq!(changeset.errors[0].get_message(), Some("must not equal %{value}"));
    }

    #[test]
    fn of_generic_actions() {
        let build = |params: Map| ActionInput::for_action(Article::resource(), "shout", params, ());
        assert!(build(map! { text: "abc" }).valid);
        let input = build(map! { text: "abcd" });
        assert_eq!(input.errors[0].get_message(), Some("too long"));
        assert_eq!(input.errors[0].get_field(), Some(atom!("text")));
        assert!(!build(map! { text: "abc", limit: 1 }).valid);
    }
}

#[test]
fn negated_changes_as_an_atomic_condition() {
    resource! {
        pub Published, name: "ValidationsTest.Published", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*, update: :*] }
        attributes {
            uuid_primary_key :id
            attribute :status, :atom, public?: true
        }
        validations {
            validate negate(changing(:status)) {
                on :update
                where [data_one_of(:status, [:published])]
                message "The status of a published post cannot be changed."
            }
        }
    }
    let archive = map! { status: atom!("archived") };
    let draft = create(Published, map! { status: atom!("draft") });
    for result in update_both_ways(&draft, "update", archive.clone()) {
        assert_eq!(result.unwrap()["status"], Value::atom("archived"));
    }
    let published = create(Published, map! { status: atom!("published") });
    let [atomic, in_memory] = update_both_ways(&published, "update", archive);
    let message = "The status of a published post cannot be changed.";
    let error = atomic.unwrap_err();
    let error = error.find(ErrorKind::InvalidChanges).expect("the changes are invalid");
    assert_eq!(error.get("fields"), Some(&list![atom!("status")]));
    assert_eq!(error.get_message(), Some(message));
    let error = in_memory.unwrap_err().to_string();
    assert!(error.contains(message), "{error}");
}

#[test]
fn pre_flight_authorization_is_known() {
    let validation = pre_flight_authorization();
    let mut changeset = creating(());
    let message = "action is not being run in a pre-flight authorization context";
    assert_eq!(check(&validation, &changeset).unwrap_err().get_message(), Some(message));
    changeset.private.pre_flight_authorization = true;
    assert_passes(&validation, &changeset);
}

#[test]
fn functions() {
    let validation = validation_fn(|subject, _context| {
        if subject.get_attribute("title").is_nil() { Err("needs a title".into()) } else { Ok(()) }
    });
    assert_passes(&validation, &creating(map! { title: "x" }));
    assert_eq!(check(&validation, &creating(())).unwrap_err().get_message(), Some("needs a title"));
    let result = validation.atomic((&creating(())).into(), &Context::default()).unwrap();
    assert!(matches!(result, Atomic::NotAtomic(_)));
    assert!(validation.describe().0.contains("must pass function"));

    resource! {
        pub Checked, name: "ValidationsTest.Checked", domain: TestDomain, data_layer: Ets;
        ets { private? true }
        actions {
            defaults [:read]
            create :valid { validate |_subject, _context| Ok(()) }
            create :invalid { validate |_subject, _context| Err("validation failed".into()) }
        }
        attributes { uuid_primary_key :id }
    }
    let create = |action| ash::create(Changeset::for_create(Checked, action, (), ()), ());
    create("valid").unwrap();
    let error = create("invalid").unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(error.to_string().contains("validation failed"), "{error}");
}

#[test]
fn definitions() {
    let validation = present(vec![atom!("name"), atom!("contents")], kw! { at_least: 1 });
    assert_eq!(validation.name(), "Ash.Resource.Validation.Present");
    assert_eq!(
        validation.opts(),
        kw! { at_least: 1, attributes: list![atom!("name"), atom!("contents")] }
    );
}

mod pre_flight {
    use super::*;
    use crate::support::{see, seen};
    use ash::policy::PolicyAuthorizer;

    resource! {
        pub Guarded, name: "ValidationsTest.Guarded", domain: TestDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :create]
            update :skipped_in_pre_flight {
                require_atomic? false
                validate |_subject, _context| { see("validated"); Ok(()) } {
                    where negate(pre_flight_authorization())
                }
            }
            update :only_in_pre_flight {
                require_atomic? false
                validate |_subject, _context| { see("validated"); Ok(()) } {
                    where pre_flight_authorization()
                }
            }
        }
        policies { policy always() { authorize_if always() } }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
        }
    }

    #[test]
    fn is_told_apart_from_running_the_action() {
        let record = create(Guarded, map! { title: "hello" });
        let can = |action: &str, pre_flight: bool| {
            assert!(ash::can((&record, action), (), opts! { pre_flight: pre_flight }).unwrap());
            !seen().is_empty()
        };
        let runs = |action: &str| {
            update(&record, action, ()).unwrap();
            !seen().is_empty()
        };
        assert!(!can("skipped_in_pre_flight", true));
        assert!(can("skipped_in_pre_flight", false));
        assert!(runs("skipped_in_pre_flight"));
        assert!(can("only_in_pre_flight", true));
        assert!(!can("only_in_pre_flight", false));
        assert!(!runs("only_in_pre_flight"));
    }
}
