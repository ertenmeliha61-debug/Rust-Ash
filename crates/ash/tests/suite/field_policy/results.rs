//! Forbidden fields in the results of actions.

use super::*;
use NotLoadedType::{Aggregate, Attribute};
use ash::authorizer::Authorizer;
use ash::resource::BulkStrategy;

#[test]
fn just_created_records() {
    let create = |action: &str| {
        let changeset =
            Changeset::for_create(User, action, map! {}, ()).load("see_if_just_created");
        ash::create(changeset, ()).unwrap().value("see_if_just_created")
    };
    assert_eq!(create("special_create"), Value::from("was just created with special create"));
    assert_hidden(&create("create"), "see_if_just_created", Attribute);
}

#[test]
fn introspection() {
    let user = User::resource();
    let bypasses: Vec<bool> = info::field_policies(user).iter().map(|p| p.bypass).collect();
    assert_eq!(bypasses, [true, false, false, false, false, false, false, false]);
    assert_eq!(info::private_fields_policy(user), PrivateFields::Show);
    let count = |field: &str| info::field_policies_for_field(user, field.into()).map(|p| p.len());
    assert_eq!(count("ticket_count"), Some(4));
    assert_eq!((count("top_secret"), count("id"), count("tickets")), (None, None, None));
    let protected: Vec<Atom> = PolicyAuthorizer.protected_fields(user);
    assert!(protected.contains(&"role".into()) && !protected.contains(&"id".into()));
    // Some can see it, others can not.
    assert!(!protected.contains(&"manager_id".into()));
}

#[test]
fn reads() {
    let People { representative, user, admin, ticket, other_ticket, .. } = People::new();
    let role_as = |actor: &Record| read_record(&representative, actor).value("role");
    assert_eq!(role_as(&representative), Value::atom("representative"));
    assert_eq!(role_as(&admin), Value::atom("representative"));
    assert_hidden(&role_as(&user), "role", Attribute);

    let ticket =
        ash::update_input(&ticket, map! { internal_status: "new" }, opts! { authorize: false })
            .unwrap();
    assert_hidden(&read_record(&ticket, &user)["internal_status"], "internal_status", Attribute);
    assert_eq!(read_record(&ticket, &admin)["internal_status"], "new".into());

    // Checks on related data
    assert!(read_record(&ticket, &user)["status"].is_nil());
    assert_hidden(&read_record(&other_ticket, &user)["status"], "status", Attribute);
    // Checks on the record itself
    assert_eq!(read_record(&user, &user)["points"], Value::from(3));
    assert_hidden(&read_record(&representative, &user)["points"], "points", Attribute);
}

#[test]
fn loads() {
    let People { representative, user, .. } = People::new();
    let query =
        Query::from(User).filter(expr!(id == ^representative.value("id"))).load("ticket_count");
    let record = read(query, &representative).remove(0);
    assert_hidden(&record["ticket_count"], "ticket_count", Aggregate);

    let record = read(Query::from(User).select(&[]).limit(1), &user).remove(0);
    let loaded = ash::load(record, "role", opts! { authorize: true }).unwrap();
    assert_hidden(&loaded["role"], "role", Attribute);
}

#[test]
fn writes() {
    let People { representative, user, .. } = People::new();
    let input = map! {
        representative_id: representative.value("id"),
        reporter_id: user.value("id"),
        internal_status: "new",
    };
    let created = ash::create_input(Ticket, input.clone(), opts! { actor: &user }).unwrap();
    assert_hidden(&created["internal_status"], "internal_status", Attribute);

    let ticket = seed(Ticket, input);
    let updated = ash::update_input(&ticket, map! { name: "x" }, opts! { actor: &user }).unwrap();
    assert_hidden(&updated["internal_status"], "internal_status", Attribute);
    let opts = opts! { actor: &user, return_destroyed: true };
    let destroyed = ash::destroy(&ticket, opts).unwrap().unwrap();
    assert_hidden(&destroyed["internal_status"], "internal_status", Attribute);
}

#[test]
fn loading_relationships_does_not_need_visible_attributes() {
    let People { user, post, .. } = People::new();
    let record = read(Query::from(Post).load("reporter"), &user).remove(0);
    assert_hidden(&record["reporter_id"], "reporter_id", Attribute);
    assert_eq!(record.related("reporter").unwrap()["id"], user["id"]);
    let loaded = ash::load(post, "reporter", opts! { actor: &user }).unwrap();
    assert_eq!(loaded.related("reporter").unwrap()["id"], user["id"]);
}

#[test]
fn fields_that_are_visible_through_a_relationship() {
    let People { representative, user, .. } = People::new();
    // Filters of the application can use it for everybody.
    let query = || {
        let query = Query::from(Ticket).filter(expr!(reporter.ticket_count > 0));
        query.load(("reporter", ["ticket_count"]))
    };
    for ticket in read(query(), &representative) {
        assert_eq!(ticket.related("reporter").unwrap()["ticket_count"], Value::from(1));
    }
    let tickets = read(query(), &user);
    assert_eq!(tickets.len(), 2);
    let count = &tickets[0].related("reporter").unwrap()["ticket_count"];
    assert_hidden(count, "ticket_count", Aggregate);

    let query = Query::from(Ticket)
        .filter(expr!(reporter_id == ^user.value("id")))
        .load(("reporter", ["tickets"]));
    let ticket = read(query, &user).remove(0);
    assert_hidden(&ticket["internal_status"], "internal_status", Attribute);
    let nested = ticket.related("reporter").unwrap().related_list("tickets").remove(0);
    assert!(nested["internal_status"].is_nil());
}

#[test]
fn private_fields() {
    let People { user, admin, ticket, post, .. } = People::new();
    let select = |record: &Record, field: &str, actor: &Record| {
        let query =
            Query::from(record.resource).filter(expr!(id == ^record.value("id"))).select(&[field]);
        read(query, actor).remove(0).value(field)
    };
    assert_hidden(&select(&ticket, "top_secret", &user), "top_secret", Attribute);
    assert!(select(&user, "top_secret", &user).is_nil());
    assert!(select(&post, "internal_status", &user).is_nil());
    assert_hidden(&select(&post, "internal_status", &admin), "internal_status", Attribute);
}

#[test]
fn embedded_resources() {
    let People { user, admin, post, .. } = People::new();
    assert_hidden(&read_record(&post, &user)["admin_notes"], "admin_notes", Attribute);
    assert_eq!(read_record(&post, &admin)["admin_notes"], list![]);
}

/// Not selected by default, but the data layer can return it anyway.
mod lazy_secrets {
    use super::*;

    domain! { pub SecretDomain; resources { resource Secret  resource Shop  resource Pruned } }

    resource! {
        pub Secret, domain: SecretDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            defaults [:read, :destroy, create: [:name, :secret, :lazy_secret], update: [:name]]
            update :atomic { change atomic_update(:name, expr(name <> "!")) }
        }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :secret, :string
            attribute :lazy_secret, :string, select_by_default?: false
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            private_fields :include
            field_policy [:secret, :lazy_secret] {
                authorize_if actor_attribute_equals(:role, :admin)
            }
            field_policy :name { authorize_if always() }
        }
    }

    fn input() -> Map {
        map! { name: "name", secret: "secret", lazy_secret: "lazy secret" }
    }
    fn as_role(role: &str) -> Opts {
        opts! { actor: map! { role: Atom::new(role) }, return_records: true }
    }
    #[track_caller]
    fn assert_all_hidden(record: &Record) {
        for field in ["secret", "lazy_secret"] {
            let value = &record[field];
            assert!(value.is_forbidden_field() || value.is_not_loaded(), "{field}: {value:?}");
        }
    }

    #[test]
    fn bulk_and_atomic_actions() {
        for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
            seed(Secret, input());
            let target = || Query::from(Secret);
            let opts = as_role("user").strategy(&[strategy]);
            let updated = ash::bulk_update(target(), "update", map! { name: "b" }, opts.clone());
            assert_all_hidden(&updated.records.unwrap()[0]);
            let destroyed = ash::bulk_destroy(target(), "destroy", map! {}, opts);
            assert_all_hidden(&destroyed.records.unwrap()[0]);
        }
        let record = seed(Secret, input());
        let updated =
            ash::update_input(&record, map! {}, as_role("user").action("atomic")).unwrap();
        assert_all_hidden(&updated);

        let created = ash::bulk_create([input()], Secret, "create", as_role("user"));
        assert_all_hidden(&created.records.unwrap()[0]);
        let created =
            ash::bulk_create([input()], Secret, "create", as_role("user").select(&["name"]));
        assert_all_hidden(&created.records.unwrap()[0]);

        let query = Query::from(Secret).filter(expr!(id == ^record.value("id")));
        let updated = ash::bulk_update(query, "update", map! { name: "b" }, as_role("admin"));
        let updated = &updated.records.unwrap()[0];
        assert_eq!(updated["secret"], Value::from("secret"));
        assert!(!updated["lazy_secret"].is_forbidden_field());
    }

    resource! {
        pub ShopSettings, embedded: true;
        attributes { attribute :theme, :string, public?: true }
    }
    resource! {
        pub Shop, domain: SecretDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :settings, ShopSettings, public?: true
        }
        actions { defaults [:read, :destroy, create: [:name, :settings], update: [:name]] }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :settings { authorize_if actor_present() }
            field_policy :* { authorize_if always() }
        }
    }

    #[test]
    fn actions_on_records_with_forbidden_fields() {
        let shop = seed(Shop, map! { name: "shop", settings: map! { theme: "dark" } });
        let authorized = || opts! { authorize: true };
        let shop = ash::get(Shop, shop.value("id"), authorized()).unwrap();
        let hidden = |record: &Record| assert_hidden(&record["settings"], "settings", Attribute);
        hidden(&shop);
        hidden(&ash::update_input(&shop, map! {}, authorized()).unwrap());
        let opts = authorized().strategy(&[BulkStrategy::Stream]).return_records(true);
        let result = ash::bulk_update(vec![shop.clone()], "update", map! {}, opts);
        hidden(&result.records.unwrap()[0]);
        hidden(&ash::load(shop.clone(), "name", authorized().reuse_values(true)).unwrap());
        hidden(&ash::destroy(&shop, authorized().return_destroyed(true)).unwrap().unwrap());
    }

    resource! {
        pub Pruned, domain: SecretDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { defaults [:read, :create] }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :* { authorize_if always() }
            field_policy [:calc, :needed_by_calc] { forbid_if always() }
        }
        calculations {
            calculate :needed_by_calc, :string, |records, _context| {
                Ok(records.iter().map(|record| record.value("id")).collect::<Vec<Value>>())
            } {
                public? true
            }
            calculate :calc, :string, |_records, _context| {
                panic!("nobody can see this")
            } {
                public? true
                load :needed_by_calc
            }
        }
    }

    #[test]
    fn calculations_that_nobody_can_see_do_not_run() {
        seed(Pruned, map! {});
        let query = Query::from(Pruned).load(["calc", "needed_by_calc"]);
        let record = ash::read(query, opts! { authorize: true }).unwrap().into_iter().next();
        for calculation in ["calc", "needed_by_calc"] {
            let value = &record.as_ref().unwrap()[calculation];
            assert_hidden(value, calculation, NotLoadedType::Calculation);
        }
    }
}

#[test]
fn records_that_did_not_come_from_a_read() {
    let People { user, admin, ticket, other_ticket, .. } = People::new();
    let apply = |actor: &Record, opts: Opts| {
        let records = vec![ticket.clone(), other_ticket.clone()];
        let opts = opts.actor(actor);
        ash::authorizer::apply_field_level_auth(Ticket::resource(), records, &opts).unwrap()
    };
    let records = apply(&user, Opts::new());
    assert!(records[0]["status"].is_nil());
    assert_hidden(&records[1]["status"], "status", Attribute);
    for record in &records {
        assert_hidden(&record["internal_status"], "internal_status", Attribute);
        assert_eq!(record["id"].as_str().map(str::len), Some(36));
        assert_eq!(record.calculations.len(), 0);
    }
    let records = apply(&user, Opts { for_fields: Some(vec!["name".into()]), ..Opts::new() });
    assert!(records[1]["status"].is_nil());
    assert!(apply(&admin, Opts::new())[1]["internal_status"].is_nil());
}

mod several_policies {
    use super::*;

    domain! { pub SeveralDomain; resources { resource Several } }
    resource! {
        pub Several, domain: SeveralDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        multitenancy { strategy :attribute  attribute :tenant  global? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :other_name, :string, public?: true
            attribute :third_name, :string, public?: true
            attribute :tenant, :string, public?: true
        }
        field_policies {
            field_policy :name, [actor_attribute_equals(:admin, true)] { authorize_if always() }
            field_policy :name, expr(name == ^actor(:name)) { authorize_if always() }
            field_policy :other_name, [actor_attribute_equals(:admin, true)] { forbid_if always() }
            field_policy :other_name, expr(name == ^actor(:name)) { forbid_if always() }
            field_policy :third_name, [actor_attribute_equals(:admin, true)] {
                authorize_if always()
            }
            field_policy :third_name, expr(name == ^actor(:name)) { forbid_if always() }
            field_policy :tenant, expr(tenant == ^tenant()) { authorize_if always() }
        }
        policies { policy always() { forbid_if never()  authorize_if always() } }
        actions {
            default_accept :*
            defaults [:read, create: :*]
        }
    }

    #[test]
    fn with_different_conditions() {
        for name in ["foo", "baz"] {
            let input = map! { name: name, other_name: name, third_name: name };
            ash::create_input(Several, input, opts! { tenant: "a" }).unwrap();
        }
        let opts = opts! { actor: map! { name: "baz", admin: true }, tenant: "a" };
        let records = ash::read(Query::from(Several).sort("name"), opts).unwrap();
        let [baz, foo] = &records.into_iter().collect::<Vec<_>>()[..] else { panic!() };
        assert_eq!((&baz["name"], &foo["name"]), (&"baz".into(), &"foo".into()));
        assert_eq!((&baz["tenant"], &foo["third_name"]), (&"a".into(), &"foo".into()));
        assert_hidden(&baz["other_name"], "other_name", Attribute);
        assert_hidden(&foo["other_name"], "other_name", Attribute);
        assert_hidden(&baz["third_name"], "third_name", Attribute);
    }
}
