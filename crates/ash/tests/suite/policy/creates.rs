//! Policies of create actions that depend on the created record: it is checked inside of the
//! transaction, which is rolled back when it is not allowed.

use super::*;
use ash::data_layer::ets::Ets;
use ash::opts::BulkTransaction;
use ash::policy::*;
use ash::tracer::simple::{Simple, Span, gather_spans};
use ash::tracer::{SpanType, TracerRef};
use std::cell::RefCell;

domain! {
    pub Domain;
    resources {
        resource Organization
        resource Post
        resource UnknownPost
        resource MixedPost
        resource ActorCalcPost
        resource BeforeTransactionPost
        resource PostWithoutTransactions
        resource OrganizationWithoutTransactions
    }
}

thread_local! {
    static CHECKED: RefCell<Vec<usize>> = const { RefCell::new(vec![]) };
    static BEFORE_TRANSACTION: RefCell<usize> = const { RefCell::new(0) };
}

/// Can not be expressed as a filter, so it has to see the record.
struct CustomCheck;
impl Check for CustomCheck {
    fn check_type(&self) -> CheckType {
        CheckType::Filter
    }
    fn describe(&self) -> String {
        "custom check without a filter".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(
        &self,
        actor: &Value,
        records: Vec<Record>,
        _: &Map,
        _: &PolicyState,
    ) -> Result<Vec<Record>> {
        CHECKED.with_borrow_mut(|checked| checked.push(records.len()));
        let text = Value::from(format!("ok-{}", actor.field("id")));
        Ok(records.into_iter().filter(|record| record["text"] == text).collect())
    }
}

resource! {
    pub Organization, domain: Domain, data_layer: Ets;
    ets { private? true  transaction_group :policy_creates }
    attributes {
        uuid_primary_key :id
        attribute :owner_id, :uuid, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
}

macro_rules! post {
    ($name:ident { $($actions:tt)* } { $($policies:tt)* } $($rest:tt)*) => {
        resource! {
            pub $name, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true  transaction_group :policy_creates }
            attributes {
                uuid_primary_key :id
                attribute :text, :string, public?: true, allow_nil?: false
            }
            relationships { belongs_to :organization, Organization, public?: true }
            actions {
                default_accept :*
                defaults [:read]
                $($actions)*
            }
            policies {
                policy action_type(:read) { authorize_if always() }
                $($policies)*
            }
            $($rest)*
        }
    };
}

post! {
    Post { defaults [create: :*] } {
        policy action_type(:create) { authorize_if expr(organization.owner_id == ^actor(:id)) }
    }
}
post! {
    UnknownPost { defaults [create: :*] } {
        policy action_type(:create) { authorize_if CustomCheck }
    }
}
post! {
    MixedPost { defaults [create: :*] } {
        policy action_type(:create) {
            forbid_unless expr(organization.owner_id == ^actor(:id))
            authorize_if CustomCheck
        }
    }
}
post! {
    ActorCalcPost {
        create :create_forbid_others {}
        create :create_authorize_own {}
        create :create_in_context_org {}
    } {
        policy action(:create_forbid_others) {
            forbid_if expr(in_others_org? == true)
            authorize_if always()
        }
        policy action(:create_authorize_own) { authorize_if expr(in_actors_org? == true) }
        policy action(:create_in_context_org) { authorize_if expr(in_context_org? == true) }
    }
    calculations {
        calculate :in_others_org?, :boolean,
            expr(not is_nil(^actor(:id)) and organization.owner_id != ^actor(:id))
        calculate :in_actors_org?, :boolean, expr(organization.owner_id == ^actor(:id))
        calculate :in_context_org?, :boolean, expr(organization.id == ^context(:organization_id))
    }
}

fn count_before_transaction(changeset: Changeset, _: &Context) -> Result<Changeset> {
    BEFORE_TRANSACTION.with_borrow_mut(|count| *count += 1);
    Ok(changeset)
}
post! {
    BeforeTransactionPost {
        create :without_opt_in { change before_transaction(count_before_transaction) }
        create :with_opt_in {
            allow_post_action_authorization? true
            change before_transaction(count_before_transaction)
        }
    } {
        policy action_type(:create) { authorize_if expr(organization.owner_id == ^actor(:id)) }
    }
}

resource! {
    pub OrganizationWithoutTransactions, domain: Domain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :owner_id, :uuid, public?: true
    }
}
resource! {
    pub PostWithoutTransactions, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :organization, OrganizationWithoutTransactions, public?: true }
    actions { defaults [create: [:organization_id]] }
    policies {
        policy action_type(:create) { authorize_if expr(organization.owner_id == ^actor(:id)) }
    }
}

fn id() -> Value {
    ash::uuid::generate().into()
}
fn actor(id: &Value) -> Map {
    map! { id: id.clone() }
}
fn organization(owner: &Value) -> Record {
    seed(Organization, map! { owner_id: owner.clone() })
}
fn create(
    resource: impl Into<Resource>,
    text: &str,
    organization: &Record,
    actor_id: &Value,
    opts: Opts,
) -> Result<Record> {
    let input = map! { text: text, organization_id: organization.value("id") };
    ash::create_input(resource, input, opts.actor(actor(actor_id)))
}
fn stored(resource: impl Into<Query>) -> usize {
    ash::read(resource, opts! { authorize: false }).unwrap().len()
}

#[test]
fn filters_on_relationships() {
    let owner = id();
    let organization = organization(&owner);
    create(Post, "hi", &organization, &owner, Opts::new()).unwrap();
    assert_forbidden(create(Post, "hi", &organization, &id(), Opts::new()));
    assert_eq!(stored(Post), 1);
}

#[test]
fn filters_on_calculations() {
    let owner = id();
    let (own, other) = (organization(&owner), organization(&id()));
    let create = |action: &str, organization: &Record, context: Map| {
        let opts = opts! { action: action, context: context };
        create(ActorCalcPost, "hi", organization, &owner, opts)
    };
    assert_forbidden(create("create_forbid_others", &other, map! {}));
    create("create_forbid_others", &own, map! {}).unwrap();
    assert_eq!(stored(ActorCalcPost), 1);

    create("create_authorize_own", &own, map! {}).unwrap();
    assert_forbidden(create("create_authorize_own", &other, map! {}));

    let context = |organization: &Record| map! { organization_id: organization.value("id") };
    create("create_in_context_org", &own, context(&own)).unwrap();
    assert_forbidden(create("create_in_context_org", &own, context(&other)));
}

#[test]
fn checks_without_a_filter_see_the_record() {
    let owner = id();
    let organization = organization(&owner);
    let opts = opts! { tracer: TracerRef::new(Simple) };
    create(UnknownPost, &format!("ok-{owner}"), &organization, &owner, opts).unwrap();
    assert_eq!(CHECKED.take(), [1]);
    fn find<'a>(spans: &'a [Span], type_: &SpanType) -> Option<&'a Span> {
        let nested = |span: &'a Span| find(&span.spans, type_);
        spans.iter().find(|span| span.type_ == *type_).or_else(|| spans.iter().find_map(nested))
    }
    let spans = gather_spans();
    let span = find(&spans, &SpanType::Authorization("runtime_check".into())).unwrap();
    assert_eq!(span.metadata.get_atom("resource"), Some(&UnknownPost::resource().into()));
    assert_eq!(span.metadata.get_atom("action"), Some(&atom!("create").into()));
    assert_eq!(span.metadata.get_atom("phase"), Some(&atom!("runtime_check").into()));
    assert!(span.parent_id.is_some());

    assert_forbidden(create(UnknownPost, "nope", &organization, &owner, Opts::new()));
    assert_eq!(CHECKED.take(), [1]);
    assert_eq!(stored(UnknownPost), 1);
}

#[test]
fn filters_together_with_other_checks() {
    let owner = id();
    let (own, other) = (organization(&owner), organization(&id()));
    let ok = format!("ok-{owner}");
    create(MixedPost, &ok, &own, &owner, Opts::new()).unwrap();
    assert_eq!(CHECKED.take(), [1]);
    assert_forbidden(create(MixedPost, "wrong", &own, &owner, Opts::new()));
    assert_eq!(CHECKED.take(), [1]);
    // The check does not run when the filter does not match.
    assert_forbidden(create(MixedPost, &ok, &other, &owner, Opts::new()));
    assert_eq!(CHECKED.take(), [0; 0]);
    assert_eq!(stored(MixedPost), 1);
}

#[test]
fn hooks_outside_of_the_transaction_need_an_opt_in() {
    let owner = id();
    let organization = organization(&owner);
    let create = |action: &str, text: &str, actor: &Value| {
        create(BeforeTransactionPost, text, &organization, actor, opts! { action: action })
    };
    let error = assert_forbidden(create("without_opt_in", "hi", &owner));
    assert!(error.has_kind(ErrorKind::CannotFilterCreates));
    assert!(error.to_string().contains("before_transaction"), "{error}");
    assert_eq!(BEFORE_TRANSACTION.take(), 0);

    create("with_opt_in", "hi", &owner).unwrap();
    assert_eq!(BEFORE_TRANSACTION.take(), 1);
    // The hook runs, although the record is rolled back.
    assert_forbidden(create("with_opt_in", "rejected", &id()));
    assert_eq!(BEFORE_TRANSACTION.take(), 1);
    assert_eq!(stored(BeforeTransactionPost), 1);
}

#[test]
fn bulk_creates_without_a_transaction_are_forbidden() {
    let organization = organization(&id());
    let create = |transaction: BulkTransaction| {
        let input = map! { text: "rejected", organization_id: organization.value("id") };
        let opts = opts! { actor: actor(&id()), transaction: transaction, return_errors: true };
        ash::bulk_create([input], Post, "create", opts)
    };
    let result = create(BulkTransaction::Batch);
    assert_eq!(result.errors.unwrap()[0].class(), ErrorClass::Forbidden);
    assert_eq!(stored(Post), 0);

    let errors = create(BulkTransaction::None).errors.unwrap();
    assert!(errors[0].has_kind(ErrorKind::CannotFilterCreates), "{errors:?}");
}

#[test]
fn data_layers_without_transactions() {
    let result = ash::create_input(PostWithoutTransactions, map! {}, opts! { actor: actor(&id()) });
    let error = assert_forbidden(result);
    assert!(error.has_kind(ErrorKind::CannotFilterCreates));
    assert!(error.to_string().contains("does not\nsupport transactions"), "{error}");

    // Asking says that it can not work, instead of being optimistic.
    let asked = ash::can((PostWithoutTransactions, "create"), actor(&id()), ());
    assert!(assert_forbidden(asked).has_kind(ErrorKind::CannotFilterCreates));
}

#[test]
fn can_does_not_know_before_the_record_exists() {
    let owner = id();
    let changeset = |organization: &Record| {
        let input = map! { text: "hi", organization_id: organization.value("id") };
        Changeset::for_create(Post, "create", input, ())
    };
    // The answer is optimistic, because only the transaction of the action finds out.
    assert!(ash::can(changeset(&organization(&owner)), actor(&owner), ()).unwrap());
    let other = organization(&id());
    assert!(ash::can(changeset(&other), actor(&owner), ()).unwrap());
    let outcome = |opts: Opts| ash::can_outcome(changeset(&other), actor(&owner), opts).unwrap();
    assert_eq!(outcome(opts! { run_queries: false }).as_bool(), None);
}
