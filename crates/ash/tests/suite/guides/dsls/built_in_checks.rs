//! The examples of `Ash.Policy.Check.Builtins`

use super::*;
use ash::policy::PolicyAuthorizer;

/// A resource with a policy that has to pass for everything that is asked here.
macro_rules! guarded {
    ($name:ident { $($policies:tt)* } $($sections:tt)*) => {
        resource! {
            pub $name, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            actions {
                default_accept :*
                defaults [:read, :destroy, create: :*, update: :*]
                read :internal, public?: false {}
            }
            policies { $($policies)* }
            $($sections)*
        }
    };
}
resource! {
    pub Actor, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
        attribute :middle_name, :string, public?: true
    }
    relationships {
        has_many :profiles, Profile { destination_attribute :user_id  public? true }
        belongs_to :role, Role { public? true }
    }
    aggregates { count :profile_count, :profiles }
}
guarded! {
    // The actor can read and filter on their own email, and no one else can.
    Account {
        policy action_type(:read) {
            authorize_if expr(id == ^actor(:id))
            forbid_if selecting(:email)
            forbid_if filtering_on(:email)
            authorize_if always()
        }
    }
    attributes { uuid_primary_key :id  attribute :email, :string, public?: true }
}
guarded! {
    Tweet {
        policy actor_attribute_equals(:is_admin, false) {
            forbid_if filtering_on([:owner], :email)
            authorize_if always()
        }
        policy actor_attribute_equals(:is_admin, true) { authorize_if always() }
    }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :owner, Account { public? true } }
}
guarded! {
    // `accessing_from`, and what the context says
    Profile {
        policy action(:read) {
            authorize_if accessing_from(Actor, :profiles)
            authorize_if context_equals(:allow_this?, true)
        }
        policy private_action?() { authorize_if actor_present() }
        policy action_type([:create, :update, :destroy]) { authorize_if always() }
    }
    attributes { uuid_primary_key :id  attribute :bio, :string, public?: true }
    relationships { belongs_to :user, Actor { public? true } }
}
guarded! {
    Ticket {
        policy action_type([:read, :update]) {
            // Path of relationships
            authorize_if relates_to_actor_via([:account, :user])
            // When the resource relates to a field of the actor
            authorize_if relates_to_actor_via(:roles, field: :role)
        }
    }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :account, TicketAccount { public? true }
        many_to_many :roles, Role {
            through TicketRole
            source_attribute_on_join_resource :ticket_id
            destination_attribute_on_join_resource :role_id
        }
    }
}
resource! {
    pub TicketAccount, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :user, Actor }
}
resource! {
    pub Role, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
}
resource! {
    pub TicketRole, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    relationships {
        belongs_to :ticket, Ticket { primary_key? true  allow_nil? false }
        belongs_to :role, Role { primary_key? true  allow_nil? false }
    }
}
macro_rules! changing {
    ($($name:ident: $check:tt),* $(,)?) => {$(
        guarded! {
            $name { policy action_type(:update) { authorize_if changing_attributes $check } }
            attributes {
                uuid_primary_key :id
                attribute :first_name, :string, public?: true
                attribute :last_name, :string, public?: true
                attribute :middle_name, :string, public?: true
            }
        }
    )*};
}
changing! {
    // both first name and last name
    BothNames: ([:first_name, :last_name]),
    // first name to fred
    ToFred: (first_name: [to: "fred"]),
    // last name from bob
    FromBob: (last_name: [from: "bob"]),
    // `first_name` at all, `last_name` from "bob", and middle name from "tom" to "george"
    Everything: ([:first_name, last_name: [from: "bob"], middle_name: [from: "tom", to: "george"]]),
}
guarded! {
    DenyList {
        policy action_type(:read) {
            forbid_if actor_attribute_equals(:disabled, true)
            forbid_if actor_attribute_equals(:active, false)
            forbid_if matches("the actor is named fred", |actor, _state| {
                Ok(actor.field("first_name") == "fred".into())
            })
            authorize_if always()
        }
        policy action_type(:create) { authorize_if actor_attribute_equals(:missing_key, nil) }
    }
    attributes { uuid_primary_key :id }
}

fn can<T: ResourceModule>(resource: T, action: &str, actor: Map) -> bool {
    ash::can((resource, action), actor, ()).unwrap()
}
fn is_forbidden<T>(result: Result<T>) -> bool {
    result.is_err_and(|error| error.class() == ErrorClass::Forbidden)
}

#[test]
fn deny_lists() {
    assert!(can(DenyList, "read", map! {}));
    assert!(!can(DenyList, "read", map! { disabled: true }));
    assert!(!can(DenyList, "read", map! { active: false }));
    assert!(!can(DenyList, "read", map! { first_name: "fred" }));
    // It never passes when the actor does not have the key.
    assert!(!can(DenyList, "create", map! {}));
    assert!(can(DenyList, "create", map! { missing_key: Value::Nil }));
}

#[test]
fn selecting_and_filtering() {
    let [own, other] = ["own", "other"].map(|email| create(Account, map! { email: email }));
    let actor = opts! { actor: &own };
    let accounts = || Query::new(Account::resource());
    let emails = ash::read(accounts(), actor.clone()).unwrap();
    assert_eq!(emails.iter().map(|a| a["email"].clone()).collect::<Vec<_>>(), texts(["own"]));
    // Without the email, everybody can be seen.
    let ids = ash::read(accounts().select(&["id"]), actor.clone()).unwrap();
    assert_eq!(ids.len(), 2);
    let guess = accounts().select(&["id"]).filter(expr!(email == "other"));
    assert!(ash::read(guess, actor.clone()).unwrap().is_empty());
    let own_email = accounts().select(&["id"]).filter(expr!(email == "own"));
    assert_eq!(ash::read(own_email, actor).unwrap().len(), 1);
    drop(other);
}

#[test]
fn filtering_on_related_fields() {
    let read =
        |query: Query, admin: bool| ash::read(query, opts! { actor: map! { is_admin: admin } });
    let query = || Query::new(Tweet::resource()).filter(expr!(owner.email == "blah"));
    assert!(is_forbidden(read(query(), false)));
    read(query(), true).unwrap();
    read(Query::new(Tweet::resource()), false).unwrap();
}

#[test]
fn accessing_from() {
    let user = create(Actor, map! { first_name: "a" });
    create(Profile, map! { bio: "x", user_id: user["id"].clone() });
    assert!(is_forbidden(ash::read(Profile, ())));
    // Loading related data, aggregating and filtering on relationships go through the user.
    let loaded = ash::load(user.clone(), ["profiles", "profile_count"], ()).unwrap();
    assert_eq!(loaded.related_list("profiles").len(), 1);
    assert_eq!(loaded["profile_count"], 1.into());
    let query = Query::new(Actor::resource()).filter_input(map! { profiles: map! { bio: "x" } });
    assert_eq!(ash::read(query, ()).unwrap().len(), 1);
}

#[test]
fn context_equals() {
    resource! {
        Reader, domain: Guides, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id }
        relationships { has_one :profile, Profile { destination_attribute :user_id } }
    }
    let reader = create(Reader, map! {});
    create(Profile, map! { user_id: reader["id"].clone() });
    let allowed = || map! { "allow_this?": true };
    // The context is not shared with other queries.
    let shared = ash::load(reader.clone(), "profile", opts! { context: allowed() });
    assert!(is_forbidden(shared));
    let query = Query::new(Profile::resource()).set_context(allowed());
    let loaded = ash::load(reader, load![profile: (query)], ()).unwrap();
    assert!(loaded["profile"].as_record().is_some());
}

#[test]
fn private_actions() {
    assert!(can(Profile, "internal", map! {}));
    assert!(!ash::can((Profile, "internal"), Value::Nil, ()).unwrap());
}

#[test]
fn relates_to_actor_via() {
    let [user, other] = ["support", "sales"].map(|name| {
        let role = create(Role, map! { name: name });
        create(Actor, map! { role_id: role["id"].clone() })
    });
    let account = create(TicketAccount, map! { user_id: user["id"].clone() });
    let of_account = create(Ticket, map! { account_id: account["id"].clone() });
    let of_role = create(Ticket, map! {});
    let role = map! { role_id: user["role_id"].clone(), ticket_id: of_role["id"].clone() };
    create(TicketRole, role);
    let count = |actor: &Record| ash::read(Ticket, opts! { actor: actor }).unwrap().len();
    assert_eq!((count(&user), count(&other)), (2, 0));
    // The original data counts for updates.
    for ticket in [&of_account, &of_role] {
        ash::update_input(ticket, map! { account_id: Value::Nil }, opts! { actor: &user }).unwrap();
        assert!(is_forbidden(ash::update_input(ticket, map! {}, opts! { actor: &other })));
    }
}

#[test]
fn changing_attributes() {
    let can = |resource: Resource, input: Map| {
        let names = map! { first_name: "alice", last_name: "bob", middle_name: "tom" };
        let record = ash::seed::seed(resource, names, ()).unwrap();
        let changeset = Changeset::for_update(&record, "update", input, ());
        ash::can(changeset, Value::Nil, ()).unwrap()
    };
    assert!(can(BothNames.into(), map! { first_name: "x", last_name: "x" }));
    assert!(!can(BothNames.into(), map! { first_name: "x" }));
    assert!(can(ToFred.into(), map! { first_name: "fred" }));
    assert!(!can(ToFred.into(), map! { first_name: "x" }));
    assert!(can(FromBob.into(), map! { last_name: "x" }));
    assert!(!can(FromBob.into(), map! { first_name: "x" }));
    let everything =
        |middle_name: &str| map! { first_name: "x", last_name: "x", middle_name: middle_name };
    assert!(can(Everything.into(), everything("george")));
    assert!(!can(Everything.into(), everything("x")));
    assert!(!can(Everything.into(), map! { last_name: "x", middle_name: "george" }));
}
