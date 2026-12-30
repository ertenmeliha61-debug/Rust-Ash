//! Tests of `parent(..)` in the filters of relationships, and in `exists`.

use crate::database::Database;
use ash::data_layer::simple::Simple;
use ash::expr::EvalOpts;
use ash::expr::function::Evaluated;
use ash::page::{Page, PageOpts};
use ash::prelude::*;
use ash::sort::SortOrder;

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

/// The same resource in a data layer that has lateral joins, and in one that does not. There, the
/// values of `parent(..)` have to be on the source records.
macro_rules! nodes {
    ($module:ident, $data_layer:ident) => {
        mod $module {
            use super::*;

            resource! {
                pub Node, domain: Parents, data_layer: $data_layer;
                ets { transaction_group :$module }
                actions { default_accept :*  defaults [create: :*]
                    read :read { primary? true  pagination offset?: true, required?: false }
                }
                attributes {
                    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
                    attribute :size, :integer, public?: true
                }
                relationships {
                    belongs_to :up, Node, public?: true, attribute_type: :integer, attribute_public?: true
                    has_many :down, Node, public?: true, destination_attribute: :up_id
                    has_many :links, Link, public?: true, destination_attribute: :from_id
                    many_to_many :linked, Node {
                        public? true  through Link  join_relationship :links
                        source_attribute_on_join_resource :from_id
                        destination_attribute_on_join_resource :to_id
                        filter expr(size > parent(up.size) and size > parent(links.weight))
                    }
                    has_many :larger, Node { public? true  no_attributes? true
                        filter expr(size > parent(size))
                        sort :id
                    }
                    has_many :larger_than_up, Node { public? true  no_attributes? true
                        filter expr(size > parent(up.up.size))
                        sort :id
                    }
                    has_many :cousins, Node, public?: true, through: [:up, :up, :down, :down] {
                        filter expr(up_id != parent(up.id) and size != parent(size))
                        sort :id
                    }
                    has_many :ordered, Node { public? true  no_attributes? true
                        sort [{calc(size * parent(up.size)), :desc}, {:id, :asc}]
                    }
                }
            }
            resource! {
                pub Link, domain: Parents, data_layer: $data_layer;
                ets { transaction_group :$module }
                actions { default_accept :*  defaults [:read, create: :*] }
                attributes {
                    attribute :from_id, :integer, primary_key?: true, allow_nil?: false, public?: true
                    attribute :to_id, :integer, primary_key?: true, allow_nil?: false, public?: true
                    attribute :weight, :integer, public?: true
                }
            }
        }
    };
}
nodes!(joining, Ets);
nodes!(selecting, Database);

/// Reads nodes with a relationship in different ways, without selecting what `parent(..)` needs.
fn related_ids(node: Resource, relationship: &str) -> Vec<String> {
    let ids = |record: &Record| -> Vec<i128> {
        let related = match &record[relationship] {
            Value::Opaque(page) => page.downcast_ref::<Page>().unwrap().results.clone(),
            _ => record.related_list(relationship),
        };
        related.iter().map(|record| record["id"].as_int().unwrap()).collect()
    };
    let only_ids = || Query::new(node).sort("id").select(&["id"]);
    let read = |query: Query| ash::read(query, ()).unwrap().to_vec();
    let nested = |through: &str| {
        let records = read(only_ids().load((through, only_ids().load(relationship))));
        let of_all = |record: &Record| record.related_list(through).iter().map(ids).collect();
        records.iter().map(of_all).collect::<Vec<Vec<_>>>()
    };
    let direct = |records: Vec<Record>| records.iter().map(ids).collect::<Vec<_>>();
    let page = Query::new(node).sort("id").page(PageOpts::new().limit(1).offset(1));
    vec![
        format!("{:?}", direct(read(only_ids().load(relationship)))),
        format!("{:?}", direct(ash::load(read(only_ids()), relationship, ()).unwrap())),
        format!("{:?}", direct(read(only_ids().load((relationship, page))))),
        format!("{:?}", nested("up")),
        format!("{:?}", nested("down")),
    ]
}
#[test]
fn what_parents_need_is_read_when_it_was_not_selected() {
    let nodes: [Resource; 2] = [joining::Node::resource(), selecting::Node::resource()];
    let links: [Resource; 2] = [joining::Link::resource(), selecting::Link::resource()];
    for (node, link) in nodes.into_iter().zip(links) {
        for id in 1..=12_i64 {
            let up = if id == 1 { Value::Nil } else { (id / 3 + 1).min(id - 1).into() };
            let size = if id == 4 { Value::Nil } else { (id * 5 % 7).into() };
            ash::create_input(node, map! { id: id, up_id: up, size: size }, ()).unwrap();
        }
        for (from, to) in (1..=12_i64).flat_map(|id| [(id, id * 5 % 12 + 1), (id, id * 7 % 11 + 1)])
        {
            let input = map! { from_id: from, to_id: to, weight: from * to % 4 };
            ash::create_input(link, input, ()).unwrap();
        }
    }
    for relationship in ["larger", "larger_than_up", "cousins", "ordered", "linked"] {
        let [expected, found] = nodes.map(|node| related_ids(node, relationship));
        assert_eq!(found, expected, "{relationship}");
    }
    // Sorts that compare all records with a related one, like filters do.
    let has_smaller_up = [
        expr!(exists(joining::Node, size > parent(up.size))),
        expr!(exists(selecting::Node, size > parent(up.size))),
    ];
    for (node, has_smaller_up) in nodes.into_iter().zip(has_smaller_up) {
        let ids = |query: Query| -> Vec<Value> {
            let records = ash::read(query, ()).unwrap();
            records.iter().map(|record| record["id"].clone()).collect()
        };
        let sorted = [(has_smaller_up.clone(), SortOrder::Desc), (expr!(id), SortOrder::Asc)];
        let first = ids(Query::new(node).sort("id").filter(has_smaller_up.clone()));
        let others = ids(Query::new(node).sort("id").filter(expr!(not ^ has_smaller_up)));
        // The first has nothing above it, and three are below the one without a size.
        assert_eq!((first.len(), others.len()), (8, 4));
        assert_eq!(ids(Query::new(node).sort(sorted)), [first, others].concat());
    }
}

#[test]
fn unrelated_exists_does_not_know_what_is_not_loaded_on_the_parent() {
    let node = Record::build(joining::Node::resource(), map! { id: 100, up_id: 200 });
    let opts = |record: Record| EvalOpts {
        resource: Some(record.resource),
        record: Some(record),
        unknown_on_unknown_refs: true,
        ..Default::default()
    };
    let expr = expr!(not exists(joining::Node, id == -1 and parent(up.size) == 1));
    let result = ash::expr::eval(&expr, &opts(node.clone())).unwrap();
    assert_eq!(result, Evaluated::Unknown);
    let up = Record::build(joining::Node::resource(), map! { id: 200, size: 1 });
    let result = ash::expr::eval(&expr, &opts(node.with("up", up))).unwrap();
    assert_eq!(result, Evaluated::Known(true.into()));
}
