//! Validations and preparations of read actions, with their conditions.

use crate::support::assert_error;
use ash::prelude::*;

domain! { pub ReadValidationDomain; resources { allow_unregistered? true } }
resource! {
    pub ReadValidated, domain: ReadValidationDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        read :custom {
            argument :must_be_true, :boolean
            validate |query, _| if query.get_argument("must_be_true").is_truthy() {
                Ok(())
            } else {
                Err(kw! { field: "must_be_true", message: "must be true" }.into())
            }
        }
        read :action_is { argument :unused, :string  validate action_is([:action_is]) }
        read :does_not_equal {
            argument :status, :string
            validate argument_does_not_equal(:status, "forbidden")
        }
        read :equals { argument :mode, :string  validate argument_equals(:mode, "active") }
        read :is_in {
            argument :category, :string
            validate argument_in(:category, ["news", "sports", "tech"])
        }
        read :compare {
            argument :min_value, :integer
            argument :max_value, :integer
            validate compare(:min_value, less_than: :max_value)
        }
        read :confirm {
            argument :password, :string
            argument :password_confirmation, :string
            validate confirm(:password, :password_confirmation)
        }
        read :matches {
            argument :email, :string
            validate match(:email, r"^[^\s]+@[^\s]+\.[^\s]+$")
        }
        read :negate {
            argument :name, :string
            validate negate(argument_equals(:name, "banned"))
        }
        read :one_of {
            argument :priority, :string
            validate one_of(:priority, ["low", "medium", "high"])
        }
        read :present { argument :required_field, :string  validate present([:required_field]) }
        read :string_length {
            argument :username, :string
            validate string_length(:username, min: 3, max: 20)
        }
        read :byte_size { argument :username, :string  validate byte_size(:username, min: 3, max: 4) }
        read :prepared_where {
            argument :should_prepare, :boolean, default: false
            prepare set_context(%{prepared: true}) { where argument_equals(:should_prepare, true) }
        }
        read :validated_where {
            argument :validate_email, :boolean, default: false
            argument :email, :string
            validate match(:email, "@") { where argument_equals(:validate_email, true) }
        }
        read :prepared_when_valid {
            argument :required_arg, :string
            validate present([:required_arg])
            prepare set_context(%{prepared: true}) { only_when_valid? true }
        }
        read :validated_when_valid {
            argument :value, :integer
            validate compare(:value, greater_than: 0)
            validate |_, _| Err(kw! { message: "ran while the query was valid" }.into()) {
                only_when_valid? true
            }
        }
        read :without_global { skip_global_validations? true }
    }
    validations {
        validate argument_does_not_equal(:unused, "globally forbidden") { on [:read] }
    }
    attributes { uuid_primary_key :id }
}

fn query(action: &str, args: Map) -> Query {
    ReadValidated::query().for_read(action, args, ())
}
#[track_caller]
fn assert_invalid(action: &str, args: Map, message: &str) {
    let error = assert_error(ash::read(query(action, args), ()), message);
    assert_eq!(error.class(), ErrorClass::Invalid);
}

#[test]
fn arguments_are_validated() {
    let long = "this_username_is_way_too_long_to_be_valid";
    let valid = [
        ("custom", map! { must_be_true: true }),
        ("action_is", map! { unused: "test" }),
        ("does_not_equal", map! { status: "active" }),
        ("equals", map! { mode: "active" }),
        ("is_in", map! { category: "news" }),
        ("compare", map! { min_value: 5, max_value: 10 }),
        ("confirm", map! { password: "secret", password_confirmation: "secret" }),
        ("matches", map! { email: "test@example.com" }),
        ("negate", map! { name: "allowed" }),
        ("one_of", map! { priority: "high" }),
        ("present", map! { required_field: "value" }),
        ("string_length", map! { username: "john" }),
        ("byte_size", map! { username: "🔥" }),
    ];
    for (action, args) in valid {
        assert_eq!(ash::read(query(action, args), ()).unwrap().len(), 0, "{action}");
    }
    let invalid = [
        ("custom", map! { must_be_true: false }, "must be true"),
        ("does_not_equal", map! { status: "forbidden" }, "must not equal"),
        ("equals", map! { mode: "inactive" }, "must equal"),
        ("is_in", map! { category: "invalid" }, "must be in"),
        ("compare", map! { min_value: 15, max_value: 10 }, "must be less than"),
        (
            "confirm",
            map! { password: "secret", password_confirmation: "different" },
            "confirmation did not match",
        ),
        ("matches", map! { email: "invalid-email" }, "must match"),
        ("negate", map! { name: "banned" }, "must not pass validation"),
        ("one_of", map! { priority: "urgent" }, "expected one of"),
        ("present", map! {}, "must be present"),
        ("string_length", map! { username: "ab" }, "must have length of between"),
        ("string_length", map! { username: long }, "must have length of between"),
        ("byte_size", map! { username: "no" }, "must have byte size of between"),
        ("byte_size", map! { username: "🔥a" }, "must have byte size of between"),
    ];
    for (action, args, message) in invalid {
        assert_invalid(action, args, message);
    }
}

#[test]
fn conditions() {
    let prepared = |query: Query| query.context.get_atom("prepared").is_some();
    assert!(prepared(query("prepared_where", map! { should_prepare: true })));
    assert!(!prepared(query("prepared_where", map! { should_prepare: false })));
    let args = |validate: bool| map! { validate_email: validate, email: "invalid" };
    assert_invalid("validated_where", args(true), "must match");
    ash::read(query("validated_where", args(false)), ()).unwrap();
    let valid = map! { validate_email: true, email: "test@example.com" };
    ash::read(query("validated_where", valid), ()).unwrap();
}

#[test]
fn only_when_valid() {
    let prepared = |query: Query| query.context.get_atom("prepared").is_some();
    assert!(prepared(query("prepared_when_valid", map! { required_arg: "provided" })));
    assert!(!prepared(query("prepared_when_valid", map! {})));
    assert_invalid("validated_when_valid", map! { value: 5 }, "ran while the query was valid");
    let error = ash::read(query("validated_when_valid", map! { value: 0 }), ());
    let error = assert_error(error, "must be greater than");
    assert_eq!(error.errors().len(), 1);
}

#[test]
fn validations_of_the_resource() {
    assert_invalid("action_is", map! { unused: "globally forbidden" }, "must not equal");
    ash::read(query("without_global", map! {}), ()).unwrap();
}
