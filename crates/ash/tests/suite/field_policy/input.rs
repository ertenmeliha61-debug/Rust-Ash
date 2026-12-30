//! Forbidden fields in filters, sorts and aggregates that come from user input.

use super::*;
use ash::filter::FilterInput;
use ash::page::PageOpts;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;

fn filtered(resource: impl Into<Query>, filter: impl Into<FilterInput>, actor: &Record) -> usize {
    read(resource.into().filter_input(filter), actor).len()
}
fn at(relationship: &str, filter: Map) -> Map {
    Map::new().with(relationship, filter)
}

#[test]
fn filters() {
    let People { representative, user, ticket, .. } = People::new();
    let role = || map! { role: atom!("representative") };
    assert_eq!(filtered(User, role(), &user), 0);
    assert_eq!(filtered(User, role(), &representative), 1);
    // Filters of the application can use every field.
    let trusted = Query::from(User).filter(expr!(role == :representative));
    assert_eq!(read(trusted, &user).len(), 1);

    let own = Query::from(User).filter(expr!(id == ^user.value("id")));
    assert_eq!(filtered(own, map! { points: 3 }, &user), 1);
    // The policy looks at the related record.
    let own = Query::from(Ticket).filter(expr!(id == ^ticket.value("id")));
    assert_eq!(filtered(own, at("reporter", map! { points: 3 }), &user), 1);
}

#[test]
fn filters_through_relationships() {
    let People { representative, user, .. } = People::new();
    let count = |count: i64| map! { ticket_count: count };
    let tickets = |filter: Map, actor: &Record| filtered(Ticket, filter, actor);
    assert_eq!(tickets(at("reporter", count(1)), &representative), 2);
    let exists = expr!(exists(reporter, ticket_count == 1));
    assert_eq!(filtered(Ticket, exists, &representative), 2);
    // No policy is about this relationship, or about this role.
    assert_eq!(tickets(at("representative", count(0)), &representative), 0);
    assert_eq!(tickets(at("reporter", count(1)), &user), 0);
    assert_eq!(filtered(User, count(0), &representative), 0);

    let either = |op: &str, first: Map, second: Map| Map::new().with(op, list![first, second]);
    let hidden = || at("representative", count(0));
    let visible = || at("reporter", count(1));
    assert_eq!(tickets(either("or", hidden(), visible()), &representative), 2);
    assert_eq!(tickets(either("and", visible(), hidden()), &representative), 0);
}

#[test]
fn filters_on_the_parent() {
    let People { representative, .. } = People::new();
    let visible = expr!(exists(representative, parent(reporter.ticket_count) == 1));
    assert_eq!(filtered(Ticket, visible, &representative), 2);
    let hidden = expr!(exists(tickets, parent(ticket_count) == 1));
    assert_eq!(filtered(User, hidden, &representative), 0);
}

#[test]
fn filters_through_a_relationship_to_the_same_resource() {
    let People { representative, user, .. } = People::new();
    let managed = seed(User, map! { role: atom!("user"), manager_id: user.value("id") });
    seed(
        Ticket,
        map! { representative_id: representative.value("id"), reporter_id: managed.value("id") },
    );
    let ids = |filter: Map| -> Vec<Value> {
        read(Query::from(User).filter_input(filter), &representative)
            .iter()
            .map(|r| r.value("id"))
            .collect()
    };
    let own = || map! { ticket_count: 1 };
    let manager = || at("manager", own());
    assert_eq!(ids(manager()), [managed.value("id")]);
    assert_eq!(ids(own()), []);
    assert_eq!(ids(map! { or: list![own(), manager()] }), [managed.value("id")]);
    assert_eq!(ids(map! { and: list![manager(), own()] }), []);
}

#[test]
fn sorts() {
    let People { user, .. } = People::new();
    let position = |query: Query| {
        let records = read(query.select(&["points"]), &user);
        records.iter().position(|r| r["id"] == user["id"]).unwrap()
    };
    // Only the own points are visible, the others sort as `nil`.
    assert_eq!(position(Query::from(User).sort_input("points")), 0);
    assert_eq!(position(Query::from(User).sort_input("++points")), 3);
    assert_eq!(position(Query::from(User).sort("++points")), 2);
}

fn project_tickets() -> Record {
    for id in [1, 2] {
        seed(Project, map! { id: id });
    }
    for (id, hours, owner_id, project_id) in
        [(1, 5, 1, 1), (2, 20, 1, 1), (3, 30, 2, 1), (4, 40, 2, 1), (5, 50, 2, 1), (6, 60, 1, 2)]
    {
        let input = map! { id: id, hours: hours, owner_id: owner_id, project_id: project_id };
        seed(ProjectTicket, input);
    }
    ash::get(Project, 1, ()).unwrap()
}

#[test]
fn counts_only_use_visible_fields() {
    let project = project_tickets();
    let actor = |id: i64| map! { id: id };
    let page = || PageOpts::new().limit(10).count(true);
    let long = |hours: i64| {
        Query::from(ProjectTicket)
            .filter_input(map! { hours: map! { greater_than: hours } })
            .page(page())
    };
    let ids = |page: &ash::page::Page| -> Vec<Value> {
        page.results.iter().map(|r| r.value("id")).collect()
    };
    let read_page = |query: Query, id: i64| {
        let query = query.filter_input(map! { project_id: 1 });
        ash::read(query, opts! { actor: actor(id) }).unwrap().into_page().unwrap()
    };
    let load_page = |query: Query, id: i64| {
        let loaded = ash::load(project.clone(), ("tickets", query), opts! { actor: actor(id) });
        let Some(Value::Opaque(page)) = loaded.unwrap().get("tickets").cloned() else { panic!() };
        page.downcast_ref::<ash::page::Page>().unwrap().clone()
    };
    for page in [read_page(long(10), 1), load_page(long(10), 1)] {
        assert_eq!((ids(&page), page.count), (vec![2.into()], Some(1)));
    }
    let count = |hours: i64| {
        let filter = map! { hours: map! { greater_than: hours } };
        let query = Query::from(ProjectTicket).filter_input(filter);
        let options = AggregateOpts { query: Some(Box::new(query)), ..Default::default() };
        let query = Query::from(Project).filter(expr!(id == 1)).aggregate(
            "long",
            AggregateKind::Count,
            &["tickets"],
            options,
        );
        let project = ash::read_one(query, opts! { actor: actor(1) }).unwrap().unwrap();
        project.aggregates.get_name("long").cloned().unwrap()
    };
    assert_eq!((count(10), count(35)), (1.into(), 0.into()));
    let empty = load_page(long(35), 1);
    assert_eq!((ids(&empty), empty.count), (vec![], Some(0)));

    // The hours of the parent are only used when they are visible.
    for (id, hours) in [(1, 30), (2, 60)] {
        seed(HoursBenchmark, map! { id: id, hours: hours });
    }
    let matching = || expr!(exists(HoursBenchmark, hours == parent(hours)));
    let input = || Query::from(ProjectTicket).filter_input(matching()).page(page());
    let trusted = || Query::from(ProjectTicket).filter(matching()).page(page());
    for (query, actor, expected) in
        [(input(), 1, vec![]), (input(), 2, vec![3.into()]), (trusted(), 1, vec![3.into()])]
    {
        for page in [read_page(query.clone(), actor), load_page(query, actor)] {
            assert_eq!((page.count, ids(&page)), (Some(expected.len()), expected.clone()));
        }
    }
}

/// Fields of every kind are `nil` for those who can not see them.
mod kinds_of_fields {
    use super::*;

    domain! { pub KindsDomain; resources { resource Article  resource Comment  resource Score } }
    resource! {
        pub Article, domain: KindsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { defaults [:read, create: [:secret]] }
        attributes {
            uuid_primary_key :id
            attribute :secret, :string, public?: true
        }
        calculations { calculate :secret_calc, :string, expr(secret), public?: true }
        aggregates { count :comment_count, :comments, public?: true }
        relationships { has_many :comments, Comment, public?: true }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy [:secret, :secret_calc, :comment_count] {
                authorize_if actor_attribute_equals(:admin, true)
            }
        }
    }
    resource! {
        pub Comment, domain: KindsDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: [:article_id]] }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :article, Article, public?: true, allow_nil?: false }
    }
    resource! {
        pub Score, domain: KindsDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :points, :integer, public?: true
        }
        calculations {
            calculate :points_calc, :integer, expr(points * 2), public?: true
            calculate :secret_calc, :integer, expr(points * 3), public?: true
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :secret_calc { authorize_if actor_attribute_equals(:admin, true) }
            field_policy :* { authorize_if always() }
        }
        actions { defaults [:read, create: [:points]] }
    }

    #[test]
    fn filters() {
        let article = seed(Article, map! { secret: "shh" });
        seed(Comment, map! { article_id: article.value("id") });
        let count = |filter: Map, admin: bool| {
            let query = Query::from(Article).filter_input(filter);
            ash::read(query, opts! { actor: map! { admin: admin } }).unwrap().len()
        };
        let filters =
            [map! { secret: "shh" }, map! { secret_calc: "shh" }, map! { comment_count: 1 }];
        for filter in filters {
            assert_eq!(count(filter.clone(), true), 1, "{filter:?}");
            assert_eq!(count(filter.clone(), false), 0, "{filter:?}");
        }
        for field in ["secret", "secret_calc"] {
            let is_nil = Map::new().with(field, map! { is_nil: true });
            assert_eq!(count(is_nil, false), 1, "{field}");
        }
    }

    #[test]
    fn sorts() {
        for points in [3, 1, 2] {
            seed(Score, map! { points: points });
        }
        let points = |sort: &str, admin: bool| -> Vec<Value> {
            let query = Query::from(Score).sort_input(sort);
            let records = ash::read(query, opts! { actor: map! { admin: admin } }).unwrap();
            records.iter().map(|r| r.value("points")).collect()
        };
        let ascending: Vec<Value> = vec![1.into(), 2.into(), 3.into()];
        let descending: Vec<Value> = ascending.iter().rev().cloned().collect();
        for (sort, expected) in [("points_calc", &ascending), ("-points_calc", &descending)] {
            let sorted =
                ash::read(Query::from(Score).sort(sort), opts! { actor: map! {} }).unwrap();
            let points: Vec<Value> = sorted.iter().map(|r| r.value("points")).collect();
            assert_eq!(points, *expected);
        }
        assert_eq!(points("points_calc", false), ascending);
        assert_eq!(points("-points_calc", false), descending);
        assert_eq!(points("secret_calc", true), ascending);
        assert_eq!(points("-secret_calc", true), descending);
        // All keys are `nil`, so the direction does not make a difference.
        assert_eq!(points("secret_calc", false), points("-secret_calc", false));
        assert_eq!(points("secret_calc", false).len(), 3);
    }
}

mod keysets {
    use super::*;

    domain! { pub KeysetDomain; resources { resource OwnedDoc } }
    resource! {
        pub OwnedDoc, domain: KeysetDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :owner_id, :string, public?: true
            attribute :secret_score, :integer, public?: true
        }
        actions {
            defaults [create: [:owner_id, :secret_score]]
            read :read { primary? true  pagination keyset?: true, required?: false }
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :secret_score { authorize_if expr(owner_id == ^actor(:id)) }
            field_policy :* { authorize_if always() }
        }
    }

    #[test]
    fn do_not_reveal_values() {
        for (owner, score) in [("me", 10), ("someone_else", 20), ("someone_else", 30)] {
            seed(OwnedDoc, map! { owner_id: owner, secret_score: score });
        }
        let read = |page: PageOpts| {
            let query = Query::from(OwnedDoc).sort_input("secret_score").page(page);
            let page = ash::read(query, opts! { actor: map! { id: "me" } }).unwrap();
            page.into_page().unwrap().results
        };
        let keyset = |record: &Record| record.get_metadata("keyset").unwrap().clone();
        let contents: Vec<String> = read(PageOpts::new().limit(3))
            .iter()
            .map(|record| {
                use base64::Engine;
                let engine = base64::engine::general_purpose::STANDARD;
                let bytes = engine.decode(keyset(record).as_str().unwrap()).unwrap();
                String::from_utf8(bytes).unwrap()
            })
            .collect();
        assert!(contents[0].contains("10"), "{contents:?}");
        for hidden in &contents[1..] {
            assert!(hidden.contains("null") && !hidden.contains("0,"), "{contents:?}");
        }
        let first = read(PageOpts::new().limit(2));
        let second = read(PageOpts::new().limit(2).after(keyset(&first[1]).as_str().unwrap()));
        let mut ids: Vec<Value> =
            first.iter().chain(&second).map(|record| record.value("id")).collect();
        ids.sort();
        ids.dedup();
        assert_eq!((first.len(), second.len(), ids.len()), (2, 1, 3));
    }
}

/// The policies of a related resource see the actor and tenant of the read.
mod related_scope {
    use super::*;

    domain! {
        pub ActorDomain;
        authorization { require_actor? true }
        resources { resource Author  resource Book }
    }
    resource! {
        pub Author, domain: ActorDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :code, :string, public?: true
        }
        actions { defaults [:read, create: [:name, :code]] }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :name { authorize_if actor_present() }
            field_policy :code {
                authorize_if matches("the tenant is org", |_actor, state| {
                    state.query().is_some_and(|query| query.tenant == Some("org".into()))
                })
            }
        }
    }
    resource! {
        pub Book, domain: ActorDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes { uuid_primary_key :id }
        relationships { belongs_to :author, Author, public?: true }
        actions { defaults [:read, create: [:author_id]] }
        policies { policy always() { authorize_if always() } }
    }

    #[test]
    fn filters() {
        let actor = || map! { id: 1 };
        let create = |resource: Resource, input: Map| {
            ash::create_input(resource, input, opts! { actor: actor(), authorize: false }).unwrap()
        };
        for name in ["x", "y"] {
            let author = create(Author::resource(), map! { name: name, code: name });
            create(Book::resource(), map! { author_id: author.value("id") });
        }
        let count = |filter: Map, opts: Opts| {
            let query = Query::from(Book).filter_input(at("author", filter));
            ash::read(query, opts.actor(actor())).unwrap().len()
        };
        assert_eq!(count(map! { name: "x" }, Opts::new()), 1);
        assert_eq!(count(map! { code: "x" }, opts! { tenant: "org" }), 1);
        assert_eq!(count(map! { code: "x" }, opts! { tenant: "other" }), 0);
    }
}

/// With `authorize_fields`, aggregates over a field respect its field policies.
#[test]
fn aggregates() {
    let People { representative, user, admin, .. } = People::new();
    let outsider = seed(User, map! { role: atom!("user") });
    seed(
        Ticket,
        map! {
            representative_id: representative.value("id"),
            reporter_id: user.value("id"),
            status: "SECRET",
        },
    );
    let secret = Value::from("SECRET");
    let aggregate = |resource: Resource, kind: AggregateKind, field: &str, opts: Opts| {
        let aggregates = vec![("agg".into(), kind, AggregateOpts::new().field(field))];
        let values = ash::aggregate(resource, aggregates, opts)?;
        Ok(values.get_atom("agg").cloned().unwrap())
    };
    let fields = || opts! { authorize_fields: true };
    for kind in [AggregateKind::List, AggregateKind::First, AggregateKind::Max, AggregateKind::Min]
    {
        let shows = &|actor: &Record, opts: Opts| {
            let found = aggregate(Ticket::resource(), kind.clone(), "status", opts.actor(actor));
            found.unwrap().wrap_list().contains(&secret)
        };
        assert!(!shows(&outsider, fields()), "{kind:?}");
        assert!(shows(&admin, fields()), "{kind:?}");
        assert!(shows(&outsider, Opts::new()), "{kind:?}");
        assert!(shows(&outsider, fields().authorize(false)), "{kind:?}");
    }
    assert_ne!(ash::max(Ticket, "status", fields().actor(&outsider)).unwrap(), secret);

    let counts = |actor: &Record| -> Result<Value> {
        let opts = fields().actor(actor);
        aggregate(User::resource(), AggregateKind::List, "ticket_count", opts)
    };
    assert_eq!(counts(&outsider).unwrap_err().class(), ErrorClass::Forbidden);
    assert!(!counts(&admin).unwrap().wrap_list().is_empty());
}

/// Aggregates in filters from user input only see visible values.
#[test]
fn inline_aggregates() {
    let People { representative, user, admin, .. } = People::new();
    seed(User, map! { role: atom!("user"), points: 7, manager_id: representative.value("id") });
    let tickets = |input: Expr, actor: &Record| filtered(Ticket, input, actor);
    let count = |input: Expr| (tickets(input.clone(), &user), tickets(input, &representative));
    // Only users can see their own points.
    let (own, others) = count(expr!(max(reporter, field: :points) == 3));
    assert!(own > 0 && others == 0);
    let points = expr!(sum(reporter, expr: points + 1, expr_type: :integer) == 4);
    assert_eq!(count(points), (own, 0));
    assert_eq!(count(expr!(count(reporter, query: [filter: expr(points == 3)]) == 1)), (own, 0));
    assert_eq!(count(expr!(list(User, field: :points) == [3])), (2, 0));
    // The order would tell which value is larger.
    let highest = expr!(first(User, field: :id, query: [sort: [points: :desc_nils_last]]) == ^user.value("id"));
    assert!(tickets(highest.clone(), &user) > 0);
    assert_eq!(tickets(highest, &admin), 0);
    // Aggregates of the application can use every field.
    let trusted = Query::from(Ticket).filter(expr!(max(reporter, field: :points) == 3));
    assert_eq!(read(trusted, &representative).len(), own);
}

mod aggregate_context {
    use super::*;

    domain! { pub BillDomain; resources { resource Bill } }
    resource! {
        pub Bill, domain: BillDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :amount, :integer, public?: true
            attribute :secret, :integer, public?: true
        }
        actions { defaults [:read, create: [:amount, :secret]] }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :amount { authorize_if context_equals([:shared, :details], true) }
            field_policy :secret {
                forbid_if context_equals([:shared, :hide_secret], true)
                authorize_if always()
            }
        }
    }

    #[test]
    fn is_the_one_of_the_caller() {
        seed(Bill, map! { amount: 25, secret: 7 });
        let sum = |field: &str, shared: Map| {
            let opts = opts! {
                context: map! { shared: shared }, authorize: true, authorize_fields: true
            };
            ash::sum(Bill, field, opts)
        };
        assert_eq!(sum("amount", map! { details: true }).unwrap(), Value::from(25));
        let error = sum("secret", map! { hide_secret: true }).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Forbidden);
    }
}
