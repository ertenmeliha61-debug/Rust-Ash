//! Tests of the functions that code interfaces generate.

use ash::Scope;
use ash::code_interface::{self, InterfaceConfig, InterfaceResult, Reference};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::{ActionType, Interface};
use ash::{BulkResult, BulkStatus};
use std::cell::RefCell;

struct Recorder;
thread_local! {
    static RECEIVED: RefCell<Vec<Notification>> = const { RefCell::new(vec![]) };
}
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        RECEIVED.with_borrow_mut(|all| all.push(notification.clone()));
    }
}

resource! {
    NonStreamable, domain: InterfaceDomain, data_layer: Ets, notifiers: [Recorder];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [create: [:name]]
        update :update {
            primary? true
            require_atomic? false
            accept [:name]
            change |changeset, _context| changeset
        }
        read :read { primary? true }
    }
    code_interface { define :update }
}

thread_local! {
    /// How often default options were computed.
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
fn fetch(value: Value, name: &str) -> Result<Value> {
    value.get_field(name).cloned().ok_or_else(|| AshError::unknown("the key is missing"))
}
resource! {
    User, domain: InterfaceDomain, data_layer: Ets, notifiers: [Recorder];
    ets { private? true }
    code_interface {
        define :get_user, action: :read, get_by: :id
        define :get_user_safely, action: :read, get_by: :id, not_found_error?: false
        define :get_user_by_first_name, action: :read, get_by: :first_name
        define :update_user_by_id, action: :update, get_by: :id, get?: true
        define :destroy_user_by_id, action: :destroy, get_by: :id
        define :read_users, action: :read
        define :get_by_id, action: :by_id, get?: true, args: [:id]
        define :update_by_id, action: :update_by_id_without_filter, get?: true, args: [:id]
        define :destroy_by_id, action: :destroy_by_id_without_filter, get?: true, args: [:id]
        define :create, args: [{:optional, :first_name}]
        define :insert, action: :create
        define :hello, args: [:name]
        define :user_exists?, args: [:first_name]
        define :update_by_id_map {
            action :update_by_id_without_filter
            get? true
            args [:map]
            custom_input :map, :map { transform { to :id  using |map| fetch(map, "id") } }
        }
        define :hello_excluded { action :hello  exclude_inputs [:name] }
        define :rename_keeping_first_name, action: :update, exclude_inputs: [:first_name]
        define :hello_to_user {
            action :hello
            args [:user]
            custom_input :user, :map {
                allow_nil? false
                transform { to :name  using |user| fetch(user, "name") }
            }
        }
        define :hello_actor_with_default {
            action :hello_actor
            default_options || opts! { actor: map! { name: "William Shatner" } }
        }
        define :hello_actor_with_function_default {
            action :hello_actor
            default_options || {
                CALLS.set(CALLS.get() + 1);
                opts! { actor: map! { name: format!("Dynamic Actor {}", CALLS.get()) } }
            }
        }
        define :get_user_with_invalid_load {
            action :read
            get_by :id
            default_options || opts! { load: LoadStatement::from("invalid") }
        }
        define :read_first_names {
            action :read
            default_options || opts! {
                page: ash::page::PageOpts::new().limit(1), load: LoadStatement::from("full_name")
            }
        }
        define :hello_actor
        define :create_with_map, args: [:map]
        define :update_with_map, args: [:map]
        define :update, action: :update
        define :destroy, action: :destroy
        define :create_with_private
        define :update_with_private
        define :atomic_update_with_private
        define :assign_with_private
        define :destroy_with_private
        define :hard_destroy_with_private

        define_calculation :full_name, args: [:first_name, :last_name]
        define_calculation :full_name_excluded {
            calculation :full_name
            args [:separator]
            exclude_inputs [:separator]
        }
        define_calculation :full_name_opt {
            calculation :full_name
            args [:first_name, :last_name, {:optional, :separator}]
        }
        define_calculation :full_name_record, calculation: :full_name, args: [:_record]
        define_calculation :full_name_functional_record {
            calculation :full_name_functional
            args [:_record]
        }
    }
    actions {
        default_accept :*
        read :read { primary? true  pagination keyset?: true, required?: false }
        create :create
        create :create_with_map { argument :map, :map, allow_nil?: false }
        update :update
        update :update_with_map { argument :map, :map, allow_nil?: false }
        destroy :destroy
        read :by_id {
            argument :id, :uuid, allow_nil?: false
            filter expr(id == ^arg(:id))
        }
        read :only {
            get? true
            argument :first_name, :string
            filter expr(first_name == ^arg(:first_name))
        }
        update :update_by_id_without_filter { argument :id, :string, allow_nil?: false }
        destroy :destroy_by_id_without_filter { argument :id, :string, allow_nil?: false }
        action :hello, :string {
            argument :name, :string, allow_nil?: false
            run |input, _context| Ok(format!("Hello {}", input.get_argument("name")))
        }
        action :user_exists?, :boolean {
            argument :first_name, :string, allow_nil?: false
            run |input, _context| {
                let name = input.get_argument("first_name");
                ash::exists(Query::new(User).filter(expr!(first_name == ^name)), ())
            }
        }
        action :hello_actor, :string {
            run |_input, context| Ok(format!("Hello, {}.", context.actor().field("name")))
        }
        create :create_with_private {
            argument :private_tag, :string, allow_nil?: false, public?: false
            accept [:first_name, :last_name]
            change |changeset, _context| {
                let tag = changeset.get_argument("private_tag");
                changeset.change_attribute("last_name", format!("{tag}_tagged"))
            }
        }
        update :update_with_private {
            require_atomic? false
            argument :private_flag, :string, allow_nil?: false, public?: false
            accept [:first_name, :last_name]
            change atomic_update(:last_name, expr(^arg(:private_flag) <> "_flagged"))
        }
        update :atomic_update_with_private {
            argument :private_flag, :string, allow_nil?: false, public?: false
            accept [:first_name, :last_name]
            change atomic_update(:last_name, expr(^arg(:private_flag) <> "_flagged"))
        }
        update :assign_with_private {
            argument :trigger_side_effect?, :boolean {
                allow_nil? false
                public? false
                default true
            }
            accept [:first_name]
            change set_attribute(:last_name, "side_effect") {
                where argument_equals(:trigger_side_effect?, true)
            }
        }
        destroy :hard_destroy_with_private {
            argument :private_reason, :string, allow_nil?: false, public?: false
            accept []
        }
        destroy :destroy_with_private {
            require_atomic? false
            soft? true
            argument :private_reason, :string, allow_nil?: false, public?: false
            accept []
            change |changeset, _context| {
                let reason = changeset.get_argument("private_reason");
                changeset.change_attribute("last_name", format!("destroyed_by_{reason}"))
            }
        }
    }
    calculations {
        calculate :full_name, :string, expr(first_name <> ^arg(:separator) <> last_name) {
            public? true
            argument :separator, :string {
                default " "
                allow_nil? false
                constraints [allow_empty?: true, trim?: false]
            }
        }
        calculate :full_name_functional, :string, |records, _context| {
            let name = |r: &Record| Value::from(format!("{} {}", r["first_name"], r["last_name"]));
            Ok(records.iter().map(name).collect::<Vec<_>>())
        } { load [:first_name, :last_name] }
    }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string, public?: true, allow_nil?: false, default: "fred"
        attribute :last_name, :string, public?: true
    }
}

fn record_subject(kind: &'static str, tenant: Option<&Value>, context: &Map, actor: Value) {
    let prepared = map! { action: kind, actor: actor, tenant: tenant, context: context };
    PREPARED.with_borrow_mut(|all| all.push(prepared));
}
thread_local! {
    static PREPARED: RefCell<Vec<Map>> = const { RefCell::new(vec![]) };
}
resource! {
    Scoped, domain: InterfaceDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    code_interface {
        define :create
        define :read
        define :update
        define :destroy
        define :hello
        define :update_by_id, action: :atomic_update, get_by: :id
    }
    policies {
        policy always() {
            access_type :strict
            authorize_if actor_attribute_equals(:allowed?, true)
        }
    }
    actions {
        create :create {
            primary? true
            change |changeset, context| {
                let tenant = changeset.tenant.as_ref();
                record_subject("create", tenant, &changeset.context, context.actor());
                changeset
            }
        }
        read :read {
            primary? true
            prepare |query, context| {
                record_subject("read", query.tenant.as_ref(), &query.context, context.actor());
                query
            }
        }
        update :update {
            require_atomic? false
            change |changeset, context| {
                let tenant = changeset.tenant.as_ref();
                record_subject("update", tenant, &changeset.context, context.actor());
                changeset
            }
        }
        update :atomic_update { change set_attribute(:name, actor(:name)) }
        destroy :destroy {
            require_atomic? false
            change |changeset, context| {
                let tenant = changeset.tenant.as_ref();
                record_subject("destroy", tenant, &changeset.context, context.actor());
                changeset
            }
        }
        action :hello, :string {
            prepare |input, context| {
                record_subject("hello", input.tenant.as_ref(), &input.context, context.actor());
                input
            }
            run |_input, _context| Ok("hello")
        }
    }
}

domain! {
    InterfaceDomain;
    resources {
        allow_unregistered? true
        resource User {
            define :get_user, action: :read, get_by: :id
            define :only_user, type: :read, action: :only, args: [:first_name]
            define :hello_to_user, type: :action {
                action :hello
                args [:user]
                custom_input :user, :map {
                    allow_nil? false
                    transform { to :name  using |user| fetch(user, "name") }
                }
            }
            define_calculation :full_name, args: [:first_name, :last_name]
        }
    }
}

fn name(name: &str) -> Map {
    map! { first_name: name }
}
fn user(name: &str) -> Record {
    User::create(Some(name.into()), (), ()).unwrap()
}
fn names() -> Vec<String> {
    let users = User::read_users((), opts! { query: Query::new(User).sort("first_name") }).unwrap();
    users.iter().map(|user| user["first_name"].to_string()).collect()
}
fn return_records() -> Opts {
    opts! { bulk_options: opts! { return_records: true, return_errors: true } }
}

// ------------------------------------------------------------------------------------ Inputs

#[test]
fn excluded_inputs_are_rejected() {
    let error = User::hello_excluded(map! { name: "fred" }, ()).unwrap_err().to_string();
    assert!(error.contains("`name` not accepted by"), "{error}");
    assert!(error.contains("User.hello_excluded/2"), "{error}");
    let error = User::full_name_excluded("-", ()).unwrap_err().to_string();
    assert!(error.contains("`separator` not accepted by"), "{error}");
    assert!(error.contains("User.full_name/2"), "{error}");
    let bob = user("bob");
    for error in [
        User::rename_keeping_first_name(&bob, name("robert"), ()).unwrap_err(),
        User::can_rename_keeping_first_name((), &bob, name("robert"), ()).unwrap_err(),
    ] {
        let error = error.to_string();
        assert!(error.contains("`first_name` not accepted by"), "{error}");
        assert!(error.contains("User.rename_keeping_first_name/3"), "{error}");
    }
    // What a custom input is transformed to can not be given directly.
    for hello in [
        User::hello_to_user(map! { name: "a" }, map! { name: "b" }, ()),
        InterfaceDomain::hello_to_user(map! { name: "a" }, map! { name: "b" }, ()),
    ] {
        let error = hello.unwrap_err().to_string();
        assert!(error.contains("`name` not accepted"), "{error}");
    }
}

#[test]
fn custom_inputs_are_validated_and_transformed() {
    for hello in [
        User::hello_to_user(Value::Nil, (), ()),
        InterfaceDomain::hello_to_user(Value::Nil, (), ()),
    ] {
        let error = hello.unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert!(error.to_string().contains("custom_input user is required"), "{error}");
    }
    let error = User::update_by_id_map(10, (), ()).unwrap_err().to_string();
    assert!(error.contains("Invalid value provided for map: is invalid"), "{error}");
    let hello = User::hello_to_user(map! { name: "name" }, (), ()).unwrap();
    assert_eq!(hello, "Hello name".into());
    let hello = InterfaceDomain::hello_to_user(map! { name: "name" }, (), ()).unwrap();
    assert_eq!(hello, "Hello name".into());
}

#[test]
fn optional_arguments_have_a_default() {
    assert_eq!(User::create(None, (), ()).unwrap()["first_name"], "fred".into());
    assert_eq!(user("joe")["first_name"], "joe".into());
    let fred = User::create(Some("fred".into()), map! { last_name: "weasley" }, ()).unwrap();
    assert_eq!(fred["last_name"], "weasley".into());
    let fred = User::create(Some("fred".into()), kw! { last_name: "weasley" }, ()).unwrap();
    assert_eq!(fred["last_name"], "weasley".into());
}

/// The domain does not know that the action returns one record.
#[test]
fn a_domain_returns_the_one_record_as_a_list() {
    let john = user("john");
    let only = |name: &str| InterfaceDomain::only_user(name, (), ());
    let found = only("john").unwrap();
    assert_eq!((found.len(), &found[0]["id"]), (1, &john["id"]));
    assert!(only("nobody").unwrap_err().has_kind(ErrorKind::NotFound));
}

#[test]
fn default_options_are_merged() {
    let leonard = opts! { actor: map! { name: "Leonard Nimoy" } };
    let hello = User::hello_actor_with_default((), leonard).unwrap();
    assert_eq!(hello, "Hello, Leonard Nimoy.".into());
    let hello = User::hello_actor_with_default((), ()).unwrap();
    assert_eq!(hello, "Hello, William Shatner.".into());

    CALLS.set(0);
    for call in 1..=2 {
        let hello = User::hello_actor_with_function_default((), ()).unwrap();
        assert_eq!(hello, format!("Hello, Dynamic Actor {call}.").into());
    }
    let given = opts! { actor: map! { name: "Override Actor" } };
    let hello = User::hello_actor_with_function_default((), given).unwrap();
    assert_eq!(hello, "Hello, Override Actor.".into());

    let john = user("john");
    let error = User::get_user_with_invalid_load(john["id"].clone(), (), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidLoad), "{error}");

    user("other");
    let given = opts! { page: ash::page::PageOpts::new().count(true), load: ["last_name"] };
    let found = User::read_first_names((), given).unwrap();
    let page = found.page().unwrap();
    assert_eq!((page.results.len(), page.count), (1, Some(2)));
    assert!(!page.results[0]["full_name"].is_not_loaded());
    let all = User::read_first_names((), opts! { page: false }).unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn merging_of_options() {
    let merge = code_interface::merge_default_opts;
    let load = |name: &str| Opts { load: Some(LoadStatement::from(name)), ..Opts::new() };
    let merged = merge(load("b").tenant("x"), load("a").tenant("y").batch_size(5));
    assert_eq!(merged.load.unwrap(), LoadStatement::from(["a", "b"]));
    assert_eq!((merged.tenant, merged.batch_size), (Some("x".into()), Some(5)));
    let bulk = |opts: Opts| opts! { bulk_options: opts };
    let merged = merge(bulk(opts! { batch_size: 1 }), bulk(opts! { batch_size: 2, sorted: true }));
    let merged = merged.bulk_options.unwrap();
    assert_eq!((merged.batch_size, merged.sorted), (Some(1), Some(true)));
    let merged = merge(opts! { page: false }, opts! { page: ash::page::PageOpts::new().limit(5) });
    assert!(merged.page.unwrap().disabled);
}

// -------------------------------------------------------------------------- Generic actions

#[test]
fn generic_actions() {
    assert_eq!(User::hello("fred", (), ()).unwrap(), "Hello fred".into());
    let input = User::input_to_hello("bob", (), ());
    assert_eq!(input.action.as_ref().unwrap().name, "hello");
    assert_eq!(input.get_argument("name"), "bob".into());
    assert!(User::can_hello((), "fred", (), ()).unwrap());
    user("alice");
    assert!(User::user_exists("alice", (), ()).unwrap());
    assert!(!User::user_exists("brian", (), ()).unwrap());
    assert!(User::can_user_exists((), "alice", (), ()).unwrap());
}

// ----------------------------------------------------------------------------------- Reading

#[test]
fn read_functions() {
    let query = User::query_to_read_users((), ());
    assert_eq!(query.action.as_ref().unwrap().name, "read");
    let query = User::query_to_get_by_id("some uuid", (), ());
    assert_eq!(query.action.as_ref().unwrap().name, "by_id");
    assert!(User::can_read_users((), (), ()).unwrap());
    assert!(User::can_get_by_id((), ash::uuid::generate(), (), ()).unwrap());

    let bob = user("bob");
    user("cob");
    assert_eq!(names(), ["bob", "cob"]);
    let descending = opts! { query: Query::new(User).sort("-first_name"), authorize: false };
    let first_names = User::read_users((), descending).unwrap();
    let first_names = first_names.iter().map(|user| user["first_name"].clone());
    assert_eq!(first_names.collect::<Vec<_>>(), ["cob", "bob"].map(Value::from));
    let query = Query::new(User).sort("-first_name");
    for stream_options in [Opts::new(), opts! { batch_size: 1 }] {
        let opts = opts! { query: query.clone(), stream_options: stream_options };
        let users: Vec<Record> =
            User::read_users_stream((), opts).unwrap().collect::<Result<_>>().unwrap();
        assert_eq!(users[0]["first_name"], "cob".into());
        assert_eq!(users.len(), 2);
    }
    assert_eq!(User::get_by_id(bob["id"].clone(), (), ()).unwrap()["id"], bob["id"]);
    let error = User::read_users((), opts! { query: Query::new(NonStreamable) }).unwrap_err();
    assert!(error.to_string().contains("does not match expected resource"), "{error}");
}

#[test]
fn get_functions_fail_when_nothing_is_found() {
    let id = ash::uuid::generate;
    for error in [
        User::get_user(id(), (), ()).unwrap_err(),
        InterfaceDomain::get_user(id(), (), ()).unwrap_err(),
    ] {
        assert!(error.has_kind(ErrorKind::NotFound));
        assert!(error.to_string().contains("not found"), "{error}");
    }
    assert!(User::get_user_safely(id(), (), ()).unwrap().is_none());
    let opts = opts! { not_found_error: true, context: map! { test: "value" } };
    assert!(User::get_user_safely(id(), (), opts).is_err());

    let config = InterfaceConfig {
        domain: None,
        resource: User::resource(),
        interface: Interface { get_by: vec![atom!("id")], ..Interface::new("read") },
    };
    let opts = opts! { not_found_error: false };
    let result =
        code_interface::call(&config, Reference::None, map! { id: id() }, map! {}, opts).unwrap();
    assert!(matches!(result, InterfaceResult::None));
}

/// Without the DSL, and its defaults.
#[test]
fn interfaces_can_be_built_by_hand() {
    let config = |interface: Interface| InterfaceConfig {
        domain: None,
        resource: User::resource(),
        interface,
    };
    let call = |action: &str, reference: Reference, params: Map| {
        let config = config(Interface::new(action));
        code_interface::call(&config, reference, map! {}, params, opts! {}).unwrap()
    };
    let (bob, fred) = (user("bob"), user("fred"));
    let list = || call("read", Reference::None, map! {}).into_records().unwrap();
    assert_eq!(list().len(), 2);
    let read = config(Interface::new("read"));
    let query = code_interface::subject(&read, Reference::None, map! {}, map! {}, opts! {});
    let query = query.unwrap().into_query().unwrap();
    assert_eq!(query.action.as_ref().unwrap().name, "read");
    let can = |config: &InterfaceConfig, reference: Reference| {
        let nobody = Value::Nil;
        code_interface::can(config, nobody, reference, map! {}, map! {}, opts! {}).unwrap()
    };
    assert_eq!(can(&read, Reference::None).as_bool(), Some(true));

    let renamed = call("update", bob.clone().into(), name("robert")).into_record().unwrap();
    assert_eq!(renamed["first_name"], "robert".into());
    let id = |user: &Record| Reference::Id(user["id"].clone());
    let renamed = call("update", id(&bob), name("rob")).into_record().unwrap();
    assert_eq!(renamed["first_name"], "rob".into());
    let update = config(Interface::new("update"));
    assert_eq!(can(&update, bob.clone().into()).as_bool(), Some(true));

    call("destroy", bob.into(), map! {});
    call("destroy", id(&fred), map! {});
    assert!(list().is_empty());
}

#[test]
fn get_by_casts_like_an_argument() {
    let query = User::query_to_get_user("not a uuid", (), ());
    assert_eq!(query.errors[0].kind(), ErrorKind::InvalidQueryArgument);
    for error in [
        User::get_user("not a uuid", (), ()).unwrap_err(),
        InterfaceDomain::get_user("not a uuid", (), ()).unwrap_err(),
        User::update_user_by_id("not a uuid", name("bob"), ()).unwrap_err(),
        User::destroy_user_by_id("not a uuid", (), ()).unwrap_err(),
    ] {
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert!(error.to_string().contains("Invalid value provided for id: is invalid"));
        let error = error.leaves()[0];
        assert_eq!(error.kind(), ErrorKind::InvalidQueryArgument);
        assert_eq!(error.get_field(), Some(atom!("id")));
        assert_eq!(error.get("value"), Some(&"not a uuid".into()));
    }
    assert!(User::get_user(Value::Nil, (), ()).is_err());

    let fred = user("fred");
    assert_eq!(User::get_user(fred["id"].clone(), (), ()).unwrap()["id"], fred["id"]);
    let found = User::get_user_by_first_name("fred", (), ()).unwrap();
    assert_eq!(found["id"], fred["id"]);
    let updated = User::update_user_by_id(fred["id"].clone(), name("bob"), ()).unwrap();
    assert_eq!(updated["first_name"], "bob".into());
    assert!(User::destroy_user_by_id(fred["id"].clone(), (), ()).unwrap().is_none());
    assert!(names().is_empty());
    let error = User::update_user_by_id(fred["id"].clone(), name("bob"), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
}

// ---------------------------------------------------------------------------------- Writing

#[test]
fn create_functions() {
    let first_name = |changeset: Changeset| changeset.get_attribute("first_name");
    assert_eq!(first_name(User::changeset_to_create(None, (), ())), "fred".into());
    assert_eq!(first_name(User::changeset_to_create(Some("bob".into()), (), ())), "bob".into());
    for first_name in [None, Some("bob".into())] {
        assert!(User::can_create((), first_name, (), ()).unwrap());
    }
    let context = || opts! { context: map! { test: "value" } };
    let changeset = User::changeset_to_create(Some("bob".into()), (), context());
    assert_eq!(changeset.context.get_atom("test"), Some(&"value".into()));
    User::create(Some("bob".into()), (), context()).unwrap();
    assert!(User::insert_many([name("a")], context()).unwrap().is_success());
    User::create_with_map(map! { some_random_key: 10 }, (), ()).unwrap();
    let changeset = Changeset::new(User).set_context(map! { seeded: true });
    let seeded = User::changeset_to_create(Some("bob".into()), (), opts! { changeset: changeset });
    assert_eq!(seeded.context.get_atom("seeded"), Some(&true.into()));

    let created = User::insert_many([name("a"), name("b")], return_records()).unwrap();
    assert_eq!(created.status, BulkStatus::Success);
    assert_eq!(created.records.unwrap().len(), 2);
    let nothing = User::insert_many(Vec::<Map>::new(), ()).unwrap();
    assert_eq!(nothing.status, BulkStatus::Success);
}

#[test]
fn notifications_can_be_returned() {
    let config = |action: &str| InterfaceConfig {
        domain: None,
        resource: User::resource(),
        interface: Interface::new(action),
    };
    let opts = || opts! { return_notifications: true };
    let call = code_interface::call_returning_notifications;
    let (created, notifications) =
        call(&config("create"), Reference::None, map! {}, name("a"), opts()).unwrap();
    assert_eq!(notifications.len(), 1);
    let id = created.into_record().unwrap()["id"].clone();
    let (_, notifications) =
        call(&config("destroy"), Reference::Id(id), map! {}, map! {}, opts()).unwrap();
    assert_eq!(notifications[0].action.as_ref().unwrap().type_, ActionType::Destroy);
    assert!(RECEIVED.take().is_empty());
}

#[test]
fn update_functions_take_many_kinds_of_references() {
    let bob = user("bob");
    let changeset = User::changeset_to_update(&bob, name("fred"), ());
    assert_eq!(changeset.get_attribute("first_name"), "fred".into());
    assert!(User::can_update((), &bob, (), ()).unwrap());
    User::update_with_map(&bob, map! { some_random_key: 10 }, (), ()).unwrap();

    let updated = User::update(&bob, name("a"), opts! { context: map! { test: 1 } }).unwrap();
    assert_eq!(updated["first_name"], "a".into());
    RECEIVED.take();
    let updated = User::update(bob["id"].clone(), name("b"), ()).unwrap();
    assert_eq!(updated["first_name"], "b".into());
    let received = RECEIVED.take();
    assert_eq!(received[0].action.as_ref().unwrap().name, "update");
    User::update(Changeset::new(&bob), name("c"), ()).unwrap();
    assert_eq!(names(), ["c"]);

    let id = bob["id"].clone();
    let query = Query::new(User).filter(expr!(id == ^id));
    let result = User::update_many(query, name("d"), ()).unwrap();
    assert!(result.is_success(), "{result:?}");
    assert_eq!(names(), ["d"]);
    let users = vec![user("x"), user("y")];
    let opts = return_records().context(map! { test: "value" });
    let result = User::update_many(users, name("z"), opts).unwrap();
    assert!(result.records.unwrap().iter().all(|user| user["first_name"] == "z".into()));
    let result = User::update_many(Vec::<Record>::new(), name("other"), ()).unwrap();
    assert!(result.is_success());
    let params = kw! { first_name: "other" };
    assert!(User::update_many(Vec::<Record>::new(), params, ()).unwrap().is_success());

    let error = User::update(ash::uuid::generate(), name("a"), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    let changeset = Changeset::for_create(NonStreamable, "create", map! { name: "name" }, ());
    let other = ash::create(changeset, ()).unwrap();
    assert!(User::update(&other, name("a"), ()).is_err());
    let updated = NonStreamable::update(other["id"].clone(), map! { name: "new" }, ()).unwrap();
    assert_eq!(updated["name"], "new".into());
}

#[test]
fn destroy_functions() {
    let bob = user("bob");
    let changeset = User::changeset_to_destroy(&bob, (), ());
    assert_eq!(changeset.action.as_ref().unwrap().name, "destroy");
    let context = || opts! { context: map! { test: "value" } };
    assert!(User::destroy(&bob, (), context()).unwrap().is_none());
    assert!(names().is_empty());
    assert!(User::destroy_many(vec![user("a")], (), context()).unwrap().is_success());
    let bob = user("bob");
    let destroyed = User::destroy(bob["id"].clone(), (), opts! { return_destroyed: true });
    assert_eq!(destroyed.unwrap().unwrap()["id"], bob["id"]);
    assert!(names().is_empty());

    let users = vec![user("a"), user("b")];
    let result = User::destroy_many(users, (), opts! { return_destroyed: true }).unwrap();
    assert_eq!((result.status, result.records.unwrap().len()), (BulkStatus::Success, 2));
    assert!(User::destroy_many(Vec::<Record>::new(), (), ()).unwrap().is_success());
    let error = User::destroy(bob["id"].clone(), (), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
}

#[test]
fn get_functions_fail_for_several_records() {
    let ted = user("ted");
    user("fred");
    let id = || ted["id"].clone();
    // The actions do not use their argument to filter.
    let error = User::update_by_id(id(), (), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::MultipleResults), "{error}");
    let error = User::destroy_by_id(id(), (), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::MultipleResults), "{error}");
    assert!(User::can_update_by_id(&ted, id(), (), ()).unwrap());
    assert!(User::can_destroy_by_id(&ted, id(), (), ()).unwrap());
}

#[test]
fn private_arguments_are_passed_on() {
    let private = |name: &str, value: &str| {
        let mut opts = return_records();
        opts.private_arguments = Some(Map::new().with(name, value));
        opts
    };
    let created = User::create_with_private(name("john"), private("private_tag", "test")).unwrap();
    assert_eq!(created["last_name"], "test_tagged".into());
    let all_named = |result: BulkResult, name: &str| {
        let users = result.records.unwrap_or_else(|| panic!("{:?}", result.errors));
        assert_eq!(users.len(), 2);
        assert!(users.iter().all(|user| user["last_name"] == name.into()));
        users
    };
    let inputs = [name("john"), name("jane")];
    let created = User::create_with_private_many(inputs, private("private_tag", "bulk")).unwrap();
    let users = all_named(created, "bulk_tagged");

    let opts = private("private_flag", "updated");
    let updated = User::update_with_private(&users[0], (), opts).unwrap();
    assert_eq!(updated["last_name"], "updated_flagged".into());
    let opts = private("private_flag", "atomic");
    let updated = User::atomic_update_with_private(&users[0], (), opts).unwrap();
    assert_eq!(updated["last_name"], "atomic_flagged".into());
    let opts = private("private_flag", "bulk");
    all_named(
        User::atomic_update_with_private_many(users.clone(), (), opts.clone()).unwrap(),
        "bulk_flagged",
    );
    for trigger in [false, true] {
        let john = user("john");
        let opts = opts! { private_arguments: map! { "trigger_side_effect?": trigger } };
        let updated = User::assign_with_private(&john, (), opts).unwrap();
        assert_eq!(updated["last_name"] == "side_effect".into(), trigger);
    }
    let users = all_named(User::update_with_private_many(users, (), opts).unwrap(), "bulk_flagged");

    let opts = private("private_reason", "admin");
    User::destroy_with_private(&users[0], (), opts).unwrap();
    let found = User::get_user(users[0]["id"].clone(), (), ()).unwrap();
    assert_eq!(found["last_name"], "destroyed_by_admin".into());
    let opts = private("private_reason", "cleanup").return_destroyed(true);
    let users = User::destroy_with_private_many(users, (), opts).unwrap();
    let mut users = all_named(users, "destroyed_by_cleanup");

    let first = users.remove(0);
    let opts = || private("private_reason", "admin");
    User::hard_destroy_with_private(&first, (), opts()).unwrap();
    let error = User::get_user(first["id"].clone(), (), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    let result = User::hard_destroy_with_private_many(users.clone(), (), opts()).unwrap();
    assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
    assert!(User::get_user(users[0]["id"].clone(), (), ()).is_err());
    assert!(User::hard_destroy_with_private(user("a"), (), ()).is_err());
}

// ------------------------------------------------------------------------------ Calculations

#[test]
fn calculation_functions() {
    let zach_daniel: Value = "Zach Daniel".into();
    let refs = map! { first_name: "Zach", last_name: "Daniel" };
    let calculated = ash::calculate(User::resource(), "full_name", opts! { refs: refs });
    assert_eq!(calculated.unwrap(), zach_daniel);
    assert_eq!(User::full_name("Zach", "Daniel", ()).unwrap(), zach_daniel);
    assert_eq!(InterfaceDomain::full_name("Zach", "Daniel", ()).unwrap(), zach_daniel);
    let with_separator = |separator: Option<&str>| {
        User::full_name_opt("Zach", "Daniel", separator.map(Value::from), ()).unwrap()
    };
    assert_eq!(with_separator(None), zach_daniel);
    assert_eq!(with_separator(Some("-")), "Zach-Daniel".into());
    let user = User::create(Some("Zach".into()), map! { last_name: "Daniel" }, ()).unwrap();
    assert_eq!(User::full_name_record(&user, ()).unwrap(), zach_daniel);
    assert_eq!(User::full_name_functional_record(&user, ()).unwrap(), zach_daniel);
}

// ------------------------------------------------------------------------------------ Scopes

struct TestScope {
    allowed: bool,
    name: &'static str,
}
impl Scope for TestScope {
    fn actor(&self) -> Option<Value> {
        Some(map! { "allowed?": self.allowed, name: self.name }.into())
    }
    fn tenant(&self) -> Option<Value> {
        Some("tenant".into())
    }
    fn context(&self) -> Option<Map> {
        Some(map! { shared: map! { locale: "en" } })
    }
}
fn scope(allowed: bool) -> Opts {
    opts! { scope: TestScope { allowed, name: "Jelly Belly" } }
}

#[test]
fn scopes_provide_options() {
    let hello = |opts: Opts| User::hello_actor((), opts).unwrap();
    assert_eq!(hello(scope(true)), "Hello, Jelly Belly.".into());
    let explicit = scope(true).actor(map! { name: "Jimmy Bimmy" });
    assert_eq!(hello(explicit), "Hello, Jimmy Bimmy.".into());
}

#[test]
fn checks_resolve_scopes() {
    let record = Record::build(Scoped::resource(), map! { id: ash::uuid::generate() });
    let checks: [(&str, &dyn Fn(Opts) -> bool); 5] = [
        ("create", &|opts| Scoped::can_create((), (), opts).unwrap()),
        ("read", &|opts| Scoped::can_read((), (), opts).unwrap()),
        ("update", &|opts| Scoped::can_update((), &record, (), opts).unwrap()),
        ("destroy", &|opts| Scoped::can_destroy((), &record, (), opts).unwrap()),
        ("hello", &|opts| Scoped::can_hello((), (), opts).unwrap()),
    ];
    for (action, can) in checks {
        PREPARED.take();
        assert!(can(scope(true)), "{action}");
        assert!(can(scope(true).tenant("override")), "{action}");
        assert!(!can(scope(false)), "{action}");
        let german = map! { shared: map! { locale: "de" } };
        let prepared = PREPARED.take();
        assert!(can(scope(true).context(german)), "{action}");
        let context = PREPARED.take()[0]["context"].field("shared");
        assert_eq!(context.field("locale"), "de".into());
        let first = &prepared[0];
        assert_eq!(first.get_atom("action"), Some(&action.into()));
        assert_eq!(first.get_atom("tenant"), Some(&"tenant".into()));
        let shared = first.get_atom("context").unwrap().field("shared");
        assert_eq!(shared.field("locale"), "en".into());
        assert_eq!(first.get_atom("actor").unwrap().field("name"), "Jelly Belly".into());
        assert!(prepared.iter().any(|p| p.get_atom("tenant") == Some(&"override".into())));
    }
    // An actor wins over the one of the scope, which still has the tenant and the context.
    PREPARED.take();
    let actor = map! { "allowed?": true };
    assert!(Scoped::can_create(actor.clone(), (), scope(false)).unwrap());
    let prepared = PREPARED.take().remove(0);
    assert_eq!(prepared["actor"], actor.into());
    assert_eq!(prepared["tenant"], "tenant".into());
    assert_eq!(prepared["context"].field("shared").field("locale"), "en".into());
}

#[test]
fn atomic_checks_resolve_scopes() {
    let id = ash::uuid::generate();
    assert!(Scoped::can_update_by_id((), &id, (), scope(true)).unwrap());
    let read = PREPARED.take().remove(0);
    assert_eq!(read.get_atom("action"), Some(&"read".into()));
    assert_eq!(read.get_atom("tenant"), Some(&"tenant".into()));
    assert_eq!(read["actor"].field("name"), "Jelly Belly".into());
    assert_eq!(read["context"].field("shared").field("locale"), "en".into());
    assert!(!Scoped::can_update_by_id((), &id, (), scope(false)).unwrap());
}

resource! {
    LogEvent, domain: InterfaceDomain, data_layer: Ets;
    ets { private? true }
    code_interface { define :create, args: [:event]  define :list, action: :read }
    attributes {
        uuid_primary_key :id
        attribute :user_id, :uuid, public?: true
        attribute :org_id, :string, public?: true
        attribute :product_id, :integer, public?: true
        attribute :event, :string, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:event]
            change set_attribute(:user_id, actor(:id))
            change set_attribute(:org_id, context(:org_id))
            change set_attribute(:product_id, context(:product_id))
        }
    }
}
resource! {
    ContextUser, domain: InterfaceDomain, data_layer: Ets;
    ets { private? true }
    code_interface { define :create  define :enable_product, args: [:product_id] }
    attributes {
        uuid_primary_key :id
        attribute :last_used_product_id, :integer, public?: true
    }
    actions {
        create :create { primary? true  accept [:last_used_product_id] }
        update :enable_product {
            require_atomic? false
            argument :product_id, :integer
            change set_attribute(:last_used_product_id, arg(:product_id))
            change after_action(|changeset, user, context| {
                let shared = map! { product_id: changeset.get_argument("product_id") };
                let opts = opts! { scope: context.clone(), context: map! { shared: shared } };
                LogEvent::create("product enabled", (), opts)?;
                Ok(user)
            })
        }
    }
}
struct ContextScope(Record);
impl Scope for ContextScope {
    fn actor(&self) -> Option<Value> {
        Some((&self.0).into())
    }
    fn context(&self) -> Option<Map> {
        Some(map! { shared: map! { org_id: "org", product_id: Value::Nil } })
    }
}
#[test]
fn scopes_and_contexts_are_merged() {
    let user = ContextUser::create(map! { last_used_product_id: 0 }, ()).unwrap();
    let opts = opts! { scope: ContextScope(user.clone()) };
    let user = ContextUser::enable_product(&user, 123, (), opts).unwrap();
    assert_eq!(user["last_used_product_id"], 123.into());
    let events = LogEvent::list((), ()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["user_id"], user["id"]);
    assert_eq!(events[0]["org_id"], "org".into());
    assert_eq!(events[0]["product_id"], 123.into());
}

// -------------------------------------------------------------------------------- Namespaces

resource! {
    NamespacedUser, domain: NamespaceDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { default_accept [:name]  defaults [:read, :destroy, create: :*, update: :*] }
    calculations { calculate :shout, :string, expr(name <> "!") }
    code_interface {
        namespace Iface
        define :create_user, action: :create
        define :read_users, action: :read
        define :read_alt, action: :read, namespace: :alt_names
        define_calculation :shout, args: [:name]
    }
}
resource! {
    UndefinedUser, domain: NamespaceDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, create: []] }
    code_interface { define? false  define :create_user, action: :create }
}
domain! {
    NamespaceDomain;
    resources {
        resource NamespacedUser {
            namespace Iface
            define :create_user, action: :create
            define :read_users, action: :read
            define :read_alt, action: :read, namespace: Alt
        }
        resource UndefinedUser { define :create_undefined, action: :create }
    }
}
// There would be two functions with one of these names if the interfaces were not where they belong.
impl NamespacedUser {
    const fn create_user() -> &'static str {
        "mine"
    }
}
impl UndefinedUser {
    const fn create_user() -> &'static str {
        "mine"
    }
}
impl NamespaceDomain {
    const fn create_user() -> &'static str {
        "mine"
    }
}
impl NamespacedUserIface {
    const fn read_alt() -> &'static str {
        "mine"
    }
}
impl NamespaceDomainIface {
    const fn read_alt() -> &'static str {
        "mine"
    }
}
#[test]
fn namespaces_are_structs_of_their_own() {
    let user = NamespacedUserIface::create_user(map! { name: "Marty" }, ()).unwrap();
    NamespaceDomainIface::create_user(map! { name: "Doc" }, ()).unwrap();
    assert_eq!(NamespacedUserIface::read_users((), ()).unwrap().len(), 2);
    assert_eq!(NamespacedUserAltNames::read_alt((), ()).unwrap().len(), 2);
    assert_eq!(NamespaceDomainIface::read_users((), ()).unwrap().len(), 2);
    assert_eq!(NamespaceDomainAlt::read_alt((), ()).unwrap().len(), 2);
    assert_eq!(NamespacedUserIface::shout("Marty", ()).unwrap(), "Marty!".into());
    assert!(NamespacedUserIface::can_create_user((), (), ()).unwrap());
    assert_eq!(user["name"], "Marty".into());

    assert_eq!((NamespacedUser::create_user(), UndefinedUser::create_user()), ("mine", "mine"));
    assert_eq!(NamespaceDomain::create_user(), "mine");
    assert_eq!(
        (NamespacedUserIface::read_alt(), NamespaceDomainIface::read_alt()),
        ("mine", "mine")
    );
    NamespaceDomain::create_undefined((), ()).unwrap();
    let interface = NamespacedUser::resource().dsl.interfaces[2].clone();
    assert_eq!(interface.namespace, Some("alt_names".into()));
}
