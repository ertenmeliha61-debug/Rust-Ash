//! `documentation/dsls/DSL-Ash.Policy.Authorizer.md`

use super::*;
use ash::policy::*;

/// Checks of the application, written as functions.
fn not_logged_in() -> CheckRef {
    checks::actor_absent()
}
fn user_is_denylisted() -> CheckRef {
    checks::matches("the user is on a list", |actor, _| Ok(actor.field("listed").is_truthy()))
}
fn user_is_in_denylisted_group() -> CheckRef {
    checks::actor_attribute_equals("group", "spammers")
}

macro_rules! resource_with {
    ($name:ident { $($sections:tt)* }) => {
        resource! {
            pub $name, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            actions { default_accept :*  defaults [:read, create: :*] }
            attributes {
                uuid_primary_key :id
                attribute :admin_only_field, :string, public?: true
                attribute :sensitive, :string, public?: true
                attribute :fields, :string, public?: true
                attribute :name, :string, public?: true
            }
            $($sections)*
        }
    };
}
resource_with! {
    DenyList {
        policies {
            policy action_type(:read) {
                forbid_if not_logged_in()
                forbid_if user_is_denylisted()
                forbid_if user_is_in_denylisted_group(), name: "not in a bad group"
                authorize_if always()
            }
        }
    }
}
resource_with! {
    Grouped {
        policies {
            policy_group action_type(:read) {
                policy actor_absent() { forbid_if always() }
                policy actor_present() { authorize_if user_is_in_denylisted_group() }
            }
        }
    }
}
resource_with! {
    Ungrouped {
        policies {
            policy [action_type(:read), actor_absent()] { forbid_if always() }
            policy [action_type(:read), actor_present()] {
                authorize_if user_is_in_denylisted_group()
            }
        }
    }
}
resource_with! {
    Fields {
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy_bypass [:sensitive, :fields], actor_attribute_equals(:boss, true) {
                description "The boss sees everything"
                authorize_if always()
            }
            field_policy :admin_only_field { authorize_if actor_attribute_equals(:admin, true) }
            field_policy [:sensitive, :fields] {
                authorize_if actor_attribute_equals(:admin, true)
            }
            field_policy :* { authorize_if always() }
        }
    }
}

#[test]
fn deny_lists() {
    let can = |actor: Value| ash::can((DenyList, "read"), actor, ()).unwrap();
    assert!(can(map! { group: "users" }.into()));
    assert!(!can(Value::Nil));
    assert!(!can(map! { listed: true }.into()));
    assert!(!can(map! { group: "spammers" }.into()));
}

#[test]
fn names_of_checks_explain_the_result() {
    let error = ash::read(DenyList, opts! { actor: map! { group: "spammers" } }).unwrap_err();
    let text = report::report(&error);
    assert!(text.contains("forbid if: not in a bad group | ✓ | ⛔"), "{text}");
    assert!(text.contains("forbid if: the user is on a list | ✘ | ⬇"), "{text}");
}

#[test]
fn groups_are_only_syntax() {
    let policies = |resource: Resource| info::policies(None, resource);
    assert_eq!(policies(Grouped::resource()), policies(Ungrouped::resource()));
    for actor in [Value::Nil, map! {}.into(), map! { group: "spammers" }.into()] {
        let can = |resource: Resource| ash::can((resource, "read"), actor.clone(), ()).unwrap();
        assert_eq!(can(Grouped::resource()), can(Ungrouped::resource()), "{actor:?}");
    }
}

#[test]
fn field_policies() {
    let sees = |actor: Map| {
        let fields = ["admin_only_field", "sensitive", "fields", "name"];
        let visible = ash::visible_fields(Fields, actor, &fields, ()).unwrap();
        visible
            .into_iter()
            .filter(|(_, visible)| *visible)
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    assert_eq!(sees(map! {}), ["name"]);
    assert_eq!(sees(map! { admin: true }), ["admin_only_field", "sensitive", "fields", "name"]);
    assert_eq!(sees(map! { boss: true }), ["sensitive", "fields", "name"]);
}

#[test]
fn field_policies_have_to_cover_every_field() {
    use ash::resource::Attribute;
    let public = |name: &str| Attribute { public: true, ..Attribute::new(name, "string") };
    let error = ash::resource::ResourceDsl::new("guides.Uncovered")
        .tap(|dsl| dsl.authorizers = vec![&PolicyAuthorizer])
        .add(ash::resource::Attribute::uuid_primary_key("id"))
        .add(public("a"))
        .add(public("b"))
        .add(Action::read("read").tap(|read| read.primary = true))
        .add(FieldPolicy::new("a", vec![]).authorize_if(checks::always()))
        .build();
    let problems = match error {
        Ok(resource) => format!("{:?}", resource.verify()),
        Err(error) => error.to_string(),
    };
    assert!(problems.contains(":b") || problems.contains("`b`"), "{problems}");
}
