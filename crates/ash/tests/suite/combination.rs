//! Tests for combination queries.

use ash::expr::calc;
use ash::prelude::*;
use ash::query::{Combination, QueryCalculation};
use ash::seed::seed;
use ash::sort::{SortInputItem, SortOrder};

domain! {
    pub CombinationDomain;
    resources { resource CombinationUser }
}
resource! {
    pub CombinationUser, domain: CombinationDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :email, :string { public? true  sensitive? true }
    }
    actions { defaults [:read] }
}

fn users(users: &[(&str, &str)]) {
    for (name, email) in users {
        seed(CombinationUser, map! { name: *name, email: *email }, ()).unwrap();
    }
}
fn query() -> Query {
    Query::new(CombinationUser::resource())
}
fn read(query: Query) -> Vec<Record> {
    let query = query.for_read("read", (), ());
    let data_layer_query = query.data_layer_query().unwrap();
    ash::data_layer::run_query(data_layer_query, query.resource).map_err(AshError::from).unwrap()
}
fn emails(records: &[Record]) -> Vec<String> {
    records.iter().map(|record| record.value("email").to_string()).collect()
}
fn sorted_emails(query: Query) -> Vec<String> {
    let mut emails = emails(&read(query));
    emails.sort();
    emails
}
fn integer(value: i32) -> QueryCalculation {
    calc(value.into(), Some("integer".into())).unwrap()
}
fn string(expr: Expr) -> QueryCalculation {
    calc(expr, Some("string".into())).unwrap()
}
fn named(name: &str) -> Expr {
    expr!(name == ^name)
}
fn by(expr: Expr, order: SortOrder) -> SortInputItem {
    (calc(expr, None).unwrap(), order).into()
}
fn ranks(records: &[Record]) -> Vec<i128> {
    let rank = |record: &Record| record.calculations.get_atom("rank").and_then(Value::as_int);
    records.iter().filter_map(rank).collect()
}

#[test]
fn several_queries_become_one_result() {
    users(&[
        ("fred", "a@bar.com"),
        ("fred", "b@bar.com"),
        ("fred", "c@bar.com"),
        ("fred", "d@baz.com"),
    ]);
    let part = |part: Combination, order| {
        part.filter(expr!(contains(email, "bar.com"))).limit(1).sort([("email", order)])
    };
    let query = query().filter(named("fred")).combination_of(vec![
        part(Combination::base(), SortOrder::Desc),
        part(Combination::union_all(), SortOrder::Asc),
    ]);
    assert_eq!(emails(&read(query)), ["c@bar.com", "a@bar.com"]);
}

#[test]
fn parts_that_select_less_are_still_told_apart() {
    users(&[("fred", "a@bar.com"), ("fred", "b@bar.com")]);
    let query = query().combination_of(vec![
        Combination::base().filter(expr!(email == "a@bar.com")).select(&["name"]),
        Combination::union().filter(expr!(email == "b@bar.com")).select(&["name"]),
    ]);
    assert_eq!(read(query).len(), 2);
}

#[test]
fn intersect_and_except() {
    users(&[
        ("fred", "a@bar.com"),
        ("fred", "b@baz.com"),
        ("john", "j@bar.com"),
        ("alice", "x@qux.com"),
    ]);
    let bar = || expr!(contains(email, "bar.com"));
    let with = |parts| sorted_emails(query().combination_of(parts));
    assert_eq!(
        with(vec![
            Combination::base().filter(named("fred")),
            Combination::intersect().filter(bar()),
        ]),
        ["a@bar.com"]
    );
    assert_eq!(
        with(vec![Combination::base().filter(named("fred")), Combination::except().filter(bar()),]),
        ["b@baz.com"]
    );
    // Later parts apply to what the ones before them left.
    assert_eq!(
        with(vec![
            Combination::base(),
            Combination::except().filter(named("fred")),
            Combination::union().filter(bar()),
        ]),
        ["a@bar.com", "j@bar.com", "x@qux.com"]
    );
    assert_eq!(
        with(vec![
            Combination::base(),
            Combination::intersect().filter(named("fred")),
            Combination::union().filter(bar()),
        ]),
        ["a@bar.com", "b@baz.com", "j@bar.com"]
    );
}

#[test]
fn offsets_and_many_parts() {
    users(&[("fred", "a@bar.com"), ("fred", "b@bar.com"), ("john", "c@bar.com")]);
    let base = Combination::base().offset(1).limit(2).sort("email");
    let result = read(query().combination_of(vec![base]));
    assert_eq!(emails(&result), ["b@bar.com", "c@bar.com"]);
    let parts = vec![
        Combination::base().filter(expr!(email == "a@bar.com")),
        Combination::union_all().filter(expr!(email == "b@bar.com")),
        Combination::union_all().filter(named("john")),
    ];
    assert_eq!(read(query().combination_of(parts)).len(), 3);
}

mod calculations {
    use super::*;

    fn ranked() -> Vec<Combination> {
        vec![
            Combination::base().filter(named("fred")).calculate("rank", integer(1)),
            Combination::union().filter(named("alice")).calculate("rank", integer(2)),
        ]
    }

    #[test]
    fn are_on_the_records() {
        users(&[("fred", "a@bar.com")]);
        let records = read(query().combination_of(ranked()));
        assert_eq!(ranks(&records), [1]);

        // One with the name of a field replaces the field.
        let part = Combination::base().calculate("name", string(expr!("from-combination")));
        let records = read(query().combination_of(vec![part]));
        assert_eq!(records[0]["name"], "from-combination".into());
        assert!(!records[0].calculations.has_name("name"));
    }

    #[test]
    fn can_be_sorted_on() {
        users(&[("fred", "a@bar.com"), ("alice", "b@bar.com")]);
        let query = query()
            .combination_of(ranked())
            .sort([by(expr!(^combinations(:rank)), SortOrder::Desc)]);
        assert_eq!(query.errors, []);
        assert_eq!(ranks(&read(query)), [2, 1]);
    }

    #[test]
    fn can_be_filtered_on_in_any_order() {
        users(&[("fred", "a@bar.com"), ("alice", "b@bar.com")]);
        let read_ranks = |query: Query| {
            assert_eq!(query.errors, []);
            let mut ranks = ranks(&read(query));
            ranks.sort();
            ranks
        };
        let positive = || expr!(^combinations(:rank) > 0);
        assert_eq!(read_ranks(query().combination_of(ranked()).filter(positive())), [1, 2]);
        assert_eq!(read_ranks(query().filter(positive()).combination_of(ranked())), [1, 2]);
        let second = query().combination_of(ranked()).filter(expr!(^combinations(:rank) == 2));
        assert_eq!(read_ranks(second), [2]);
    }

    #[test]
    fn tell_the_same_record_apart() {
        users(&[("fred", "a@bar.com")]);
        for other in [Combination::union, Combination::union_all] {
            let part = |part: Combination, rank| {
                part.filter(named("fred")).calculate("rank", integer(rank))
            };
            let query = query()
                .combination_of(vec![
                    part(Combination::base(), 1),
                    part(other(), 2),
                    part(other(), 3),
                ])
                .sort([by(expr!(^combinations(:rank)), SortOrder::Desc)]);
            assert_eq!(ranks(&read(query)), [3, 2, 1]);
        }
    }

    #[test]
    fn can_be_distinct() {
        users(&[("fred", "a@bar.com"), ("alice", "b@bar.com"), ("john", "c@baz.com")]);
        let part = |part: Combination, domain: &str| {
            part.filter(expr!(contains(email, ^domain)))
                .select(&["id"])
                .calculate("domain", string(expr!(^domain)))
        };
        let query = query()
            .combination_of(vec![
                part(Combination::base(), "bar.com"),
                part(Combination::union_all(), "baz.com"),
            ])
            .distinct([by(expr!(^combinations(:domain)), SortOrder::Asc)]);
        let mut domains: Vec<Value> = read(query)
            .iter()
            .filter_map(|record| record.calculations.get_atom("domain").cloned())
            .collect();
        domains.sort();
        assert_eq!(domains, ["bar.com", "baz.com"].map(Value::from));
    }

    #[test]
    fn can_be_used_in_other_calculations() {
        users(&[("fred", "a@bar.com"), ("john", "b@baz.com")]);
        let part = |part: Combination, name: &str, domain: &str| {
            part.filter(named(name))
                .calculate("domain", string(expr!(^domain)))
                .calculate("full_name", string(expr!(name <> "@" <> ^domain)))
        };
        let query = query()
            .combination_of(vec![
                part(Combination::base(), "fred", "bar"),
                part(Combination::union_all(), "john", "baz"),
            ])
            .calculate("display_name", "string", expr!(^combinations(:full_name)), ())
            .sort("name");
        let records = ash::read(query, ()).unwrap();
        let names: Vec<Value> = records
            .iter()
            .map(|record| record.calculations.get(&"display_name".into()).cloned().unwrap())
            .collect();
        assert_eq!(names, ["fred@bar", "john@baz"].map(Value::from));
    }

    #[test]
    fn decide_which_duplicate_is_kept() {
        users(&[("fred", "a@bar.com"), ("fred", "b@bar.com"), ("fred", "c@bar.com")]);
        let part = |part: Combination, rank, order| {
            part.filter(expr!(contains(email, "bar.com")))
                .limit(1)
                .calculate("rank", integer(rank))
                .calculate("same", integer(1))
                .sort([("email", order)])
        };
        let query = query()
            .combination_of(vec![
                part(Combination::base(), 1, SortOrder::Desc),
                part(Combination::union_all(), 2, SortOrder::Asc),
            ])
            .distinct_sort([by(expr!(^combinations(:same)), SortOrder::Asc)])
            .sort([by(expr!(^combinations(:rank)), SortOrder::Desc)])
            .distinct([by(expr!(^combinations(:same)), SortOrder::Asc)])
            .calculate(atom!("rank"), "integer", expr!(^combinations(:rank)), ());
        let records = ash::read(query, ()).unwrap();
        assert_eq!(emails(&records), ["c@bar.com"]);
        assert_eq!(ranks(&records), [1]);
    }
}
