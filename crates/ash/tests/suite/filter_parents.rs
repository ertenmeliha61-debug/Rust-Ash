//! Tests of `parent(..)` in the filters of relationships, and in `exists`.

use ash::data_layer::simple::Simple;
use ash::prelude::*;

domain! {
    pub Parents;
    resources { allow_unregistered? true }
}
resource! {
    pub User, domain: Parents, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships { has_many :posts, Post, destination_attribute: :author_id, public?: true }
}
resource! {
    pub Post, domain: Parents, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships { belongs_to :author, User, public?: true, attribute_public?: true }
}
resource! {
    pub Comment, domain: Parents, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :post, Post, public?: true, attribute_public?: true
        has_one :post_author, User {
            no_attributes? true
            filter expr(id == parent(post.author_id))
        }
    }
}
resource! {
    pub ScopedNote, domain: Parents, data_layer: Simple;
    actions { defaults [:read] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, public?: true
        attribute :secret, :string, public?: true
    }
}
resource! {
    pub ScopeParent, domain: Parents, data_layer: Simple;
    actions { defaults [:read] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, public?: true
    }
    relationships {
        has_many :notes, ScopedNote {
            no_attributes? true
            filter expr(is_nil(parent(org_id)) or org_id == parent(org_id))
            public? true
        }
    }
}
resource! {
    pub Shelved, domain: Parents, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [create: :*, update: :*]
        read :read {
            primary? true
            filter expr(shelved == false)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :kind, :string, public?: true
        attribute :shelved, :boolean, default: false, public?: true
    }
    relationships {
        has_many :items, ShelvedItem {
            public? true
            filter expr(kind == parent(kind))
        }
    }
}
resource! {
    pub ShelvedItem, domain: Parents, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :kind, :string, public?: true
    }
    relationships { belongs_to :shelved, Shelved, public?: true, attribute_writable?: true }
}

fn create<T: ResourceModule>(_: T, input: Map) -> Record {
    ash::create_input(T::resource(), input, ()).unwrap()
}

#[test]
fn aggregates_are_scopes_of_their_own() {
    let filter = expr!(count(posts, query: [filter: expr(title == parent(name))]) > 0);
    let filter = Filter::parse(User::resource(), filter).unwrap();
    assert!(!ash::filter::has_parent_expr(filter.expression.as_ref().unwrap()));
}
#[test]
fn filters_of_relationships_can_use_other_relationships_of_the_parent() {
    let author = create(User, map! { name: "best" });
    create(User, map! { name: "other" });
    let post = create(Post, map! { title: "best", author_id: author["id"].clone() });
    let comment = create(Comment, map! { post_id: post["id"].clone() });
    let comment = ash::load(comment, "post_author", ()).unwrap();
    assert_eq!(comment["post_author"].as_record().unwrap()["id"], author["id"]);
    let without_post = ash::load(create(Comment, map! {}), "post_author", ()).unwrap();
    assert_eq!(without_post["post_author"], Value::Nil);
}

/// A field of the parent that is not known must not be taken for `nil`.
#[test]
fn fields_that_are_not_selected_are_not_nil() {
    let parent = Record::build(ScopeParent::resource(), map! { id: 1, org_id: 10 });
    let note = |id: i64, org: Value, secret: &str| {
        Record::build(ScopedNote::resource(), map! { id: id, org_id: org, secret: secret })
    };
    let notes = vec![note(1, 10.into(), "same organization"), note(2, Value::Nil, "unscoped")];
    let data = map! {
        (ScopeParent::resource()): vec![parent],
        (ScopedNote::resource()): notes,
    };
    let query = Query::new(ScopeParent::resource())
        .set_context(map! { shared: map! { data_layer: map! { data: data } } })
        .filter(expr!(id == 1))
        .load("notes");
    assert!(ash::read_one(query.clone().select(&["id"]), ()).is_err());
    let parent = ash::read_one(query.select(&["id", "org_id"]), ()).unwrap().unwrap();
    let secrets: Vec<Value> =
        parent.related_list("notes").iter().map(|note| note["secret"].clone()).collect();
    assert_eq!(secrets, ["same organization".into()]);
}

#[test]
fn records_that_can_not_be_read_anymore_have_relationships() {
    let shelved = create(Shelved, map! { kind: "book" });
    let item = create(ShelvedItem, map! { kind: "book", shelved_id: shelved["id"].clone() });
    create(ShelvedItem, map! { kind: "other", shelved_id: shelved["id"].clone() });
    let shelved = ash::update_input(&shelved, map! { shelved: true }, ()).unwrap();
    assert!(ash::read(Shelved, ()).unwrap().is_empty());
    let shelved = ash::load(shelved, "items", ()).unwrap();
    let items = shelved.related_list("items");
    assert_eq!(items.iter().map(|item| &item["id"]).collect::<Vec<_>>(), [&item["id"]]);
}
