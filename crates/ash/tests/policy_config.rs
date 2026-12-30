//! Policies with another configuration, which is global, so these tests are on their own.

use ash::config::{self, LogLevel};
use ash::data_layer::ets::Ets;
use ash::data_layer::{DataLayer, DlQuery, DlResult, Feature};
use ash::policy::*;
use ash::prelude::*;
use ash::sort::Sort;
use std::cell::RefCell;
use std::sync::{Arc, Once};

thread_local! {
    static LOGS: RefCell<Vec<(LogLevel, String)>> = const { RefCell::new(vec![]) };
}

/// All tests use the same configuration. Logs are collected for the thread that wrote them.
fn setup() {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        config::update(|config| {
            config.no_filter_static_forbidden_reads = false;
            config.show_policy_breakdowns = true;
            config.log_policy_breakdowns = Some(LogLevel::Error);
            config.log_successful_policy_breakdowns = Some(LogLevel::Debug);
            config.log_level = LogLevel::Debug;
            config.logger = Arc::new(|level, message| {
                LOGS.with_borrow_mut(|logs| logs.push((level, message.to_owned())));
            });
        });
    });
}
fn take_logs(level: LogLevel) -> Vec<String> {
    let logs = LOGS.take();
    logs.into_iter().filter(|(own, _)| *own == level).map(|(_, message)| message).collect()
}

domain! {
    pub Domain;
    resources {
        resource Tweet
        resource Strict
        resource Mixed
        resource Secretive
        resource Paged
        resource Gated
        resource Parent
        resource Child
        resource FinalBypass
        resource Leveled
    }
}

struct OldEnough;
impl FilterCheck for OldEnough {
    fn describe(&self) -> Option<String> {
        Some("is old enough when writing".into())
    }
    fn filter(&self, _: &Value, state: &PolicyState) -> Result<Expr> {
        let reads = state.action.type_ == ash::resource::ActionType::Read;
        Ok(if reads { true.into() } else { expr!(age > 21) })
    }
}

resource! {
    pub Tweet, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :age, :integer, public?: true
    }
    actions { defaults [:read, create: [:age], update: [:age]] }
    policies {
        policy action_type(:read) { authorize_if expr(^actor(:admin) == true) }
        policy action_type(:create) { authorize_if actor_present() }
        policy action_type(:update) { authorize_if filter_check(OldEnough) }
    }
}
resource! {
    pub Strict, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create] }
    policies {
        policy action_type(:read) {
            access_type :strict
            authorize_if actor_attribute_equals(:admin, true)
        }
        policy action_type(:read) { authorize_if expr(id == ^actor(:id)) }
    }
}
resource! {
    pub Mixed, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create]  read :unknown {} }
    policies {
        policy action([:read, :create]) { authorize_if actor_present() }
    }
}
resource! {
    pub Secretive, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :secret, :string, public?: true
    }
    actions { defaults [:read, create: [:secret]] }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :secret {
            forbid_unless actor_attribute_equals(:admin, true)
            authorize_if filter_check(OldEnough)
        }
    }
}

resource! {
    /// Can be read until the end of 2025.
    pub Gated, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create] }
    policies { policy action_type(:read) { authorize_if expr(now() < ~U[2026-01-01 00:00:00Z]) } }
}

/// Prepares queries like [`Ets`], but can not run them.
struct Unreadable;
impl DataLayer for Unreadable {
    fn name(&self) -> Atom {
        Atom::new("Unreadable")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        Ets.can(resource, feature)
    }
    fn resource_to_query(&self, resource: Resource, domain: Option<ash::Domain>) -> DlQuery {
        Ets.resource_to_query(resource, domain)
    }
    fn filter(&self, query: DlQuery, filter: &Filter, resource: Resource) -> DlResult<DlQuery> {
        Ets.filter(query, filter, resource)
    }
    fn sort(&self, query: DlQuery, sort: &Sort, resource: Resource) -> DlResult<DlQuery> {
        Ets.sort(query, sort, resource)
    }
    fn limit(&self, query: DlQuery, limit: usize, resource: Resource) -> DlResult<DlQuery> {
        Ets.limit(query, limit, resource)
    }
    fn offset(&self, query: DlQuery, offset: usize, resource: Resource) -> DlResult<DlQuery> {
        Ets.offset(query, offset, resource)
    }
}
resource! {
    pub Paged, domain: Domain, data_layer: Unreadable, authorizers: [PolicyAuthorizer];
    attributes { uuid_primary_key :id }
    actions { read :read { primary? true  pagination offset?: true, countable: true } }
    policies { policy action_type(:read) { authorize_if expr(^actor(:admin) == true) } }
}

resource! {
    pub Parent, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships {
        has_one :first_child, Child, public?: true
        has_many :children, Child, public?: true
        belongs_to :favorite, Child, public?: true
    }
    actions {
        defaults [:read, :create]
        read :admins_only {}
        update :choose {
            require_atomic? false
            argument :favorite, :uuid
            change manage_relationship(:favorite, type: :append_and_remove)
        }
    }
    policies {
        policy action([:read, :create, :choose]) { authorize_if always() }
        policy action(:admins_only) { authorize_if actor_attribute_equals(:admin, true) }
    }
}
resource! {
    pub Child, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :secret, :string, public?: true
    }
    relationships { belongs_to :parent, Parent, public?: true }
    actions {
        defaults [:read, create: :*]
        read :of_admins {}
    }
    policies {
        policy action(:read) {
            forbid_if selecting(:secret)
            authorize_if always()
        }
        policy action(:of_admins) { authorize_if can_read(:parent, action: :admins_only) }
    }
}
resource! {
    pub FinalBypass, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :create] }
    policies {
        bypass always() {
            access_type :runtime
            authorize_if matches("never", |_actor, _state| false)
        }
    }
}

/// A filter that is only needed for some actors.
struct Level;
impl FilterCheck for Level {
    fn filter(&self, actor: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(match actor.field("level").as_int() {
            Some(2) => true.into(),
            Some(1) => expr!(public == true),
            _ => false.into(),
        })
    }
}
resource! {
    pub Leveled, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :public, :boolean, public?: true
    }
    actions { defaults [:read, create: :*] }
    policies {
        bypass actor_attribute_equals(:admin, true) { authorize_if always() }
        policy action_type(:read) { authorize_if filter_check(Level) }
    }
}

fn seed(resource: impl Into<Resource>, input: Map) -> Record {
    ash::create_input(resource, input, opts! { authorize: false }).unwrap()
}

#[test]
fn now_is_the_instant_that_is_read() {
    setup();
    seed(Gated, map! {});
    let count = |as_of: &str| {
        let as_of: chrono::DateTime<chrono::Utc> = as_of.parse().unwrap();
        let query = Query::from(Gated).for_read("read", (), opts! { actor: "me", as_of: as_of });
        ash::read(query, opts! { authorize: true }).unwrap().len()
    };
    assert_eq!(count("2025-06-01T00:00:00Z"), 1);
    assert_eq!(count("2026-06-01T00:00:00Z"), 0);
}

#[test]
fn static_decisions_filter_reads() {
    setup();
    seed(Tweet, map! {});
    seed(Mixed, map! {});
    seed(Strict, map! {});
    let read = |resource: Resource, actor: Value| ash::read(resource, opts! { actor: actor });
    let admin = || Value::from(map! { admin: true });
    assert_eq!(read(Tweet::resource(), Value::Nil).unwrap().len(), 0);
    assert_eq!(read(Tweet::resource(), admin()).unwrap().len(), 1);
    assert_eq!(read(Mixed::resource(), Value::Nil).unwrap().len(), 0);
    assert_eq!(read(Mixed::resource(), admin()).unwrap().len(), 1);

    // Strict policies, and actions without any policy, are still forbidden.
    let is_forbidden = |result: Result<_>| -> bool {
        let _: &ash::page::Results = match &result {
            Ok(results) => results,
            Err(error) => return error.class() == ErrorClass::Forbidden,
        };
        false
    };
    assert!(is_forbidden(read(Strict::resource(), Value::Nil)));
    assert_eq!(read(Strict::resource(), admin()).unwrap().len(), 0);
    let query = Query::from(Mixed).for_read("unknown", map! {}, ());
    assert!(is_forbidden(ash::read(query, ())));
    // Other actions are not filtered.
    assert!(ash::create_input(Mixed, map! {}, ()).is_err());
}

#[test]
fn every_kind_of_static_decision_filters() {
    setup();
    let count =
        |resource: Resource, actor: Map| ash::read(resource, opts! { actor: actor }).unwrap().len();
    seed(FinalBypass, map! {});
    assert_eq!(count(FinalBypass::resource(), map! {}), 0);

    seed(Leveled, map! { public: true });
    seed(Leveled, map! { public: false });
    let leveled = |actor: Map| count(Leveled::resource(), actor);
    assert_eq!([0, 1, 2].map(|level| leveled(map! { level: level })), [0, 1, 2]);
    assert_eq!(leveled(map! { level: 0, admin: true }), 2);

    let child = seed(Child, map! { parent_id: seed(Parent, map! {}).value("id") });
    seed(Child, map! {});
    let of_admins = |admin: bool| -> Vec<Value> {
        let opts = opts! { action: "of_admins", actor: map! { admin: admin } };
        ash::read(Child, opts).unwrap().iter().map(|child| child.value("id")).collect()
    };
    assert_eq!(of_admins(true), [child.value("id")]);
    assert_eq!(of_admins(false), []);
}

#[test]
fn static_decisions_filter_related_records() {
    setup();
    let parent = seed(Parent, map! {});
    let child = seed(Child, map! { parent_id: parent.value("id"), secret: "x" });
    let related = |query: Query| {
        let parents = Query::from(Parent).load(("first_child", query.clone()));
        let parents = parents.load(("children", query));
        let parent = ash::read_one(parents, opts! { authorize: true }).unwrap().unwrap();
        assert!(!parent["first_child"].is_not_loaded());
        (parent.related("first_child").is_some(), parent.related_list("children").len())
    };
    assert_eq!(related(Child.into()), (false, 0));
    assert_eq!(related(Query::from(Child).select(&["secret"])), (false, 0));
    assert_eq!(related(Query::from(Child).select(&["id"])), (true, 1));

    // A record that is hidden can not be related.
    let choose = |authorize: bool| {
        let opts = opts! { action: "choose", authorize: authorize };
        ash::update_input(&parent, map! { favorite: child.value("id") }, opts)
    };
    let error = choose(true).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(error.to_string().contains("not found"), "{error}");
    assert_eq!(choose(false).unwrap()["favorite_id"], child["id"]);
}

#[test]
fn nothing_is_read_or_counted_when_no_record_can_be_returned() {
    setup();
    let query = Query::from(Paged).filter(expr!(id == ^ash::uuid::generate()));
    let page = ash::page::PageOpts::new().limit(5).count(true);
    let read = |actor: Value| ash::read(query.clone(), opts! { actor: actor, page: page.clone() });
    let page = read(Value::Nil).unwrap().into_page().unwrap();
    assert_eq!((page.results.len(), page.count), (0, Some(0)));
    let error = read(map! { admin: true }.into()).unwrap_err().to_string();
    assert!(error.contains("does not support read"), "{error}");
}

#[test]
fn errors_show_breakdowns() {
    setup();
    let error = ash::create_input(Tweet, map! {}, ()).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("forbidden:\n\npolicy_config::Tweet.create\n"), "{text}");
    assert!(text.contains("authorize if: actor is present | ✘ | ⬇"), "{text}");
}

#[test]
fn breakdowns_are_logged() {
    setup();
    let can = |opts: Opts| ash::can((Tweet, "create"), Value::Nil, opts).unwrap();
    assert!(!can(Opts::new()));
    let logs = take_logs(LogLevel::Error);
    assert_eq!(logs.len(), 1);
    assert!(logs[0].contains("Policy Breakdown"));
    assert!(!can(opts! { log_policy_breakdown: false }));
    assert_eq!(take_logs(LogLevel::Error), [""; 0]);
}

#[test]
fn successful_breakdowns_are_logged() {
    setup();
    let tweet = seed(Tweet, map! { age: 30 });
    take_logs(LogLevel::Debug);
    ash::update_input(&tweet, map! {}, opts! { actor: map! { id: 1 } }).unwrap();
    let logs = take_logs(LogLevel::Debug);
    assert!(logs[0].starts_with("Successful authorization: policy_config::Tweet.update\n"));
    assert!(logs[0].contains("Generated Filter:\nage > 21\n"), "{}", logs[0]);
    assert!(
        logs[0].contains("authorize if: is old enough when writing | age > 21 | ✓ | 🔎"),
        "{}",
        logs[0]
    );

    // Hidden fields are part of successful requests.
    let record = seed(Secretive, map! { secret: "x" });
    take_logs(LogLevel::Debug);
    let opts = opts! { actor: map! { admin: false } };
    let records =
        ash::authorizer::apply_field_level_auth(Secretive::resource(), vec![record], &opts);
    assert!(records.unwrap()[0]["secret"].is_forbidden_field());
    let logs = take_logs(LogLevel::Debug);
    assert!(logs[0].contains(" for applying field-level auth fields: [:secret] "), "{}", logs[0]);
    assert!(logs[0].contains("authorize if: is old enough when writing | true"), "{}", logs[0]);
}
