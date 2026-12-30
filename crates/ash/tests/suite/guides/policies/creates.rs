//! Filter checks on create actions.

use super::*;
use crate::support::{see, seen};
use ash::opts::BulkTransaction;

resource! {
    pub Organization, domain: Guides, data_layer: Ets;
    ets { private? true  transaction_group :guides_policies }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :owner, User }
}

macro_rules! post {
    ($name:ident [$($ets:tt)*] { $($actions:tt)* } { $($policies:tt)* }) => {
        resource! {
            pub $name, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true  $($ets)* }
            actions { default_accept :*  defaults [:read, create: :*]  $($actions)* }
            attributes {
                uuid_primary_key :id
                attribute :status, :atom, default: :draft, public?: true
                attribute :visibility, :atom, default: :private, public?: true
            }
            relationships { belongs_to :organization, Organization { public? true } }
            policies {
                policy action_type(:read) { authorize_if always() }
                $($policies)*
            }
        }
    };
}
post! {
    Post [transaction_group :guides_policies] {
        create :notify {
            accept :*
            change after_action(|_, record, _| { see("after action"); Ok(record) })
            change before_transaction(|changeset, _| { see("before transaction"); Ok(changeset) })
        }
        create :notify_anyway {
            accept :*
            allow_post_action_authorization? true
            change after_action(|_, record, _| { see("after action"); Ok(record) })
            change before_transaction(|changeset, _| { see("before transaction"); Ok(changeset) })
        }
        create :without_transaction { accept :*  transaction? false }
    } {
        policy action_type(:create) { authorize_if expr(organization.owner_id == ^actor(:id)) }
    }
}
post! {
    // Tables are only transactional together when they are in the same group.
    WithoutTransactions [] {} {
        policy action_type(:create) { authorize_if expr(organization.owner_id == ^actor(:id)) }
    }
}
post! {
    Attributes [transaction_group :guides_policies] {} {
        policy action_type(:create) {
            // Evaluated against the inserted row's `status` field
            authorize_if expr(status == :active)
            // Evaluated against the inserted row's organization relationship
            authorize_if expr(organization.owner_id == ^actor(:id))
        }
    }
}
post! {
    // Decided without a query, so transactions are not needed.
    Changing [] {} {
        policy action_type(:create) {
            authorize_if changing_attributes(status: [to: :active])
            authorize_if changing_attributes(visibility: [to: :public])
        }
    }
}
post! {
    // `^atomic_ref` is the new value, which is known before the insert.
    ForeignKey [] {} {
        policy action_type(:create) {
            authorize_if expr(^atomic_ref(:organization_id) == ^actor(:organization_id))
        }
    }
}

struct World {
    owner: Record,
    stranger: Record,
    organization: Record,
}
impl World {
    fn new() -> Self {
        let (owner, stranger) = (user(map! {}), user(map! {}));
        let organization = create(Organization, map! { owner_id: owner["id"].clone() });
        World { owner, stranger, organization }
    }
    fn input(&self) -> Map {
        map! { organization_id: self.organization["id"].clone() }
    }
    fn create(&self, resource: Resource, action: &str, actor: &Record) -> Result<Record> {
        ash::create_input(resource, self.input(), opts! { action: action, actor: actor })
    }
}
fn count<T: ResourceModule>(_: T) -> usize {
    ash::count(T::resource(), opts! { authorize: false }).unwrap()
}
#[track_caller]
fn assert_cannot_filter<T: std::fmt::Debug>(result: Result<T>) -> String {
    let error = assert_forbidden(result);
    assert!(error.has_kind(ErrorKind::CannotFilterCreates), "{error}");
    error.to_string()
}

#[test]
fn are_checked_after_the_insert() {
    let world = World::new();
    world.create(Post::resource(), "create", &world.owner).unwrap();
    assert_forbidden(world.create(Post::resource(), "create", &world.stranger));
    assert_eq!(count(Post), 1);

    let create = |input: Map| ash::create_input(Attributes, input, opts! { actor: &world.owner });
    create(map! { status: "active" }).unwrap();
    create(world.input()).unwrap();
    assert_forbidden(create(map! {}));
    assert_eq!(count(Attributes), 2);
}

#[test]
fn need_transactions() {
    let world = World::new();
    let result = world.create(WithoutTransactions::resource(), "create", &world.owner);
    let text = assert_cannot_filter(result);
    assert!(text.contains("does not support transactions"), "{text}");
    let text =
        assert_cannot_filter(world.create(Post::resource(), "without_transaction", &world.owner));
    assert!(text.contains("transaction? false"), "{text}");
}

#[test]
fn hooks_outside_of_the_transaction_need_an_opt_in() {
    let world = World::new();
    seen();
    let text = assert_cannot_filter(world.create(Post::resource(), "notify", &world.owner));
    assert!(text.contains("allow_post_action_authorization? true"), "{text}");
    assert!(seen().is_empty());
    // The side effects happen regardless of the outcome.
    assert_forbidden(world.create(Post::resource(), "notify_anyway", &world.stranger));
    assert_eq!(seen(), ["before transaction", "after action"]);
    world.create(Post::resource(), "notify_anyway", &world.owner).unwrap();
    assert_eq!(count(Post), 1);
}

#[test]
fn in_bulk() {
    let world = World::new();
    let other = create(Organization, map! { owner_id: world.stranger["id"].clone() });
    let inputs = || [world.input(), map! { organization_id: other["id"].clone() }];
    let opts = |transaction| {
        opts! {
            actor: &world.owner, transaction: transaction, return_records: true, return_errors: true
        }
    };
    let result =
        ash::bulk_create(inputs(), Post, "create", opts(BulkTransaction::Batch).batch_size(1));
    assert_eq!((result.records.unwrap().len(), result.error_count), (1, 1), "{:?}", result.errors);
    assert_forbidden::<()>(Err(result.errors.unwrap().remove(0)));
    assert_eq!(count(Post), 1);

    let result = ash::bulk_create(inputs(), Post, "create", opts(BulkTransaction::None));
    assert!(!result.is_success());
    let errors = result.errors.unwrap();
    assert!(errors.iter().all(|e| e.has_kind(ErrorKind::CannotFilterCreates)), "{errors:?}");
    assert_eq!(count(Post), 1);
}

#[test]
fn without_a_query() {
    let actor = map! { id: 1, organization_id: ash::uuid::generate() };
    let create = |resource: Resource, input: Map| {
        ash::create_input(resource, input, opts! { actor: actor.clone() })
    };
    create(Changing::resource(), map! { status: "active" }).unwrap();
    create(Changing::resource(), map! { visibility: "public" }).unwrap();
    assert_forbidden(create(Changing::resource(), map! { visibility: "private" }));
    assert_forbidden(create(Changing::resource(), map! {}));

    let id = actor.get_atom(atom!("organization_id")).unwrap().clone();
    create(ForeignKey::resource(), map! { organization_id: id }).unwrap();
    let other = ash::uuid::generate();
    assert_forbidden(create(ForeignKey::resource(), map! { organization_id: other }));
}
