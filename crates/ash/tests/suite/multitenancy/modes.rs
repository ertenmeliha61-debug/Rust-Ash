//! Actions and calculations that do not enforce multitenancy.

use super::*;
use ash::resource::BulkStrategy;
use ash::{BulkResult, BulkStatus};

fn everyone() -> Value {
    names(TenancyUser::query().for_read("bypass", (), ()), opts! {})
}
fn in_tenant(tenant_: &str) -> Value {
    names(TenancyUser::query(), tenant(tenant_))
}

#[test]
fn reads() {
    user("a", "one");
    user("b", "two");
    let read =
        |action: &str, opts: Opts| names(TenancyUser::query().for_read(action, (), opts), opts! {});
    assert_eq!(read("allow_global", opts! {}), list!["a", "b"]);
    assert_eq!(read("allow_global", tenant("one")), list!["a"]);
    for action in ["bypass", "bypass_all", "bypass_with_policy", "bypass_all_with_policy"] {
        assert_eq!(read(action, tenant("one")), list!["a", "b"], "{action}");
    }
    assert_eq!(read("bypass", opts! {}), list!["a", "b"]);

    // Each tenant has a table of its own, so there is nothing to find without one.
    comment("a", "one");
    let read = |action: &str, opts: Opts| {
        names(TenancyComment::query().for_read(action, (), opts), opts! {})
    };
    assert_eq!(read("allow_global", opts! {}), list![]);
    assert_eq!(read("allow_global", tenant("one")), list!["a"]);
    assert_eq!(read("bypass", opts! {}), list![]);
}

#[test]
fn bypass_all_includes_what_is_loaded() {
    let user = user("a", "one");
    let post = create(TenancyPost::resource(), map! { author_id: id(&user) }, "one");
    let like = create(TenancyLike::resource(), map! { post_id: id(&post) }, "one");
    let load = LoadStatement::from(("posts", "likes"));
    let users =
        ash::read(TenancyUser::query().for_read("bypass_all", (), ()).load(load.clone()), ());
    let likes = users.unwrap()[0].related_list("posts")[0].related_list("likes");
    assert_eq!(likes.len(), 1);
    assert_eq!(id(&likes[0]), id(&like));
    let query = TenancyUser::query().for_read("bypass", (), ()).load(load);
    assert_tenant_required(ash::read(query, ()), TenancyLike::resource());
}

#[test]
fn creates() {
    let create = |action: &str, opts: Opts| {
        let input = map! { name: action };
        ash::create_input(TenancyUser::resource(), input, opts.action(action)).unwrap()
    };
    assert!(create("create_bypass", opts! {})["org_id"].is_nil());
    assert!(create("create_bypass", tenant("one"))["org_id"].is_nil());
    assert!(create("create_allow_global", opts! {})["org_id"].is_nil());
    assert_eq!(in_tenant("one"), list![]);
    assert_eq!(create("create_allow_global", tenant("one"))["org_id"], "one".into());
    assert_eq!(in_tenant("one"), list!["create_allow_global"]);
    assert_eq!(everyone().as_list().unwrap().len(), 4);

    let create = |action: &str, opts: Opts| {
        let input = map! { name: action };
        ash::create_input(TenancyComment::resource(), input, opts.action(action)).unwrap()
    };
    create("create_bypass", opts! {});
    create("create_allow_global", opts! {});
    create("create_allow_global", tenant("one"));
    let comments = names(TenancyComment::query(), tenant("one"));
    assert_eq!(comments, list!["create_allow_global"]);
}

#[test]
fn updates() {
    let update = |record: &Record, action: &str, opts: Opts| {
        let input = map! { name: format!("{}!", record["name"]) };
        ash::update_input(record, input, opts.action(action)).unwrap()
    };
    let mut record = user("a", "one");
    user("b", "two");
    for (action, opts) in [
        ("update_bypass", opts! {}),
        ("update_bypass", tenant("two")),
        ("update_allow_global", tenant("one")),
        ("update_allow_global", opts! {}),
    ] {
        record = update(&record, action, opts);
        assert_eq!(in_tenant("one"), list![record.value("name")]);
        assert_eq!(in_tenant("two"), list!["b"]);
    }
    let record = comment("a", "one");
    let record = update(&record, "update_bypass", opts! {});
    let record = update(&record, "update_allow_global", tenant("one"));
    assert_eq!(names(TenancyComment::query(), tenant("one")), list![record.value("name")]);
}

#[test]
fn destroys() {
    for (action, opts) in [
        ("destroy_bypass", opts! {}),
        ("destroy_bypass", tenant("two")),
        ("destroy_allow_global", tenant("one")),
        ("destroy_allow_global", opts! {}),
    ] {
        let record = user("a", "one");
        let other = user("b", "two");
        ash::destroy(&record, opts.clone().action(action)).unwrap();
        assert_eq!(everyone(), list!["b"]);
        ash::destroy(&other, ()).unwrap();
        if opts.tenant != Some("two".into()) {
            let record = comment("a", "one");
            ash::destroy(&record, opts.action(action)).unwrap();
            assert_eq!(names(TenancyComment::query(), tenant("one")), list![]);
        }
    }
}

mod bulk {
    use super::*;

    fn opts(opts: Opts) -> Opts {
        let opts = opts.return_records(true).return_errors(true);
        opts.allow_stream_with(ash::opts::StreamStrategy::FullRead)
    }
    #[track_caller]
    fn records(result: BulkResult) -> Vec<Record> {
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        result.records.unwrap_or_default()
    }

    #[test]
    fn creates() {
        let create = |resource: Resource, action: &str, given: Opts| {
            let inputs = vec![map! { name: "a" }, map! { name: "b" }];
            ash::bulk_create(inputs, resource, action, opts(given))
        };
        let user = TenancyUser::resource();
        for (action, given, tenant) in [
            ("create_bypass", opts! {}, None),
            ("create_bypass", tenant("one"), None),
            ("create_allow_global", opts! {}, None),
            ("create_allow_global", tenant("one"), Some("one")),
        ] {
            let created = records(create(user, action, given));
            assert_eq!(created.len(), 2);
            assert!(created.iter().all(|user| user["org_id"] == tenant.into()), "{action}");
        }
        assert_eq!(records(create(TenancyComment::resource(), "create_bypass", opts! {})).len(), 2);
        let failed = create(user, "create", opts! {});
        assert_eq!((failed.status, failed.error_count), (BulkStatus::Error, 1));
    }

    fn both() -> Query {
        user("a", "one");
        user("b", "two");
        TenancyUser::query().for_read("bypass", (), ())
    }
    fn first() -> Query {
        TenancyUser::query().set_tenant("one")
    }
    const STRATEGIES: &[BulkStrategy] = &[BulkStrategy::Atomic, BulkStrategy::Stream];

    #[test]
    fn updates() {
        for strategies in [STRATEGIES, &STRATEGIES[1..]] {
            let update = |query: Query, action: &str, given: Opts| {
                let given = opts(given).strategy(strategies);
                let updated =
                    records(ash::bulk_update(query, action, map! { name: "updated" }, given));
                assert!(updated.iter().all(|user| user["name"] == "updated".into()));
                updated.len()
            };
            let query = both();
            assert_eq!(update(query.clone(), "update_bypass", opts! {}), 2);
            assert_eq!(update(query.clone(), "update_bypass", tenant("one")), 2);
            assert_eq!(update(query.clone(), "update_allow_global", opts! {}), 2);
            assert_eq!(update(first(), "update_allow_global", tenant("one")), 1);
            ash::bulk_destroy(query, "destroy_bypass", (), opts! {});
            assert_eq!(everyone(), list![]);
        }
    }

    #[test]
    fn destroys() {
        for strategies in [STRATEGIES, &STRATEGIES[1..]] {
            let destroy = |query: Query, action: &str, given: Opts| {
                let given = opts(given).strategy(strategies);
                records(ash::bulk_destroy(query, action, (), given));
                everyone()
            };
            assert_eq!(destroy(both(), "destroy_bypass", opts! {}), list![]);
            assert_eq!(destroy(both(), "destroy_bypass", tenant("one")), list![]);
            assert_eq!(destroy(both(), "destroy_allow_global", opts! {}), list![]);
            both();
            assert_eq!(destroy(first(), "destroy_allow_global", tenant("one")), list!["b"]);
            destroy(both(), "destroy_bypass", opts! {});
        }
    }
}

#[test]
fn calculations() {
    let alice = user("Alice", "one");
    user("Bob", "two");
    create(TenancyPost::resource(), map! { author_id: id(&alice) }, "one");
    let load = |query: Query, field: &str| {
        let users = ash::read(query.load([field, "name"]).sort("name"), ()).unwrap();
        users.iter().map(|user| user.value(field)).collect::<Value>()
    };
    let scoped = || TenancyUser::query().set_tenant("one");
    let bypass = || TenancyUser::query().for_read("bypass", (), ());
    for field in ["name_lower", "name_lower_bypass"] {
        assert_eq!(load(scoped(), field), list!["alice"]);
        assert_eq!(load(bypass(), field), list!["alice", "bob"]);
    }
    let both = ["name_lower_bypass", "name_lower"];
    for (query, expected) in [(scoped(), list!["alice"]), (bypass(), list!["alice", "bob"])] {
        let users = ash::read(query.load(both).sort("name"), ()).unwrap();
        for field in both {
            assert_eq!(users.iter().map(|user| user.value(field)).collect::<Value>(), expected);
        }
    }
    assert_eq!(load(scoped(), "post_count"), list![1]);
    assert_eq!(load(bypass(), "post_count"), list![1, 0]);
    let global = || TenancyUser::query().for_read("allow_global", (), ());
    let field = "name_lower_allow_global";
    assert_eq!(load(global().set_tenant("one"), field), list!["alice"]);
    assert_eq!(load(global(), field), list!["alice", "bob"]);

    comment("Hello", "one");
    let query = TenancyComment::query();
    assert_eq!(load(query.clone().set_tenant("one"), "name_lower_bypass"), list!["hello"]);
    assert_eq!(load(query.for_read("bypass", (), ()), "name_lower_bypass"), list![]);
}
