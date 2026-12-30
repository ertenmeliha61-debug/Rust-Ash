//! Hooks around the action and the transaction of a read.

use super::{ReadPost, post, titles};
use crate::support::{assert_error, see, seen};
use ash::page::{PageOpts, Results};
use ash::prelude::*;

domain! { pub ReadHookDomain; resources { allow_unregistered? true } }
resource! {
    pub ReadHookAuthor, domain: ReadHookDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*]  read :in_transaction { transaction? true } }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
fn authors(names: &[&str]) {
    for name in names {
        ash::create_input(ReadHookAuthor::resource(), map! { name: *name }, ()).unwrap();
    }
}
fn read(query: Query) -> Result<Results> {
    ash::read(query, opts! { action: "in_transaction" })
}
fn names(results: Results) -> Vec<Value> {
    results.iter().map(|record| record.value("name")).collect()
}

#[test]
fn around_the_transaction() {
    post("a", "x");
    seen();
    let query = ReadPost::query()
        .around_transaction(|query, run| {
            see("start");
            let results = run(query)?;
            see(if results.page().is_some() { "page" } else { "list" });
            Ok(results)
        })
        .before_action(|query| {
            see("before action");
            query
        });
    assert_eq!(titles(&ash::read(query.clone(), ()).unwrap()), ["a"]);
    assert_eq!(seen(), ["start", "before action", "list"]);
    let page = ash::read(query, opts! { page: PageOpts::new().limit(1) }).unwrap();
    assert!(page.page().is_some());
    assert_eq!(seen(), ["start", "before action", "page"]);
}

#[test]
fn everything_in_order() {
    assert_eq!(read(ReadHookAuthor::query()).unwrap().len(), 0);
    authors(&["Test"]);
    seen();
    let query = ReadHookAuthor::query()
        .around_transaction(|query, run| {
            see("around");
            let result = run(query);
            see("around end");
            result
        })
        .before_transaction(|query| {
            see("before 1");
            Ok(query)
        })
        .before_transaction(|query| {
            see("before 2");
            if query.get_argument("fail").is_nil() && query.limit == Some(0) {
                return Err("before transaction error".into());
            }
            Ok(query)
        })
        .after_transaction(|query, result| {
            see(format!("after 1 {:?} {}", query.resource.short_name(), result.is_ok()));
            result
        })
        .after_transaction(|_, result| {
            see("after 2");
            result
        });
    assert_eq!(read(query.clone()).unwrap().len(), 1);
    let name = ReadHookAuthor::resource().short_name();
    let events = |success: bool| {
        let after = format!("after 1 {name:?} {success}");
        ["around", "before 1", "before 2", &after, "after 2", "around end"].map(str::to_owned)
    };
    assert_eq!(seen(), events(true));
    assert_error(read(query.limit(0)), "before transaction error");
    assert_eq!(seen(), events(false));
}

#[test]
fn before_the_transaction_queries_can_be_changed() {
    authors(&["Test", "Other"]);
    let query =
        ReadHookAuthor::query().before_transaction(|query| Ok(query.filter(expr!(name == "Test"))));
    assert_eq!(names(read(query).unwrap()), ["Test".into()]);
}

#[test]
fn after_the_transaction_results_and_errors_can_be_changed() {
    authors(&["Test"]);
    let query = ReadHookAuthor::query();
    let renamed = query.clone().after_transaction(|_, result| {
        Ok(result?.into_iter().map(|record| record.with("name", "changed")).collect())
    });
    assert_eq!(names(read(renamed).unwrap()), ["changed".into()]);
    let failing = query.clone().after_transaction(|_, _| Err("custom error".into()));
    assert_eq!(assert_error(read(failing), "custom error").class(), ErrorClass::Unknown);

    let forbidden = query.clone().after_action(|_, _: Vec<Record>| -> Result<Vec<Record>> {
        Err(AshError::new(ErrorKind::Policy))
    });
    let replaced = forbidden.clone().after_transaction(|_, result| {
        assert_eq!(result.unwrap_err().class(), ErrorClass::Forbidden);
        Err("custom error".into())
    });
    assert_eq!(read(forbidden).unwrap_err().class(), ErrorClass::Forbidden);
    assert_eq!(assert_error(read(replaced), "custom error").class(), ErrorClass::Unknown);
    let recovered = query
        .before_transaction(|_| Err("not now".into()))
        .after_transaction(|_, result| result.or(Ok(vec![])));
    assert_eq!(read(recovered).unwrap().len(), 0);
}

/// Hooks can change the tenant, and records know the one that they were read in.
mod tenants {
    use super::*;

    resource! {
        pub ReadTenantPost, domain: ReadHookDomain, data_layer: Ets;
        ets { private? true }
        multitenancy { strategy :attribute  attribute :org_id }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            read :with_other_tenant {
                prepare |query, _| query.before_action(|query| {
                    let tenant = format!("modified-{}", query.tenant.clone().unwrap());
                    query.set_tenant(tenant)
                })
            }
            read :bypass_and_set_tenant {
                multitenancy :bypass
                prepare |query, _| query.before_action(|query| query.set_tenant("dynamic"))
            }
        }
        attributes { uuid_primary_key :id  attribute :org_id, :string, public?: true }
    }

    #[test]
    fn are_remembered() {
        let one = || opts! { tenant: "one" };
        ash::create_input(ReadTenantPost::resource(), map! {}, one()).unwrap();
        for (opts, tenant) in [
            (one().action("with_other_tenant"), "modified-one"),
            (opts! { action: "bypass_and_set_tenant" }, "dynamic"),
        ] {
            let posts = ash::read(ReadTenantPost::query(), opts).unwrap();
            assert_eq!(posts.len(), 1);
            assert_eq!(posts[0].get_metadata("tenant"), Some(&tenant.into()));
        }
    }

    #[test]
    fn hooks_see_that_one_is_missing() {
        let query = ReadTenantPost::query().after_transaction(|_, result| {
            assert!(result.unwrap_err().has_kind(ErrorKind::TenantRequired));
            Err("custom error".into())
        });
        assert_error(ash::read(query, ()), "custom error");
    }
}
