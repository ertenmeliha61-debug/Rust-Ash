//! What Ash does with the answers of data layers and authorizers, whatever they are.

use ash::authorizer::{
    Authorizer, AuthorizerContext, AuthorizerState, CheckResult, StrictCheckResult, forbidden_error,
};
use ash::data_layer::{self, DataLayer, DlError, DlQuery, DlResult, Feature, LateralJoinLink};
use ash::filter::Filter;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::query::Aggregate;
use std::sync::Arc;

domain! { AnswersDomain; resources { allow_unregistered? true } }

/// Has no records, and forbids to count them, or to find them for several others at once. Such an
/// error does not have to roll back anything.
struct Uncountable;
impl DataLayer for Uncountable {
    fn name(&self) -> Atom {
        atom!("Uncountable")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        !matches!(feature, Feature::Transact | Feature::AsyncEngine | Feature::Select)
    }
    fn resource_to_query(&self, _: Resource, _: Option<Domain>) -> DlQuery {
        DlQuery::new(())
    }
    fn limit(&self, query: DlQuery, _: usize, _: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn offset(&self, query: DlQuery, _: usize, _: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn sort(&self, query: DlQuery, _: &ash::sort::Sort, _: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn filter(&self, query: DlQuery, _: &Filter, _: Resource) -> DlResult<DlQuery> {
        Ok(query)
    }
    fn run_query(&self, _: DlQuery, _: Resource) -> DlResult<Vec<Record>> {
        Ok(vec![])
    }
    fn run_aggregate_query(&self, _: DlQuery, _: &[Aggregate], _: Resource) -> DlResult<Map> {
        Err(forbidden())
    }
    fn run_query_with_lateral_join(
        &self,
        _: DlQuery,
        _: &[Record],
        _: Resource,
        _: &[LateralJoinLink],
    ) -> DlResult<Vec<Record>> {
        Err(forbidden())
    }
    fn run_aggregate_query_with_lateral_join(
        &self,
        _: DlQuery,
        _: &[Aggregate],
        _: &[Record],
        _: Resource,
        _: &[LateralJoinLink],
    ) -> DlResult<Vec<(Value, Map)>> {
        Err(forbidden())
    }
}
fn forbidden() -> DlError {
    DlError { error: forbidden_error(vec![]), no_rollback: true }
}
resource! {
    Uncounted, domain: AnswersDomain, data_layer: Uncountable;
    attributes { uuid_primary_key :id }
    actions {
        defaults [:read]
        read :paginated { pagination offset?: true, countable: true, required?: false }
    }
    relationships { belongs_to :owner, Owner }
}
resource! {
    pub Owner, domain: AnswersDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, create: []] }
    relationships { has_many :uncounted, Uncounted }
}

#[test]
fn errors_that_do_not_roll_back_are_errors() {
    ash::read(Uncounted, ()).unwrap();
    let page = PageOpts { limit: Some(1), count: Some(true), ..Default::default() };
    let error = ash::read(Uncounted, opts! { action: "paginated", page: page }).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
    let error = ash::count(Uncounted, ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");

    let owners = [(); 2].map(|()| ash::create_input(Owner, map! {}, ()).unwrap()).to_vec();
    ash::load(owners.clone(), "uncounted", ()).unwrap();
    let limited = Query::new(Uncounted).limit(1);
    let error = ash::load(owners, ("uncounted", limited), ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
    let resource = Uncounted::resource();
    let query = Query::new(Uncounted).data_layer_query().unwrap();
    let error = data_layer::run_aggregate_query_with_lateral_join(query, &[], &[], resource, &[]);
    assert_eq!(error.unwrap_err().class(), ErrorClass::Forbidden);
}

/// Allows everything, and says which fields it may hide.
struct Protecting(&'static str, &'static [&'static str]);
impl Authorizer for Protecting {
    fn name(&self) -> Atom {
        Atom::new(self.0)
    }
    fn initial_state(
        &self,
        _: &Value,
        _: Resource,
        _: &Arc<Action>,
        _: Option<Domain>,
    ) -> AuthorizerState {
        Arc::new(())
    }
    fn strict_check(&self, state: AuthorizerState, _: &AuthorizerContext) -> StrictCheckResult {
        StrictCheckResult::Authorized(state)
    }
    fn check(&self, _: &AuthorizerState, _: &AuthorizerContext) -> CheckResult {
        CheckResult::Authorized
    }
    fn protected_fields(&self, _: Resource) -> Vec<Atom> {
        self.1.iter().map(|name| Atom::new(name)).collect()
    }
}
static NAMES: Protecting = Protecting("Names", &["name"]);
static CONTACTS: Protecting = Protecting("Contacts", &["name", "email"]);
/// Does not say anything about fields.
struct Silent;
impl Authorizer for Silent {
    fn name(&self) -> Atom {
        atom!("Silent")
    }
    fn initial_state(
        &self,
        _: &Value,
        _: Resource,
        _: &Arc<Action>,
        _: Option<Domain>,
    ) -> AuthorizerState {
        Arc::new(())
    }
    fn strict_check(&self, state: AuthorizerState, _: &AuthorizerContext) -> StrictCheckResult {
        StrictCheckResult::Authorized(state)
    }
    fn check(&self, _: &AuthorizerState, _: &AuthorizerContext) -> CheckResult {
        CheckResult::Authorized
    }
}
resource! {
    Protected, domain: AnswersDomain, data_layer: Ets, authorizers: [NAMES, Silent, CONTACTS];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :email, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}

#[test]
fn every_authorizer_can_protect_fields() {
    assert_eq!(Protected::resource().protected_fields(), ["name", "email"]);
    assert!(Silent.protected_fields(Protected::resource()).is_empty());
    let opts = || opts! { authorize: true };
    ash::create_input(Protected, map! { name: "a" }, opts()).unwrap();
    assert_eq!(ash::read(Protected, opts()).unwrap().len(), 1);
}
