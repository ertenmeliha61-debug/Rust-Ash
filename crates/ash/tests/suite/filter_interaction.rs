//! Tests of filters and policies across data layers: posts are in Mnesia, everything else in ETS.

use ash::changeset::{ManageOpts, ManageType};
use ash::data_layer::mnesia::Mnesia;
use ash::prelude::*;

domain! {
    pub Interaction;
    resources { allow_unregistered? true }
}
resource! {
    pub OrgUser, domain: Interaction, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :user, User, public?: true
        belongs_to :organization, Organization, public?: true
    }
}
resource! {
    pub Organization, domain: Interaction, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    policies {
        policy actor_absent() {
            forbid_if always()
            access_type :strict
        }
        policy action_type(:read) { authorize_if relates_to_actor_via(:users) }
    }
    relationships {
        many_to_many :users, User, public?: true, through: OrgUser
        has_many :posts, Post, public?: true
    }
}
resource! {
    pub User, domain: Interaction, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    policies {
        policy actor_absent() {
            forbid_if always()
            access_type :strict
        }
        policy action_type(:read) { authorize_if expr(id == ^actor(:id)) }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        has_many :posts, Post, public?: true, destination_attribute: :author_id
        many_to_many :organizations, Organization, public?: true, through: OrgUser
    }
}
resource! {
    pub PostLink, domain: Interaction, data_layer: Mnesia;
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        belongs_to :source_post, Post, public?: true, primary_key?: true, allow_nil?: false
        belongs_to :destination_post, Post, public?: true, primary_key?: true, allow_nil?: false
    }
}
resource! {
    pub Post, domain: Interaction, data_layer: Mnesia, authorizers: [PolicyAuthorizer];
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        // Tells the posts of tests apart, which share the store
        attribute :test, :string, public?: true
    }
    policies {
        policy actor_absent() {
            forbid_if always()
            access_type :strict
        }
        policy action_type(:read) {
            authorize_if relates_to_actor_via(:author)
            authorize_if relates_to_actor_via([:organization, :users])
        }
    }
    relationships {
        belongs_to :author, User, public?: true
        belongs_to :organization, Organization, public?: true
        many_to_many :related_posts, Post {
            public? true
            through PostLink
            source_attribute_on_join_resource :source_post_id
            destination_attribute_on_join_resource :destination_post_id
        }
    }
}

/// Keeps the store running while a test uses it.
fn start() -> impl Drop {
    let guard = super::mnesia_data_layer::STORE.read();
    Mnesia::start(None, &[Post::resource(), PostLink::resource()]).unwrap();
    guard
}
fn unauthorized() -> Opts {
    opts! { authorize: false }
}
fn create<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::create_input(T::resource(), input, unauthorized()).unwrap()
}
fn user(name: &str) -> Record {
    create(User, map! { name: name })
}
/// A post of a test, with related records.
fn post(test: &str, title: &str, related: &[(&str, &[&Record])]) -> Record {
    let input = map! { title: title, test: test };
    let mut changeset = Changeset::for_create(Post, "create", input, unauthorized());
    for (relationship, records) in related {
        let records: Vec<Record> = records.iter().copied().cloned().collect();
        let input = match records.len() {
            1 if *relationship != "related_posts" => Value::from(records[0].clone()),
            _ => Value::from(records),
        };
        let options = ManageOpts::of_type(ManageType::AppendAndRemove);
        changeset = changeset.manage_relationship(*relationship, input, options);
    }
    ash::create(changeset, ()).unwrap()
}
fn titles(test: &str, filter: Expr) -> Vec<String> {
    let query = Query::new(Post::resource()).filter(expr!(test == ^test)).filter(filter);
    let records = ash::read(query.sort("title"), unauthorized()).unwrap();
    records.iter().map(|record| record["title"].to_string()).collect()
}

#[test]
fn policies_through_relationships() {
    let _store = start();
    let (author, member, stranger) = (user("author"), user("member"), user("stranger"));
    let organization =
        Changeset::for_create(Organization, "create", map! { name: "org 1" }, unauthorized())
            .manage_relationship(
                "users",
                vec![author.clone(), member.clone()],
                ManageOpts::of_type(ManageType::AppendAndRemove),
            );
    let organization = ash::create(organization, ()).unwrap();
    let post =
        post("policies", "best", &[("author", &[&author]), ("organization", &[&organization])]);

    let read = |record: &Record, actor: &Record| {
        let query = Query::new(record.resource).filter(kw! { id: record["id"].clone() });
        let found = ash::read(query.clone(), opts! { actor: actor }).unwrap().len();
        let query = query.for_read("read", (), opts! { actor: actor });
        assert_eq!(ash::read(query, ()).unwrap().len(), found);
        found
    };
    for (actor, visible) in [(&author, 1), (&member, 1), (&stranger, 0)] {
        assert_eq!(read(&post, actor), visible, "post for {}", actor["name"]);
        assert_eq!(read(&organization, actor), visible, "organization for {}", actor["name"]);
    }
    let error = ash::read(Post, opts! { actor: Value::Nil, authorize: true }).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);
}

#[test]
fn related_records_in_another_data_layer() {
    let _store = start();
    let test = "other data layer";
    let (best, second, worst) = (user("best author"), user("best author"), user("worst author"));
    post(test, "a", &[("author", &[&best])]);
    post(test, "b", &[("author", &[&second])]);
    post(test, "c", &[("author", &[&worst])]);
    post(test, "d", &[]);
    assert_eq!(titles(test, expr!(author.name == "best author")), ["a", "b"]);
    assert_eq!(titles(test, expr!(exists(author, contains(name, "best")))), ["a", "b"]);
    assert_eq!(titles(test, expr!(not exists(author, contains(name, "best")))), ["c", "d"]);
    assert_eq!(titles(test, expr!(author.name == "worst author" or title == "a")), ["a", "c"]);
}

#[test]
fn related_records_in_the_same_data_layer() {
    let _store = start();
    let test = "same data layer";
    let (two, three) = (post(test, "two", &[]), post(test, "three", &[]));
    post(test, "one", &[("related_posts", &[&two, &three])]);
    post(test, "four", &[("related_posts", &[&three])]);
    assert_eq!(titles(test, expr!(related_posts.title == "two")), ["one"]);
    assert_eq!(titles(test, expr!(exists(related_posts, title == "two"))), ["one"]);
    assert_eq!(titles(test, expr!(related_posts.title == "three")), ["four", "one"]);

    let related = Query::new(Post::resource()).filter(expr!(title == "three"));
    let query = Query::new(Post::resource())
        .filter(expr!(related_posts.title == "two"))
        .load(load![related_posts: (related)]);
    let posts = ash::read(query, unauthorized()).unwrap();
    let related = posts[0].related_list("related_posts");
    assert_eq!((posts.len(), related.len()), (1, 1));
    assert_eq!(related[0]["id"], three["id"]);
}
