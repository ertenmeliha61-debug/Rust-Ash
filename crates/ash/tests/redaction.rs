//! Values of sensitive attributes and arguments in errors, with
//! `redact_sensitive_values_in_errors`. A test binary of its own, because the setting is global.

use ash::prelude::*;
use std::sync::Once;

domain! {
    pub RedactionDomain, validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}
resource! {
    pub Vault, domain: RedactionDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :confirm {
            argument :confirm_secret, :string, allow_nil?: false, sensitive?: true
            validate confirm(:secret, :confirm_secret)
        }
        create :one_of { validate one_of(:secret, ["allowed1", "allowed2"]) }
        create :argument_equals {
            argument :code, :string, allow_nil?: false, sensitive?: true
            validate argument_equals(:code, "correct")
        }
        create :argument_does_not_equal {
            argument :code, :string, allow_nil?: false, sensitive?: true
            validate argument_does_not_equal(:code, "forbidden")
        }
        create :argument_in {
            argument :code, :string, allow_nil?: false, sensitive?: true
            validate argument_in(:code, ["a", "b", "c"])
        }
        create :compare { validate compare(:secret_number, greater_than: 10) }
        create :string_length { validate string_length(:secret, min: 5) }
        create :of_public_values { validate one_of(:label, ["a"]) }
        update :one_of_atomic { validate one_of(:secret, ["allowed1", "allowed2"]) }
    }
    attributes {
        uuid_primary_key :id
        attribute :secret, :string, public?: true, sensitive?: true
        attribute :secret_number, :integer, public?: true, sensitive?: true
        attribute :label, :string, public?: true
    }
}
resource! {
    pub Unmarked, domain: RedactionDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :confirm {
            argument :confirm_secret, :string, allow_nil?: false
            validate confirm(:secret, :confirm_secret)
        }
    }
    attributes { uuid_primary_key :id  attribute :secret, :string, public?: true }
}

fn configure() {
    static CONFIGURE: Once = Once::new();
    CONFIGURE.call_once(|| {
        ash::config::update(|config| config.redact_sensitive_values_in_errors = true)
    });
}

#[test]
fn sensitive_values_are_left_out_of_the_errors_of_validations() {
    configure();
    let cases = [
        ("confirm", map! { secret: "foo", confirm_secret: "bar" }),
        ("one_of", map! { secret: "invalid" }),
        ("argument_equals", map! { code: "wrong" }),
        ("argument_does_not_equal", map! { code: "forbidden" }),
        ("argument_in", map! { code: "z" }),
        ("compare", map! { secret_number: 5 }),
        ("string_length", map! { secret: "ab" }),
    ];
    for (action, input) in cases {
        let changeset = Changeset::for_create(Vault, action, input, ());
        let [error] = &changeset.errors[..] else { panic!("{action}: {:?}", changeset.errors) };
        assert_eq!(error.get("value"), Some(&"**redacted**".into()), "{action}: {error}");
    }
    let changeset = Changeset::for_create(Vault, "of_public_values", map! { label: "blart" }, ());
    assert_eq!(changeset.errors[0].get("value"), Some(&"blart".into()));
}

#[test]
fn sensitive_values_are_left_out_of_atomic_errors() {
    configure();
    let vault = ash::create_input(Vault, map! { secret: "bad_value" }, ()).unwrap();
    let opts = || opts! { return_errors: true };
    let result = ash::bulk_update(vec![vault], "one_of_atomic", (), opts());
    let errors = result.errors.unwrap();
    assert_eq!(errors[0].errors()[0].get("value"), Some(&"**redacted**".into()), "{errors:?}");

    // The stored value is not part of the error, whether the attribute is sensitive or not.
    let record = ash::create_input(Unmarked, map! { secret: "TOP-SECRET-VALUE" }, ()).unwrap();
    let guess = || map! { confirm_secret: "wrong-guess" };
    let bulk = ash::bulk_update(vec![record.clone()], "confirm", guess(), opts());
    let query = ash::bulk_update(Query::new(Unmarked), "confirm", guess(), opts());
    let single = ash::update(Changeset::for_update(&record, "confirm", guess(), ()), ());
    for error in
        [bulk.errors.unwrap().remove(0), query.errors.unwrap().remove(0), single.unwrap_err()]
    {
        let text = format!("{error} {error:?}");
        assert!(text.contains("confirmation did not match value"), "{text}");
        assert!(!text.contains("TOP-SECRET-VALUE"), "{text}");
    }
}
