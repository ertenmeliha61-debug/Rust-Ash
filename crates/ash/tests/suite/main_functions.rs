//! The functions that run actions: changesets that are built already or not yet, with input and options.

use crate::support::assert_error;
use ash::prelude::*;

domain! {
    pub MainDomain;
    resources { allow_unregistered? true }
}
resource! {
    pub MainUser, domain: MainDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :state, :atom {
            public? true
            default :sleeping
            constraints [one_of: [:sleeping, :awake]]
        }
    }
    actions {
        default_accept [:name, :state]
        defaults [:read, :create, :update]
        create :create_awake {
            accept [:name]
            argument :name, :string
            change set_attribute(:name, ^arg(:name))
            change set_attribute(:state, :awake)
        }
        update :update_state {
            accept [:state]
            argument :state, :atom
            change set_attribute(:state, ^arg(:state))
        }
        action :action { run |_input, _context| Ok(()) }
    }
    calculations { calculate :awaken?, :boolean, expr(^context(:awake?)), public?: true }
}

fn alice() -> Map {
    map! { name: "Alice" }
}
fn bob() -> Map {
    map! { name: "Bob" }
}
/// The name and the state.
fn fields(user: Result<Record>) -> (Value, Value) {
    let user = user.unwrap();
    (user.value("name"), user.value("state"))
}
const REFUSED: &str = "params should not be provided";

#[test]
fn creates() {
    let new = || Changeset::new(MainUser::resource());
    let (sleeping, awake) = (Value::atom("sleeping"), Value::atom("awake"));
    let nobody = (Value::Nil, sleeping.clone());
    assert_eq!(fields(ash::create(new(), ())), nobody);
    assert_eq!(fields(ash::create_input(MainUser, (), ())), nobody);
    assert_eq!(fields(ash::create(new(), opts! { action: "create" })), nobody);
    assert_eq!(fields(ash::create_input(MainUser, (), opts! { action: "create" })), nobody);

    let named = ("Alice".into(), sleeping);
    assert_eq!(fields(ash::create(new(), opts! { params: alice() })), named);
    assert_eq!(fields(ash::create(new(), opts! { params: alice(), action: "create" })), named);
    assert_eq!(fields(ash::create_input(MainUser, alice(), ())), named);
    assert_eq!(fields(ash::create_input(MainUser, alice(), opts! { action: "create" })), named);
    let opts = || opts! { action: "create_awake" };
    let named = ("Alice".into(), awake);
    assert_eq!(fields(ash::create(new(), opts().params(alice()))), named);
    assert_eq!(fields(ash::create_input(MainUser, alice(), opts())), named);

    let finished = Changeset::for_create(new(), "create", (), ());
    assert_error(ash::create(finished, opts! { params: alice() }), REFUSED);
}

#[test]
fn updates() {
    let user = ash::create_input(MainUser, alice(), ()).unwrap();
    let new = || Changeset::new(&user);
    let name = |result: Result<Record>| fields(result).0;
    assert_eq!(name(ash::update(new(), ())), "Alice".into());
    assert_eq!(name(ash::update(&user, ())), "Alice".into());
    assert_eq!(name(ash::update_input(&user, (), ())), "Alice".into());
    assert_eq!(name(ash::update(new(), opts! { action: "update" })), "Alice".into());
    assert_eq!(name(ash::update(&user, opts! { action: "update" })), "Alice".into());

    assert_eq!(name(ash::update(new(), opts! { params: bob() })), "Bob".into());
    assert_eq!(name(ash::update_input(&user, bob(), ())), "Bob".into());
    assert_eq!(name(ash::update_input(&user, bob(), opts! { action: "update" })), "Bob".into());
    let awake = || map! { state: Value::atom("awake") };
    let opts = || opts! { action: "update_state" };
    let expected = Value::atom("awake");
    assert_eq!(fields(ash::update(new(), opts().params(awake()))).1, expected);
    assert_eq!(fields(ash::update_input(&user, awake(), opts())).1, expected);

    let finished = Changeset::for_update(&user, "update", (), ());
    assert_error(ash::update(finished, opts! { params: bob() }), REFUSED);
}

#[test]
fn contexts_are_options() {
    let user = ash::create_input(MainUser, alice(), ()).unwrap();
    let shared = map! { shared: map! { "awake?": true } };
    let context = Context { source_context: shared, ..Context::default() };
    let awake = |opts: Opts| ash::calculate(&user, "awaken?", opts).unwrap();
    assert_eq!(awake(Opts::from_scope(context)), true.into());
    assert_eq!(awake(Opts { authorize: None, ..Opts::new() }), awake(Opts::new()));

    let input = ActionInput::for_action(MainUser, "action", (), ());
    let result = ash::run_action(input, Opts::from_scope(Context::default()));
    assert_eq!(result.unwrap(), Value::Nil);
}

#[test]
fn getting_a_record() {
    let user = ash::create_input(MainUser, alice(), ()).unwrap();
    let opts = opts! { action: "this_action_does_not_exist" };
    let error = assert_error(ash::get(MainUser, &user["id"], opts), "No such action");
    assert_eq!(error.class(), ErrorClass::Invalid);

    assert_eq!(ash::get(MainUser, &user["id"], ()).unwrap()["name"], "Alice".into());
    let missing = "dcbbe7f0-0d77-4c38-923b-ab66a42cc817";
    assert_eq!(ash::get_optional(MainUser, missing, ()).unwrap(), None);
    let error = ash::get(MainUser, missing, ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
}
