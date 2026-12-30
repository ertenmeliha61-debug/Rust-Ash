//! The examples of `documentation/dsls/DSL-Ash.Resource.md` and `DSL-Ash.Domain.md`

use super::*;
use ash::CalculationContext;
use ash::resource::CustomAggregate;
use ash::resource::calculation::Calculation;
use ash::resource::change::Change;
use ash::resource::preparation::Preparation;
use ash::resource::validation::Validation;
use ash::resource::{MultitenancyStrategy, SignalListener};
use ash::signals::{Delivery, DeliveryContext};
use ash::value::StructValue;
use std::sync::Arc;

domain! {
    pub Laboratory;
    domain {
        description r"
        Resources related to the flux capacitor.
        "
    }
    resources {
        resource User {
            define :create_user, action: :signup, type: :create
            define :get_user_by_id, action: :get_by_id, args: [:id], get?: true
            define_calculation :referral_link, args: [:id]
            define_calculation :referral_link_of,
                calculation: :referral_link, args: [{:arg, :id}, {:ref, :id}]
        }
        resource Team
        resource Ticket
        resource Follow {
            define :follow, action: :create, args: [:artist] {
                custom_input :artist, :struct {
                    transform to: :artist_id, using: |artist| Ok(artist.field("id"))
                    constraints instance_of: Artist
                }
            }
            define :rate, action: :create, args: [:stars, :artist_id] {
                custom_input :stars, :string {
                    transform {
                        to :points
                        using try_parse_integer
                    }
                }
            }
        }
        resource Artist
    }
    execution { timeout 30_000 }
    authorization { authorize :always }
}
fn try_parse_integer(value: Value) -> Result<Value> {
    let number: Option<i64> = value.to_string().parse().ok();
    number.map(Value::from).ok_or_else(|| "is not a number".into())
}

/// A custom change without options.
struct HashPassword;
impl Change for HashPassword {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let password = changeset.get_argument("password");
        changeset.force_change_attribute("hashed_password", format!("#{password}"))
    }
}
/// `{MyCustomChange, :foo}`
struct MyCustomChange(&'static str);
impl Change for MyCustomChange {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.put_context("changed_by", self.0)
    }
}
/// `{Mod, [foo: :bar]}`: works everywhere.
struct Mod {
    foo: Atom,
}
impl Change for Mod {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.put_context("foo", self.foo)
    }
}
impl Validation for Mod {
    fn validate(&self, changeset: SubjectRef<'_>, _: &Context) -> Result<()> {
        match changeset.get_argument_or_attribute("last_name") {
            Value::Str(name) if self.foo == *name => Err("is a bar".into()),
            _ => Ok(()),
        }
    }
}
impl Preparation for Mod {
    fn prepare(&self, query: Query, _: &Context) -> Query {
        query.put_context("foo", self.foo)
    }
}
struct FullName {
    keys: Vec<Atom>,
}
impl Calculation for FullName {
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let name = |record: &Record| {
            let names = self.keys.iter().map(|key| record.value(*key).to_string());
            names.collect::<Vec<_>>().join(" ").into()
        };
        Ok(Some(records.iter().map(name).collect()))
    }
}
struct StringAgg {
    delimiter: &'static str,
}
impl CustomAggregate for StringAgg {
    fn describe(&self) -> String {
        "StringAgg".into()
    }
    fn aggregate(&self, values: &[Value]) -> Result<Value> {
        let mut values: Vec<String> = values.iter().map(Value::to_string).collect();
        values.sort();
        Ok(values.join(self.delimiter).into())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

resource! {
    pub User, domain: Laboratory, data_layer: Ets;

    resource {
        description "A description of this resource"
        base_filter [is_nil: :deleted_at]
    }
    ets { private? true }
    attributes {
        uuid_primary_key :id

        attribute :first_name, :string {
            allow_nil? false
        }
        attribute :last_name, :string {
            allow_nil? false
        }
        attribute :email, :string {
            allow_nil? false
            constraints [
                match: r"^[a-zA-Z0-9_.+-]+@[a-zA-Z0-9-]+.[a-zA-Z0-9-.]+$"
            ]
        }
        attribute :type, :atom {
            constraints [
                one_of: [:admin, :teacher, :student]
            ]
        }
        attribute :hashed_password, :string
        attribute :role, :atom
        attribute :state, :atom
        attribute :score, :integer, default: 5
        attribute :deleted_at, :utc_datetime_usec

        create_timestamp :inserted_at
        update_timestamp :updated_at
    }
    identities {
        identity :full_name, [:first_name, :last_name], pre_check?: true
        identity :email, [:email], pre_check?: true
    }
    relationships {
        belongs_to :team, Team
        has_many :reported_tickets, Ticket { destination_attribute :reporter_id }
        has_many :assigned_tickets, Ticket { destination_attribute :representative_id }
    }
    actions {
        default_accept [:first_name, :last_name, :email]

        create :signup {
            primary? true
            argument :password, :string
            argument :password_confirmation, :string
            validate confirm(:password, :password_confirmation)
            change HashPassword // A custom implemented Change
        }
        read :read { primary? true }
        read :me {
            // An action that auto filters to only return the user for the current user
            filter [id: actor(:id)]
        }
        read :get_by_id {
            argument :id, :uuid
            filter expr(id == ^arg(:id))
        }
        read :sorted {
            argument :first_name, :string
            argument :last_name, :string
            prepare build(sort: [:last_name, :first_name])
            validate present([:first_name, :last_name], at_least: 1)
            metadata :api_token, :string, allow_nil?: false
        }
        read :weasleys {
            filter expr(last_name == "weasley")
            filter expr(first_name == "fred")
        }
        update :update {
            primary? true
            require_atomic? false
            accept [:first_name, :last_name]
        }
        update :change_state {
            require_atomic? false
            accept [:state, :role]
            pipe_through [:change_state], where: attribute_equals(:role, :super_user)
        }
        update :change_email { require_atomic? false  validate changing(:email) }
        destroy :destroy {
            primary? true
            require_atomic? false
            accept []
            change set_attribute(:deleted_at, Value::now)
            // This tells it that even though this is a delete action, it
            // should be treated like an update because `deleted_at` is set.
            // This should be coupled with a `base_filter` on the resource
            // or with the read actions having a `filter` for `is_nil: :deleted_at`
            soft? true
        }
        action :top_user_emails, {:array, :string} {
            argument :limit, :integer, default: 10, allow_nil?: false
            run |input, _context| {
                let limit = input.get_argument("limit").as_int().unwrap_or_default();
                let query = Query::new(User).sort("-score").limit(limit as usize);
                let users = ash::read(query, opts! { actor: "somebody" })?;
                Ok(users.iter().map(|user| user["email"].clone()).collect::<Value>())
            }
        }
    }
    pipelines {
        pipeline :change_state {
            validate changing(:state)
            change set_attribute(:score, 0)
        }
    }
    changes {
        change {Mod, [foo: :bar]}
        change set_context(%{some: :context})
        change MyCustomChange("foo")
    }
    preparations {
        prepare {Mod, [foo: :bar]}
        prepare set_context(%{some: :context})
    }
    validations {
        validate {Mod, [foo: :bar]}
        validate present([:first_name, :last_name], at_least: 1)
    }
    code_interface {
        define :create_user, action: :signup
        define :get_user_by_id, action: :get_by_id, args: [:id], get?: true
    }
    aggregates {
        count :assigned_ticket_count, :assigned_tickets {
            filter [active: true]
        }
        count :namesakes, Artist {
            filter expr(name == parent(first_name))
        }
        exists :has_ticket, :assigned_tickets
        first :first_assigned_ticket_subject, :assigned_tickets, :subject {
            filter [active: true]
            sort [:subject]
        }
        sum :assigned_ticket_price_sum, :assigned_tickets, :price {
            filter [active: true]
        }
        list :assigned_ticket_prices, :assigned_tickets, :price {
            filter [active: true]
        }
        max :highest_severity, :assigned_tickets, :severity {
            filter [active: true]
        }
        min :lowest_severity, :assigned_tickets, :severity {
            filter [active: true]
        }
        avg :average_price, :assigned_tickets, :price {
            filter [active: true]
        }
        custom :subjects, :assigned_tickets, :string {
            field :subject
            implementation {StringAgg, delimiter: ","}
        }
        exists :has_reporter_with_team, [:assigned_tickets, :reporter, :team] {
            join_filter [:assigned_tickets, :reporter], expr(score > 1)
        }
    }
    calculations {
        calculate :full_name, :string, {FullName, keys: [:first_name, :last_name]},
            load: [:first_name, :last_name]
        calculate :expr_full_name, :string, expr(first_name <> " " <> last_name) {
            allow_nil? false
            public? true
        }
        calculate :referral_link, :string, expr("/refer/" <> id <> "/" <> ^arg(:id)) {
            argument :id, :string
        }
        calculate :retries, :integer, |records, context| {
            let retries = context.arg("retries");
            let extra = context.arg("params").field("extra");
            let total = retries.as_int().unwrap_or(0) + extra.as_int().unwrap_or(0);
            Ok(vec![Value::from(total); records.len()])
        } {
            argument :params, :map {
                default %{}
            }
            argument :retries, :integer {
                allow_nil? false
            }
        }
    }
}
resource! {
    pub Team, domain: Laboratory, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
}
resource! {
    pub Ticket, domain: Laboratory, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :subject, :string
        attribute :active, :boolean, default: true
        attribute :price, :integer
        attribute :severity, :integer
    }
    relationships {
        belongs_to :reporter, User
        belongs_to :representative, User
    }
}
resource! {
    pub Artist, domain: Laboratory, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
}
resource! {
    pub Follow, domain: Laboratory, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:artist_id, :points]] }
    attributes { uuid_primary_key :id  attribute :points, :integer }
    relationships { belongs_to :artist, Artist }
}

fn signup(first_name: &str, last_name: &str) -> Changeset {
    let input = map! {
        first_name: first_name, last_name: last_name, email: format!("{first_name}@{last_name}.com"),
        password: "secret", password_confirmation: "secret",
    };
    Changeset::for_create(User, "signup", input, ())
}
fn user(first_name: &str, last_name: &str) -> Record {
    ash::create(signup(first_name, last_name), ()).unwrap()
}

#[test]
fn definitions() {
    assert_eq!(User::resource().dsl.description.as_deref(), Some("A description of this resource"));
    let laboratory = Laboratory::domain();
    let description = laboratory.dsl.description.as_deref().unwrap();
    assert!(description.contains("Resources related to the flux capacitor."), "{description}");
    assert_eq!(laboratory.dsl.timeout, Some(30_000));
    User::resource().verify().unwrap();
    let metadata = &User::resource().action(atom!("sorted")).unwrap().metadata;
    assert_eq!(metadata[0].name, "api_token");
}

#[test]
fn actions() {
    let changeset = signup("fred", "weasley");
    for (key, value) in [("foo", "bar"), ("some", "context")] {
        assert_eq!(changeset.context.get_name(key), Some(&Atom::new(value).into()));
    }
    assert_eq!(changeset.context.get_name("changed_by"), Some(&"foo".into()));
    let fred = ash::create(changeset, ()).unwrap();
    assert_eq!(fred["hashed_password"], "#secret".into());
    let input = map! { password: "a", password_confirmation: "b" };
    let errors = Changeset::for_create(User, "signup", input, ()).errors;
    assert!(
        errors.iter().any(|e| e.to_string().contains("confirmation did not match")),
        "{errors:?}"
    );
    assert!(ash::create(signup("fred", "weasley"), ()).is_err());
    assert!(!signup("a", "bar").valid);

    let george = user("george", "weasley");
    user("harry", "potter");
    let run = |action: &str, input: Map, options: Opts| {
        read(Query::new(User).for_read(action, input, options), "first_name")
    };
    assert_eq!(run("me", map! {}, opts! { actor: george.clone() }), texts(["george"]));
    assert_eq!(run("weasleys", map! {}, opts! {}), texts(["fred"]));
    let sorted = run("sorted", map! { first_name: "a" }, opts! {});
    assert_eq!(sorted, texts(["harry", "fred", "george"]));
    assert!(!Query::new(User).for_read("sorted", (), ()).valid);

    let input = ActionInput::for_action(User, "top_user_emails", map! { limit: 2 }, ());
    let emails = ash::run_action(input, ()).unwrap();
    assert_eq!(emails.as_list().unwrap().len(), 2);

    ash::destroy(&george, ()).unwrap();
    assert_eq!(ash::count(User, ()).unwrap(), 2);
}

#[test]
fn pipelines() {
    let fred = user("fred", "weasley");
    let change =
        |input: Map| ash::update(Changeset::for_update(&fred, "change_state", input, ()), ());
    let updated = change(map! { role: atom!("user") }).unwrap();
    assert_eq!(updated["score"], 5.into());
    assert!(change(map! { role: atom!("super_user") }).is_err());
    let updated = change(map! { role: atom!("super_user"), state: atom!("on") }).unwrap();
    assert_eq!(updated["score"], 0.into());
    let same = Changeset::for_update(&fred, "change_email", (), ());
    assert!(!same.valid);
}

#[test]
fn code_interfaces() {
    let input = map! { first_name: "a", last_name: "b", email: "a@b.c" };
    let user = Laboratory::create_user(input, ()).unwrap();
    assert_eq!(Laboratory::get_user_by_id(&user["id"], (), ()).unwrap()["id"], user["id"]);
    assert_eq!(User::get_user_by_id(&user["id"], (), ()).unwrap()["id"], user["id"]);
    assert_eq!(Laboratory::referral_link("x", ()).unwrap(), "/refer/x/x".into());
    assert_eq!(Laboratory::referral_link_of("x", "y", ()).unwrap(), "/refer/y/x".into());

    let artist = create(Artist, map! {});
    assert_eq!(Laboratory::follow(&artist, (), ()).unwrap()["artist_id"], artist["id"]);
    assert_eq!(Laboratory::rate("5", &artist["id"], (), ()).unwrap()["points"], 5.into());
    let error = Laboratory::rate("many", &artist["id"], (), ()).unwrap_err();
    assert!(error.to_string().contains("is not a number"), "{error}");
}

#[test]
fn aggregates_and_calculations() {
    let [fred, george] = [user("fred", "weasley"), user("george", "weasley")];
    let team = create(Team, map! {});
    let fred = ash::update(
        Changeset::for_update(&fred, "update", (), ())
            .force_change_attribute("team_id", team["id"].clone()),
        (),
    );
    let fred = fred.unwrap();
    for (subject, active, price, severity) in
        [("b", true, 2, 1), ("a", true, 4, 3), ("c", false, 100, 9)]
    {
        create(
            Ticket,
            map! {
                subject: subject, active: active, price: price, severity: severity,
                representative_id: george["id"].clone(), reporter_id: fred["id"].clone(),
            },
        );
    }
    create(Artist, map! { name: "george" });
    for (name, expected) in [
        ("assigned_ticket_count", Value::from(2)),
        ("namesakes", 1.into()),
        ("has_ticket", true.into()),
        ("first_assigned_ticket_subject", "a".into()),
        ("assigned_ticket_price_sum", 6.into()),
        ("highest_severity", 3.into()),
        ("lowest_severity", 1.into()),
        ("average_price", 3.0.into()),
        ("subjects", "a,b,c".into()),
        ("has_reporter_with_team", true.into()),
        ("full_name", "george weasley".into()),
        ("expr_full_name", "george weasley".into()),
    ] {
        let loaded = ash::load(george.clone(), name, ());
        assert_eq!(loaded.map(|user| user[name].clone()), Ok(expected), "{name}");
    }
    let prices = ash::load(george.clone(), "assigned_ticket_prices", ()).unwrap();
    let mut prices = prices["assigned_ticket_prices"].clone().wrap_list();
    prices.sort();
    assert_eq!(prices, [2.into(), 4.into()]);

    let loaded = ash::load(george.clone(), load![retries: { retries: 2 }], ()).unwrap();
    assert_eq!(loaded["retries"], 2.into());
    let load = load![retries: { retries: 2, params: map! { extra: 3 } }];
    assert_eq!(ash::load(george.clone(), load, ()).unwrap()["retries"], 5.into());
    assert!(ash::load(george, "retries", ()).is_err());
}

// Relationships

resource! {
    pub Word, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :text, :string }
    relationships {
        has_one :dictionary_entry, DictionaryEntry {
            source_attribute :text
            destination_attribute :word_text
        }
        has_many :definitions, DictionaryEntry {
            source_attribute :text
            destination_attribute :word_text
            filter expr(meaning != "nothing")
        }
        belongs_to :entry, DictionaryEntry {
            source_attribute :text,
            destination_attribute :word_text
            define_attribute? false
        }
        many_to_many :books, Book {
            through BookWord
            source_attribute :text
            source_attribute_on_join_resource :word_text
            destination_attribute :id
            destination_attribute_on_join_resource :book_id
        }
    }
}
resource! {
    pub DictionaryEntry, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :word_text, :string
        attribute :meaning, :string
    }
}
resource! {
    pub Book, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :title, :string }
}
resource! {
    pub BookWord, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    relationships {
        belongs_to :book, Book, primary_key?: true, allow_nil?: false
        belongs_to :word, Word {
            primary_key? true
            allow_nil? false
            source_attribute :word_text
            destination_attribute :text
            attribute_type :string
        }
    }
}

#[test]
fn relationships() {
    let word = create(Word, map! { text: "ash" });
    create(DictionaryEntry, map! { word_text: "ash", meaning: "a tree" });
    create(DictionaryEntry, map! { word_text: "oak", meaning: "a tree" });
    let book = create(Book, map! { title: "Trees" });
    create(BookWord, map! { word_text: "ash", book_id: book["id"].clone() });
    let all = ["dictionary_entry", "definitions", "entry", "books"];
    let word = ash::load(word, all, ()).unwrap();
    assert_eq!(word.related("dictionary_entry").unwrap()["meaning"], "a tree".into());
    assert_eq!(word.related("entry").unwrap()["meaning"], "a tree".into());
    assert_eq!(word.related_list("definitions").len(), 1);
    assert_eq!(word.related_list("books"), [book]);
}

// Signals

signals! {
    pub BlogSignals {
        signal :post_created { argument :post_id, :uuid  argument :title, :string }
        signal :post_archived { argument :post_id, :uuid }
    }
}
struct JobDelivery {
    queue: Atom,
}
impl Delivery for JobDelivery {
    fn key(&self) -> Value {
        self.queue.into()
    }
    fn deliver(
        &self,
        _: &[StructValue],
        _: &[Arc<SignalListener>],
        _: &DeliveryContext,
    ) -> Result<()> {
        Ok(())
    }
}
resource! {
    pub Feed, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid, public?: true
        attribute :body, :string, public?: true
        attribute :archived, :boolean, default: false
    }
    signals_in {
        from BlogSignals {
            on :post_created, :add_to_feeds
            on :post_created, :add_all_to_feeds, batch?: true
            on :post_created, :record_post, action: :create, inputs: [:post_id, body: :title]
            on :post_archived, :archive_read, action: :archive, read_action: :for_post, args: [:post_id]
            on :post_archived, :archive, get_by: [post_id: :post_id]
            on :post_archived, :send_receipt, delivery: {JobDelivery, queue: :mailers}
        }
    }
    actions {
        defaults [:read, create: :*]
        read :for_post { argument :post_id, :uuid  filter expr(post_id == ^arg(:post_id)) }
        update :archive { accept []  change set_attribute(:archived, true) }
        action :add_to_feeds {
            argument :signal, BlogSignals::payload("post_created"), allow_nil?: false
            run |_input, _context| Ok(())
        }
        action :add_all_to_feeds {
            argument :signals, {:array, BlogSignals::payload("post_created")}, allow_nil?: false
            run |_input, _context| Ok(())
        }
        action :send_receipt {
            argument :signal, BlogSignals::payload("post_archived"), allow_nil?: false
            run |_input, _context| Ok(())
        }
    }
}
#[test]
fn signals() {
    use ash::signals::testing::react_to_signal;
    let post = ash::uuid::generate();
    Feed::resource().verify().unwrap();
    react_to_signal(BlogSignals, "post_created", map! { post_id: &post, title: "Hi" }, ()).unwrap();
    assert_eq!(read(Feed, "body"), texts(["Hi"]));
    react_to_signal(BlogSignals, "post_archived", map! { post_id: &post }, ()).unwrap();
    assert_eq!(read(Feed, "archived"), [true.into()]);
}

// Multitenancy and time

resource! {
    pub Tenant, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :organization_id, :integer }
    multitenancy {
        strategy :attribute
        attribute :organization_id
        global? true
    }
}
resource! {
    pub Price, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*, update: :*] }
    attributes { uuid_primary_key :id  attribute :amount, :integer, public?: true }
    temporal {
        strategy :context
        attribute :valid_at
        recorded_at :recorded_at
    }
}

#[test]
fn multitenancy() {
    let strategy = Tenant::resource().dsl.multitenancy.as_ref().map(|config| config.strategy);
    assert_eq!(strategy, Some(MultitenancyStrategy::Attribute));
    for tenant in [1, 2] {
        let tenant = ash::create_input(Tenant, (), opts! { tenant: tenant }).unwrap();
        assert!(!tenant["organization_id"].is_nil());
    }
    assert_eq!(ash::count(Tenant, opts! { tenant: 1 }).unwrap(), 1);
    assert_eq!(ash::count(Tenant, ()).unwrap(), 2);
}

#[test]
fn temporal() {
    let price = ash::create_input(Price, map! { amount: 1 }, ()).unwrap();
    let before = Value::now();
    ash::update_input(&price, map! { amount: 2 }, ()).unwrap();
    assert_eq!(read(Price, "amount"), [2.into()]);
    assert!(!price["recorded_at"].is_nil());
    let past = ash::read(Price, opts! { as_of: before }).unwrap();
    assert_eq!(past[0]["amount"], 1.into());
}
