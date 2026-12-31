//! What limits and locks promise, with the store in memory. All tests share it, so each has actions of its own.

use ash::describe::{FeatureKind, Place};
use ash::prelude::*;
use ash::resource::DslEntity;
use ash_limits::{Limited, check, with_lock};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [Limited];

    limits {
        limit :place, to: 2, per: 60, by: :actor
        limit :search, to: 1, per: 3600, by: [:client_ip, :term]
        limit :rename, to: 1, per: 60, by: :id
        lock :close_month, for: 1
        lock :import, by: :supplier, wait: 5
        lock :pack
    }
    attributes {
        uuid_primary_key :id
        attribute :item, :string, public?: true
    }
    actions {
        defaults [:read]
        create :place { accept [:item] }
        create :pack {
            accept [:item]
            change after_action(|_changeset, record, _context| match record["item"].as_str() {
                Some("broken") => Err(AshError::unknown("it is broken")),
                Some("panic") => panic!("it fell down"),
                _ => {
                    assert!(is_locked("Order.pack"));
                    Ok(record)
                }
            })
        }
        update :rename { accept [:item] }
        read :search { argument :term, :ci_string }
        action :close_month, :string {
            run |_input, _context| {
                // Longer than the time of the lock.
                thread::sleep(Duration::from_millis(1500));
                Ok("closed")
            }
        }
        action :import {
            argument :supplier, :string, labels: [ko: "공급업체", en: "supplier", zh_TW: "供應商"]
            run |_input, _context| {
                let others = RUNNING.fetch_add(1, Ordering::SeqCst);
                MOST.fetch_max(others + 1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(100));
                RUNNING.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }
        }
    }
}
domain! {
    pub Shop;
    resources {
        resource Order {
            define :place, action: :place, type: :create
            define :pack, action: :pack, type: :create
            define :search, action: :search, type: :read, args: [:term]
            define :close_month, action: :close_month, type: :action
            define :import, action: :import, type: :action, args: [:supplier]
        }
    }
}
static RUNNING: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

fn is_locked(action: &str) -> bool {
    let name = Order::resource().name().to_string();
    let key = format!("limits:lock:{}.{}", name, action.rsplit('.').next().unwrap());
    ash_store::get().get(&key).unwrap().is_some()
}
fn retry_after<T: std::fmt::Debug>(result: ash::Result<T>) -> i128 {
    let error = result.unwrap_err();
    let cause = error.errors().first().unwrap_or(&error);
    assert_eq!(cause.kind(), ErrorKind::TOO_MANY_REQUESTS, "{error}");
    cause.get("retry_after").and_then(Value::as_int).unwrap()
}
fn from(ip: &str) -> Opts {
    opts! { context: map! { shared: map! { client_ip: ip } } }
}

#[test]
fn each_actor_and_address_has_its_own_limit() {
    Shop::domain().verify().unwrap();
    let place = |opts: Opts| Shop::place(map! { item: "Tea" }, opts);
    let ada = || opts! { actor: map! { id: 1, name: "Ada" } };
    place(ada()).unwrap();
    // It is the same user, whatever else has changed.
    place(opts! { actor: map! { id: 1, name: "Ada L." } }).unwrap();
    let seconds = retry_after(place(ada()));
    assert!((1..=120).contains(&seconds), "{seconds}");
    place(opts! { actor: map! { id: 2 } }).unwrap();

    // Without an actor, the address counts, and a network of IPv6 addresses is one client.
    place(from("2001:db8:1:2::1")).unwrap();
    place(from("2001:db8:1:2::ffff")).unwrap();
    retry_after(place(from("2001:db8:1:2:3::")));
    place(from("203.0.113.7")).unwrap();
    // Nothing is known about these two.
    place(opts! {}).unwrap();
    place(opts! {}).unwrap();
    retry_after(place(opts! {}));
}

#[test]
fn reads_and_updates_are_limited_too() {
    Shop::search("tea", (), from("203.0.113.7")).unwrap();
    let seconds = retry_after(Shop::search("TEA", (), from("203.0.113.7")));
    assert!((3590..=3600).contains(&seconds), "{seconds}");
    Shop::search("milk", (), from("203.0.113.7")).unwrap();
    Shop::search("tea", (), from("203.0.113.8")).unwrap();

    let order = Shop::place(map! { item: "Milk" }, from("203.0.113.9")).unwrap();
    let rename =
        |item: &str| ash::update_input(&order, map! { item: item }, opts! { action: "rename" });
    assert_eq!(rename("Sugar").unwrap()["item"], "Sugar".into());
    retry_after(rename("Salt"));
    // Each record of a bulk action is a call of its own.
    let orders = ["a", "b", "c"].map(|item| map! { item: item });
    let opts = Opts { return_errors: Some(true), ..from("203.0.113.10") };
    let result = ash::bulk_create(orders, Order, "place", opts);
    assert_eq!((result.error_count, result.status), (1, ash::bulk::BulkStatus::PartialSuccess));
    // An update of many at once would go around it.
    let query = ash::Query::new(Order);
    let result =
        ash::bulk_update(query, "rename", map! { item: "x" }, opts! { return_errors: true });
    assert_eq!(result.status, ash::bulk::BulkStatus::Error);
}

#[test]
fn a_lock_lasts_as_long_as_the_action() {
    let begin = Instant::now();
    thread::scope(|scope| {
        let first = scope.spawn(|| Shop::close_month((), ()));
        thread::sleep(Duration::from_millis(1250));
        assert_eq!(retry_after(Shop::close_month((), ())), 5);
        assert_eq!(first.join().unwrap().unwrap(), "closed".into());
    });
    assert!(begin.elapsed() < Duration::from_secs(3));
    assert!(!is_locked("close_month"));

    // These wait for each other, and somebody else does not have to.
    thread::scope(|scope| {
        let imports =
            [scope.spawn(|| Shop::import("a", (), ())), scope.spawn(|| Shop::import("a", (), ()))];
        imports.into_iter().for_each(|import| assert!(import.join().unwrap().is_ok()));
    });
    assert_eq!(MOST.load(Ordering::SeqCst), 1);
    thread::scope(|scope| {
        let imports =
            [scope.spawn(|| Shop::import("a", (), ())), scope.spawn(|| Shop::import("b", (), ()))];
        imports.into_iter().for_each(|import| assert!(import.join().unwrap().is_ok()));
    });
    assert_eq!(MOST.load(Ordering::SeqCst), 2);
}

#[test]
fn a_lock_is_released_after_an_error_and_a_panic() {
    assert!(Shop::pack(map! { item: "broken" }, ()).is_err());
    assert!(!is_locked("pack"));
    let panicking = || Shop::pack(map! { item: "panic" }, ());
    let _ = std::panic::catch_unwind(panicking);
    assert!(!is_locked("pack"));
}

#[test]
fn functions_do_the_same() {
    let short = Duration::from_millis(300);
    for _ in 0..3 {
        check("own", 3, short).unwrap();
    }
    assert_eq!(retry_after(check("own", 3, short)), 1);
    thread::sleep(short * 2);
    check("own", 3, short).unwrap();

    with_lock("own", short, || {
        assert_eq!(retry_after(with_lock("own", short, || Ok(()))), 5);
        with_lock("other", short, || Ok(()))
    })
    .unwrap();
    with_lock("own", short, || Ok(())).unwrap();
}

#[test]
fn wrong_names_are_found() {
    let with_rule = |kind: &str, options: ash::Keyword| {
        let entity = DslEntity { name: Atom::new(kind), args: vec![], options, entities: vec![] };
        let dsl = Order::dsl().tap(|dsl| {
            dsl.name = atom!("Wrong");
            dsl.sections.get_mut(&atom!("limits")).unwrap().entities = vec![entity];
        });
        dsl.build().unwrap().verify().unwrap_err().to_string()
    };
    let error = with_rule("lock", kw! { action: atom!("nope") });
    assert!(error.contains("there is no action `nope`"), "{error}");
    let by = Value::list([Value::atom("user")]);
    let error = with_rule("limit", kw! { action: atom!("place"), to: 1, per: 1, by: by });
    assert!(error.contains("`user` in `by` is no argument or attribute of `place`"), "{error}");
}

#[test]
fn they_say_what_they_do() {
    let resource = Order::resource();
    let describe = |name: &str| {
        let action = resource.action(name).unwrap();
        ash::resource::Extension::describe_action(&Limited, resource, action).features.remove(0)
    };
    let place = describe("place");
    assert_eq!((place.place, place.kind), (Place::Allowed, FeatureKind::Limit));
    assert_eq!(place.title.text("en"), "At most twice per minute for each user");
    assert_eq!(place.title.text("ko"), "사용자마다 1분에 2번까지");
    assert_eq!(place.title.text("zh-TW"), "每個使用者每分鐘最多 2 次");
    assert_eq!(place.refusal.unwrap().status, 429);
    let import = describe("import");
    assert_eq!(import.kind, FeatureKind::Lock);
    assert_eq!(import.title.text("en"), "Only one at a time for each supplier");
    assert_eq!(import.cases[0].1.text("en"), "The call waits for up to 5 s, and is then refused");
    assert_eq!(import.code.as_deref(), Some("lock :import, for: 60, wait: 5, by: :supplier"));
    assert_eq!(describe("close_month").title.text("ja"), "同時に 1 つだけ実行");
}
