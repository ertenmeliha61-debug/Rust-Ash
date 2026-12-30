//! `documentation/topics/advanced/multitenancy.md`

use super::*;
use ash::context::Scope;
use ash::resource::MultitenancyStrategy;

resource! {
    pub Organization, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { attribute :id, :integer, primary_key?: true, allow_nil?: false }
    actions { defaults [:read] }
}
resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    multitenancy {
        strategy :attribute
        attribute :organization_id
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :email, :string, public?: true
    }
    relationships {
        belongs_to :organization, Organization { attribute_type :integer }
    }
    actions {
        defaults [:read, create: :*]
        read :list_all
    }
    code_interface {
        define :list_all
        define :create_user, action: :create, args: [:name]
    }
}

fn new(input: Map, tenant: impl Into<Value>) -> Result<Record> {
    ash::create(Changeset::for_create(User, "create", input, ()).set_tenant(tenant), ())
}
fn users() -> Query {
    Query::new(User)
}

#[test]
fn by_attribute() {
    // Automatically setting `organization_id` to `1`
    let fred = new(map! { name: "fred" }, 1).unwrap();
    assert_eq!(fred["organization_id"], 1.into());
    new(map! { name: "fred" }, 2).unwrap();
    new(map! { name: "george" }, 2).unwrap();

    // Error when not setting a tenant
    let fred = || users().filter(expr!(name == "fred"));
    let error = ash::read(fred(), ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    let expected = format!(
        "Queries against the {:?} resource require a tenant to be specified",
        User::resource()
    );
    assert!(error.to_string().contains(&expected), "{error}");
    // Automatically filtering by `organization_id == 1`
    assert_eq!(read(fred().set_tenant(1), "organization_id"), [1.into()]);
    assert_eq!(ash::read(fred(), opts! { tenant: 2 }).unwrap().len(), 1);
    // Setting tenant with a code interface
    assert_eq!(User::list_all((), opts! { tenant: 2 }).unwrap().len(), 2);
}

struct CurrentScope {
    current_user: Value,
    current_tenant: i64,
    locale: &'static str,
}
impl Scope for CurrentScope {
    fn actor(&self) -> Option<Value> {
        Some(self.current_user.clone())
    }
    fn tenant(&self) -> Option<Value> {
        Some(self.current_tenant.into())
    }
    fn context(&self) -> Option<Map> {
        Some(map! { shared: map! { locale: self.locale } })
    }
}
#[test]
fn scopes() {
    let scope = || CurrentScope { current_user: "ada".into(), current_tenant: 3, locale: "en" };
    let user = User::create_user("new", (), opts! { scope: scope() }).unwrap();
    assert_eq!(user["organization_id"], 3.into());
    let changeset = User::changeset_to_create_user("new", (), opts! { scope: scope() });
    assert_eq!(changeset.context["locale"], "en".into());
    assert_eq!(changeset.private.actor, Some("ada".into()));
}

mod transforming {
    use super::*;

    // Transforms tenant -> attribute value
    fn parse_tenant(tenant: &Value) -> Value {
        match tenant.as_str().and_then(|tenant| tenant.strip_prefix("org_")) {
            Some(id) => id.parse::<i64>().unwrap().into(),
            None => tenant.clone(),
        }
    }
    // Transforms attribute value -> tenant (inverse of parse_tenant)
    fn format_tenant(id: &Value) -> Value {
        format!("org_{id}").into()
    }
    resource! {
        pub Member, domain: Guides, data_layer: Ets;
        ets { private? true }
        multitenancy {
            strategy :attribute
            attribute :organization_id
            parse_attribute parse_tenant
            tenant_from_attribute format_tenant
            global? true
        }
        attributes { uuid_primary_key :id  attribute :organization_id, :integer }
        actions { defaults [:read, create: :*] }
    }

    #[test]
    fn tenants() {
        for tenant in [Value::from("org_10"), 10.into(), 11.into()] {
            ash::create_input(Member, (), opts! { tenant: tenant }).unwrap();
        }
        let of = |tenant: Value| read(Query::new(Member).set_tenant(tenant), "organization_id");
        assert_eq!(of("org_10".into()), [10.into(), 10.into()]);
        assert_eq!(of(11.into()), [11.into()]);
        // Running queries without a tenant
        assert_eq!(read(Member, "id").len(), 3);
        let multitenancy = Member::resource().multitenancy().unwrap();
        let from_attribute = multitenancy.tenant_from_attribute.as_ref().unwrap();
        assert_eq!(from_attribute(&10.into()), "org_10".into());
    }
}

resource! {
    pub Account, domain: Guides, data_layer: Ets;
    // For a data layer that checks identities by itself
    ets { private? true  transaction_group :guides_accounts }
    multitenancy {
        strategy :attribute
        attribute :organization_id
    }
    attributes {
        uuid_primary_key :id
        attribute :organization_id, :integer
        attribute :email, :string, public?: true
        attribute :username, :string, public?: true
    }
    identities {
        // This email must be unique within a tenant
        identity :tenant_scoped_email, [:email]
        // This username must be unique across all tenants
        identity :global_username, [:username], all_tenants?: true
    }
    actions { defaults [:read, create: :*] }
}
#[test]
fn identities() {
    let new = |input: Map, tenant: i64| {
        let changeset = Changeset::for_create(Account, "create", input, ());
        ash::create(changeset.set_tenant(tenant), ())
    };
    // These are valid because they're in different tenants
    new(map! { email: "fred@example.com" }, 1).unwrap();
    new(map! { email: "fred@example.com" }, 2).unwrap();
    let error = new(map! { email: "fred@example.com" }, 1).unwrap_err();
    assert!(error.to_string().contains("has already been taken"), "{error}");
    // This fails because usernames are global
    new(map! { username: "fred" }, 1).unwrap();
    let error = new(map! { username: "fred" }, 2).unwrap_err();
    assert!(error.to_string().contains("has already been taken"), "{error}");
}

mod records_as_tenants {
    use super::*;

    resource! {
        pub Company, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { attribute :id, :integer, primary_key?: true, allow_nil?: false }
        actions { defaults [:read] }
    }
    resource! {
        pub Invoice, domain: Guides, data_layer: Ets;
        ets { private? true }
        multitenancy { strategy :context }
        attributes { uuid_primary_key :id  attribute :number, :integer, public?: true }
        actions { defaults [:read, create: :*] }
    }
    resource! {
        pub Employee, domain: Guides, data_layer: Ets;
        ets { private? true }
        multitenancy { strategy :attribute  attribute :company_id }
        attributes { uuid_primary_key :id  attribute :company_id, :integer }
        actions { defaults [:read, create: :*] }
    }

    fn to_tenant(company: &Record, resource: Resource) -> Value {
        let id = company["id"].clone();
        match resource.multitenancy().map(|multitenancy| multitenancy.strategy) {
            Some(MultitenancyStrategy::Context) => format!("org_{id}").into(),
            _ => id,
        }
    }

    #[test]
    fn are_converted() {
        ash::tenant::register_converter(Company::resource(), to_tenant);
        // The record does not have to be looked up
        let company = |id: i64| Record::build(Company::resource(), map! { id: id });
        for (id, number) in [(1, 10), (2, 20)] {
            let opts = opts! { tenant: company(id) };
            ash::create_input(Invoice, map! { number: number }, opts.clone()).unwrap();
            let employee = ash::create_input(Employee, (), opts).unwrap();
            assert_eq!(employee["company_id"], id.into());
        }
        let invoices = |tenant: Value| read(Query::new(Invoice).set_tenant(tenant), "number");
        assert_eq!(invoices(company(1).into()), [10.into()]);
        assert_eq!(invoices("org_2".into()), [20.into()]);
        assert!(ash::read(Invoice, ()).is_err());
        let employees = Query::new(Employee).set_tenant(company(2));
        assert_eq!(read(employees, "company_id"), [2.into()]);
    }
}
