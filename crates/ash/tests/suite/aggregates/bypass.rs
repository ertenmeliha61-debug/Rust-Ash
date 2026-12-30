//! Aggregates that read the records of all tenants.

use super::*;
use crate::support::{assert_error, id};
use ash::sort::SortOrder::Desc;

domain! { pub BypassDomain; resources { allow_unregistered? true } }

resource! {
    pub BypassComment, domain: BypassDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :tenant_id }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :post_id, :uuid, public?: true
        attribute :status, :string, public?: true, default: "active"
        attribute :rating, :integer, public?: true
        attribute :author, :string, public?: true
    }
    actions { default_accept :*  defaults [:read, create: :*] }
    relationships {
        belongs_to :post, BypassPost, public?: true
        has_many :likes, BypassLike, destination_attribute: :comment_id, public?: true
    }
}
resource! {
    pub BypassLike, domain: BypassDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context }
    attributes { uuid_primary_key :id  attribute :comment_id, :uuid, public?: true }
    actions { default_accept :*  defaults [:read, create: :*] }
}
resource! {
    pub BypassPost, domain: BypassDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :tenant_id }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :title, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        read :read_all { multitenancy :bypass }
    }
    relationships {
        has_many :comments, BypassComment, destination_attribute: :post_id, public?: true
        has_many :comment_likes, BypassLike, through: [:comments, :likes]
    }
    aggregates {
        count :count_all, :comments, public?: true, multitenancy: :bypass
        count :active_all, :comments, public?: true, multitenancy: :bypass,
            filter: expr(status == "active")
        exists :exists_all, :comments, public?: true, multitenancy: :bypass
        first :first_all, :comments, :author, public?: true, multitenancy: :bypass, sort: :rating
        sum :sum_all, :comments, :rating, public?: true, multitenancy: :bypass
        list :list_all, :comments, :author, public?: true, multitenancy: :bypass, sort: :rating
        max :max_all, :comments, :rating, public?: true, multitenancy: :bypass
        min :min_all, :comments, :rating, public?: true, multitenancy: :bypass
        avg :avg_all, :comments, :rating, public?: true, multitenancy: :bypass
        count :count_own, :comments, public?: true
        count :active_own, :comments, public?: true, filter: expr(status == "active")
        exists :exists_own, :comments, public?: true
        first :first_own, :comments, :author, public?: true, sort: :rating
        sum :sum_own, :comments, :rating, public?: true
        list :list_own, :comments, :author, public?: true, sort: :rating
        max :max_own, :comments, :rating, public?: true
        min :min_own, :comments, :rating, public?: true
        avg :avg_own, :comments, :rating, public?: true
        count :likes_all, [:comments, :likes], public?: true, multitenancy: :bypass
        count :likes_own, [:comments, :likes], public?: true
    }
}
resource! {
    pub BypassContextPost, domain: BypassDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, create: :*]  read :read_all { multitenancy :bypass } }
    relationships {
        has_many :comments, BypassComment, destination_attribute: :post_id, public?: true
    }
    aggregates {
        count :count_all, :comments, public?: true, multitenancy: :bypass
        count :count_own, :comments, public?: true
    }
}

fn create_in(tenant: &str, resource: Resource, input: Map) -> Record {
    ash::create_input(resource, input, opts! { tenant: tenant }).unwrap()
}
fn post(tenant: &str, title: &str) -> Record {
    create_in(tenant, BypassPost::resource(), map! { title: title })
}
fn comments(post: &Record, tenant: &str, count: usize) {
    for _ in 0..count {
        create_in(tenant, BypassComment::resource(), map! { post_id: id(post) });
    }
}

#[test]
fn every_kind_can_read_all_tenants() {
    let post = post("one", "Post");
    for (tenant, status, rating, author) in [
        ("one", "active", 5, "a"),
        ("one", "active", 10, "b"),
        ("one", "inactive", 25, "c"),
        ("two", "active", 1, "d"),
        ("two", "active", 20, "e"),
        ("two", "inactive", 35, "f"),
    ] {
        let input = map! { post_id: id(&post), status: status, rating: rating, author: author };
        create_in(tenant, BypassComment::resource(), input);
    }
    let names = ["count", "active", "exists", "first", "sum", "list", "max", "min", "avg"];
    let load: Vec<Atom> = names
        .iter()
        .flat_map(|name| ["all", "own"].map(|which| Atom::new(&format!("{name}_{which}"))))
        .collect();
    let post = ash::load(post, load, opts! { tenant: "one" }).unwrap();
    for (name, all, own) in [
        ("count", Value::from(6), Value::from(3)),
        ("active", 4.into(), 2.into()),
        ("exists", true.into(), true.into()),
        ("first", "d".into(), "a".into()),
        ("sum", 96.into(), 40.into()),
        ("list", list!["d", "a", "b", "e", "c", "f"], list!["a", "b", "c"]),
        ("max", 35.into(), 25.into()),
        ("min", 1.into(), 5.into()),
        ("avg", 16.0.into(), (40.0 / 3.0).into()),
    ] {
        assert_eq!(post[&*format!("{name}_all")], all, "{name}");
        assert_eq!(post[&*format!("{name}_own")], own, "{name}");
    }
}

#[test]
fn aggregates_and_actions_bypass_on_their_own() {
    let (one, two) = (post("one", "T1"), post("two", "T2"));
    comments(&one, "one", 3);
    comments(&one, "two", 2);
    comments(&two, "two", 4);
    let counts = |query: Query, opts: Opts, names: &[&str]| -> Vec<Vec<Value>> {
        let query = query.load(names.to_vec()).sort("title");
        let posts = ash::read(query, opts).unwrap();
        posts.iter().map(|post| names.iter().map(|name| post.value(*name)).collect()).collect()
    };
    let both = ["count_all", "count_own"];
    let own = counts(BypassPost::query(), opts! { tenant: "one" }, &both);
    assert_eq!(own, [[Value::from(5), 3.into()]]);
    let all = || BypassPost::query().for_read("read_all", (), ());
    assert_eq!(counts(all(), opts! {}, &["count_all"]), [[Value::from(5)], [4.into()]]);
    // The other ones use the tenant that was given
    assert_eq!(
        counts(all(), opts! { tenant: "one" }, &both),
        [[Value::from(5), 3.into()], [4.into(), 0.into()]]
    );
    let error = ash::read(all().load("count_own"), ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
}

#[test]
fn filters_and_sorts_read_all_tenants() {
    let posts = ["Mostly Elsewhere", "Local", "Only Elsewhere"].map(|title| post("one", title));
    for (post, tenant, count) in
        [(&posts[0], "one", 1), (&posts[0], "two", 3), (&posts[1], "one", 2), (&posts[2], "two", 1)]
    {
        comments(post, tenant, count);
    }
    let titles = |query: Query| -> Vec<String> {
        let posts = ash::read(query, opts! { tenant: "one" }).unwrap();
        posts.iter().map(|post| post["title"].to_string()).collect()
    };
    let query = BypassPost::query;
    assert_eq!(titles(query().filter(expr!(count_all > 3))), ["Mostly Elsewhere"]);
    let elsewhere = query().filter(expr!(exists_all and not exists_own));
    assert_eq!(titles(elsewhere), ["Only Elsewhere"]);
    let sorted = query().sort([("count_all", Desc)]);
    assert_eq!(titles(sorted.clone()), ["Mostly Elsewhere", "Local", "Only Elsewhere"]);
    assert_eq!(titles(sorted.load("count_all")), ["Mostly Elsewhere", "Local", "Only Elsewhere"]);
    let comments = BypassComment::query().filter(expr!(post.count_all > 3));
    let comments = ash::read(comments, opts! { tenant: "one" }).unwrap();
    assert_eq!(comments.iter().map(|c| c.value("post_id")).collect::<Vec<_>>(), [id(&posts[0])]);
}

#[test]
fn tenants_in_the_context_can_not_be_bypassed() {
    let query = BypassContextPost::query().for_read("read_all", (), ()).load("count_all");
    assert_error(ash::read(query, ()), "uses `:context` multitenancy strategy");
    let query = BypassContextPost::query().load("count_own");
    ash::read(query, opts! { tenant: "one" }).unwrap();

    let error = ash::read(BypassPost::query().load("likes_all"), opts! { tenant: "one" });
    let error = assert_error(error, "in relationship `likes`").to_string();
    assert!(error.contains("uses `:context` multitenancy strategy"), "{error}");
}

#[test]
fn other_aggregates_can_go_through_them() {
    let post = post("one", "Post");
    let comment = create_in("one", BypassComment::resource(), map! { post_id: id(&post) });
    let like = create_in("one", BypassLike::resource(), map! { comment_id: id(&comment) });
    let load = ash::load![count_all, likes_own, comment_likes, comments: [likes]];
    let post = ash::read_one(BypassPost::query().load(load), opts! { tenant: "one" });
    let post = post.unwrap().unwrap();
    assert_eq!((&post["count_all"], &post["likes_own"]), (&1.into(), &1.into()));
    let comments = post.related_list("comments");
    assert_eq!(id(&comments[0].related_list("likes")[0]), id(&like));
    assert_eq!(id(&post.related_list("comment_likes")[0]), id(&like));
}

/// What is aggregated is not what is related to the parent, although it is the same relationship.
#[test]
fn parents_only_know_their_own_tenant() {
    let other = post("two", "Post");
    let comment = create_in("one", BypassComment::resource(), map! { post_id: id(&other) });
    let count = |filter: Expr| {
        let options = AggregateOpts {
            filter: Some(filter),
            multitenancy: Some(ash::resource::MultitenancyMode::Bypass),
            ..Default::default()
        };
        let query = BypassComment::query().aggregate("n", AggregateKind::Count, &["post"], options);
        let comment = ash::load_query(comment.clone(), query, opts! { tenant: "one" });
        aggregated(&comment.unwrap(), "n")
    };
    assert_eq!(count(expr!(title == "Post")), 1.into());
    assert_eq!(count(expr!(title == parent(post.title))), 0.into());
    assert_eq!(count(expr!(is_nil(parent(post.title)))), 1.into());
}
