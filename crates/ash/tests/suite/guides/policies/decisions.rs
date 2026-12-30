//! Policies, bypasses, groups and access types.

use super::*;

/// A policy on its own resource, on which everything else is allowed.
macro_rules! resource_with_policies {
    ($name:ident { $($policies:tt)* }) => {
        resource! {
            pub $name, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                uuid_primary_key :id
                attribute :title, :string, public?: true
                attribute :public, :boolean, default: false, public?: true
            }
            relationships { belongs_to :owner, User { public? true } }
            actions {
                default_accept :*
                defaults [:read, :destroy, create: :*, update: :*]
                read :read_hidden {}
            }
            policies { $($policies)* }
        }
    };
}

resource_with_policies! {
    Simplest { policy always() { authorize_if always() } }
}
resource_with_policies! {
    ConditionInside {
        policy {
            condition always()
            authorize_if always()
        }
        policy {
            condition [action_type(:read), actor_absent()]
            forbid_if always()
        }
    }
}
resource_with_policies! {
    FourTypes {
        policy action(:read) { authorize_if actor_attribute_equals(:flag, true) }
        policy action(:create) { authorize_unless actor_attribute_equals(:flag, true) }
        policy action(:update) {
            forbid_if actor_attribute_equals(:flag, true)
            authorize_if always()
        }
        policy action(:destroy) {
            forbid_unless actor_attribute_equals(:flag, true)
            authorize_if always()
        }
    }
}

/// A check that is true when the actor has the flag.
macro_rules! flags {
    ($($name:ident: $flag:literal),*) => {$(
        struct $name;
        impl SimpleCheck for $name {
            fn describe(&self) -> String {
                concat!("actor is ", $flag).into()
            }
            fn matches(&self, actor: &Value, _: &PolicyState) -> Result<bool> {
                Ok(actor.field($flag).is_truthy())
            }
        }
    )*};
}
flags! {
    IsSuperUser: "super_user",
    Deactivated: "deactivated",
    IsAdminUser: "admin",
    RegularUserCanCreate: "can_create",
    RegularUserAuthorized: "authorized"
}
resource_with_policies! {
    Ordered {
        policy action_type(:create) {
            authorize_if IsSuperUser
            forbid_if Deactivated
            authorize_if IsAdminUser
            forbid_if RegularUserCanCreate
            authorize_if RegularUserAuthorized
        }
    }
}
resource_with_policies! {
    Realistic {
        bypass actor_attribute_equals(:super_user, true) { authorize_if always() }
        policy action_type(:read) {
            // Unless the actor is an active user, forbid
            forbid_unless actor_attribute_equals(:active, true)
            // If the record is marked as public, authorize
            authorize_if expr(public == true)
            // If the actor is related to the data via its `owner` relationship, authorize
            authorize_if relates_to_actor_via(:owner)
        }
    }
}
resource_with_policies! {
    Grouped {
        policy_group actor_attribute_equals(:role, :owner) {
            policy action_type(:read) { authorize_if expr(owner_id == ^actor(:id)) }
            policy action_type([:update, :destroy]) { authorize_if expr(owner_id == ^actor(:id)) }
            policy action_type(:create) { authorize_if relating_to_actor(:owner) }
        }
    }
}
resource_with_policies! {
    Nested {
        policy_group action_type(:read) {
            policy_group actor_present() {
                policy actor_attribute_equals(:role, :owner) { authorize_if never() }
            }
        }
        policy always() { authorize_if always() }
    }
}
resource_with_policies! {
    Filtered {
        policy action(:read_hidden) { authorize_if expr(^actor(:is_admin) == true) }
    }
}
resource_with_policies! {
    Strict {
        policy action(:read_hidden) {
            access_type :strict
            authorize_if actor_attribute_equals(:is_admin, true)
        }
    }
}

#[test]
fn simplest() {
    ash::create_input(Simplest, map! { title: "a" }, ()).unwrap();
    assert_eq!(visible(Simplest, "title", Value::Nil), texts(["a"]));
}

#[test]
fn condition_inside() {
    ash::create_input(ConditionInside, map! { title: "a" }, ()).unwrap();
    // All policies that apply must pass.
    assert_forbidden(ash::read(ConditionInside, ()));
    assert_eq!(visible(ConditionInside, "title", map! { id: 1 }), texts(["a"]));
}

#[test]
fn types_of_checks() {
    let record = create(FourTypes, map! {});
    for (action, allowed_with_flag) in
        [("read", true), ("create", false), ("update", false), ("destroy", true)]
    {
        for flag in [true, false] {
            let actor = map! { flag: flag };
            let allowed = ash::can((&record, action), actor, ()).unwrap();
            assert_eq!(allowed, flag == allowed_with_flag, "{action} with {flag}");
        }
    }
}

#[test]
fn the_first_check_that_decides_wins() {
    let can = |actor: Map| ash::can((Ordered, "create"), actor, ()).unwrap();
    assert!(can(map! { super_user: true, deactivated: true }));
    assert!(!can(map! { deactivated: true, admin: true }));
    assert!(can(map! { admin: true, can_create: true }));
    assert!(!can(map! { can_create: true, authorized: true }));
    assert!(can(map! { authorized: true }));
    // Nothing decides, which is treated as forbidden.
    assert!(!can(map! {}));
}

#[test]
fn a_realistic_policy() {
    let owner = user(map! { name: "owner" });
    create(Realistic, map! { title: "public", public: true });
    create(Realistic, map! { title: "own", owner_id: owner["id"].clone() });
    create(Realistic, map! { title: "other" });
    let titles = |actor: &Record| visible(Realistic, "title", actor);
    assert_eq!(titles(&owner), texts(["own", "public"]));
    assert_eq!(titles(&user(map! {})), texts(["public"]));
    assert_forbidden(ash::read(Realistic, opts! { actor: user(map! { active: false }) }));
    // The bypass makes the policies after it irrelevant.
    let super_user = user(map! { super_user: true, active: false });
    assert_eq!(titles(&super_user), texts(["other", "own", "public"]));
    ash::create_input(Realistic, map! {}, opts! { actor: super_user }).unwrap();
    assert_forbidden(ash::create_input(Realistic, map! {}, opts! { actor: owner }));
}

#[test]
fn reads_are_filtered() {
    let (owner, other) = (user(map! {}), user(map! {}));
    let post = create(Realistic, map! { owner_id: owner["id"].clone() });
    let id = &post["id"];
    let get = |opts: Opts| ash::get(Realistic, id.clone(), opts);
    get(opts! { actor: &owner }).unwrap();
    assert_not_found(get(opts! { actor: &other }));
    let with_error = |actor| opts! { actor: actor, authorize_with: AuthorizeWith::Error };
    assert_forbidden(get(with_error(&other)));
    get(with_error(&owner)).unwrap();
    // The same for many records
    assert!(visible(Realistic, "id", &other).is_empty());
    assert_forbidden(ash::read(Realistic, with_error(&other)));
}

#[test]
fn groups() {
    let owner = user(map! { role: atom!("owner") });
    let opts = || opts! { actor: &owner };
    let input = |owner: &Record| map! { owner_id: owner["id"].clone() };
    let own = ash::create_input(Grouped, input(&owner), opts()).unwrap();
    let other_user = user(map! {});
    assert_forbidden(ash::create_input(Grouped, input(&other_user), opts()));
    let other = create(Grouped, input(&other_user));
    assert_eq!(visible(Grouped, "id", &owner), [own["id"].clone()]);
    ash::update_input(&own, map! { title: "x" }, opts()).unwrap();
    assert_forbidden(ash::update_input(&other, map! { title: "x" }, opts()));
    ash::destroy(&own, opts()).unwrap();
    assert_forbidden(ash::destroy(&other, opts()));
    // Without the role no policy applies.
    assert_forbidden(ash::read(Grouped, opts! { actor: other_user }));
}

#[test]
fn nested_groups() {
    let forbidden = |action: &str, actor: Value| !ash::can((Nested, action), actor, ()).unwrap();
    let owner = || Value::from(map! { role: atom!("owner") });
    assert!(forbidden("read", owner()));
    // Every condition has to be true.
    assert!(!forbidden("create", owner()));
    assert!(!forbidden("read", Value::Nil));
    assert!(!forbidden("read", map! { role: atom!("guest") }.into()));
}

#[test]
fn groups_have_no_bypasses() {
    let entry =
        PolicyEntry::from(Policy::bypass(vec![]).authorize_if(ash::policy::checks::always()));
    let group =
        PolicyGroup { condition: vec![ash::policy::checks::always()], entries: vec![entry] };
    let error = ash::resource::ResourceDsl::new("guides.BypassInGroup")
        .add(ash::resource::Attribute::uuid_primary_key("id"))
        .add(group)
        .build()
        .unwrap_err();
    assert!(error.to_string().contains("Policy groups cannot contain bypass policies"), "{error}");
}

#[test]
fn access_types() {
    create(Filtered, map! { title: "hidden" });
    create(Strict, map! { title: "hidden" });
    let read = |resource: Resource, admin: bool| {
        let query = Query::new(resource).for_read("read_hidden", (), ());
        ash::read(query, opts! { actor: map! { is_admin: admin } })
    };
    // Upstream's default forbids a read right away when it is known that nothing can be read. See
    // `tests/policy_config.rs` for the other one, which returns an empty list.
    assert_forbidden(read(Filtered::resource(), false));
    assert_forbidden(read(Strict::resource(), false));
    assert_eq!(read(Filtered::resource(), true).unwrap().len(), 1);
    assert_eq!(read(Strict::resource(), true).unwrap().len(), 1);
}
