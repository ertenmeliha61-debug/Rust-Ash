//! Policies that are decided against the records.

use super::*;
use ash::Domain as DomainRef;
use ash::data_layer::ets::Ets;
use ash::data_layer::{DataLayer, DlQuery, DlResult, Feature, LateralJoinLink};
use ash::policy::*;
use ash::query::DataLayerQueryOpts;
use ash::resource::BulkStrategy;
use ash::sort::Sort;
use chrono::{DateTime, Utc};
use std::cell::Cell;

domain! {
    pub Domain;
    resources {
        resource Plain
        resource NotSelectedByDefault
        resource ForbidIf
        resource TwoFilters
        resource TwoFiltersAndRuntime
        resource AuthorizeUnless
        resource ExprUnless
        resource Transactional
        resource Unsafe
        resource TenantGrant
        resource TenantDoc
        resource TenantRecord
        resource VersionedDoc
        resource VersionedOwnedDoc
        resource ArgumentNote
        resource ActorNote
        resource Tag
        resource RuntimePostTag
        resource FilterPostTag
        resource Post
        resource RuntimeTag
        resource JoinedPost
        resource JoinedTag
    }
}
domain! {
    pub AlwaysAuthorize;
    authorization { authorize :always }
    resources { resource AlwaysAuthorized }
}

/// Never says anything without data.
macro_rules! runtime_check {
    ($name:ident, $description:literal, |$record:ident| $passes:expr) => {
        struct $name;
        impl Check for $name {
            fn describe(&self) -> String {
                $description.into()
            }
            fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
                Ok(CheckOutcome::Unknown)
            }
            fn check(
                &self,
                _: &Value,
                records: Vec<Record>,
                _: &Map,
                _: &PolicyState,
            ) -> Result<Vec<Record>> {
                Ok(records.into_iter().filter(|$record| $passes).collect())
            }
        }
    };
}
runtime_check!(Allowed, "record is allowed", |record| record["allowed"].is_truthy());
runtime_check!(Denied, "record is denied", |record| !record["allowed"].is_truthy());
runtime_check!(Never, "never, decided against the records", |_record| false);
runtime_check!(EveryRecord, "always, decided against the records", |_record| true);

/// A resource with a flag, whose reads have the given policies.
macro_rules! flagged {
    ($name:ident $domain:ident { $($attributes:tt)* } { $($policies:tt)* } $($rest:tt)*) => {
        resource! {
            pub $name, domain: $domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                uuid_primary_key :id
                $($attributes)*
            }
            policies {
                policy action_type(:create) { authorize_if always() }
                $($policies)*
            }
            $($rest)*
        }
    };
}

flagged! {
    Plain Domain { attribute :allowed, :boolean, allow_nil?: false, public?: true } {
        policy action_type([:update, :destroy]) { authorize_if always() }
        policy action_type(:read) { access_type :runtime  authorize_if Allowed }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    code_interface { define :destroy_record, action: :destroy, type: :destroy }
}
flagged! {
    NotSelectedByDefault Domain {
        attribute :allowed, :boolean, allow_nil?: false, public?: true, select_by_default?: false
    } {
        policy action_type(:read) { access_type :runtime  authorize_if Allowed }
    }
    actions { defaults [:read, create: [:allowed]] }
}
flagged! {
    ForbidIf Domain { attribute :allowed, :boolean, allow_nil?: false, public?: true } {
        policy action_type(:read) {
            access_type :runtime
            forbid_if Denied
            authorize_if always()
        }
    }
    actions { defaults [:read, create: [:allowed]] }
}
flagged! {
    TwoFilters Domain {
        attribute :allowed, :boolean, allow_nil?: false, public?: true
        attribute :shown, :boolean, allow_nil?: false, default: true, public?: true
    } {
        policy action_type(:read) {
            access_type :runtime
            forbid_unless expr(shown == true)
            authorize_if expr(allowed == true)
        }
    }
    actions { defaults [:read, create: [:allowed, :shown]] }
}
flagged! {
    TwoFiltersAndRuntime Domain {
        attribute :allowed, :boolean, allow_nil?: false, public?: true
        attribute :visible, :boolean, allow_nil?: false, public?: true
        attribute :published, :boolean, allow_nil?: false, public?: true
    } {
        policy action_type(:read) { authorize_if expr(visible == true) }
        policy action_type(:read) { authorize_if expr(published == true) }
        policy action_type(:read) { access_type :runtime  authorize_if Allowed }
    }
    actions { defaults [:read, create: [:allowed, :visible, :published]] }
}
flagged! {
    AuthorizeUnless Domain { attribute :allowed, :boolean, allow_nil?: false, public?: true } {
        policy action_type(:read) { access_type :runtime  authorize_unless Denied }
    }
    actions { defaults [:read, create: [:allowed]] }
}
flagged! {
    ExprUnless Domain { attribute :allowed, :boolean, allow_nil?: false, public?: true } {
        policy action_type(:read) {
            access_type :runtime
            authorize_if Never
            authorize_unless expr(allowed == false)
        }
    }
    actions { defaults [:read, create: [:allowed]] }
}
flagged! {
    AlwaysAuthorized AlwaysAuthorize {
        attribute :allowed, :boolean, allow_nil?: false, public?: true
    } {
        policy action_type(:read) { access_type :runtime  authorize_if Allowed }
    }
    actions { defaults [:read, create: [:allowed]] }
}

resource! {
    pub Transactional, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_runtime }
    attributes {
        uuid_primary_key :id
        attribute :allowed, :boolean, allow_nil?: false, public?: true
        attribute :body, :string, public?: true
    }
    actions { defaults [:read, :destroy, create: [:allowed, :body], update: [:body]] }
    policies {
        policy action_type([:read, :create]) { authorize_if always() }
        policy action_type([:update, :destroy]) {
            access_type :runtime
            forbid_if Denied
            authorize_if always()
        }
    }
}

resource! {
    pub TenantGrant, domain: Domain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id  global? true }
    attributes {
        uuid_primary_key :id
        attribute :org_id, :string, public?: true
        attribute :doc_id, :uuid, public?: true
        attribute :user_id, :string, public?: true
    }
    actions { defaults [:read, create: [:org_id, :doc_id, :user_id]] }
}
resource! {
    pub TenantDoc, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id  global? true }
    attributes {
        uuid_primary_key :id
        attribute :org_id, :string, public?: true
        attribute :owner_id, :string, public?: true
    }
    relationships {
        has_many :grants, TenantGrant, destination_attribute: :doc_id, public?: true
    }
    actions {
        defaults [:read, create: [:org_id, :owner_id]]
        read :all_tenants { multitenancy :bypass }
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) {
            access_type :runtime
            authorize_if expr(owner_id == ^actor(:id))
            authorize_if expr(exists(grants, user_id == ^actor(:id)))
        }
    }
}
resource! {
    pub TenantRecord, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org_id  global? true }
    attributes {
        uuid_primary_key :id
        attribute :org_id, :string, public?: true
        attribute :allowed, :boolean, allow_nil?: false, public?: true
    }
    actions {
        defaults [:read, create: [:org_id, :allowed]]
        read :all_tenants { multitenancy :bypass }
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) { access_type :runtime  authorize_if Allowed }
    }
}

resource! {
    pub VersionedDoc, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :body, :string, public?: true
        attribute :owner_id, :string, public?: true
        attribute :shown, :boolean, default: false, public?: true
    }
    actions {
        defaults [:read, create: [:id, :body, :owner_id, :shown], update: [:body, :shown]]
    }
    policies {
        policy action_type([:create, :update]) { authorize_if always() }
        policy action_type(:read) {
            access_type :runtime
            authorize_if expr(owner_id == ^actor(:id))
            authorize_if expr(shown == true)
        }
    }
}
resource! {
    pub VersionedOwnedDoc, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_runtime }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :owner_id, :string, public?: true
        attribute :body, :string, public?: true
    }
    actions {
        defaults [:read, create: [:id, :owner_id, :body]]
        update :update { primary? true  accept [:owner_id, :body]  require_atomic? false }
        update :edit { accept [:body]  require_atomic? false }
        update :edit_runtime { accept [:body]  require_atomic? false }
    }
    policies {
        policy action([:read, :create, :update]) { authorize_if always() }
        policy action(:edit) {
            authorize_if Never
            forbid_if expr(owner_id != ^actor(:id))
            authorize_if always()
        }
        policy action(:edit_runtime) {
            access_type :runtime
            authorize_if Never
            forbid_if expr(owner_id != ^actor(:id))
            authorize_if always()
        }
    }
}

resource! {
    pub ArgumentNote, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :owner_id, :string, public?: true
    }
    actions {
        defaults [create: [:owner_id]]
        read :read { primary? true  argument :required_thing, :string, allow_nil?: false }
        read :own_runtime {}
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action(:own_runtime) {
            access_type :runtime
            forbid_unless EveryRecord
            authorize_if expr(owner_id == ^actor(:id))
        }
    }
}
resource! {
    pub ActorNote, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_runtime }
    attributes {
        uuid_primary_key :id
        attribute :owner_id, :string, public?: true
        attribute :org, :string, public?: true
        attribute :title, :string, public?: true
    }
    calculations {
        calculate :hidden_from_actor?, :boolean,
            expr(not is_nil(^actor(:id)) and owner_id != ^actor(:id))
        calculate :owned_by_actor?, :boolean, expr(owner_id == ^actor(:id))
        calculate :owned_by_actor_function?, :boolean, |records, context| {
            let owner = context.actor().field("id");
            let owned = |r: &Record| Value::from(!owner.is_nil() && r["owner_id"] == owner);
            Ok(records.iter().map(owned).collect::<Vec<Value>>())
        } {
            load [:owner_id]
        }
        calculate :in_context_org?, :boolean, expr(org == ^context(:org))
    }
    actions {
        defaults [:read, create: [:owner_id, :org, :title]]
        read :forbid_others {}
        read :forbid_others_runtime {}
        read :authorize_own_runtime {}
        read :authorize_own_function_runtime {}
        read :authorize_unless_others_runtime {}
        read :context_org_runtime {}
        update :update_runtime { accept [:title]  require_atomic? false }
        update :retitle_runtime { accept [:title]  require_atomic? false }
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action(:read) { authorize_if always() }
        policy action(:forbid_others) {
            authorize_if Never
            forbid_if expr(hidden_from_actor? == true)
            authorize_if always()
        }
        policy action([:forbid_others_runtime, :update_runtime]) {
            access_type :runtime
            authorize_if Never
            forbid_if expr(hidden_from_actor? == true)
            authorize_if always()
        }
        policy action(:authorize_own_runtime) {
            access_type :runtime
            forbid_unless EveryRecord
            authorize_if expr(owned_by_actor? == true)
        }
        policy action(:authorize_own_function_runtime) {
            access_type :runtime
            forbid_unless EveryRecord
            authorize_if expr(owned_by_actor_function? == true)
        }
        policy action(:authorize_unless_others_runtime) {
            access_type :runtime
            authorize_if Never
            authorize_unless expr(hidden_from_actor? == true)
        }
        policy action(:context_org_runtime) {
            access_type :runtime
            forbid_unless EveryRecord
            authorize_if expr(in_context_org? == true)
        }
        // A title may not be changed to the name of the org of the note.
        policy action(:retitle_runtime) {
            access_type :runtime
            authorize_if Never
            forbid_if expr(^atomic_ref(:title) == org)
            authorize_if always()
        }
    }
}

resource! {
    pub Tag, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: [:name]] }
}
flagged! {
    RuntimeTag Domain {
        attribute :name, :string, public?: true
        attribute :allowed, :boolean, allow_nil?: false, public?: true
    } {
        policy action_type(:read) { access_type :runtime  authorize_if Allowed }
    }
    actions { defaults [:read, create: [:name, :allowed]] }
}
macro_rules! post_tag {
    ($name:ident { $($policy:tt)* }) => {
        resource! {
            pub $name, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                attribute :post_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
                attribute :tag_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
                attribute :allowed, :boolean, allow_nil?: false, public?: true
            }
            relationships {
                belongs_to :tag, Tag, source_attribute: :tag_id, define_attribute?: false
                // Because of the sort, the tag is read for each parent.
                has_one :runtime_tag, RuntimeTag {
                    source_attribute :tag_id
                    destination_attribute :id
                    sort [name: :asc]
                }
            }
            actions { defaults [:read, create: [:post_id, :tag_id, :allowed]] }
            policies {
                policy action_type(:create) { authorize_if always() }
                policy action_type(:read) { $($policy)* }
            }
        }
    };
}
post_tag!(RuntimePostTag { access_type :runtime  authorize_if Allowed });
post_tag!(FilterPostTag { authorize_if expr(allowed == true) });
resource! {
    pub Post, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, create: []] }
    relationships {
        many_to_many :runtime_tags, Tag {
            through RuntimePostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
        has_many :runtime_post_tags, RuntimePostTag, destination_attribute: :post_id
        has_many :runtime_tags_through, Tag, through: [:runtime_post_tags, :tag]
        many_to_many :filter_tags, Tag {
            through FilterPostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
        has_many :filter_post_tags, FilterPostTag, destination_attribute: :post_id
        has_many :filter_tags_through, Tag, through: [:filter_post_tags, :tag]
        has_many :runtime_destination_tags_through, RuntimeTag,
            through: [:filter_post_tags, :runtime_tag]
    }
}

fn authorized() -> Opts {
    opts! { authorize: true }
}
fn read(query: impl Into<Query>, opts: Opts) -> Vec<Record> {
    ash::read(query, opts).unwrap().into_iter().collect()
}
fn allowed_and_denied(resource: impl Into<Resource>) -> (Record, Record) {
    let resource = resource.into();
    (seed(resource, map! { allowed: true }), seed(resource, map! { allowed: false }))
}

#[test]
fn every_record_is_checked() {
    for resource in [
        Plain::resource(),
        ForbidIf::resource(),
        AuthorizeUnless::resource(),
        ExprUnless::resource(),
    ] {
        let (allowed, _) = allowed_and_denied(resource);
        seed(resource, map! { allowed: false });
        assert_eq!(ids(read(resource, authorized())), sorted_ids(&[&allowed]), "{resource:?}");
    }
}

#[test]
fn several_filters_in_runtime_policies() {
    let allowed = seed(TwoFilters, map! { allowed: true });
    seed(TwoFilters, map! { allowed: true, shown: false });
    seed(TwoFilters, map! { allowed: false });
    assert_eq!(ids(read(TwoFilters, authorized())), sorted_ids(&[&allowed]));

    let create = |allowed: bool, visible: bool, published: bool| {
        let input = map! { allowed: allowed, visible: visible, published: published };
        seed(TwoFiltersAndRuntime, input)
    };
    let allowed = create(true, true, true);
    create(false, true, true);
    create(true, false, true);
    create(true, true, false);
    assert_eq!(ids(read(TwoFiltersAndRuntime, authorized())), sorted_ids(&[&allowed]));
}

#[test]
fn checks_see_attributes_that_are_not_selected() {
    for resource in [Plain::resource(), ForbidIf::resource()] {
        let (allowed, _) = allowed_and_denied(resource);
        let records = read(Query::new(resource).select(&["id"]), authorized());
        assert!(records[0]["allowed"].is_not_loaded());
        assert_eq!(ids(records), sorted_ids(&[&allowed]));
    }
    let (allowed, denied) = allowed_and_denied(NotSelectedByDefault);
    for query in
        [Query::from(NotSelectedByDefault), Query::from(NotSelectedByDefault).select(&["id"])]
    {
        let records = read(query, authorized());
        assert!(records[0]["allowed"].is_not_loaded());
        assert_eq!(ids(records), sorted_ids(&[&allowed]));
    }
    let error = ash::get(NotSelectedByDefault, denied.value("id"), authorized()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound));

    // The check is internal, so a domain that requires authorization does not get in the way.
    let (allowed, _) = allowed_and_denied_as_users(AlwaysAuthorized);
    let records = read(Query::from(AlwaysAuthorized).select(&["id"]), Opts::new());
    assert_eq!(ids(records), sorted_ids(&[&allowed]));
}
fn allowed_and_denied_as_users(resource: impl Into<Resource>) -> (Record, Record) {
    let resource = resource.into();
    let create =
        |allowed: bool| ash::create_input(resource, map! { allowed: allowed }, ()).unwrap();
    (create(true), create(false))
}

#[test]
fn altered_queries_carry_the_check() {
    let query = Query::from(Plain).for_read("read", map! {}, ());
    let opts = opts! { alter_source: true, run_queries: false, maybe_is: false };
    let outcome = ash::can_outcome(query, Value::Nil, opts).unwrap();
    let ash::can::CanOutcome::Yes(Some(subject)) = outcome else { panic!("{outcome:?}") };
    let query = subject.into_query().unwrap();
    assert_eq!(query.authorize_results.len(), 1);
    // Nobody would run the check.
    let error = query.data_layer_query().err().unwrap();
    assert_eq!(error.kind(), ErrorKind::AssumptionFailed);
    let opts = DataLayerQueryOpts { runs_authorize_results: true, ..Default::default() };
    assert!(query.data_layer_query_with(opts).is_ok());
}

fn as_user(id: &str) -> Opts {
    opts! { actor: map! { id: id } }
}

#[test]
fn filters_on_records_respect_tenants() {
    let doc = |org: &str| {
        let opts = opts! { tenant: org, authorize: false };
        ash::create_input(TenantDoc, map! { owner_id: "owner" }, opts).unwrap()
    };
    let own = doc("org_a");
    let grant = |org: &str| {
        let input = map! { doc_id: own.value("id"), user_id: "other" };
        ash::create_input(TenantGrant, input, opts! { tenant: org }).unwrap()
    };
    grant("org_b");
    assert_eq!(read(TenantDoc, as_user("other").tenant("org_a")).len(), 0);
    grant("org_a");
    assert_eq!(ids(read(TenantDoc, as_user("other").tenant("org_a"))), sorted_ids(&[&own]));

    doc("org_b");
    let all = as_user("owner").tenant("org_a").action("all_tenants");
    assert_eq!(read(TenantDoc, all).len(), 2);

    let record = |org: &str, allowed: bool| {
        ash::create_input(TenantRecord, map! { allowed: allowed }, opts! { tenant: org }).unwrap()
    };
    let allowed = record("org_a", true);
    record("org_b", false);
    let query = Query::from(TenantRecord).select(&["id"]);
    let all = opts! { tenant: "org_a", action: "all_tenants" };
    assert_eq!(ids(read(query, all)), sorted_ids(&[&allowed]));
}

fn date(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}

#[test]
fn filters_on_records_respect_time_travel() {
    let (then, later) = (date("2020-06-01T00:00:00Z"), date("2021-06-01T00:00:00Z"));
    let between = date("2020-09-01T00:00:00Z");
    let at = |time: DateTime<Utc>| opts! { as_of: time, authorize: false };
    for (id, shown_first) in [(1, false), (2, true)] {
        let body = |shown: bool| if shown { "shown" } else { "hidden" };
        let input = map! {
            id: id, body: body(shown_first), owner_id: "owner", shown: shown_first
        };
        let doc = ash::create_input(VersionedDoc, input, at(then)).unwrap();
        let input = map! { body: body(!shown_first), shown: !shown_first };
        ash::update_input(&doc, input, at(later)).unwrap();
    }
    let visible = |opts: Opts| -> Vec<(Value, Value)> {
        read(VersionedDoc, opts).iter().map(|r| (r.value("id"), r.value("body"))).collect()
    };
    assert_eq!(visible(as_user("other").as_of(between)), [(2.into(), "shown".into())]);
    assert_eq!(visible(as_user("other")), [(1.into(), "shown".into())]);

    // Updates are decided on the version that they change.
    let input = map! { id: 1, owner_id: "bob", body: "bob's" };
    let doc = ash::create_input(VersionedOwnedDoc, input, opts! { as_of: then }).unwrap();
    let input = map! { owner_id: "alice", body: "alice's" };
    ash::update_input(&doc, input, opts! { as_of: later }).unwrap();
    let bobs = read(VersionedOwnedDoc, opts! { as_of: between }).remove(0);
    for action in ["edit", "edit_runtime"] {
        let opts = as_user("alice").as_of(between).action(action);
        assert_forbidden(ash::update_input(&bobs, map! { body: "changed" }, opts));
    }
}

#[test]
fn records_are_not_checked_through_a_read_action() {
    let own = seed(ArgumentNote, map! { owner_id: "alice" });
    seed(ArgumentNote, map! { owner_id: "bob" });
    let records = read(ArgumentNote, as_user("alice").action("own_runtime"));
    assert_eq!(ids(records), sorted_ids(&[&own]));
}

#[test]
fn filters_on_calculations() {
    let note = |owner: &str, org: &str| {
        seed(ActorNote, map! { owner_id: owner, org: org, title: format!("{owner}'s") })
    };
    let alices = note("alice", "org_a");
    let bobs = note("bob", "org_b");
    let titles = |action: &str, context: Map| -> Vec<Value> {
        let opts = as_user("alice").action(action).context(context);
        read(ActorNote, opts).iter().map(|r| r.value("title")).collect()
    };
    for action in [
        "forbid_others",
        "forbid_others_runtime",
        "authorize_own_runtime",
        "authorize_own_function_runtime",
        "authorize_unless_others_runtime",
    ] {
        assert_eq!(titles(action, map! {}), [Value::from("alice's")], "{action}");
    }
    assert_eq!(titles("context_org_runtime", map! { org: "org_a" }), ["alice's".into()]);
    let shared = map! { shared: map! { org: "org_b" } };
    assert_eq!(titles("context_org_runtime", shared), ["bob's".into()]);

    let update = |note: &Record, action: &str, title: &str| {
        ash::update_input(note, map! { title: title }, as_user("alice").action(action))
    };
    assert_forbidden(update(&bobs, "update_runtime", "changed"));
    update(&alices, "update_runtime", "changed").unwrap();
    assert_forbidden(update(&bobs, "retitle_runtime", "org_b"));
    update(&bobs, "retitle_runtime", "changed").unwrap();
}

#[test]
fn updates_and_destroys() {
    let (allowed, denied) = allowed_and_denied(Transactional);
    let update = |record: &Record| ash::update_input(record, map! { body: "x" }, authorized());
    assert_forbidden(update(&denied));
    update(&allowed).unwrap();
    assert_forbidden(ash::destroy(&denied, authorized()));
    ash::destroy(&allowed, authorized()).unwrap();
    assert_eq!(ids(read(Transactional, opts! { authorize: false })), sorted_ids(&[&denied]));
}

// Its runtime checks can not undo anything.
resource! {
    pub Unsafe, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :allowed, :boolean, allow_nil?: false, public?: true
    }
    actions { defaults [:read, create: [:allowed], update: [:allowed]] }
    policies {
        policy action_type(:update) { access_type :runtime  authorize_if Allowed }
    }
}
#[test]
fn updates_without_transactions() {
    let record = ash::seed::seed(Unsafe, map! { allowed: true }, ()).unwrap();
    let error = ash::can((&record, "update"), Value::Nil, ()).unwrap_err().to_string();
    assert!(error.contains("data layer does\nnot support transactions"), "{error}");
}

#[test]
fn bulk_actions_without_records() {
    let (allowed, denied) = allowed_and_denied(Plain);
    let all = || read(Plain, opts! { authorize: false });
    let opts = || opts! { authorize: true, return_errors: true };
    for opts in [
        opts(),
        opts().strategy(&[BulkStrategy::Atomic]),
        opts().strategy(&[BulkStrategy::Atomic, BulkStrategy::Stream]),
    ] {
        let result = ash::bulk_destroy(Query::from(Plain), "destroy", map! {}, opts);
        assert_eq!(result.errors.unwrap()[0].class(), ErrorClass::Forbidden);
        assert_eq!(all().len(), 2);
    }
    // Code interfaces that are given a primary key use bulk actions.
    for record in [&allowed, &denied] {
        assert_forbidden(Plain::destroy_record(record.value("id"), (), authorized()));
        assert_eq!(all().len(), 2);
    }
    let atomic = opts! { authorize: true, return_errors: true, strategy: &[BulkStrategy::Atomic] };
    let result = ash::bulk_update(Query::from(Plain), "update", map! { allowed: true }, atomic);
    assert_eq!(result.errors.unwrap()[0].class(), ErrorClass::Forbidden);

    let stream = opts! { authorize: true, strategy: &[BulkStrategy::Stream] };
    assert!(ash::bulk_destroy(Query::from(Plain), "destroy", map! {}, stream).is_success());
    assert_eq!(ids(all()), sorted_ids(&[&denied]));
}

#[test]
fn join_resources() {
    let post = seed(Post, map! {});
    let mut tags = vec![];
    for (name, allowed) in [("allowed", true), ("denied", false)] {
        let tag = seed(Tag, map! { name: name });
        let join = map! {
            post_id: post.value("id"), tag_id: tag.value("id"), allowed: allowed
        };
        seed(RuntimePostTag, join.clone());
        seed(FilterPostTag, join);
        tags.push(tag);
    }
    let names = |post: &Record, relationship: &str| -> Vec<Value> {
        post.related_list(relationship).iter().map(|tag| tag.value("name")).collect()
    };
    let load = |relationship: &str, limit: Option<usize>| {
        let query = Query::from(Tag).limit(limit);
        ash::load(post.clone(), (relationship, query), authorized())
            .map(|post| names(&post, relationship))
    };
    assert_eq!(load("runtime_tags", None).unwrap(), ["allowed".into()]);
    assert_eq!(load("filter_tags", None).unwrap(), ["allowed".into()]);
    assert_eq!(load("filter_tags", Some(10)).unwrap(), ["allowed".into()]);
    assert_eq!(load("filter_tags_through", None).unwrap(), ["allowed".into()]);
    // The data layer joins the records without anybody seeing them.
    assert_forbidden(load("runtime_tags", Some(10)));
    assert_forbidden(load("runtime_tags_through", None));
    assert_forbidden(load("runtime_tags_through", Some(10)));

    // Neither are the records at the end of the path, when they are read for each parent.
    for allowed in [true, false] {
        let tag = seed(RuntimeTag, map! { name: "tag", allowed: allowed });
        let join = map! { post_id: post.value("id"), tag_id: tag.value("id"), allowed: true };
        seed(FilterPostTag, join);
    }
    let loaded = ash::load(post.clone(), "runtime_destination_tags_through", authorized());
    assert_forbidden(loaded);

    // The records of each post are kept apart.
    let other = seed(Post, map! {});
    let join = map! {
        post_id: other.value("id"), tag_id: tags[0].value("id"), allowed: false
    };
    seed(RuntimePostTag, join);
    let posts = ash::load(vec![post.clone(), other], "runtime_tags", authorized()).unwrap();
    assert_eq!(names(&posts[0], "runtime_tags"), ["allowed".into()]);
    assert_eq!(names(&posts[1], "runtime_tags").len(), 0);
}

thread_local! {
    static LATERAL_JOINS: Cell<usize> = const { Cell::new(0) };
}
/// An [`Ets`] that prefers lateral joins for many to many relationships.
struct Joining;
impl DataLayer for Joining {
    fn name(&self) -> Atom {
        atom!("Joining")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        Ets.can(resource, feature)
    }
    fn prefer_lateral_join_for_many_to_many(&self) -> bool {
        true
    }
    fn resource_to_query(&self, resource: Resource, domain: Option<DomainRef>) -> DlQuery {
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
    fn set_context(&self, resource: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        Ets.set_context(resource, query, context)
    }
    fn run_query(&self, query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
        Ets.run_query(query, resource)
    }
    fn run_query_with_lateral_join(
        &self,
        query: DlQuery,
        root_data: &[Record],
        source: Resource,
        path: &[LateralJoinLink],
    ) -> DlResult<Vec<Record>> {
        LATERAL_JOINS.set(LATERAL_JOINS.get() + 1);
        Ets.run_query_with_lateral_join(query, root_data, source, path)
    }
    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        Ets.create(resource, changeset)
    }
}
resource! {
    pub JoinedTag, domain: Domain, data_layer: Joining;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: [:name]] }
}
resource! {
    pub JoinedPost, domain: Domain, data_layer: Joining;
    attributes { uuid_primary_key :id }
    actions { defaults [:read, create: []] }
    relationships {
        many_to_many :runtime_tags, JoinedTag {
            through RuntimePostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
        many_to_many :filter_tags, JoinedTag {
            through FilterPostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
    }
}

/// A data layer that joins the records can not run the check on the ones in between.
#[test]
fn join_resources_are_read_for_checks_instead_of_joined() {
    let posts = [seed(JoinedPost, map! {}), seed(JoinedPost, map! {})];
    let tags = ["allowed", "denied"].map(|name| seed(JoinedTag, map! { name: name }));
    // The tag that the first post may show belongs to the second one as well.
    for (post, tag, allowed) in [(0, 0, true), (0, 1, false), (1, 0, false)] {
        for join in [RuntimePostTag::resource(), FilterPostTag::resource()] {
            let ids = map! { post_id: posts[post].value("id"), tag_id: tags[tag].value("id") };
            seed(join, ids.with("allowed", allowed));
        }
    }
    let load = |relationship: &str| {
        LATERAL_JOINS.take();
        let loaded = ash::load(posts.to_vec(), relationship, authorized()).unwrap();
        let names = |post: &Record| -> Vec<Value> {
            post.related_list(relationship).iter().map(|tag| tag.value("name")).collect()
        };
        (loaded.iter().map(names).collect::<Vec<_>>(), LATERAL_JOINS.take())
    };
    let expected = vec![vec![Value::from("allowed")], vec![]];
    assert_eq!(load("runtime_tags"), (expected.clone(), 0));
    assert_eq!(load("filter_tags"), (expected, 1));
}
