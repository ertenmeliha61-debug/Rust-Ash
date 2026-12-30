//! Conditions and checks that look at the records, the actor and the context.

use super::*;
use ash::data_layer::ets::Ets;
use ash::policy::*;
use ash::resource::AuthorizeWith;
use ash::value::NotLoadedType;

macro_rules! secured {
    ($domain:ident $name:ident { $($sections:tt)* } $policies:tt) => {
        resource! {
            pub $name, domain: $domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            $($sections)*
            policies $policies
        }
    };
}
fn read_as(resource: impl Into<Query>, actor: impl Into<Value>) -> Result<Vec<Record>> {
    ash::read(resource, opts! { actor: actor }).map(|records| records.into_iter().collect())
}

/// A field of the actor can lead to what a record is related to.
mod fields_of_the_actor {
    use super::*;

    domain! {
        pub AccountDomain;
        resources { resource Actor  resource Company  resource User  resource Account  resource Role
            resource BadName  resource BadPath }
    }
    secured! {
        AccountDomain Actor {
            actions { default_accept :*  defaults [:read, create: :*] }
            attributes { uuid_primary_key :id }
            relationships {
                belongs_to :user, User, public?: true
                belongs_to :role, Role, public?: true
                belongs_to :company, Company, public?: true
            }
            calculations {
                calculate :type, :atom, expr(if is_nil(role_id) { :user } else { :role }) {
                    public? true
                }
            }
        } {
            policy action(:read) { authorize_if relates_to_actor_via(:company, field: :company) }
        }
    }
    resource! {
        pub Company, domain: AccountDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:create, :read] }
        attributes { uuid_primary_key :id }
    }
    resource! {
        pub User, domain: AccountDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:create, :read] }
        attributes { uuid_primary_key :id }
    }
    secured! {
        AccountDomain Account {
            actions { default_accept :*  defaults [:read, create: :*] }
            attributes { uuid_primary_key :id }
            relationships {
                belongs_to :user, User, public?: true
                has_many :roles, Role, public?: true
            }
        } {
            policy actor_attribute_equals(:type, :user) {
                authorize_if relates_to_actor_via(:user, field: :user)
            }
            policy actor_attribute_equals(:type, :role) {
                authorize_if relates_to_actor_via(:roles, field: :role)
            }
        }
    }
    resource! {
        pub Role, domain: AccountDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :account, Account, public?: true }
    }
    secured! {
        AccountDomain BadName {
            actions { defaults [:create, :read] }
            attributes { uuid_primary_key :id }
        } {
            policy always() { authorize_if relates_to_actor_via(:does_not_exist) }
        }
    }
    secured! {
        AccountDomain BadPath {
            actions { defaults [:create, :read] }
            attributes { uuid_primary_key :id }
        } {
            policy always() { authorize_if relates_to_actor_via([:does_not_exist, :neither]) }
        }
    }

    #[test]
    fn of_both_kinds() {
        let user = seed(User, map! {});
        let account = seed(Account, map! { user_id: user.value("id") });
        let role = seed(Role, map! { account_id: account.value("id") });
        for input in [map! { user_id: user.value("id") }, map! { role_id: role.value("id") }] {
            let actor = seed(Actor, input);
            let actor = ash::load(actor, "type", opts! { authorize: false }).unwrap();
            ash::get(Account, account.value("id"), opts! { actor: &actor }).unwrap();
        }
    }

    #[test]
    fn use_the_source_attribute() {
        let companies = [seed(Company, map! {}), seed(Company, map! {})];
        let employee = |company: &Record| seed(Actor, map! { company_id: company.value("id") });
        let actor = employee(&companies[0]);
        let (colleague, stranger) = (employee(&companies[0]), employee(&companies[1]));
        let get = |record: &Record, actor: &Record| {
            ash::get(Actor, record.value("id"), opts! { actor: actor })
        };
        // The relationship does not have to be loaded.
        assert!(actor["company"].is_not_loaded());
        get(&colleague, &actor).unwrap();
        assert!(get(&stranger, &actor).unwrap_err().has_kind(ErrorKind::NotFound));

        // The relationship is used when there is no source attribute.
        let not_loaded = || actor["company"].clone();
        let loaded = ash::load(actor.clone(), "company", opts! { authorize: false }).unwrap();
        get(&colleague, &loaded.with("company_id", not_loaded())).unwrap();
        let error = get(&colleague, &actor.clone().with("company_id", not_loaded()));
        let error = error.unwrap_err().to_string();
        assert!(error.contains("Loading `:company_id` is more optimal"), "{error}");
    }

    #[test]
    fn relationships_have_to_exist() {
        for resource in [BadName::resource(), BadPath::resource()] {
            let result = ash::create_input(resource, map! {}, opts! { authorize: true });
            let error = result.unwrap_err();
            assert_eq!(error.class(), ErrorClass::Framework);
            assert!(error.to_string().contains(":does_not_exist"), "{error}");
        }
    }
}

/// Comparing with a field that is not loaded would give a wrong answer.
mod fields_that_are_not_loaded {
    use super::*;

    domain! { pub LoadedDomain; resources { resource Post  resource Article } }
    secured! {
        LoadedDomain Post {
            attributes { uuid_primary_key :id }
            actions { defaults [:read, :create] }
        } {
            policy action_type(:read) {
                forbid_if expr(^actor(:banned) == true)
                authorize_if always()
            }
        }
    }
    secured! {
        LoadedDomain Article {
            attributes { uuid_primary_key :id }
            actions { defaults [:read, :create] }
        } {
            policy action_type(:read) {
                authorize_if expr(^actor([:settings, :can_read]) == true)
            }
        }
    }

    #[test]
    fn are_an_error() {
        seed(Post, map! {});
        seed(Article, map! {});
        let settings = |can_read: bool| map! { settings: map! { can_read: can_read } };
        assert_eq!(read_as(Post, map! { banned: false }).unwrap().len(), 1);
        assert_forbidden(read_as(Post, map! { banned: true }));
        assert_eq!(read_as(Article, settings(true)).unwrap().len(), 1);
        assert_forbidden(read_as(Article, settings(false)));
        // Without an actor, its fields are `nil`.
        assert_eq!(read_as(Post, Value::Nil).unwrap().len(), 1);
        assert_forbidden(read_as(Article, Value::Nil));

        let not_loaded = |field: &str| {
            let field = Atom::new(field);
            let kind = NotLoadedType::Attribute;
            Value::NotLoaded(std::sync::Arc::new(ash::value::NotLoaded {
                field,
                kind,
                resource: None,
            }))
        };
        for result in [
            read_as(Post, map! { banned: not_loaded("banned") }),
            read_as(Article, map! { settings: not_loaded("settings") }),
        ] {
            let error = result.unwrap_err();
            assert_eq!(error.class(), ErrorClass::Framework);
            assert!(error.to_string().contains("not loaded"), "{error}");
        }
    }
}

mod filters_as_conditions {
    use super::*;

    domain! {
        pub ConditionDomain;
        resources { resource Filtered  resource Strict  resource RuntimeBypass
            resource FinalBypass  resource Author  resource Entry  resource Doc }
    }
    macro_rules! visible {
        ($name:ident, $access:ident) => {
            secured! {
                ConditionDomain $name {
                    actions { default_accept :*  defaults [:read, create: :*] }
                    attributes {
                        uuid_primary_key :id
                        attribute :visible, :boolean, allow_nil?: false, public?: true
                    }
                } {
                    default_access_type :$access
                    policy [action(:read), expr(visible == true)] { authorize_if always() }
                }
            }
        };
    }
    visible!(Filtered, filter);
    visible!(Strict, strict);

    #[test]
    fn filter_unless_the_policy_is_strict() {
        for resource in [Filtered::resource(), Strict::resource()] {
            seed(resource, map! { visible: true });
            seed(resource, map! { visible: false });
        }
        let records = read_as(Filtered, map! { id: "foo" }).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["visible"], Value::from(true));
        assert_forbidden(read_as(Strict, map! { id: "foo" }));
    }

    struct Falsy {
        at_runtime: bool,
    }
    impl Check for Falsy {
        fn describe(&self) -> String {
            "returns false".into()
        }
        fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
            Ok(if self.at_runtime { CheckOutcome::Unknown } else { CheckOutcome::False })
        }
    }
    secured! {
        ConditionDomain RuntimeBypass {
            actions { defaults [:read, :create] }
            attributes { uuid_primary_key :id }
        } {
            bypass (Falsy { at_runtime: true }) { authorize_if always() }
        }
    }
    secured! {
        ConditionDomain FinalBypass {
            actions { defaults [:read, :create] }
            attributes { uuid_primary_key :id }
        } {
            bypass always() {
                access_type :runtime
                authorize_if (Falsy { at_runtime: false })
            }
        }
    }

    #[test]
    fn a_bypass_that_never_authorizes() {
        seed(RuntimeBypass, map! {});
        seed(FinalBypass, map! {});
        // The check can not be a filter, so it does not match anything.
        assert_eq!(ash::read(RuntimeBypass, opts! { authorize: true }).unwrap().len(), 0);
        assert_forbidden(ash::read(FinalBypass, opts! { authorize: true }));
    }

    secured! {
        ConditionDomain Author {
            actions { defaults [:read, create: [:is_active]] }
            attributes {
                uuid_primary_key :id
                attribute :is_active, :boolean, public?: true
            }
            calculations { calculate :is_deactivated, :boolean, expr(not is_active) }
        } {
            policy always() { authorize_if always() }
        }
    }
    secured! {
        ConditionDomain Entry {
            actions { defaults [:read, create: [:title], update: [:title]] }
            attributes {
                uuid_primary_key :id
                attribute :title, :string, public?: true
            }
            relationships { belongs_to :author, Author, public?: true }
            changes { change relate_actor(:author, allow_nil?: true) }
        } {
            policy action_type([:create, :read]) { authorize_if always() }
            policy action_type(:update) {
                forbid_if expr(author.is_deactivated)
                authorize_if always()
            }
        }
    }

    #[test]
    fn calculations_of_related_resources() {
        for (active, allowed) in [(false, false), (true, true)] {
            let author = seed(Author, map! { is_active: active });
            let opts = || opts! { actor: &author };
            let entry = ash::create_input(Entry, map! { title: "1" }, opts()).unwrap();
            let updated = ash::update_input(&entry, map! { title: "2" }, opts());
            if allowed {
                updated.unwrap();
            } else {
                assert_forbidden(updated);
            }
        }
    }

    secured! {
        ConditionDomain Doc {
            attributes {
                uuid_primary_key :id
                attribute :title, :string, public?: true
                attribute :private, :boolean, public?: true, default: false
                attribute :owner_id, :uuid, public?: true
            }
            actions {
                default_accept :*
                defaults [:read, :destroy, create: :*, update: :*]
                update :update_unless { accept [:title] }
            }
        } {
            policy action_type(:read) {
                forbid_if expr(private == true and owner_id != ^actor(:id))
                authorize_if always()
            }
            policy action([:update, :destroy]) {
                forbid_if expr(owner_id != ^actor(:id))
                authorize_if always()
            }
            policy action(:update_unless) { authorize_unless expr(owner_id != ^actor(:id)) }
        }
    }

    /// No actor must not get more access than an actor whose fields are `nil`.
    #[test]
    fn without_an_actor() {
        let owner = Value::from(ash::uuid::generate());
        let doc = |private: bool| seed(Doc, map! { private: private, owner_id: owner.clone() });
        let (public, private) = (doc(false), doc(true));
        let actor = |id: Value| Value::from(map! { id: id });
        let update = |action: &str, actor: &Value| {
            let opts = opts! { action: action, actor: actor.clone() };
            ash::update_input(&private, map! { title: "x" }, opts)
        };
        for actor in [Value::Nil, actor(Value::Nil), actor(ash::uuid::generate().into())] {
            assert_eq!(ids(read_as(Doc, actor.clone()).unwrap()), sorted_ids(&[&public]));
            assert_forbidden(update("update", &actor));
            assert_forbidden(update("update_unless", &actor));
            assert_forbidden(ash::destroy(&private, opts! { actor: actor }));
        }
        let owner = actor(owner.clone());
        assert_eq!(read_as(Doc, owner.clone()).unwrap().len(), 2);
        update("update", &owner).unwrap();
        update("update_unless", &owner).unwrap();
        ash::destroy(&private, opts! { actor: owner }).unwrap();
    }
}

mod managed_relationships {
    use super::*;

    domain! { pub ReviewDomain; resources { resource Post  resource Reviewer } }
    resource! {
        pub Post, domain: ReviewDomain, data_layer: Ets;
        ets { private? true }
        actions {
            defaults [:read, create: []]
            update :update {
                primary? true
                require_atomic? false
                argument :reviewer_id, :uuid
                change manage_relationship(:reviewer_id, :reviewer, type: :append_and_remove)
            }
        }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :reviewer, Reviewer, public?: true }
    }
    secured! {
        ReviewDomain Reviewer {
            actions { defaults [:read, :create] }
            attributes { uuid_primary_key :id }
        } {
            policy always() { authorize_if never() }
        }
    }

    #[test]
    fn look_up_records_with_authorization() {
        let reviewer = seed(Reviewer, map! {});
        let post = seed(Post, map! {});
        let update =
            |opts: Opts| ash::update_input(&post, map! { reviewer_id: reviewer.value("id") }, opts);
        assert_forbidden(update(Opts::new()));
        update(opts! { authorize: false }).unwrap();
    }
}

mod selected_fields {
    use super::*;

    domain! { pub SelectDomain; resources { resource Parent  resource OwnerOnly } }
    secured! {
        SelectDomain Parent {
            actions { default_accept :*  defaults [:read, create: :*] }
            attributes {
                uuid_primary_key :id
                attribute :owner_id, :string, public?: true
                attribute :guest_id, :string, public?: true
            }
            relationships {
                has_one :owner_only, OwnerOnly, public?: true, destination_attribute: :parent_id
            }
        } {
            policy always() {
                authorize_if expr(owner_id == ^actor(:id) or guest_id == ^actor(:id))
            }
        }
    }
    secured! {
        SelectDomain OwnerOnly {
            actions { default_accept :*  defaults [:read, create: :*] }
            attributes {
                uuid_primary_key :id
                attribute :state, :string, public?: true
                attribute :forbidden_field, :string, public?: true, default: "forbidden"
            }
            relationships { belongs_to :parent, Parent, public?: true }
            field_policies {
                field_policy [:forbidden_field] {
                    authorize_if actor_attribute_equals(:id, "owner")
                }
                field_policy :* { authorize_if always() }
            }
        } {
            bypass actor_attribute_equals(:id, "owner") { authorize_if always() }
            policy always() {
                forbid_if selecting(:forbidden_field)
                authorize_if expr(
                    (parent.owner_id == ^actor(:id) or parent.guest_id == ^actor(:id))
                    and state in ["active", "inactive"]
                )
            }
        }
    }

    #[test]
    fn of_related_records() {
        let parent = seed(Parent, map! { owner_id: "owner", guest_id: "guest" });
        seed(OwnerOnly, map! { parent_id: parent.value("id"), state: "active" });
        let related = |actor: &str, query: Query| -> Result<bool> {
            let query = Query::from(Parent).load(("owner_only", query));
            let parents = read_as(query, map! { id: actor })?;
            Ok(parents[0].related("owner_only").is_some())
        };
        assert!(related("owner", OwnerOnly.into()).unwrap());
        assert_forbidden(related("guest", OwnerOnly.into()));
        assert!(related("guest", Query::from(OwnerOnly).select(&["state"])).unwrap());
    }
}

mod irrelevant_checks {
    use super::*;

    domain! { pub CreateDomain; resources { resource Post } }
    secured! {
        CreateDomain Post {
            attributes { uuid_primary_key :id }
            actions { defaults [:read, :create] }
        } {
            policy action_type([:create, :update]) {
                authorize_if matches("changeset only check", |_actor, state| {
                    state.changeset().expect("only runs for changesets").valid
                })
            }
            policy always() { authorize_if always() }
        }
    }

    #[test]
    fn are_not_evaluated() {
        assert_eq!(ash::read(Post, ()).unwrap().len(), 0);
        ash::create_input(Post, map! {}, ()).unwrap();
    }
}

/// The policies of related resources see the shared context of the read.
mod shared_context {
    use super::*;

    domain! { pub SharedDomain; resources { resource Parent  resource Child } }
    secured! {
        SharedDomain Child {
            attributes {
                uuid_primary_key :id
                attribute :dept_id, :integer, allow_nil?: false, public?: true
                attribute :amount, :integer, allow_nil?: false, public?: true
            }
            relationships { belongs_to :parent, Parent, public?: true, allow_nil?: false }
            actions { default_accept :*  defaults [:read, create: :*] }
        } {
            policy action_type(:read) {
                authorize_if expr(dept_id == ^context([:shared, :dept_id]))
            }
        }
    }
    secured! {
        SharedDomain Parent {
            attributes { uuid_primary_key :id }
            relationships { has_many :children, Child, public?: true }
            aggregates { sum :children_total, :children, :amount { default 0 } }
            calculations { calculate :has_any_child, :boolean, expr(exists(children, true)) }
            actions { defaults [:read, :create] }
        } {
            policy always() { authorize_if always() }
        }
    }

    #[test]
    fn applies_to_everything_that_is_read() {
        let parent = seed(Parent, map! {});
        for (dept_id, amount) in [(1, 11_000), (2, 999)] {
            let input = map! { dept_id: dept_id, amount: amount, parent_id: parent.value("id") };
            seed(Child, input);
        }
        let opts = |dept_id: i64| {
            opts! { context: map! { shared: map! { dept_id: dept_id } }, authorize: true }
        };
        assert_eq!(ash::read(Child, opts(1)).unwrap().len(), 1);
        let loads = ["children", "children_total", "has_any_child"];
        let loaded = ash::load(parent, loads, opts(1)).unwrap();
        assert_eq!(loaded.related_list("children").len(), 1);
        assert_eq!(loaded["children_total"], Value::from(11_000));
        // Calculations do not authorize what they use.
        assert_eq!(loaded["has_any_child"], Value::from(true));
        let count = |amount: i64, dept_id: i64| {
            let filter = expr!(exists(children, amount == ^amount));
            ash::read(Query::from(Parent).filter_input(filter), opts(dept_id)).unwrap().len()
        };
        assert_eq!((count(11_000, 1), count(999, 1), count(999, 2)), (1, 0, 1));
        let trusted = Query::from(Parent).filter(expr!(exists(children, amount == 11_000)));
        assert_eq!(ash::read(trusted, opts(1)).unwrap().len(), 1);
    }
}

mod context_of_can {
    use super::*;

    domain! { pub TicketDomain; resources { resource Ticket } }
    secured! {
        TicketDomain Ticket {
            attributes { uuid_primary_key :id }
            actions {
                defaults [:read, create: [], update: []]
                action :ping, :boolean { run |_input, _context| Ok(true) }
            }
        } {
            policy always() {
                access_type :strict
                authorize_if context_equals([:shared, :ok], true)
            }
        }
    }

    #[test]
    fn replaces_the_one_of_the_subject() {
        let ticket = seed(Ticket, map! {});
        let context = |ok: bool| opts! { context: map! { shared: map! { ok: ok } } };
        let check = |build: &dyn Fn(Opts) -> ash::can::Checkable| {
            assert!(!ash::can(build(context(true)), Value::Nil, context(false)).unwrap());
            assert!(ash::can(build(context(false)), Value::Nil, context(true)).unwrap());
        };
        check(&|opts| Query::from(Ticket).for_read("read", map! {}, opts).into());
        check(&|opts| Changeset::for_create(Ticket, "create", map! {}, opts).into());
        check(&|opts| Changeset::for_update(&ticket, "update", map! {}, opts).into());
        check(&|opts| ActionInput::for_action(Ticket, "ping", map! {}, opts).into());

        let read = |built: bool, called: bool| {
            let query = Query::from(Ticket).for_read("read", map! {}, context(built));
            ash::read(query, context(called).authorize(true))
        };
        assert_forbidden(read(true, false));
        assert_eq!(read(false, true).unwrap().len(), 1);
    }
}

/// The filter of the policies turns into an error of the policies.
mod authorize_with_error {
    use super::*;

    domain! { pub ErrorDomain; resources { resource Post } }
    secured! {
        ErrorDomain Post {
            attributes {
                uuid_primary_key :id
                attribute :owner_id, :string, public?: true
            }
            actions {
                defaults [:destroy, create: :*, update: :*]
                read :read {
                    primary? true
                    pagination offset?: true, required?: false, countable: true
                }
            }
        } {
            policy action_type([:read, :update, :destroy]) {
                authorize_if expr(owner_id == ^actor(:id))
            }
        }
    }

    #[test]
    fn of_every_kind_of_action() {
        let post = seed(Post, map! { owner_id: "alice" });
        let query = || Query::from(Post).filter(expr!(id == ^post.value("id")));
        let opts = |id: &str| {
            opts! {
                actor: map! { id: id }, authorize_with: AuthorizeWith::Error, return_errors: true
            }
        };
        let is_policy_error = |error: &AshError| {
            assert!(error.has_kind(ErrorKind::Policy), "{error:?}");
            assert!(!error.has_kind(ErrorKind::Placeholder), "{error:?}");
        };
        is_policy_error(&assert_forbidden(ash::read(query(), opts("bob"))));
        let page = ash::page::PageOpts::new().limit(10).count(true);
        is_policy_error(&assert_forbidden(ash::read(query(), opts("bob").page(page))));
        for result in [
            ash::bulk_destroy(query(), "destroy", map! {}, opts("bob")),
            ash::bulk_update(query(), "update", map! {}, opts("bob")),
        ] {
            assert_eq!(result.status, ash::BulkStatus::Error);
            let errors = result.errors.unwrap();
            assert_eq!((errors.len(), errors[0].class()), (1, ErrorClass::Forbidden));
            is_policy_error(&errors[0]);
        }
        assert_eq!(ash::read(query(), opts("alice")).unwrap().len(), 1);
    }
}

/// Actions can give their own error.
mod error_messages {
    use super::*;

    domain! { pub MessageDomain; resources { resource Post } }
    secured! {
        MessageDomain Post {
            attributes { uuid_primary_key :id }
            actions {
                create :requires_admin {}
                create :explicit_forbid {}
                create :dynamic_text {}
                create :returns_error {}
                create :several_policies {}
                create :no_message {}
            }
        } {
            policy action(:requires_admin) {
                error_message "only admins can do this"
                authorize_if actor_attribute_equals(:is_admin, true)
            }
            policy action(:explicit_forbid) {
                error_message "explicit deny"
                forbid_if actor_attribute_equals(:banned, true)
                authorize_if always()
            }
            policy action(:dynamic_text) {
                error_message |_subject, context| {
                    format!("actor {:?} can't do that", context.actor)
                }
                authorize_if actor_attribute_equals(:is_admin, true)
            }
            policy action(:returns_error) {
                error_message |_subject, context| {
                    let kind = ErrorKind::Custom("CustomForbidden", ErrorClass::Forbidden);
                    AshError::new(kind).message(context.action.as_ref().unwrap().name.as_str())
                }
                authorize_if actor_attribute_equals(:is_admin, true)
            }
            policy action(:several_policies) {
                error_message "first: needs admin"
                authorize_if actor_attribute_equals(:is_admin, true)
            }
            policy action(:several_policies) {
                error_message "second: explicit deny"
                forbid_if actor_attribute_equals(:banned, true)
                authorize_if always()
            }
            policy action(:no_message) { authorize_if actor_attribute_equals(:is_admin, true) }
        }
    }

    #[test]
    fn of_the_responsible_policy() {
        let error = |action: &str, actor: Map| {
            assert_forbidden(ash::create_input(
                Post,
                map! {},
                opts! { action: action, actor: actor },
            ))
        };
        for (action, message) in [
            ("requires_admin", "only admins can do this"),
            ("dynamic_text", "\"u1\""),
            ("several_policies", "first: needs admin"),
            ("no_message", "forbidden"),
        ] {
            let error = error(action, map! { id: "u1", is_admin: false }).to_string();
            assert!(error.contains(message), "{error}");
        }
        let dynamic = error("dynamic_text", map! { id: "u1" }).to_string();
        assert!(dynamic.contains("can't do that"), "{dynamic}");
        let forbidden = error("explicit_forbid", map! { banned: true }).to_string();
        assert!(forbidden.contains("explicit deny"));
        let custom = error("returns_error", map! { is_admin: false });
        assert!(!custom.has_kind(ErrorKind::Policy));
        assert_eq!(custom.leaves()[0].message_text(), "returns_error");
    }
}
