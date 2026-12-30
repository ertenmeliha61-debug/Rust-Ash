//! What Ash reads for itself in a domain that always authorizes and requires an actor.

use super::*;
use ash::policy::PolicyAuthorizer;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;

domain! {
    Domain;
    authorization { authorize :always  require_actor? true }
    resources { resource Order  resource Item }
}
resource! {
    Address, data_layer: :embedded, authorizers: [PolicyAuthorizer];
    attributes {
        attribute :city, :string, public?: true
        attribute :reader, :integer, public?: true
    }
    calculations { calculate :label, :string, expr("in " <> city), public?: true }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :label { authorize_if expr(reader == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
}
resource! {
    Order, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :number, :integer, public?: true
        attribute :address, Address, public?: true
    }
    relationships { has_many :items, Item, public?: true }
    aggregates {
        count :item_count, :items, public?: true
        sum :total, :items, :price { authorize? false  public? true }
    }
    actions {
        defaults [:read, create: :*]
        update :renumber { require_atomic? false  accept [:number] }
    }
    policies { policy always() { authorize_if actor_present() } }
}
resource! {
    Item, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :price, :integer, public?: true
        attribute :buyer, :integer, public?: true
    }
    relationships { belongs_to :order, Order, attribute_type: :integer, public?: true }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if expr(buyer == ^actor(:id)) } }
}

fn orders() {
    for id in [1, 2] {
        let address = map! { city: "Taipei", reader: id };
        let order = map! { id: id, number: id, address: address };
        ash::seed::seed(Order, order, ()).unwrap();
        for buyer in [1, 2] {
            let item = map! { id: id * 10 + buyer, price: id, buyer: buyer, order_id: id };
            ash::seed::seed(Item, item, ()).unwrap();
        }
    }
}
fn me() -> Opts {
    opts! { actor: map! { id: 1 } }
}

#[test]
fn records_with_embedded_values_can_be_loaded_and_updated() {
    orders();
    let found = ash::read(Query::new(Order).sort(["id"]), me()).unwrap().into_records();
    let loaded = ash::load(found.clone(), ("address", "label"), me()).unwrap();
    assert_eq!(loaded[0]["address"].field("label"), "in Taipei".into());
    assert!(loaded[1]["address"].field("label").is_forbidden_field());
    let changeset = Changeset::for_update(&found[0], "renumber", map! { number: 7 }, me());
    assert_eq!(ash::update(changeset, ()).unwrap()["number"], 7.into());
}

#[test]
fn an_aggregate_that_is_not_authorized_can_be_used_everywhere() {
    orders();
    let read = |query: Query| ash::read(query, me()).unwrap().into_records();
    let all = read(Query::new(Order).load(["item_count", "total"]).sort(["id"]));
    let values = |order: &Record| (order["item_count"].clone(), order["total"].clone());
    let values: Vec<_> = all.iter().map(values).collect();
    assert_eq!(values, [(1.into(), 2.into()), (1.into(), 4.into())]);
    let filtered = Query::new(Order).filter_input(map! { total: 4 });
    assert_eq!(ids(read(filtered)), [2.into()]);
    let filtered = Query::new(Item).filter_input(map! { order: map! { total: 4 } });
    assert_eq!(ids(read(filtered)), [21.into()]);
    let sorted = read(Query::new(Order).sort_input("-total"));
    assert_eq!(sorted[0]["id"], 2.into());
    let sorted = read(Query::new(Order).sort_input("item_count,-id"));
    assert_eq!(sorted[0]["id"], 2.into());

    // The caller can not go around the domain with an aggregate of its own.
    let options = AggregateOpts { authorize: Some(false), ..Default::default() };
    let query = Query::new(Order).aggregate("all", AggregateKind::Count, &["items"], options);
    assert_forbidden(ash::read(query, me()));
}
