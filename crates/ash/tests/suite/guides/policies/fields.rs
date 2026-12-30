//! Field policies, and references to fields and related data in input.

use super::*;

resource! {
    pub Employee, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :role, :string, public?: true
        attribute :email, :string, public?: true
        attribute :note, :string
    }
    calculations {
        calculate :email_length, :integer, expr(string_length(email)), public?: true
    }
    relationships {
        belongs_to :manager, Employee { public? true }
        has_many :reports, Employee { destination_attribute :manager_id  public? true }
    }
    aggregates {
        count :reports_with_email, :reports { field :email  public? true }
        list :report_emails, :reports, :email { public? true }
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :role { authorize_if actor_attribute_equals(:role, "supervisor") }
        field_policy :email { authorize_if expr(id == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
}
resource! {
    pub Secretive, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: []] }
    attributes {
        uuid_primary_key :id
        attribute :shown, :string, public?: true
        attribute :hidden, :string
        attribute :open, :string
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        private_fields :include
        field_policy [:hidden, :shown] { authorize_if never() }
        field_policy :open { authorize_if always() }
    }
}

struct Team {
    boss: Record,
    worker: Record,
}
impl Team {
    fn new() -> Self {
        let employee = |name: &str, role: &str, manager: &Value| {
            create(
                Employee,
                map! {
                    name: name, role: role, email: format!("{name}@example.com"), note: "x",
                    manager_id: manager.clone()
                },
            )
        };
        let boss = employee("boss", "supervisor", &Value::Nil);
        let worker = employee("worker", "worker", &boss["id"]);
        Team { boss, worker }
    }
}
fn employees() -> Query {
    Query::new(Employee::resource())
}

#[test]
fn forbidden_fields() {
    let Team { boss, worker } = Team::new();
    let read = |actor: &Record| {
        let query = employees().sort("name").load("email_length");
        ash::read(query, opts! { actor: actor }).unwrap().into_records()
    };
    let [of_boss, of_worker] = &read(&worker)[..] else { panic!("two records") };
    assert!(of_boss["role"].is_forbidden_field() && of_boss["email"].is_forbidden_field());
    assert!(of_worker["role"].is_forbidden_field());
    assert_eq!(of_worker["email"], "worker@example.com".into());
    // The primary key, everything else, and private fields
    assert_eq!(of_boss["id"], boss["id"]);
    assert_eq!((&of_boss["name"], &of_boss["note"]), (&"boss".into(), &"x".into()));
    // What a calculation depends on is not authorized.
    assert_eq!(of_boss["email_length"], 16.into());
    assert_eq!(read(&boss)[1]["role"], "worker".into());
}

#[test]
fn private_fields() {
    create(Secretive, map! { shown: "a", hidden: "b", open: "c" });
    let record = ash::read_one(Secretive, ()).unwrap().unwrap();
    assert!(record["shown"].is_forbidden_field() && record["hidden"].is_forbidden_field());
    assert_eq!(record["open"], "c".into());
}

#[test]
fn visibility() {
    let Team { boss, worker } = Team::new();
    let sees = |subject: ash::can::FieldsSubject, actor: &Record, fields: &[&str], opts: Opts| {
        ash::can_see_fields(subject, actor, fields, opts).unwrap()
    };
    assert!(!sees(Employee.into(), &worker, &["role"], Opts::new()));
    assert!(sees(Employee.into(), &boss, &["role"], Opts::new()));
    assert_eq!(
        ash::visible_fields((Employee, "read"), &worker, &["name", "role"], ()).unwrap(),
        [("name".into(), true), ("role".into(), false)]
    );
    // Fields that depend on the record
    assert!(sees(Employee.into(), &worker, &["email"], Opts::new()));
    assert!(!sees(Employee.into(), &worker, &["email"], opts! { filter_is: false }));
    assert!(sees((&worker, "read").into(), &worker, &["email"], Opts::new()));
    assert!(!sees(Employee.into(), &worker, &["email"], opts! { data: vec![boss.clone()] }));
}

#[test]
fn input_can_not_be_used_to_guess() {
    let Team { worker, .. } = Team::new();
    let names = |query: Query| visible(query, "name", &worker);
    let by_email = |email: &str| map! { email: email };
    // Fields of input are `nil` when they can not be seen.
    assert!(names(employees().filter_input(by_email("boss@example.com"))).is_empty());
    let own = employees().filter_input(by_email("worker@example.com"));
    assert_eq!(names(own), texts(["worker"]));
    // Not so in code
    let in_code = employees().filter(expr!(email == "boss@example.com"));
    assert_eq!(names(in_code), texts(["boss"]));
    // The same at the end of a relationship
    let managed_by = |email: &str| map! { manager: by_email(email) };
    assert!(names(employees().filter_input(managed_by("boss@example.com"))).is_empty());
    // Sorted by `nil`, `worker`
    let sorted = ash::read(employees().sort_input("email"), opts! { actor: &worker }).unwrap();
    assert_eq!(sorted[0]["name"], "worker".into());
    let sorted = ash::read(employees().sort_input("-email"), opts! { actor: &worker }).unwrap();
    assert_eq!(sorted[0]["name"], "boss".into());
}

#[test]
fn aggregates_do_not_hide_their_field() {
    let Team { worker, .. } = Team::new();
    let query = employees().load("reports_with_email").sort("name");
    let records = ash::read(query, opts! { actor: &worker }).unwrap();
    assert_eq!(records[0]["reports_with_email"], 1.into());
}

mod related {
    use super::*;

    resource! {
        pub Account, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id  attribute :email, :string, public?: true }
        policies { policy action_type(:read) { authorize_if expr(id == ^actor(:id)) } }
    }
    resource! {
        pub Post, domain: Guides, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
        relationships { belongs_to :account, Account { public? true } }
        aggregates { count :account_count, :account { public? true } }
    }

    #[test]
    fn relationships_in_input_are_authorized() {
        let [own, other] = ["own", "other"].map(|email| create(Account, map! { email: email }));
        create(Post, map! { title: "own", account_id: own["id"].clone() });
        create(Post, map! { title: "other", account_id: other["id"].clone() });
        let posts = || Query::new(Post::resource());
        let titles = |query: Query| visible(query, "title", &own);
        let by_email = |email: &str| map! { account: map! { email: email } };
        assert_eq!(titles(posts().filter_input(by_email("own"))), texts(["own"]));
        assert!(titles(posts().filter_input(by_email("other"))).is_empty());
        // Aggregates always authorize the related data.
        assert_eq!(titles(posts().filter(expr!(account_count == 1))), texts(["own"]));
        let everything = opts! { actor: &own, authorize: false };
        let counted = ash::read(posts().filter(expr!(account_count == 1)), everything).unwrap();
        assert_eq!(counted.len(), 2);
    }
}
