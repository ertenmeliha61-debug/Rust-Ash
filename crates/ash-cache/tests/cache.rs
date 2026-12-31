//! What is kept, for whom, and what ends it.
//!
//! To find out whether something came from the cache, these tests change the data behind the back of Ash, as SQL of an
//! application would.

use ash::bulk::BulkStatus;
use ash::data_layer::{self, TransactionReason};
use ash::describe::{FeatureKind, Place};
use ash::error::Result;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::resource::Extension;
use ash_cache::Cached;
use ash_postgres::{CreateTable, Postgres, Repo};
use ash_redis::Redis;
use ash_store::{Memory, Store};
use parking_lot::{Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

macro_rules! shop {
    ($shop:ident, $data_layer:ident, $product:ident, $category:ident, $review:ident, [$($extension:ident),*],
     { $($product_section:tt)* }, { $($category_section:tt)* }, { $($review_section:tt)* }) => {
        resource! {
            pub $product, domain: $shop, data_layer: $data_layer, authorizers: [PolicyAuthorizer], extensions: [Cached];
            $($product_section)*
            cache {
                action :read, ttl: 60
                action :in_category, ttl: 60
                action :recent, ttl: 60
                action :small, ttl: 60, max_size: 10
                action :search, ttl: 60
            }
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
                attribute :owner, :string, public?: true
                attribute :price, :decimal, public?: true
                attribute :code, :ci_string, public?: true
                attribute :tags, {:array, :string}, public?: true
                attribute :details, :map, public?: true
                attribute :released_on, :date, public?: true
                attribute :status, :atom, public?: true, constraints: [one_of: [:new, :old]], default: :new
                create_timestamp :inserted_at
            }
            relationships {
                belongs_to :category, $category, public?: true
                has_many :reviews, $review, destination_attribute: :product_id
            }
            calculations { calculate :label, :string, expr(name <> ":" <> owner), public?: true }
            aggregates { count :review_count, :reviews, public?: true }
            preparations { prepare build(sort: [name: :asc]) }
            actions {
                defaults [:read, :destroy, create: :*, update: :*]
                create :import {
                    accept [:name, :owner]
                    manual |changeset, _| {
                        let resource = changeset.resource;
                        Ok(resource.data_layer().create(resource, changeset)?)
                    }
                }
                read :search {
                    argument :text, :string, allow_nil?: false
                    argument :max_price, :decimal
                    filter expr(contains(string_downcase(name), string_downcase(^arg(:text))))
                    filter expr(is_nil(^arg(:max_price)) or price <= ^arg(:max_price))
                    prepare build(load: [:review_count])
                    pagination offset?: true, default_limit: 20, countable: true, required?: false
                }
                read :in_category {
                    argument :category, :string
                    filter expr(category.name == ^arg(:category))
                }
                read :recent { filter expr(inserted_at > ago(1, :day)) }
                read :small {}
            }
            policies {
                policy action_type([:create, :update, :destroy]) { authorize_if always() }
                policy action_type(:read) {
                    authorize_if actor_attribute_equals(:role, :admin)
                    authorize_if expr(owner == ^actor(:name))
                }
            }
        }
        resource! {
            pub $category, domain: $shop, data_layer: $data_layer, extensions: [$($extension),*];
            $($category_section)*
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
                attribute :place, :string, public?: true, sensitive?: true
            }
            actions { defaults [:read, create: :*, update: :*] }
        }
        resource! {
            pub $review, domain: $shop, data_layer: $data_layer, extensions: [$($extension),*];
            $($review_section)*
            attributes { uuid_primary_key :id  attribute :product_id, :uuid, public?: true }
            preparations { prepare build(sort: [id: :asc]) }
            actions { defaults [:read, create: :*] }
        }
        domain! { pub $shop; resources { resource $product  resource $category  resource $review } }
    };
}
// The category and the review do not know of the cache.
shop!(
    Shop,
    Ets,
    Product,
    Category,
    Review,
    [],
    { ets { transaction_group: shop } },
    { ets { transaction_group: shop } },
    { ets { transaction_group: shop } }
);
shop!(Store2, Postgres, Item, Shelf, Note, [Cached], { postgres { table "items" } }, {
    postgres { table "shelves" }
    cache { action :read, ttl: 60 }
}, {
    postgres { table "notes" }
});

/// The store of these tests, which can stop to work.
struct Fragile {
    memory: Memory,
}
static BROKEN: AtomicBool = AtomicBool::new(false);
impl Fragile {
    fn works(&self) -> Result<&Memory> {
        match BROKEN.load(Ordering::SeqCst) {
            true => Err(AshError::unavailable("out of order")),
            false => Ok(&self.memory),
        }
    }
}
impl Store for Fragile {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        self.works()?.get(key)
    }
    fn put(&self, key: &str, value: &[u8], time: Duration) -> Result<()> {
        self.works()?.put(key, value, time)
    }
    fn put_new(&self, key: &str, value: &[u8], time: Duration) -> Result<bool> {
        self.works()?.put_new(key, value, time)
    }
    fn renew(&self, key: &str, value: &[u8], time: Duration) -> Result<bool> {
        self.works()?.renew(key, value, time)
    }
    fn remove(&self, key: &str) -> Result<bool> {
        self.works()?.remove(key)
    }
    fn remove_if(&self, key: &str, value: &[u8]) -> Result<bool> {
        self.works()?.remove_if(key, value)
    }
    fn add(&self, key: &str, amount: i64, time: Duration) -> Result<(i64, Duration)> {
        self.works()?.add(key, amount, time)
    }
    fn remove_all(&self, prefix: &str) -> Result<()> {
        self.works()?.remove_all(prefix)
    }
    fn check(&self) -> Result<()> {
        self.works()?.check()
    }
    fn name(&self) -> &'static str {
        "memory"
    }
}

/// All tests share the store and the tables, so they run one after the other.
fn start() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock();
    ash_store::set(Fragile { memory: Memory::new(1_000) });
    alone
}
fn admin() -> Value {
    map! { name: "Ada", role: Value::atom("admin") }.into()
}
fn user(name: &str) -> Value {
    map! { name: name, role: Value::atom("user") }.into()
}
fn read(resource: impl Into<Resource>, action: &str, input: Map, actor: Value) -> Vec<Record> {
    let opts = opts! { actor: actor };
    let query = Query::new(resource.into()).for_read(action, input, opts.clone()).sort("name");
    ash::read(query, opts).unwrap().into_records()
}
fn names(records: &[Record]) -> Vec<String> {
    records.iter().map(|record| record["name"].as_str().unwrap().to_owned()).collect()
}
fn all(actor: Value) -> Vec<String> {
    names(&read(Product, "read", map! {}, actor))
}
fn add(name: &str, owner: &str) -> Record {
    ash::create_input(Product, map! { name: name, owner: owner }, ()).unwrap()
}
/// Nobody hears of this one.
fn add_behind(resource: impl Into<Resource>, input: Map) {
    let resource = resource.into();
    let changeset = Changeset::for_create(resource, "create", input, ());
    resource.data_layer().create(resource, &changeset).unwrap();
}
fn remove_all_products() {
    for product in ash::read(Product, opts! { authorize: false }).unwrap().into_records() {
        ash::destroy(product, ()).unwrap();
    }
}

#[test]
fn a_result_is_kept_until_something_is_written() {
    let _alone = start();
    remove_all_products();
    let tea = add("Tea", "Bob");
    assert_eq!(all(admin()), ["Tea"]);
    add_behind(Product, map! { name: "Coffee", owner: "Bob" });
    assert_eq!(all(admin()), ["Tea"]);

    // Every kind of write ends it.
    ash::update_input(&tea, map! { price: "2.50" }, ()).unwrap();
    assert_eq!(all(admin()), ["Coffee", "Tea"]);
    add_behind(Product, map! { name: "Milk", owner: "Bob" });
    assert_eq!(all(admin()), ["Coffee", "Tea"]);
    let input = vec![map! { name: "Water", owner: "Bob" }];
    let result = ash::bulk_create(input, Product, "create", opts! { notify: false });
    assert_eq!(result.status, BulkStatus::Success);
    assert_eq!(all(admin()), ["Coffee", "Milk", "Tea", "Water"]);
    add_behind(Product, map! { name: "Juice", owner: "Bob" });
    ash_cache::forget_resource(Product);
    assert_eq!(all(admin()).len(), 5);
    // A manual action, which does not say what it writes.
    let input = map! { name: "Wine", owner: "Bob" };
    ash::create_input(Product, input, opts! { action: "import" }).unwrap();
    assert_eq!(all(admin()).len(), 6);
}

#[test]
fn nobody_gets_the_records_of_somebody_else() {
    let _alone = start();
    remove_all_products();
    add("Tea", "Bob");
    add("Coffee", "Eve");
    for _ in 0..2 {
        assert_eq!(all(user("Bob")), ["Tea"]);
        assert_eq!(all(user("Eve")), ["Coffee"]);
        assert_eq!(all(admin()), ["Coffee", "Tea"]);
        assert!(all(user("Joe")).is_empty());
    }
    // Other fields, orders and pages are other results.
    let opts = || opts! { actor: admin() };
    let query = || Query::from(Product).sort("name");
    let first = ash::read(query().limit(1), opts()).unwrap().into_records();
    assert_eq!(names(&first), ["Coffee"]);
    let second = ash::read(query().limit(1).offset(1), opts()).unwrap().into_records();
    assert_eq!(names(&second), ["Tea"]);
    let last =
        ash::read(Query::from(Product).sort("-name").limit(1), opts()).unwrap().into_records();
    assert_eq!(names(&last), ["Tea"]);
    let fewer = ash::read(query().select(&["name"]), opts()).unwrap().into_records();
    assert!(fewer[0]["owner"].is_not_loaded());
    assert_eq!(read(Product, "read", map! {}, admin())[0]["owner"], "Eve".into());
}

#[test]
fn requests_of_the_same_kind_share_a_page() {
    let _alone = start();
    remove_all_products();
    add("Green Tea", "Bob");
    let search = |text: &str, actor: &str, request: &str| {
        let shared = map! { request_id: request };
        let context = map! { shared: shared };
        let opts = opts! { actor: user(actor), context: context, page: PageOpts::new().limit(5) };
        let query = Query::from(Product).for_read("search", map! { text: text }, opts.clone());
        names(&ash::read(query, opts).unwrap().into_records())
    };
    assert_eq!(search("tea", "Bob", "1"), ["Green Tea"]);
    add_behind(Product, map! { name: "Black Tea", owner: "Bob" });
    assert_eq!(search("tea", "Bob", "2"), ["Green Tea"]);
    // The query is the same after `string_downcase`.
    assert_eq!(search("TEA", "Bob", "3"), ["Green Tea"]);
    assert_eq!(search("black", "Bob", "3"), ["Black Tea"]);
    assert!(search("tea", "Eve", "4").is_empty());
}

#[test]
fn a_transaction_only_counts_when_it_is_committed() {
    let _alone = start();
    remove_all_products();
    add("Tea", "Bob");
    assert_eq!(all(admin()), ["Tea"]);
    add_behind(Product, map! { name: "Coffee", owner: "Bob" });
    let transact = |commits: bool| {
        let resources = [Product::resource()];
        data_layer::transaction(&resources, None, &TransactionReason::custom(), || {
            add("Milk", "Bob");
            // It sees its own writes, and does not keep them.
            assert_eq!(all(admin()), ["Coffee", "Milk", "Tea"]);
            // Others do not.
            std::thread::spawn(|| assert_eq!(all(admin()), ["Tea"])).join().unwrap();
            if commits { Ok(()) } else { Err(AshError::unknown("no")) }
        })
    };
    transact(false).unwrap_err();
    assert_eq!(all(admin()), ["Tea"]);
    transact(true).unwrap();
    assert_eq!(all(admin()), ["Coffee", "Milk", "Tea"]);
}

#[test]
fn related_resources_count_as_well() {
    let _alone = start();
    remove_all_products();
    let drinks = ash::create_input(Category, map! { name: "Drinks" }, ()).unwrap();
    let input = map! { name: "Tea", owner: "Bob", category_id: drinks["id"].clone() };
    let tea = ash::create_input(Product, input, ()).unwrap();
    let find =
        |category: &str| names(&read(Product, "in_category", map! { category: category }, admin()));
    assert_eq!(find("Drinks"), ["Tea"]);
    let behind = map! { name: "Coffee", owner: "Bob", category_id: drinks["id"].clone() };
    add_behind(Product, behind);
    assert_eq!(find("Drinks"), ["Tea"]);
    // A write to the category, which does not know of the cache.
    ash::update_input(&drinks, map! { name: "Beverages" }, ()).unwrap();
    assert!(find("Drinks").is_empty());
    assert_eq!(find("Beverages"), ["Coffee", "Tea"]);

    // An aggregate.
    let reviews = || {
        let query = Query::from(Product).filter(expr!(name == "Tea")).load("review_count");
        let tea = ash::read_one(query, opts! { actor: admin() }).unwrap().unwrap();
        tea["review_count"].as_int().unwrap()
    };
    assert_eq!(reviews(), 0);
    add_behind(Review, map! { product_id: tea["id"].clone() });
    assert_eq!(reviews(), 0);
    ash::create_input(Review, map! { product_id: tea["id"].clone() }, ()).unwrap();
    assert_eq!(reviews(), 2);
}

fn example() -> Map {
    map! {
        name: "Tea", owner: "Bob", price: "2.50", code: "AbC", tags: Value::list(["hot", "green"]),
        details: map! { weight: 1.5, sizes: Value::list([1, 2]) }, released_on: "2026-02-28"
    }
}
fn with_everything(resource: Resource) -> Vec<Record> {
    let query = Query::new(resource).sort("-price").limit(10).load(["label", "review_count"]);
    // The label needs the owner, which nobody has asked for.
    let query = query.select(&[
        "name",
        "price",
        "code",
        "tags",
        "details",
        "released_on",
        "status",
        "inserted_at",
    ]);
    let opts = opts! { actor: admin() };
    ash::read(query, opts).unwrap().into_records()
}
/// Not only equal, but the same types, metadata and fields that are not loaded.
fn exactly(records: &[Record]) -> String {
    let parts = |r: &Record| {
        format!("{r:?} {:?} {:?} {:?} {:?}", r.fields, r.metadata, r.state, r.calculations)
    };
    records.iter().map(parts).collect()
}

#[test]
fn records_come_back_exactly_as_they_were() {
    let _alone = start();
    remove_all_products();
    ash::create_input(Product, example(), ()).unwrap();
    let first = with_everything(Product::resource());
    add_behind(Product, map! { name: "Coffee", owner: "Bob" });
    let kept = with_everything(Product::resource());
    assert_eq!(kept.len(), 1);
    assert_eq!(exactly(&first), exactly(&kept));
    assert!(kept[0]["owner"].is_not_loaded() && kept[0]["category"].is_not_loaded());
    assert_eq!(kept[0]["label"], "Tea:Bob".into());
    assert_eq!(kept[0]["status"], Value::atom("new"));
}

#[test]
fn what_can_not_be_kept_is_read_again() {
    let _alone = start();
    remove_all_products();
    add("Tea", "Bob");
    // The first depends on the time, and the result of the second is too large.
    for action in ["recent", "small"] {
        let before = read(Product, action, map! {}, admin()).len();
        add_behind(Product, map! { name: "Coffee", owner: "Bob" });
        assert_eq!(read(Product, action, map! {}, admin()).len(), before + 1, "{action}");
    }
}

#[test]
fn many_who_want_the_same_wait_for_one() {
    let _alone = start();
    let runs = AtomicUsize::new(0);
    let slow = || {
        ash_cache::fetch("slow", 60, || {
            runs.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            Ok(vec![1, 2, 3])
        })
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8).map(|_| scope.spawn(slow)).collect();
        threads.into_iter().for_each(|t| assert_eq!(t.join().unwrap().unwrap(), [1, 2, 3]));
    });
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    ash_cache::forget("slow");
    slow().unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    // Errors are not kept, and the values of Ash keep their type.
    ash_cache::fetch::<i64>("bad", 60, || Err(AshError::unknown("no"))).unwrap_err();
    assert_eq!(ash_cache::fetch("bad", 60, || Ok(1)).unwrap(), 1);
    let paid = || ash_cache::fetch_value("status", 60, || Ok(Value::atom("paid")));
    paid().unwrap();
    assert_eq!(paid().unwrap(), Value::atom("paid"));
}

#[test]
fn a_store_that_does_not_work_does_not_matter() {
    let _alone = start();
    remove_all_products();
    add("Tea", "Bob");
    assert_eq!(all(admin()), ["Tea"]);
    BROKEN.store(true, Ordering::SeqCst);
    add_behind(Product, map! { name: "Coffee", owner: "Bob" });
    // The first one notices that it does not work.
    assert_eq!(all(admin()), ["Coffee", "Tea"]);
    add("Milk", "Bob");
    assert_eq!(all(admin()), ["Coffee", "Milk", "Tea"]);
    assert_eq!(ash_cache::fetch("broken", 60, || Ok(1)).unwrap(), 1);

    // When it works again, what it had kept before the write is not used.
    BROKEN.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(all(admin()), ["Coffee", "Milk", "Tea"]);
    add_behind(Product, map! { name: "Water", owner: "Bob" });
    assert_eq!(all(admin()), ["Coffee", "Milk", "Tea"]);
}

#[test]
fn mistakes_are_found() {
    resource! {
        pub Wrong, data_layer: Ets, extensions: [Cached], validate_domain_inclusion?: false;
        cache { action :create, ttl: 60 }
        attributes { uuid_primary_key :id }
        actions { defaults [:read, create: :*] }
    }
    let error = Wrong::resource().verify().unwrap_err().to_string();
    assert!(error.contains("`create`: only reads can be kept"), "{error}");
    Product::resource().verify().unwrap();
}

#[test]
fn it_says_what_it_does() {
    let product = Product::resource();
    let describe = |action: &str| {
        let mut features =
            Cached.describe_action(product, product.action(action).unwrap()).features;
        assert!(features.len() < 2);
        features.pop()
    };
    let read = describe("in_category").unwrap();
    assert_eq!((read.place, read.kind), (Place::Run, FeatureKind::Cache));
    assert_eq!(read.title.text("en"), "Use the cache for 1 minute");
    assert_eq!(read.title.text("ko"), "캐시를 1분 동안 사용");
    let cleared: Vec<&str> = read.links.iter().map(|link| link.action.unwrap().as_str()).collect();
    assert_eq!(cleared, ["update", "create", "destroy", "import"]);
    let write = describe("update").unwrap();
    assert_eq!(write.place, Place::Committed);
    assert_eq!(write.title.text("en"), "Clear the cache of product");
}

/// The real thing: the store and the data layer of an application with several servers.
#[test]
fn it_works_with_postgres_and_redis() {
    let (Ok(postgres), Ok(redis)) =
        (std::env::var("ASH_POSTGRES_URL"), std::env::var("ASH_REDIS_URL"))
    else {
        println!("ASH_POSTGRES_URL or ASH_REDIS_URL is not set");
        return;
    };
    let _alone = start();
    let redis = Redis::connect(&redis).unwrap().prefix("ash-cache-test:");
    redis.remove_all("").unwrap();
    ash_store::set(redis);
    Repo::connect(&postgres).unwrap().start();
    for resource in [Item::resource(), Shelf::resource(), Note::resource()] {
        Postgres::drop_table(resource).unwrap();
        CreateTable::new(resource).run().unwrap();
    }
    let item = ash::create_input(Item, example(), ()).unwrap();
    let first = with_everything(Item::resource());
    add_behind(Item, map! { name: "Coffee", owner: "Bob", price: "1" });
    let kept = with_everything(Item::resource());
    assert_eq!(kept.len(), 1);
    assert_eq!(exactly(&first), exactly(&kept));

    // With a timeout, like the calls of all APIs.
    let shelf = ash::create_input(Shelf, map! { name: "A" }, ()).unwrap();
    ash::update_input(&item, map! { category_id: shelf["id"].clone() }, ()).unwrap();
    let find = || {
        let opts = opts! { actor: user("Bob"), timeout: 30_000 };
        let query = Query::from(Item).for_read("in_category", map! { category: "A" }, opts.clone());
        names(&ash::read(query, opts).unwrap().into_records())
    };
    assert_eq!(find(), ["Tea"]);
    add_behind(Item, map! { name: "Milk", owner: "Bob", category_id: shelf["id"].clone() });
    assert_eq!(find(), ["Tea"]);
    ash::update_input(&shelf, map! { name: "B" }, ()).unwrap();
    assert!(find().is_empty());

    // The place of a shelf is sensitive, so it does not get into Redis.
    let shelves = || read(Shelf, "read", map! {}, admin()).len();
    let before = shelves();
    add_behind(Shelf, map! { name: "C" });
    assert_eq!(shelves(), before + 1);
}
