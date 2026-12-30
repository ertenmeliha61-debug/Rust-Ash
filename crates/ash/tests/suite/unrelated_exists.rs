//! `exists` over resources without a relationship to them.

use crate::support::id;
use ash::expr::Exists;
use ash::prelude::*;

domain! { pub ExistsDomain; resources { allow_unregistered? true } }

resource! {
    pub ExistsProfile, domain: ExistsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :active, :boolean, default: true, public?: true
        attribute :owner_id, :uuid, public?: true
        attribute :department, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) {
            authorize_if actor_attribute_equals(:role, :admin)
            authorize_if expr(owner_id == ^actor(:id))
        }
    }
}
resource! {
    pub ExistsReport, domain: ExistsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :author_name, :string, public?: true
        attribute :published, :boolean, default: false, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub ExistsUser, domain: ExistsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :role, :atom, default: :user, public?: true
        attribute :secret, :integer, public?: true
    }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :* { authorize_if always() }
        field_policy :name { authorize_if action([:create, :read]) }
        field_policy :secret {
            authorize_if actor_attribute_equals(:role, :admin)
            authorize_if action([:create])
        }
    }
    relationships { has_many :votes, ExistsVote { destination_attribute :user_id  public? true } }
    calculations {
        calculate :has_profile, :boolean, expr(exists(ExistsProfile, name == parent(name))),
            public?: true
        calculate :has_published_report, :boolean,
            expr(exists(ExistsReport, author_name == parent(name) and published == true)),
            public?: true
        calculate :status, :map, expr(%{
            has_profile: exists(ExistsProfile, name == parent(name)),
            has_report: exists(ExistsReport, author_name == parent(name))
        }), public?: true
    }
}
resource! {
    pub ExistsVote, domain: ExistsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :score, :integer, public?: true }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :* { authorize_if always() }
        field_policy :score { authorize_if actor_attribute_equals(:role, :admin) }
    }
    relationships {
        belongs_to :user, ExistsUser, primary_key?: true, allow_nil?: false, public?: true
    }
}

fn create(resource: impl Into<Resource>, input: Map) -> Record {
    ash::create_input(resource.into(), input, opts! { authorize: false }).unwrap()
}
fn user(name: &str, age: i64) -> Record {
    create(ExistsUser, map! { name: name, age: age })
}
fn ids(records: &[&Record]) -> Vec<Value> {
    let mut ids: Vec<Value> = records.iter().map(|record| id(record)).collect();
    ids.sort();
    ids
}
fn read(query: Query, opts: Opts) -> Vec<Value> {
    let found = ash::read(query, opts).unwrap();
    ids(&found.iter().collect::<Vec<_>>())
}

#[test]
fn filters() {
    let [admin, john, jane, bob] =
        [("Admin", 1), ("John", 30), ("Jane", 25), ("Bob", 35)].map(|(name, age)| user(name, age));
    for (name, age, active) in [("John", 30, true), ("Jane", 25, true), ("Alice", 28, false)] {
        create(ExistsProfile, map! { name: name, age: age, active: active });
    }
    for name in ["John", "Jane"] {
        create(ExistsReport, map! { author_name: name, published: true });
    }
    let everybody = ids(&[&admin, &john, &jane, &bob]);
    let both = ids(&[&john, &jane]);
    let same_name = || expr!(exists(ExistsProfile, name == parent(name)));
    let nobody = || expr!(name == "NonExistent" and exists(ExistsProfile, name == parent(name)));
    for (filter, expected) in [
        (same_name(), both.clone()),
        (expr!(exists(ExistsProfile, name == parent(name) and age == parent(age))), both.clone()),
        (expr!(exists(ExistsProfile, active == true)), everybody.clone()),
        (same_name().and(expr!(name == "John")), ids(&[&john])),
        (same_name().and(expr!(exists(ExistsReport, author_name == parent(name)))), both),
        (expr!(not exists(ExistsProfile, name == parent(name))), ids(&[&admin, &bob])),
        (expr!(exists(ExistsProfile, name == parent(name) or age > 27)), everybody),
        (expr!(exists(ExistsProfile, age > parent(age))), ids(&[&admin, &jane])),
        (nobody(), vec![]),
    ] {
        let query = ExistsUser::query().filter(filter.clone());
        assert_eq!(read(query, opts! { authorize: false }), expected, "{filter:?}");
    }
}

#[test]
fn input_respects_the_policies_of_the_resource() {
    let create_user = |name: &str, role: &str, secret: i64| {
        create(ExistsUser, map! { name: name, role: Atom::new(role), secret: secret })
    };
    let admin = create_user("Admin", "admin", 40);
    let user1 = create_user("User1", "user", 25);
    let user2 = create_user("User2", "user", 30);
    for (owner, name, age, department) in [
        (&admin, "Admin", 40, "Management"),
        (&user1, "User1", 25, "Engineering"),
        (&user2, "User2", 30, "Marketing"),
        (&user1, "User1", 26, "Engineering"),
    ] {
        let input = map! { name: name, age: age, owner_id: id(owner), department: department };
        create(ExistsProfile, input);
    }
    create(ExistsReport, map! { author_name: "User1", published: true });
    create(ExistsVote, map! { user_id: id(&user1), score: 2 });

    let as_actor = |filter: Expr, actor: &Record| {
        let query = ExistsUser::query().filter_input(filter);
        read(query, opts! { actor: actor, authorize: true })
    };
    let everybody = ids(&[&admin, &user1, &user2]);
    let same_name = || expr!(exists(ExistsProfile, name == parent(name)));
    assert_eq!(as_actor(same_name(), &user1), ids(&[&user1]));
    assert_eq!(as_actor(same_name(), &admin), everybody);
    let engineer =
        || expr!(exists(ExistsProfile, name == parent(name) and department == "Engineering"));
    assert_eq!(as_actor(engineer(), &user1), ids(&[&user1]));
    assert_eq!(as_actor(engineer(), &user2), ids(&[]));
    let of_user2 = || expr!(exists(ExistsProfile, name == "User2"));
    assert_eq!(as_actor(of_user2(), &user1), ids(&[]));
    assert_eq!(as_actor(of_user2(), &user2), everybody);
    let nested = expr!(exists(
        ExistsReport,
        published == true
            and exists(ExistsProfile, name == parent(author_name) and owner_id == ^id(&user1))
    ));
    assert_eq!(as_actor(nested, &user1), everybody);
    // Fields that the actor can not see
    let by_secret = || expr!(exists(ExistsProfile, age == parent(secret)));
    assert_eq!(as_actor(by_secret(), &user1), ids(&[]));
    assert_eq!(as_actor(by_secret(), &admin), everybody);
    let by_score = || expr!(exists(votes, score > 1 and exists(ExistsVote, score > 1)));
    assert_eq!(as_actor(by_score(), &user1), ids(&[]));
    assert_eq!(as_actor(by_score(), &admin), ids(&[&user1]));
}

#[test]
fn the_data_layer_supports_it() {
    let user = ExistsUser::resource();
    assert!(user.data_layer().can(user, ash::data_layer::Feature::ExistsUnrelated));
}

#[test]
fn calculations() {
    let alice = user("Alice", 25);
    create(ExistsProfile, map! { name: "Alice" });
    create(ExistsReport, map! { author_name: "Alice", published: true });
    let load = ["has_profile", "has_published_report", "status"];
    let alice = ash::load(alice, load, opts! { authorize: false }).unwrap();
    assert_eq!(alice["has_profile"], true.into());
    assert_eq!(alice["has_published_report"], true.into());
    assert_eq!(alice["status"], map! { has_profile: true, has_report: true }.into());
}

#[test]
fn nested_ones_know_their_resources() {
    let expr = expr!(exists(
        ExistsProfile,
        active == true and exists(ExistsReport, author_name == parent(name))
    ));
    let Expr::Exists(outer) = &expr else { panic!("{expr:?}") };
    assert_eq!(outer.resource, Some(ExistsProfile::resource().into()));
    let mut inner: Vec<Option<Resource>> = vec![];
    outer.expr.walk(&mut |node| {
        if let Expr::Exists(exists) = node {
            let Exists { resource, .. } = &**exists;
            inner.push(resource.as_ref().map(|resource| resource.get()));
        }
        true
    });
    assert_eq!(inner, [Some(ExistsReport::resource())]);
}

mod tenants {
    use super::*;

    macro_rules! posts_and_comments {
        ($post:ident, $comment:ident, { $($multitenancy:tt)* }, $($attributes:tt)*) => {
            resource! {
                pub $post, domain: ExistsDomain, data_layer: Ets;
                ets { private? true }
                multitenancy { $($multitenancy)* }
                attributes { uuid_primary_key :id  $($attributes)* }
                actions { defaults [:read, create: []] }
            }
            resource! {
                pub $comment, domain: ExistsDomain, data_layer: Ets;
                ets { private? true }
                multitenancy { $($multitenancy)* }
                attributes {
                    uuid_primary_key :id
                    attribute :post_id, :uuid, public?: true
                    $($attributes)*
                }
                actions { defaults [:read, create: [:post_id]] }
            }
        };
    }
    posts_and_comments!(ContextPost, ContextComment, { strategy :context },);
    posts_and_comments!(
        AttributePost, AttributeComment, { strategy :attribute  attribute :org },
        attribute :org, :string, allow_nil?: false, public?: true
    );

    #[test]
    fn the_other_resource_is_read_in_the_same_tenant() {
        let run = |post: Resource, comment: Resource, filter: Expr| {
            let create = |resource: Resource, tenant: &str, input: Map| {
                ash::create_input(resource, input, opts! { tenant: tenant }).unwrap()
            };
            let with = create(post, "one", map! {});
            let without = create(post, "one", map! {});
            create(comment, "one", map! { post_id: id(&with) });
            create(comment, "two", map! { post_id: id(&without) });
            let query = Query::new(post).filter(filter);
            assert_eq!(read(query, opts! { tenant: "one" }), ids(&[&without]));
        };
        run(
            ContextPost::resource(),
            ContextComment::resource(),
            expr!(not exists(ContextComment, post_id == parent(id))),
        );
        run(
            AttributePost::resource(),
            AttributeComment::resource(),
            expr!(not exists(AttributeComment, post_id == parent(id))),
        );
    }
}

// --------------------------------------------------------------------------------------- Tenants

resource! {
    pub ExistsLicense, domain: ExistsDomain, data_layer: Ets;
    ets { private? true  transaction_group :exists_tenants }
    multitenancy { strategy :attribute  attribute :org }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :org, :integer, public?: true
        attribute :product, :string, public?: true
    }
    actions { defaults [:read] }
}
resource! {
    pub ExistsProduct, domain: ExistsDomain, data_layer: Ets;
    ets { private? true  transaction_group :exists_tenants }
    multitenancy { strategy :attribute  attribute :org }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :org, :integer, public?: true
        attribute :name, :string, public?: true
        attribute :sold, :integer, default: 0, public?: true
    }
    actions { defaults [:read, update: :*] }
}

/// Records are compared with the filter again once an atomic update has locked them.
#[test]
fn an_atomic_update_looks_for_unrelated_records_of_its_tenant() {
    for (id, org) in [(1, 1), (2, 2)] {
        ash::seed::seed(ExistsProduct, map! { id: id, org: org, name: "ash" }, ()).unwrap();
    }
    ash::seed::seed(ExistsLicense, map! { id: 1, org: 1, product: "ash" }, ()).unwrap();
    let sell = |tenant: i64| {
        let licensed = expr!(exists(ExistsLicense, product == parent(name)));
        let opts = opts! {
            tenant: tenant,
            strategy: &[ash::resource::BulkStrategy::Atomic],
            return_records: true,
            return_errors: true,
        };
        let query = Query::new(ExistsProduct).filter(licensed);
        let result = ash::bulk_update(query, "update", map! { sold: 1 }, opts);
        assert_eq!(result.errors, Some(vec![]));
        result.records.unwrap().len()
    };
    assert_eq!((sell(1), sell(2)), (1, 0));
}

/// What `parent(..)` stands for can be the whole condition.
#[test]
fn a_condition_that_consists_of_a_value_of_the_parent() {
    for (name, published) in [("yes", Some(true)), ("no", Some(false)), ("unknown", None)] {
        let input = map! { author_name: name, published: published };
        ash::create_input(ExistsReport, input, ()).unwrap();
    }
    let names = |filter: Expr| {
        let found = ash::read(ExistsReport::query().filter(filter).sort("author_name"), ());
        let found = found.unwrap().into_records();
        found.iter().map(|report| report["author_name"].to_string()).collect::<Vec<_>>()
    };
    assert_eq!(names(expr!(exists(ExistsReport, parent(published)))), ["yes"]);
    assert_eq!(names(expr!(not exists(ExistsReport, parent(published)))), ["no", "unknown"]);
    // It is unknown inside of an expression as well.
    assert_eq!(names(expr!(exists(ExistsReport, not parent(published)))), ["no"]);
    let either = expr!(exists(ExistsReport, not (parent(published) and author_name == "yes")));
    assert_eq!(names(either), ["no", "yes"]);
    assert_eq!(names(expr!(exists(ExistsReport, parent(author_name) or published))).len(), 3);
    // Everything else is true.
    assert_eq!(names(expr!(exists(ExistsReport, parent(author_name)))).len(), 3);
}
