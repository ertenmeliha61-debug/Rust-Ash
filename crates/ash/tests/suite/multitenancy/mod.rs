//! Tests for multitenancy: which records can be seen and changed with which tenant.

mod manual;
mod modes;
mod upserts;

use crate::support::{assert_error, id};
use ash::CalculationContext;
use ash::prelude::*;
use ash::resource::calculation::Calculation;

domain! { pub TenancyDomain; resources { allow_unregistered? true } }

resource! {
    pub TenancyUser, domain: TenancyDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    policies {
        policy action(:has_policies) { authorize_if relates_to_actor_via(:self) }
        policy action([:bypass_with_policy, :bypass_all_with_policy]) {
            authorize_if matches("has a tenant", |_, state| {
                state.query().is_some_and(|query| query.tenant.is_some())
            })
        }
        policy always() { authorize_if always() }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :has_policies
        read :allow_global { multitenancy :allow_global }
        read :bypass { multitenancy :bypass }
        read :bypass_all { multitenancy :bypass_all }
        read :bypass_with_policy { multitenancy :bypass }
        read :bypass_all_with_policy { multitenancy :bypass_all }
        create :create_bypass { multitenancy :bypass }
        create :create_allow_global { multitenancy :allow_global }
        update :update_bypass { multitenancy :bypass }
        update :update_allow_global { multitenancy :allow_global }
        destroy :destroy_bypass { multitenancy :bypass }
        destroy :destroy_allow_global { multitenancy :allow_global }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :org_id, :string, public?: true
    }
    calculations {
        calculate :name_lower, :string, expr(string_downcase(name)), public?: true
        calculate :name_lower_bypass, :string, expr(string_downcase(name)), public?: true,
            multitenancy: :bypass
        calculate :name_lower_allow_global, :string, expr(string_downcase(name)), public?: true,
            multitenancy: :allow_global
        calculate :post_count, :integer, PostCount, public?: true, multitenancy: :bypass
    }
    relationships {
        has_many :posts, TenancyPost, destination_attribute: :author_id, public?: true
        has_one :self, TenancyUser, destination_attribute: :id, source_attribute: :id
    }
}
resource! {
    pub TenancyPost, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        has_many :likes, TenancyLike, destination_attribute: :post_id, public?: true
        belongs_to :author, TenancyUser, public?: true
    }
}
resource! {
    pub TenancyLike, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :org_id, :string, public?: true }
    relationships { belongs_to :post, TenancyPost, public?: true }
}
resource! {
    pub TenancyComment, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context  global? false }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :allow_global { multitenancy :allow_global }
        read :bypass { multitenancy :bypass }
        create :create_bypass { multitenancy :bypass }
        create :create_allow_global { multitenancy :allow_global }
        update :update_bypass { multitenancy :bypass }
        update :update_allow_global { multitenancy :allow_global }
        destroy :destroy_bypass { multitenancy :bypass }
        destroy :destroy_allow_global { multitenancy :allow_global }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :org_id, :string, public?: true
    }
    calculations {
        calculate :name_lower_bypass, :string, expr(string_downcase(name)), public?: true,
            multitenancy: :bypass
    }
}
resource! {
    pub TenancyTenant, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { integer_primary_key :id, writable?: true, public?: true }
}
resource! {
    pub TenancyThing, domain: TenancyDomain, data_layer: Ets;
    ets { private? true }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
        parse_attribute |tenant| Value::from(format!("tenant_{tenant}"))
    }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :name, :string, public?: true
    }
    relationships { belongs_to :other_thing, TenancyThing, public?: true }
    calculations {
        calculate :other_thing_name, :string, OtherThingName, public?: true
        calculate :other_thing_name_reversed, :string, OtherThingNameReversed, public?: true
    }
}

struct PostCount;
impl Calculation for PostCount {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        "posts".into()
    }
    fn calculate(&self, users: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(users.iter().map(|user| user.related_list("posts").len().into()).collect()))
    }
}
struct OtherThingName;
impl Calculation for OtherThingName {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ("other_thing", "name").into()
    }
    fn calculate(&self, things: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(things.iter().map(|thing| thing["other_thing"].field("name")).collect()))
    }
}
/// Loads on the records itself, which know their tenant.
struct OtherThingNameReversed;
impl Calculation for OtherThingNameReversed {
    fn calculate(&self, things: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let things = ash::load(things.to_vec(), "other_thing_name", ())?;
        let reversed = |thing: &Record| -> Option<String> {
            Some(thing["other_thing_name"].as_str()?.chars().rev().collect())
        };
        Ok(Some(things.iter().map(|thing| reversed(thing).into()).collect()))
    }
}

fn tenant(tenant: &str) -> Opts {
    opts! { tenant: tenant }
}
fn create(resource: Resource, input: Map, tenant_: &str) -> Record {
    ash::create_input(resource, input, tenant(tenant_)).unwrap()
}
fn user(name: &str, tenant: &str) -> Record {
    create(TenancyUser::resource(), map! { name: name }, tenant)
}
fn comment(name: &str, tenant: &str) -> Record {
    create(TenancyComment::resource(), map! { name: name }, tenant)
}
/// The names of the records that are found, sorted.
fn names(query: Query, opts: Opts) -> Value {
    let records = ash::read(query, opts).unwrap();
    let mut names: Vec<Value> = records.iter().map(|record| record.value("name")).collect();
    names.sort();
    names.into()
}
/// The record, as if nobody knew its tenant.
fn without_tenant(mut record: Record) -> Record {
    record.metadata.remove_name("tenant");
    record
}
#[track_caller]
fn assert_tenant_required<T: std::fmt::Debug>(result: Result<T>, resource: Resource) {
    let error = assert_error(result, "require a tenant to be specified");
    assert_eq!(error.errors()[0].kind(), ErrorKind::TenantRequired);
    assert_eq!(error.errors()[0].get("resource"), Some(&resource.into()));
}

#[test]
fn tenants_are_converted_before_they_become_attributes() {
    ash::tenant::register_converter(TenancyTenant::resource(), |tenant, _| tenant.value("id"));
    let tenants =
        [1, 2].map(|id| ash::create_input(TenancyTenant::resource(), map! { id: id }, ()).unwrap());
    let opts = || opts! { tenant: &tenants[0] };
    // The tenant is given to the changeset, or to the function that runs it.
    for (building, running) in [(opts(), opts! {}), (opts! {}, opts())] {
        let resource = TenancyThing::resource();
        let input = map! { name: "foo" };
        let changeset = Changeset::for_create(resource, "create", input, building.clone());
        let thing = ash::create(changeset, running.clone()).unwrap();
        let changeset =
            Changeset::for_update(&thing, "update", map! { name: "bar" }, building.clone());
        let thing = ash::update(changeset, running).unwrap();
        assert_eq!(thing["tenant_id"], "tenant_1".into());
    }
    let query = || TenancyThing::query();
    assert_eq!(names(query(), opts()), list!["bar", "bar"]);
    assert_eq!(names(query().set_tenant(&tenants[0]), opts! {}), list!["bar", "bar"]);
    assert_eq!(names(query(), opts! { tenant: &tenants[1] }), list![]);
}

#[test]
fn records_belong_to_one_tenant() {
    user("a", "one");
    comment("b", "one");
    for (query, name) in [(TenancyUser::query(), "a"), (TenancyComment::query(), "b")] {
        assert_eq!(names(query.clone(), tenant("one")), list![name]);
        assert_eq!(names(query.clone(), tenant("two")), list![]);
        assert_eq!(ash::list(query.clone(), "name", tenant("two")).unwrap(), []);
        assert_eq!(ash::count(query.clone(), tenant("one")).unwrap(), 1);
        assert_tenant_required(ash::read(query.clone(), ()), query.resource);
        assert_tenant_required(ash::count(query.clone(), ()), query.resource);
    }
}

#[test]
fn everything_requires_a_tenant() {
    let user_ = without_tenant(user("a", "one"));
    let comment = without_tenant(comment("a", "one"));
    for record in [user_, comment] {
        let resource = record.resource;
        assert_tenant_required(ash::create_input(resource, map! {}, ()), resource);
        assert_tenant_required(ash::update_input(&record, map! {}, ()), resource);
        assert_tenant_required(ash::destroy(&record, ()), resource);
    }
}

#[test]
fn records_are_changed_in_their_tenant() {
    let first = user("a", "one");
    let error = ash::update_input(&first, map! { name: "b" }, tenant("two"));
    assert_error(error, "Attempted to update stale record");
    ash::update_input(&first, map! { name: "b" }, tenant("one")).unwrap();
    assert_eq!(names(TenancyUser::query(), tenant("one")), list!["b"]);

    // Records know the tenant that they were read or written in.
    for (record, resource) in
        [(first, TenancyUser::resource()), (comment("a", "one"), TenancyComment::resource())]
    {
        ash::update_input(&record, map! { name: "c" }, ()).unwrap();
        assert_eq!(names(Query::new(resource), tenant("one")), list!["c"]);
        assert_eq!(names(Query::new(resource), tenant("two")), list![]);
        ash::destroy(&record, ()).unwrap();
        assert_eq!(names(Query::new(resource), tenant("one")), list![]);
    }
}

#[test]
fn filtered_updates_without_changes_read_in_the_tenant() {
    let comment = comment("fred", "one");
    let update = |name: &str| {
        let changeset = Changeset::for_update(&comment, "update", (), tenant("one"));
        ash::update(changeset.filter(expr!(name == ^name)), ())
    };
    assert_eq!(update("fred").unwrap()["name"], "fred".into());
    assert_eq!(update("george").unwrap_err().errors()[0].kind(), ErrorKind::StaleRecord);
}

#[test]
fn other_filters_still_apply() {
    let user_ = user("a", "one");
    user("b", "one");
    let opts = tenant("one").actor(&user_);
    let query = TenancyUser::query().for_read("has_policies", (), opts);
    assert_eq!(names(query, opts! {}), list!["a"]);
}

#[test]
fn calculations_know_the_tenant_of_the_records() {
    let thing = |input: Map| create(TenancyThing::resource(), input, "1");
    let other = thing(map! { name: "foo" });
    let thing = thing(map! { name: "bar", other_thing_id: id(&other) });
    let thing = ash::update_input(&thing, map! { name: "updated" }, ()).unwrap();
    let field = "other_thing_name_reversed";
    assert_eq!(ash::load(thing.clone(), field, ()).unwrap()[field], "oof".into());
    let opts = tenant("1").load(field);
    let thing = ash::get(TenancyThing::resource(), id(&thing), opts).unwrap();
    assert_eq!(thing[field], "oof".into());
}

#[test]
fn queries_are_applied_in_a_tenant() {
    let others = ["b", "a"].map(|name| create(TenancyThing::resource(), map! { name: name }, "1"));
    let things = others.iter().map(|other| {
        let input = map! { other_thing_id: id(other) };
        without_tenant(create(TenancyThing::resource(), input, "1"))
    });
    let query = TenancyThing::query().sort("other_thing_name").load("other_thing");
    let sorted = query.apply_to(things.collect(), tenant("1")).unwrap();
    let ids: Value = sorted.iter().map(|thing| thing["other_thing"].field("id")).collect();
    assert_eq!(ids, list![id(&others[1]), id(&others[0])]);
}

#[test]
fn scopes_provide_tenants() {
    comment("a", "one");
    let context = ash::Context { tenant: Some("one".into()), ..Default::default() };
    let opts = Opts::from_scope(context);
    assert_eq!(ash::count(TenancyComment::query(), opts).unwrap(), 1);
}

#[test]
fn attributes_are_converted_back_to_tenants() {
    resource! {
        pub TenancyNumbered, domain: TenancyDomain, data_layer: Ets;
        ets { private? true }
        multitenancy {
            strategy :attribute
            attribute :tenant_id
            parse_attribute |tenant| match tenant.as_str().and_then(|t| t.strip_prefix("org_")) {
                Some(id) => id.parse::<i64>().unwrap().into(),
                None => tenant.clone(),
            }
            tenant_from_attribute |id| Value::from(format!("org_{id}"))
        }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :tenant_id, :integer, public?: true
            attribute :name, :string, public?: true
        }
    }
    let thing = create(TenancyNumbered::resource(), map! { name: "test" }, "org_123");
    assert_eq!(thing["tenant_id"], 123.into());
    assert_eq!(names(TenancyNumbered::query(), tenant("org_123")), list!["test"]);
    let resource = TenancyNumbered::resource();
    assert_eq!(resource.tenant_from_attribute(&thing["tenant_id"]), "org_123".into());
    assert_eq!(TenancyUser::resource().tenant_from_attribute(&"a".into()), "a".into());
}
