//! Relationships that go through a path of others.

use super::*;
use crate::support::{assert_error, id};
use ash::sort::SortOrder;

domain! { pub ThroughDomain; resources { allow_unregistered? true } }
domain! { pub ThroughOtherDomain; resources { allow_unregistered? true } }

resource! {
    pub ThroughProduct, domain: ThroughDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships {
        has_one :media_set, ThroughMediaSet, destination_attribute: :product_id, public?: true
        has_many :media_sets, ThroughMediaSet, destination_attribute: :product_id, public?: true
        has_one :hidden_media_set, ThroughMediaSet {
            destination_attribute :product_id
            read_action :hidden
        }
        has_one :unassigned_media_set, ThroughMediaSet {
            destination_attribute :product_id
            filter expr(is_nil(product_id))
        }
        has_one :parented_media_set, ThroughMediaSet {
            destination_attribute :product_id
            filter expr(product_id == parent(id))
        }
        has_many :items, ThroughItem, through: [:media_set, :items], public?: true
        has_many :featured_items, ThroughItem, through: [:media_set, :featured_items]
        has_many :item_tags, ThroughTag, through: [:items, :tags]
        has_many :entries, ThroughEntry, through: [:media_set, :entries], public?: true
        has_many :storefront_entries, ThroughEntry, through: [:media_set, :storefront_entries]
        has_many :hidden_entries, ThroughEntry, through: [:hidden_media_set, :entries]
        has_many :unassigned_entries, ThroughEntry, through: [:unassigned_media_set, :entries]
        has_many :entries_of_parented_set, ThroughEntry, through: [:parented_media_set, :entries]
        has_many :parented_entries, ThroughEntry, through: [:media_set, :parented_entries]
        has_many :filtered_entries, ThroughEntry, through: [:media_set, :filtered_entries]
        has_many :entry_items, ThroughItem, through: [:media_set, :entries, :item]
        has_one :an_entry_item, ThroughItem, through: [:media_set, :entries, :item]
        has_many :sorted_entries, ThroughEntry, through: [:media_set, :sorted_entries]
        has_many :limited_entries, ThroughEntry, through: [:media_set, :limited_entries]
        has_many :limited_entries_of_media_sets, ThroughEntry,
            through: [:media_sets, :limited_entries]
        has_many :limited_entry_items, ThroughItem, through: [:media_set, :limited_entries, :item]
        has_many :first_entry_items, ThroughItem, through: [:media_set, :first_entry, :item]
        has_many :parented_items, ThroughItem,
            through: [:media_set, :parented_entries, :parented_item]
        has_many :parented_m2m_items, ThroughItem, through: [:media_set, :parented_items]
        has_many :parented_slots, ThroughSlot, through: [:media_set, :parented_slots]
    }
}
resource! {
    pub ThroughMediaSet, domain: ThroughDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: :*]  read :hidden { filter expr(false) } }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) {
            authorize_if actor_present()
            authorize_if accessing_from(ThroughProduct, :media_set)
        }
    }
    attributes { uuid_primary_key :id  attribute :product_id, :uuid, public?: true }
    relationships {
        has_many :entries, ThroughEntry, destination_attribute: :set_id, public?: true
        has_many :storefront_entries, ThroughEntry {
            destination_attribute :set_id
            read_action :storefront
        }
        has_many :parented_entries, ThroughEntry {
            destination_attribute :set_id
            filter expr(set_id == parent(id))
        }
        has_many :filtered_entries, ThroughEntry {
            destination_attribute :set_id
            filter expr(position > 1)
        }
        has_many :sorted_entries, ThroughEntry {
            destination_attribute :set_id
            sort position: :desc
        }
        has_many :limited_entries, ThroughEntry {
            destination_attribute :set_id
            sort position: :desc
            limit 2
        }
        has_one :first_entry, ThroughEntry {
            destination_attribute :set_id
            from_many? true
            sort position: :asc
        }
        has_many :parented_slots, ThroughSlot {
            destination_attribute :set_id
            filter expr(set_id == parent(id))
        }
        many_to_many :items, ThroughItem {
            public? true
            through ThroughEntry
            join_relationship :entries
            source_attribute_on_join_resource :set_id
            destination_attribute_on_join_resource :item_id
        }
        many_to_many :featured_items, ThroughItem {
            through ThroughEntry
            join_relationship :entries
            source_attribute_on_join_resource :set_id
            destination_attribute_on_join_resource :item_id
            filter expr(featured == true)
        }
        many_to_many :parented_items, ThroughItem {
            through ThroughEntry
            join_relationship :entries
            source_attribute_on_join_resource :set_id
            destination_attribute_on_join_resource :item_id
            filter expr(not is_nil(parent(id)))
        }
    }
}
resource! {
    pub ThroughEntry, domain: ThroughDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: :*]  read :storefront { filter expr(position > 1) } }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type(:read) {
            authorize_if actor_present()
            authorize_if accessing_from(ThroughProduct, :entries)
            authorize_if accessing_from(ThroughProduct, :storefront_entries)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :set_id, :uuid, public?: true
        attribute :item_id, :uuid, public?: true
        attribute :position, :integer, public?: true
    }
    relationships {
        has_one :item, ThroughItem { source_attribute :item_id  destination_attribute :id }
        has_one :parented_item, ThroughItem {
            source_attribute :item_id
            destination_attribute :id
            filter expr(id == parent(item_id))
        }
    }
}
resource! {
    pub ThroughSlot, domain: ThroughDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        attribute :set_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
        attribute :position, :integer, primary_key?: true, allow_nil?: false, public?: true
    }
}
resource! {
    pub ThroughItem, domain: ThroughDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :featured, :boolean, public?: true, default: false
    }
    relationships { has_many :tags, ThroughTag, destination_attribute: :item_id, public?: true }
}
resource! {
    pub ThroughTag, domain: ThroughDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :item_id, :uuid, public?: true
    }
}

fn entry(set: &Value, position: i64, item: Value) {
    let input = map! { set_id: set.clone(), item_id: item, position: position };
    create(ThroughEntry::resource(), input);
}
/// Products a and b, each with a set of three entries with an item, which has a tag. The first item
/// is featured.
fn products() -> Vec<Record> {
    let product = |name| {
        let product = create(ThroughProduct::resource(), map! { name: name });
        let set = id(&create(ThroughMediaSet::resource(), map! { product_id: id(&product) }));
        for position in 1..=3 {
            let name = format!("{name}{position}");
            let item = map! { name: name.clone(), featured: position == 1 };
            let item = create(ThroughItem::resource(), item);
            let tag = map! { name: format!("{name}-tag"), item_id: id(&item) };
            create(ThroughTag::resource(), tag);
            entry(&set, position, id(&item));
        }
        product
    };
    ["a", "b"].map(product).to_vec()
}
/// Loads a relationship for both products, and gets the sorted values of a field for each.
fn loaded(relationship: &str, field: &str, opts: Opts) -> [Value; 2] {
    let products = ash::load(products(), relationship, opts).unwrap();
    [0, 1].map(|index| related(&products[index], relationship, field))
}
fn unauthorized(relationship: &str, field: &str) -> [Value; 2] {
    loaded(relationship, field, opts! { authorize: false })
}
fn as_seller() -> Opts {
    opts! { actor: map! { id: "seller" }, authorize: true }
}

#[test]
fn many_to_many_steps() {
    assert_eq!(unauthorized("items", "name"), [list!["a1", "a2", "a3"], list!["b1", "b2", "b3"]]);
}

#[test]
fn filters_of_many_to_many_steps() {
    assert_eq!(unauthorized("featured_items", "name"), [list!["a1"], list!["b1"]]);
}

#[test]
fn nested_through_relationships() {
    let expected = [list!["a1-tag", "a2-tag", "a3-tag"], list!["b1-tag", "b2-tag", "b3-tag"]];
    assert_eq!(unauthorized("item_tags", "name"), expected);
}

#[test]
fn three_steps() {
    let expected = [list!["a1", "a2", "a3"], list!["b1", "b2", "b3"]];
    assert_eq!(unauthorized("entry_items", "name"), expected);
}

#[test]
fn options_of_the_last_step() {
    let load = ["sorted_entries", "filtered_entries", "limited_entries"];
    let products = ash::load(products(), load, opts! { authorize: false }).unwrap();
    for product in &products {
        let sorted = product.related_list("sorted_entries");
        assert_eq!(values(&sorted, "position"), list![3, 2, 1]);
        assert_eq!(related(product, "filtered_entries", "position"), list![2, 3]);
        assert_eq!(related(product, "limited_entries", "position"), list![2, 3]);
    }

    let input = map! { product_id: id(&products[0]) };
    let set = id(&create(ThroughMediaSet::resource(), input));
    for position in 4..=6 {
        entry(&set, position, Value::Nil);
    }
    let field = "limited_entries_of_media_sets";
    let product = ash::load(products[0].clone(), field, as_seller()).unwrap();
    assert_eq!(related(&product, field, "position"), list![2, 3, 5, 6]);
}

#[test]
fn limits_and_offsets_of_queries() {
    let products = products();
    let name = |offset| {
        let query = ThroughItem::query().sort([("name", SortOrder::Asc)]).limit(1).offset(offset);
        let load = ("entry_items", query);
        let product = ash::load(products[0].clone(), load, opts! { authorize: false }).unwrap();
        values(&product.related_list("entry_items"), "name")
    };
    let names: Vec<Value> = (0..5).map(name).collect();
    assert_eq!(names, [list!["a1"], list!["a2"], list!["a3"], list![], list![]]);

    let load = ("an_entry_item", ThroughItem::query().limit(1));
    for product in ash::load(products, load, opts! { authorize: false }).unwrap() {
        let item = product["an_entry_item"].field("name");
        assert!(item.as_str().unwrap().starts_with(product["name"].as_str().unwrap()));
    }
}

#[test]
fn pages() {
    use ash::page::{Page, PageOpts, PageRequest};
    let query = ThroughItem::query().sort("name").page(PageOpts::new().limit(2).count(true));
    let trusted = opts! { authorize: false };
    let products = ash::load(products(), ("entry_items", query), trusted).unwrap();
    let Value::Opaque(page) = &products[1]["entry_items"] else { panic!("expected a page") };
    let first = page.downcast_ref::<Page>().unwrap();
    assert_eq!(values(&first.results, "name"), list!["b1", "b2"]);
    assert_eq!((first.count, first.more), (Some(3), true));
    let next = ash::page(first, PageRequest::Next).unwrap();
    assert_eq!((values(&next.results, "name"), next.more), (list!["b3"], false));
}

#[test]
fn limits_of_middle_steps() {
    let expected = [list!["a2", "a3"], list!["b2", "b3"]];
    assert_eq!(unauthorized("limited_entry_items", "name"), expected);
}
#[test]
fn the_first_record_of_middle_steps() {
    assert_eq!(unauthorized("first_entry_items", "name"), [list!["a1"], list!["b1"]]);
}

#[test]
fn read_actions_and_filters_of_every_step() {
    let positions = |relationship| {
        let products = ash::load(products(), relationship, as_seller()).unwrap();
        related(&products[0], relationship, "position")
    };
    assert_eq!(positions("storefront_entries"), list![2, 3]);
    assert_eq!(positions("hidden_entries"), list![]);
    assert_eq!(positions("unassigned_entries"), list![]);
}

#[test]
fn steps_are_accessed_from_the_relationship_into_them() {
    let expected = [list![1, 2, 3], list![1, 2, 3]];
    assert_eq!(loaded("entries", "position", opts! { authorize: true }), expected);
}

#[test]
fn parent_refers_to_the_record_before() {
    let positions = [list![1, 2, 3], list![1, 2, 3]];
    assert_eq!(loaded("entries_of_parented_set", "position", as_seller()), positions);
    assert_eq!(loaded("parented_entries", "position", as_seller()), positions);
    let names = [list!["a1", "a2", "a3"], list!["b1", "b2", "b3"]];
    assert_eq!(loaded("parented_items", "name", as_seller()), names);
}

#[test]
fn parent_where_it_is_not_supported() {
    let load = |name: &str| ash::load(products(), name, opts! { authorize: false });
    assert_error(load("parented_m2m_items"), "many_to_many relationship `parented_items`");
    assert_error(load("parented_slots"), "composite primary key");
}

mod links {
    use super::*;

    resource! {
        pub ThroughPostLink, domain: ThroughOtherDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
        policies {
            policy action_type(:create) { authorize_if always() }
            policy action_type(:read) { authorize_if expr(visible == true) }
        }
        attributes {
            uuid_primary_key :id
            attribute :source_id, :uuid, public?: true
            attribute :visible, :boolean, public?: true, default: true
        }
        relationships { belongs_to :destination, ThroughPost, public?: true }
    }
    resource! {
        pub ThroughPost, domain: ThroughDomain, data_layer: Ets;
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, :destroy, update: :*]
            create :create {
                primary? true
                argument :linked_posts, {:array, :map}
                change manage_relationship(:linked_posts, type: :create)
            }
        }
        attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
        relationships {
            has_many :source_post_links, ThroughPostLink {
                public? true
                destination_attribute :source_id
                domain ThroughOtherDomain
            }
            has_many :destination_posts, ThroughPost {
                through [:source_post_links, :destination]
                sort title: :asc
            }
            has_many :post_links, ThroughPostLink {
                public? true
                destination_attribute :source_id
                domain ThroughOtherDomain
            }
            many_to_many :linked_posts, ThroughPost {
                public? true
                through ThroughPostLink
                join_relationship :post_links
                source_attribute_on_join_resource :source_id
                destination_attribute_on_join_resource :destination_id
            }
            has_many :through_linked_posts, ThroughPost, through: [:post_links, :destination],
                public?: true
        }
    }
    resource! {
        pub ThroughBroken, domain: ThroughOtherDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id }
        relationships {
            has_many :post_links, ThroughPostLink { destination_attribute :destination_id }
            has_many :source_posts, ThroughPost, through: [:post_links, :source]
        }
    }

    /// A post with a link to a visible post, and an invisible link to a hidden one.
    fn setup() -> Record {
        let post = |title: &str| create(ThroughPost::resource(), map! { title: title });
        let source = post("source");
        for (title, visible) in [("visible", true), ("hidden", false)] {
            let destination = post(title);
            let input =
                map! { source_id: id(&source), destination_id: id(&destination), visible: visible };
            create(ThroughPostLink::resource(), input);
        }
        source
    }

    #[test]
    fn across_domains() {
        let posts = list![map! { title: "foo" }, map! { title: "bar" }];
        let post = create(ThroughPost::resource(), map! { title: "buz", linked_posts: posts });
        let post = load(&post, "destination_posts");
        assert_eq!(values(&post.related_list("destination_posts"), "title"), list!["bar", "foo"]);
    }

    #[test]
    fn undefined_steps() {
        let record = create(ThroughBroken::resource(), map! {});
        let error = ash::load(record, "source_posts", ()).unwrap_err();
        assert!(error.to_string().contains("No such relationship source for resource"), "{error}");
        assert_eq!(error.class(), ErrorClass::Invalid);
    }

    #[test]
    fn policies_of_the_steps_apply() {
        let source = setup();
        for (authorize, titles) in [(false, list!["hidden", "visible"]), (true, list!["visible"])] {
            let opts = opts! { authorize: authorize, actor: map! {} };
            let post = ash::load(source.clone(), "through_linked_posts", opts.clone()).unwrap();
            assert_eq!(related(&post, "through_linked_posts", "title"), titles);
            let found = |title: &str| {
                let input = map! { through_linked_posts: map! { title: map! { eq: title } } };
                let posts = ash::read(ThroughPost::query().filter_input(input), opts.clone());
                values(posts.unwrap().iter(), "id")
            };
            assert_eq!(found("visible"), list![id(&source)]);
            assert_eq!(found("hidden"), if authorize { list![] } else { list![id(&source)] });
        }
    }

    #[test]
    fn exists_follows_the_path() {
        let source = setup();
        let found = |title: &str| {
            let filter = expr!(exists(through_linked_posts, title == ^title));
            let opts = opts! { authorize: false };
            values(ash::read(ThroughPost::query().filter(filter), opts).unwrap().iter(), "id")
        };
        assert_eq!(found("visible"), list![id(&source)]);
        assert_eq!(found("missing"), list![]);
    }
}
