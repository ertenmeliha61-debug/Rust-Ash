//! Policies in everyday use.

use super::*;
use ash::data_layer::ets::Ets;
use ash::policy::*;
use ash::resource::AuthorizeWith;

domain! {
    pub Domain;
    resources {
        resource User
        resource Organization
        resource Post
        resource Car
        resource CarUser
        resource Trip
        resource Tweet
        resource Foo
        resource Context {
            define :update_context, action: :update, args: [:name]
        }
        resource Always
        resource TwoFilters
        resource WithoutPolicies
        resource DoesNotApply
        resource StrictRead
        resource ForbidUnless
        resource ImpossibleCreate
        resource FailedFilter
        resource MixedActionTypes
        resource Conditional
        resource ConditionalAfterBypass
        resource BypassAndStrict
        resource BypassAndRead
        resource Hooks
        resource Initialized
    }
}

resource! {
    pub User, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    policies {
        policy action_type(:update) { authorize_if expr(id == ^actor(:id)) }
        policy action_type(:read) { authorize_if always() }
    }
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :admin, :boolean, public?: true
        attribute :manager, :boolean, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    aggregates {
        max :most_recent_car, :cars, :inserted_at { public? true }
    }
    calculations {
        calculate :restricted_from_driving, :boolean, expr(if is_nil(most_recent_car) { true } else { false }) {
            public? true
        }
        calculate :has_car, :boolean, expr(not is_nil(most_recent_car)) { public? true }
        calculate :post_texts, {:array, :string}, |records, _context| {
            let texts = |record: &Record| {
                Value::list(record.related_list("posts").iter().map(|post| post.value("text")))
            };
            Ok(records.iter().map(texts).collect::<Vec<Value>>())
        } {
            load posts: [:text]
        }
    }
    relationships {
        belongs_to :organization, Organization, public?: true
        has_many :posts, Post { destination_attribute :author_id  public? true }
        many_to_many :cars, Car {
            public? true
            through CarUser
            source_attribute_on_join_resource :user_id
            destination_attribute_on_join_resource :car_id
        }
    }
}

resource! {
    pub Organization, domain: Domain, data_layer: Ets;

    ets { private? true }
    attributes { uuid_primary_key :id }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        has_many :users, User, public?: true
        has_many :posts, Post, public?: true
        belongs_to :owner, User, public?: true
    }
}

resource! {
    pub Post, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    policies {
        policy action_type(:read) {
            description "You can read a post if you created it or if you own the organization"
            authorize_if expr(author.id == ^actor(:id))
            authorize_if expr(organization.owner_id == ^actor(:id))
        }
        policy action_type(:create) {
            description "Admins and managers can create posts"
            authorize_if actor_attribute_equals(:admin, true)
            authorize_if actor_attribute_equals(:manager, true)
        }
        policy action(:say_hello) {
            authorize_if expr(^actor(:admin) == true)
            forbid_if expr(^arg(:from_an_admin?))
            authorize_if always()
        }
    }
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :text, :string { public? true  allow_nil? false }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        action :say_hello, :string {
            argument :to, :string, allow_nil?: false
            argument :from_an_admin?, :boolean, allow_nil?: false, default: false
            run |input, _context| Ok(format!("Hello {}!", input.get_argument("to")))
        }
    }
    relationships {
        belongs_to :organization, Organization, public?: true
        belongs_to :author, User, public?: true
    }
}

/// Fails the test when it is evaluated.
struct Unreachable;
impl SimpleCheck for Unreachable {
    fn describe(&self) -> String {
        "should not be reachable".into()
    }
    fn matches(&self, _: &Value, _: &PolicyState) -> Result<bool> {
        panic!("this should not be reachable")
    }
}

resource! {
    pub Car, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            argument :users, {:array, :uuid}
            change manage_relationship(:users, type: :append_and_remove)
        }
        create :authorize_unless {}
        read :with_pagination { pagination offset?: true }
    }
    attributes {
        uuid_primary_key :id
        attribute :active, :boolean, default: true, public?: true
        timestamps()
    }
    policies {
        policy action(:authorize_unless) {
            authorize_if never()
            authorize_unless never()
            authorize_if never()
        }
        // Decided without an actor, so the read is filtered with `false`.
        policy action(:with_pagination) {
            authorize_if expr(^actor(:admin) == true)
        }
        policy action_type([:update, :destroy]) {
            authorize_if expr(exists(users, id == ^actor(:id)))
        }
        policy_group action_type(:read) {
            policy { authorize_if expr(exists(users, id == ^actor(:id))) }
            policy [expr(active != true)] { forbid_if always() }
        }
        // Conditions after one that is false are not evaluated.
        policy [action_type(:read), never(), simple_check(Unreachable)] {
            authorize_if simple_check(Unreachable)
        }
        policy [action_type(:read), always()] { authorize_if always() }
        policy action_type([]) { authorize_if always() }
    }
    relationships {
        many_to_many :users, User {
            public? true
            through CarUser
            source_attribute_on_join_resource :car_id
            destination_attribute_on_join_resource :user_id
        }
    }
}

resource! {
    pub CarUser, domain: Domain, data_layer: Ets;

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :user, User, public?: true
        belongs_to :car, Car, public?: true
    }
}

resource! {
    pub Trip, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    policies {
        policy action_type(:read) { authorize_if expr(car.users.id == ^actor(:id)) }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :car, Car, public?: true }
}

fn bar(state: &PolicyState) -> i128 {
    state.changeset().unwrap().get_argument("bar").as_int().unwrap()
}

resource! {
    pub Tweet, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :set_user {
            argument :user_id, :uuid, allow_nil?: false
            change atomic_update(:user_id, expr(^arg(:user_id)))
        }
        update :set_missing_user {
            argument :default_id, :uuid
            change atomic_update(:user_id, expr(user_id || ^arg(:default_id)))
        }
        create :create_foo { argument :foo, :string }
        create :create_bar { argument :bar, :integer, allow_nil?: false }
    }
    attributes { uuid_primary_key :id }
    policies {
        bypass expr(^actor(:admin)) { authorize_if always() }
        policy action_type([:read, :update, :destroy]) {
            authorize_if expr(user_id == ^actor(:id))
        }
        policy action(:create) { authorize_if relating_to_actor(:user) }
        policy action([:set_user, :set_missing_user]) { authorize_if relating_to_actor(:user) }
        policy action(:create_foo) { authorize_if expr(is_foo(foo: ^arg(:foo))) }
        policy action(:create_bar) {
            authorize_if matches("bar is big", |_actor, state| bar(state) > 5)
            authorize_if matches("bar is even", |_actor, state| bar(state) % 2 == 0)
        }
    }
    calculations {
        calculate :is_foo, :boolean, expr(^arg(:foo) == "foo") {
            public? true
            argument :foo, :string, allow_nil?: false
        }
    }
    relationships { belongs_to :user, User, public?: true }
}

resource! {
    pub Foo, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    policies {
        policy action_type(:create) { authorize_if changing_attributes(name: [to: "Foo"]) }
        policy action_type(:update) {
            authorize_if changing_attributes(name: [from: "Foo", to: "Bar"])
        }
        policy action_type(:read) { authorize_if always() }
    }
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub Context, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type([:read, :update]) {
            authorize_if expr(^context(:name) == name)
            authorize_if relates_to_actor_via(:user)
        }
    }
    ets { private? true }
    relationships { belongs_to :user, User, public?: true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        update :update {
            require_atomic? false
            argument :name, :string
            change before_action(|changeset, _context| {
                let name = changeset.get_argument("name");
                changeset.force_change_attribute("name", name)
            })
        }
    }
}

resource! {
    pub Always, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions { defaults [:read, create: [:user_id]] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :user, User }
    policies {
        policy relates_to_actor_via(:user) { authorize_if always() }
        policy always() { access_type :strict  forbid_if always() }
    }
}

resource! {
    pub TwoFilters, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];

    ets { private? true }
    actions { defaults [:read, create: [:user_id, :user2_id]] }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :user, User
        belongs_to :user2, User
    }
    policies {
        policy relates_to_actor_via(:user) { authorize_if always() }
        policy relates_to_actor_via(:user2) { authorize_if always() }
    }
}

resource! {
    pub WithoutPolicies, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:create, :read] }
}

resource! {
    pub DoesNotApply, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:create, :read] }
    policies { policy never() { authorize_if always() } }
}

resource! {
    pub StrictRead, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:create, :read] }
    policies {
        policy action_type(:read) {
            access_type :strict
            authorize_if actor_attribute_equals(:admin, true)
        }
        policy action_type(:read) { authorize_if expr(id == ^actor(:id)) }
    }
}

resource! {
    pub ForbidUnless, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:create, :read] }
    policies {
        policy action_type(:read) {
            access_type :strict
            forbid_unless actor_attribute_equals(:role, :admin)
            authorize_if actor_attribute_equals(:has_read_permission, true)
        }
    }
}

resource! {
    pub ImpossibleCreate, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_simple }
    attributes { uuid_primary_key :id }
    actions { defaults [:create, :read] }
    policies {
        policy action(:create) { authorize_if expr(self.id == ^actor(:id)) }
    }
    relationships {
        belongs_to :self, ImpossibleCreate {
            define_attribute? false
            source_attribute :id
            destination_attribute :id
        }
    }
}

struct OldEnoughToDrink;
impl FilterCheck for OldEnoughToDrink {
    fn describe(&self) -> Option<String> {
        Some("is old enough to drink".into())
    }
    fn filter(&self, _: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(expr!(age > 21))
    }
}
struct OldEnoughToDrinkWhenWriting;
impl FilterCheck for OldEnoughToDrinkWhenWriting {
    fn describe(&self) -> Option<String> {
        Some("is old enough to drink when writing".into())
    }
    fn filter(&self, _: &Value, state: &PolicyState) -> Result<Expr> {
        let reads = state.action.type_ == ash::resource::ActionType::Read;
        Ok(if reads { true.into() } else { expr!(age > 21) })
    }
}

resource! {
    pub FailedFilter, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :age, :integer
    }
    actions {
        defaults [:create, :read, :update]
        update :update_by_action_type {}
    }
    policies {
        policy action(:create) { authorize_if always() }
        policy action(:update) {
            authorize_if filter_check(OldEnoughToDrink)
            authorize_if expr(id == ^actor(:id))
            authorize_if relates_to_actor_via(:self)
        }
        policy action(:update_by_action_type) {
            authorize_if filter_check(OldEnoughToDrinkWhenWriting)
        }
    }
    relationships {
        belongs_to :self, FailedFilter {
            define_attribute? false
            source_attribute :id
            destination_attribute :id
        }
    }
}

resource! {
    pub MixedActionTypes, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
    }
    actions { defaults [:read, :destroy, create: [:name], update: [:name]] }
    policies {
        policy action_type([:create, :read, :update, :destroy]) { authorize_if actor_present() }
    }
}

struct ConditionalAccess;
impl FilterCheck for ConditionalAccess {
    fn filter(&self, actor: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(match actor.field("level").as_text() {
            Some("full") => true.into(),
            Some("partial") => expr!(access_level != :confidential),
            _ => false.into(),
        })
    }
}

macro_rules! conditional {
    ($name:ident { $($policies:tt)* }) => {
        resource! {
            pub $name, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                uuid_primary_key :id
                attribute :access_level, :atom, public?: true
            }
            actions { defaults [:read, create: [:access_level]] }
            policies { $($policies)* }
        }
    };
}
conditional!(Conditional {
    policy action_type(:read) { authorize_if filter_check(ConditionalAccess) }
    bypass actor_attribute_equals(:super_admin, true) { authorize_if always() }
});
conditional!(ConditionalAfterBypass {
    bypass actor_attribute_equals(:super_admin, true) { authorize_if always() }
    policy action_type(:read) { authorize_if filter_check(ConditionalAccess) }
});

resource! {
    pub BypassAndStrict, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: [:name]] }
    policies {
        bypass always() { authorize_if actor_attribute_equals(:admin, true) }
        policy action_type(:read) {
            access_type :strict
            authorize_if actor_attribute_equals(:admin, true)
        }
    }
}

resource! {
    pub BypassAndRead, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: [:name]] }
    policies {
        bypass always() { authorize_if actor_attribute_equals(:admin, true) }
        policy action_type(:read) { authorize_if always() }
    }
}

thread_local! {
    static HOOKS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(vec![]) };
}
fn hook(name: &'static str) {
    HOOKS.with_borrow_mut(|hooks| hooks.push(name));
}
fn take_hooks() -> Vec<&'static str> {
    HOOKS.take()
}

resource! {
    pub Hooks, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, create: [:name]]
        update :with_hooks {
            accept [:name]
            require_atomic? false
            change before_transaction(|changeset, _context| {
                hook("before_transaction");
                Ok(changeset)
            })
            change after_transaction(|_changeset, result, _context| result)
        }
        update :without_after_transaction {
            accept [:name]
            require_atomic? false
            change before_transaction(|changeset, _context| {
                hook("before_transaction");
                Ok(changeset)
            })
        }
        read :read_with_hooks {
            prepare |query, _context| query
                .before_transaction(|query| {
                    hook("before_transaction");
                    Ok(query)
                })
                .around_transaction(|query, run| {
                    hook("around_transaction");
                    run(query)
                })
                .after_transaction(|_query, result| {
                    hook("after_transaction");
                    result
                })
        }
        action :generic_with_hooks, :boolean {
            prepare |input: ActionInput, _context| input
                .before_transaction(|input| {
                    hook("before_transaction");
                    Ok(input)
                })
                .around_transaction(|input, run| {
                    hook("around_transaction");
                    run(input)
                })
                .after_transaction(|_input, result| {
                    hook("after_transaction");
                    result
                })
            run |_input, _context| Ok(true)
        }
    }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy action(:read_with_hooks) { access_type :strict  authorize_if actor_present() }
        policy action_type(:create) { authorize_if always() }
    }
}

fn user() -> Record {
    seed(User, map! {})
}
fn admin() -> Record {
    seed(User, map! { admin: true })
}
fn read_as(resource: impl Into<Query>, actor: impl Into<Value>) -> Result<Vec<Record>> {
    ash::read(resource, opts! { actor: actor }).map(|results| results.into_iter().collect())
}
fn report_of(error: &AshError) -> String {
    report::report(error)
}

#[test]
fn errors_explain_that_there_are_no_policies() {
    let text = report_of(&assert_forbidden(ash::read(WithoutPolicies, ())));
    let expected = format!(
        "No policies defined on `{:?}` or `{:?}` that applied.",
        Domain::domain(),
        WithoutPolicies::resource()
    );
    assert!(text.contains(&expected), "{text}");

    let text = report_of(&assert_forbidden(ash::read(DoesNotApply, ())));
    assert!(text.contains("No policy conditions applied to this request"), "{text}");
}

#[test]
fn a_create_that_can_not_match_the_filter_is_forbidden_after_the_insert() {
    let actor = map! { id: ash::uuid::generate() };
    assert_forbidden(ash::create_input(ImpossibleCreate, map! {}, opts! { actor: actor }));
    assert_eq!(ash::count(ImpossibleCreate, opts! { authorize: false }).unwrap(), 0);
}

#[test]
fn breakdowns_show_the_filters_of_checks() {
    let id = ash::uuid::generate();
    let actor = map! { id: id.clone() };
    let record = ash::create_input(FailedFilter, map! {}, opts! { actor: actor.clone() }).unwrap();

    let result = ash::update_input(&record, map! {}, opts! { actor: actor.clone() });
    let text = report_of(&assert_forbidden(result));
    assert!(text.contains(&format!("Actor: %{{id: {id:?}}}")), "{text}");
    assert!(text.contains("authorize if: is old enough to drink | age > 21 | ? | 🔎"), "{text}");
    assert!(text.contains(&format!("authorize if: id == {id:?} | ? | 🔎")), "{text}");

    let by_type = opts! { actor: actor, action: "update_by_action_type" };
    let text = report_of(&assert_forbidden(ash::update_input(&record, map! {}, by_type)));
    assert!(
        text.contains("authorize if: is old enough to drink when writing | age > 21"),
        "{text}"
    );
}

#[test]
fn forbid_unless_comes_before_authorize_if() {
    let actor = map! { role: atom!("viewer"), has_read_permission: true };
    assert!(!ash::can((ForbidUnless, "read"), actor, ()).unwrap());
    let actor = map! { role: atom!("admin"), has_read_permission: true };
    assert!(ash::can((ForbidUnless, "read"), actor, ()).unwrap());
}

#[test]
fn strict_policies_do_not_become_filters() {
    let record = seed(StrictRead, map! {});
    let actor = |admin: bool, id: Value| map! { id: id, admin: admin };
    assert_forbidden(read_as(StrictRead, actor(false, record.value("id"))));
    let other = ash::uuid::generate();
    assert_eq!(read_as(StrictRead, actor(true, other.into())).unwrap().len(), 0);
    assert_eq!(read_as(StrictRead, actor(true, record.value("id"))).unwrap().len(), 1);

    seed(BypassAndStrict, map! { name: "a" });
    seed(BypassAndStrict, map! { name: "b" });
    assert_eq!(read_as(BypassAndStrict, admin()).unwrap().len(), 2);
    assert_forbidden(read_as(BypassAndStrict, user()));
}

#[test]
fn a_bypass_with_a_condition_skips_later_filters() {
    let tweet = seed(Tweet, map! {});
    let (user, admin) = (user(), admin());
    assert_eq!(read_as(Tweet, &admin).unwrap().len(), 1);
    assert_eq!(read_as(Tweet, &user).unwrap().len(), 0);

    // A record can be given to find out whether it can be read.
    assert!(ash::can((Query::from(Tweet), "read"), &admin, ()).unwrap());
    assert!(ash::can((Query::from(Tweet), "read", map! {}), &user, ()).unwrap());
    assert!(ash::can((&tweet, "read"), &admin, ()).unwrap());
    assert!(!ash::can((&tweet, "read"), &user, ()).unwrap());
}

struct NameScope(&'static str);
impl ash::Scope for NameScope {
    fn context(&self) -> Option<Map> {
        Some(map! { name: self.0 })
    }
}

#[test]
fn can_uses_the_context_of_a_scope() {
    let record = seed(Context, map! { name: "Foo" });
    let admin = admin();
    let can = |scope| ash::can((&record, "read"), &admin, opts! { scope: scope }).unwrap();
    assert!(can(NameScope("Foo")));
    assert!(!can(NameScope("Bar")));

    let read = || CanCheck::from((&record, "read"));
    let all = |scope| ash::can_do_all([read(), read()], &admin, opts! { scope: scope }).unwrap();
    assert!(all(NameScope("Foo")));
    assert!(!all(NameScope("Bar")));
}

use ash::can::CanCheck;

#[test]
fn can_do_all() {
    let viewer = map! { role: atom!("viewer"), has_read_permission: true };
    let admin_role = map! { role: atom!("admin"), has_read_permission: true };
    let mixed = [(MixedActionTypes, "read"), (MixedActionTypes, "create")];
    assert!(ash::can_do_all(mixed, map! { id: "user" }, ()).unwrap());
    let checks = || [(ForbidUnless, "read"), (ForbidUnless, "create")];
    assert!(!ash::can_do_all(checks(), viewer.clone(), ()).unwrap());
    assert_eq!(ash::can_do_each(checks(), admin_role, ()).unwrap(), [Some(true), Some(false)]);
    assert_eq!(ash::can_do_each(checks(), viewer.clone(), ()).unwrap(), [Some(false); 2]);
    assert_eq!(
        ash::can_do_each(checks(), viewer, opts! { short_circuit: true }).unwrap(),
        [Some(false)]
    );

    let (user, admin) = (user(), admin());
    let own = seed(Tweet, map! { user_id: user.value("id") });
    let other = seed(Tweet, map! { user_id: admin.value("id") });
    let read =
        |tweet: &Record| CanCheck::with_opts((Tweet, "read"), opts! { data: vec![tweet.clone()] });
    assert_eq!(
        ash::can_do_each([read(&own), read(&other)], &user, ()).unwrap(),
        [Some(true), Some(false)]
    );
}

fn create_as(
    resource: impl Into<Resource>,
    action: &str,
    input: Map,
    actor: &Record,
) -> Result<Record> {
    ash::create_input(resource, input, opts! { action: action, actor: actor })
}

#[test]
fn arguments_in_expressions() {
    let (user, admin) = (user(), admin());
    let create = |foo: &str| {
        create_as(Tweet, "create_foo", map! { foo: foo, user_id: admin.value("id") }, &user)
    };
    create("foo").unwrap();
    assert_forbidden(create("bar"));
}

#[test]
fn functions_as_checks() {
    let user = user();
    let create = |bar: i32| create_as(Tweet, "create_bar", map! { bar: bar }, &user);
    create(2).unwrap();
    create(9).unwrap();
    let text = report_of(&assert_forbidden(create(1)));
    assert!(text.contains("authorize if: bar is big | ✘ | ⬇"), "{text}");
}

#[test]
fn filters_on_writes() {
    let (user, other) = (user(), user());
    ash::update_input(&user, map! {}, opts! { actor: &user }).unwrap();
    assert_forbidden(ash::update_input(&user, map! {}, opts! { actor: &other }));
}

struct UserScope(Record);
impl ash::Scope for UserScope {
    fn actor(&self) -> Option<Value> {
        Some(self.0.clone().into())
    }
}

#[test]
fn relating_to_the_actor() {
    let user = user();
    let to = |id: Value| map! { user_id: id };
    let stranger = || Value::from(ash::uuid::generate());
    create_as(Tweet, "create", to(user.value("id")), &user).unwrap();
    assert_forbidden(create_as(Tweet, "create", to(stranger()), &user));

    // The actor can come from a scope.
    let in_scope = |id: Value| {
        ash::create_input(Tweet, to(id), opts! { authorize: true, scope: UserScope(user.clone()) })
    };
    in_scope(user.value("id")).unwrap();
    assert_forbidden(in_scope(stranger()));

    let tweet = seed(Tweet, to(user.value("id")));
    let set_user =
        |id: Value| ash::update_input(&tweet, to(id), opts! { action: "set_user", actor: &user });
    set_user(user.value("id")).unwrap();
    assert_forbidden(set_user(stranger()));

    let set_all = |id: Value| {
        let opts =
            opts! { actor: &user, authorize_with: AuthorizeWith::Error, return_errors: true };
        ash::bulk_update(Query::from(Tweet), "set_user", to(id), opts)
    };
    assert_eq!(set_all(user.value("id")).status, ash::BulkStatus::Success);
    let failed = set_all(stranger());
    assert_eq!(failed.status, ash::BulkStatus::Error);
    assert_eq!(failed.errors.unwrap()[0].class(), ErrorClass::Forbidden);

    // The value is only known to the data layer.
    let input = || map! { default_id: stranger() };
    let opts = opts! { action: "set_missing_user", actor: &user };
    ash::update_input(&tweet, input(), opts).unwrap();
    let opts = opts! { actor: &user, authorize_with: AuthorizeWith::Error, return_errors: true };
    let result = ash::bulk_update(Query::from(Tweet), "set_missing_user", input(), opts);
    assert_eq!(result.status, ash::BulkStatus::Success, "{:?}", result.errors);
}

#[test]
fn relating_through_managed_input() {
    let user = user();
    let relate = |to: &Record| {
        let opts = ash::changeset::ManageOpts::of_type(ash::changeset::ManageType::AppendAndRemove);
        let changeset = Changeset::for_create(Tweet, "create", map! {}, ())
            .manage_relationship("user", to, opts);
        ash::can(changeset, &user, ()).unwrap()
    };
    assert!(relate(&user));
    assert!(!relate(&admin()));
}

#[test]
fn strict_checks_of_changesets() {
    let user = user();
    let domain = Domain::domain();
    let own = seed(Tweet, map! { user_id: user.value("id") });
    let update = |tweet: &Record| Changeset::for_update(tweet, "update", map! {}, ());
    let actor = Value::from(&user);
    assert_eq!(info::strict_check(&actor, update(&own), domain).unwrap(), Some(true));
    let orphan = seed(Tweet, map! {});
    let nobody = Value::from(user.with("id", Value::Nil));
    assert_eq!(info::strict_check(&nobody, update(&orphan), domain).unwrap(), Some(false));
}

#[test]
fn filters_on_related_data() {
    let (user, other) = (user(), user());
    assert_forbidden(create_as(Post, "create", map! { text: "foo" }, &other));

    let organization = seed(Organization, map! { owner_id: user.value("id") });
    let own = seed(Post, map! { author_id: user.value("id"), text: "aaa" });
    let owned = seed(Post, map! { organization_id: organization.value("id"), text: "bbb" });
    seed(Post, map! { text: "invalid" });
    assert_eq!(ids(read_as(Post, &user).unwrap()), sorted_ids(&[&own, &owned]));
    assert_eq!(read_as(Trip, &user).unwrap().len(), 0);
}

#[test]
fn authorize_with_error() {
    let user = user();
    let own = seed(Post, map! { author_id: user.value("id"), text: "aaa" });
    let other = seed(Post, map! { text: "invalid" });
    assert_eq!(ids(read_as(Post, &user).unwrap()), sorted_ids(&[&own]));

    let opts = || opts! { actor: &user, authorize_with: AuthorizeWith::Error };
    let error = assert_forbidden(ash::read(Post, opts()));
    assert!(error.has_kind(ErrorKind::Policy), "{error:?}");
    ash::get(Post, own.value("id"), opts()).unwrap();
    assert_forbidden(ash::get(Post, other.value("id"), opts()));
}

#[test]
fn calculations_load_without_policies() {
    let (user, other) = (user(), user());
    seed(Post, map! { author_id: user.value("id"), text: "aaa" });
    let loaded = ash::load(user, "post_texts", opts! { actor: &other }).unwrap();
    assert_eq!(loaded["post_texts"], list!["aaa"]);
}

#[test]
fn queries_that_are_applied_to_records_authorize_what_they_load() {
    let (user, admin) = (user(), admin());
    seed(Post, map! { author_id: user.value("id"), text: "aaa" });
    let count = |opts: Opts| {
        let query = Query::from(User).load("posts");
        let users = query.apply_to(vec![user.clone()], opts).unwrap();
        users[0].related_list("posts").len()
    };
    assert_eq!(count(opts! { actor: &user }), 1);
    assert_eq!(count(opts! { actor: &admin }), 0);
    assert_eq!(count(opts! { authorize: false }), 1);
}

#[test]
fn authorize_unless_between_other_checks() {
    create_as(Car, "authorize_unless", map! {}, &user()).unwrap();
}

#[test]
fn generic_actions() {
    let say_hello = |actor: &Record| {
        let input = map! { "from_an_admin?": true, to: "Fred" };
        let input = ActionInput::for_action(Post, "say_hello", input, opts! { actor: actor });
        ash::run_action(input, ())
    };
    assert_forbidden(say_hello(&user()));
    assert_eq!(say_hello(&admin()).unwrap(), Value::from("Hello Fred!"));
}

#[test]
fn many_to_many() {
    let user = user();
    let own = seed(Car, map! { users: list![user.value("id")] });
    let other = seed(Car, map! {});
    let find = |car: &Record| {
        read_as(Query::from(Car).filter(expr!(id == ^car.value("id"))), &user).unwrap()
    };
    assert_eq!(find(&other).len(), 0);
    assert_eq!(ids(find(&own)), sorted_ids(&[&own]));
    // Forbidden by the policy inside of the group that applies to inactive cars.
    let inactive = seed(Car, map! { users: list![user.value("id")], active: false });
    assert_eq!(find(&inactive).len(), 0);
}

#[test]
fn calculations_that_use_aggregates() {
    let user = user();
    seed(Car, map! { users: list![user.value("id")], active: false });
    let load = |authorize: bool, actor: Value| {
        let opts = opts! { authorize: authorize, actor: actor };
        let user = ash::load(user.clone(), ["restricted_from_driving", "has_car"], opts).unwrap();
        (user.value("restricted_from_driving"), user.value("has_car"))
    };
    for actor in [Value::Nil, Value::from(&user)] {
        assert_eq!(load(false, actor.clone()), (false.into(), true.into()));
        assert_eq!(load(true, actor), (true.into(), false.into()));
    }
}

#[test]
fn changing_attributes_to_a_value() {
    let create = |name: &str| ash::create_input(Foo, map! { name: name }, ());
    let foo = create("Foo").unwrap();
    assert_forbidden(create("Bar"));

    let update = |record: &Record, name: &str| ash::update_input(record, map! { name: name }, ());
    assert_forbidden(update(&foo, "Baz"));
    let bar = update(&foo, "Bar").unwrap();
    assert_forbidden(update(&bar, "Bar"));
}

#[test]
fn context_in_expressions() {
    let record = ash::create_input(Context, map! { name: "Foo" }, ()).unwrap();
    let read = |name: &str| {
        let opts = opts! { context: map! { name: name }, authorize: true };
        ash::read(Context, opts).unwrap().len()
    };
    assert_eq!((read("Foo"), read("Bar")), (1, 0));

    let opts = opts! { action: "update", context: map! { name: "Foo" }, authorize: true };
    let updated = ash::update_input(&record, map! { name: "Bar" }, opts).unwrap();
    assert_eq!(updated["name"], Value::from("Bar"));
    let opts = opts! { action: "update", context: map! { name: "Foo" }, authorize: true };
    assert_forbidden(ash::update_input(&updated, map! { name: "Baz" }, opts));

    let opts = opts! { context: map! { name: "Bar" }, actor: Value::Nil, authorize: true };
    let updated = Domain::update_context(updated.value("id"), "Foo", (), opts).unwrap();
    assert_eq!(updated["name"], Value::from("Foo"));
}

#[test]
fn a_final_policy_that_always_forbids() {
    let user = user();
    seed(Always, map! { user_id: user.value("id") });
    assert_forbidden(read_as(Always, &user));
}

#[test]
fn two_filters_as_conditions() {
    let (one, two) = (user(), user());
    let first = seed(TwoFilters, map! { user_id: one.value("id") });
    let second = seed(TwoFilters, map! { user2_id: two.value("id") });
    assert_eq!(ids(read_as(TwoFilters, &one).unwrap()), sorted_ids(&[&first]));
    assert_eq!(ids(read_as(TwoFilters, &two).unwrap()), sorted_ids(&[&second]));
}

#[test]
fn a_bypass_for_admins_does_not_allow_others() {
    let (user, admin) = (user(), admin());
    let create = |actor: &Record| create_as(BypassAndRead, "create", map! { name: "a" }, actor);
    assert_forbidden(create(&user));
    create(&admin).unwrap();
    assert_eq!(read_as(BypassAndRead, &user).unwrap().len(), 1);
    assert_eq!(read_as(BypassAndRead, &admin).unwrap().len(), 1);
}

/// A streamed bulk update runs the hooks of each record.
#[test]
fn hooks_of_bulk_updates_that_are_not_authorized() {
    use ash::resource::BulkStrategy::*;
    seed(Hooks, map! { name: "test" });
    for action in ["with_hooks", "without_after_transaction"] {
        let opts = opts! {
            authorize: true,
            authorize_changeset_with: AuthorizeWith::Filter,
            return_errors: true,
            return_records: true,
            strategy: &[Atomic, Stream, AtomicBatches],
            allow_stream_with: ash::opts::StreamStrategy::FullRead,
        };
        let result = ash::bulk_update(Query::from(Hooks).limit(1), action, map! {}, opts);
        assert_eq!(result.status, ash::BulkStatus::Error);
        assert_eq!(result.errors.unwrap()[0].class(), ErrorClass::Forbidden);
        assert_eq!(take_hooks(), [""; 0]);
    }
}

#[test]
fn hooks_outside_of_the_transaction() {
    let record = seed(Hooks, map! { name: "test" });
    // No policy applies to updates.
    let opts = opts! { action: "with_hooks", authorize: true };
    assert_forbidden(ash::update_input(&record, map! {}, opts));
    assert_eq!(take_hooks(), [""; 0]);

    let input = ActionInput::for_action(Hooks, "generic_with_hooks", map! {}, ());
    assert_forbidden(ash::run_action(input, opts! { authorize: true }));
    assert_eq!(take_hooks(), [""; 0]);

    let read = |opts: Opts| {
        ash::read(Query::new(Hooks::resource()).for_read("read_with_hooks", map! {}, ()), opts)
    };
    let error = assert_forbidden(read(opts! { authorize: true }));
    assert!(matches!(error.data().subject.as_deref(), Some(ash::Subject::Query(_))));
    // Hooks after the transaction run for a read that failed too.
    let hooks = take_hooks();
    assert!(!hooks.contains(&"around_transaction") && hooks.contains(&"after_transaction"));
    assert_eq!(read(opts! { authorize: true, actor: map! { id: 1 } }).unwrap().len(), 1);
    let mut hooks = take_hooks();
    hooks.sort();
    assert_eq!(hooks, ["after_transaction", "around_transaction", "before_transaction"]);
}

#[test]
fn actor_presence() {
    seed(MixedActionTypes, map! { name: "Joe" });
    assert_eq!(read_as(MixedActionTypes, atom!("bob")).unwrap().len(), 1);
    assert_forbidden(ash::read(MixedActionTypes, ()));
}

#[test]
fn filter_checks_with_fixed_results() {
    let super_admin = || map! { super_admin: true, level: atom!("none") };
    for resource in [Conditional::resource(), ConditionalAfterBypass::resource()] {
        let public = seed(resource, map! { access_level: atom!("public") });
        let confidential = seed(resource, map! { access_level: atom!("confidential") });
        let read = |actor: Map| read_as(resource, actor).map(ids);
        let both = sorted_ids(&[&public, &confidential]);
        assert_eq!(read(map! { level: atom!("full") }).unwrap(), both);
        assert_eq!(read(map! { level: atom!("partial") }).unwrap(), sorted_ids(&[&public]));
        assert_forbidden(read(map! { level: atom!("none") }));
        // A bypass is about the policies after it.
        if resource == ConditionalAfterBypass::resource() {
            assert_eq!(read(super_admin()).unwrap(), both);
        } else {
            assert_forbidden(read(super_admin()));
        }
    }
}

struct WithInit {
    required_option: bool,
}
impl SimpleCheck for WithInit {
    fn opts(&self) -> Keyword {
        kw! { required_option: self.required_option }
    }
    fn init(&self) -> Result<()> {
        if self.required_option { Ok(()) } else { Err("required_option is required".into()) }
    }
    fn describe(&self) -> String {
        "check with init".into()
    }
    fn matches(&self, _: &Value, _: &PolicyState) -> Result<bool> {
        Ok(self.required_option)
    }
}
resource! {
    pub Initialized, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:create, :read] }
    policies {
        policy action_type(:read) { authorize_if simple_check(WithInit { required_option: true }) }
        policy action_type(:create) { authorize_if always() }
    }
}

#[test]
fn invalid_options_of_checks() {
    seed(Initialized, map! {});
    assert_eq!(read_as(Initialized, map! { id: "test" }).unwrap().len(), 1);

    let mut dsl = Initialized::dsl();
    dsl.name = atom!("policy.simple.NotInitialized");
    let check = simple_check(WithInit { required_option: false });
    let error = dsl.add(Policy::new(vec![]).authorize_if(check)).build().unwrap_err();
    assert!(error.to_string().contains("required_option is required"), "{error}");
}
