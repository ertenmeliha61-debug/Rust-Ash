//! `documentation/topics/advanced/combination-queries.md`

use super::*;
use ash::UtcDateTime;
use ash::expr::calc;
use ash::query::{Combination, QueryCalculation};
use ash::sort::{SortInputItem, SortOrder};
use jiff::SignedDuration;

resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        read :best_and_worst_users {
            description r"
                Returns the top 10 active users who are not on a losing streak
                (sorted by score descending) and the bottom 10 active users who are not on a
                winning streak (sorted by score ascending)
            "
            filter expr(active == true)
            prepare |query, _context| query.combination_of(vec![
                // Must always begin with a base combination
                Combination::base()
                    .filter(expr!(not on_a_losing_streak))
                    .sort([("score", SortOrder::Desc)])
                    .limit(2),
                Combination::union()
                    .filter(expr!(not on_a_winning_streak))
                    .sort([("score", SortOrder::Asc)])
                    .limit(2),
            ])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :email, :string
        attribute :role, :string
        attribute :active, :boolean, default: true
        attribute :score, :integer
        attribute :streak, :integer, default: 0
        attribute :last_login, :utc_datetime
    }
    relationships { belongs_to :organization, Organization }
    calculations {
        calculate :on_a_losing_streak, :boolean, expr(streak < 0)
        calculate :on_a_winning_streak, :boolean, expr(streak > 0)
    }
}
resource! {
    pub Organization, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
}

fn users() -> Query {
    Query::new(User::resource())
}
fn text(expr: Expr) -> QueryCalculation {
    calc(expr, Some("string".into())).unwrap()
}
fn number(number: i64) -> QueryCalculation {
    calc(number.into(), Some("integer".into())).unwrap()
}
fn by(expr: Expr, order: SortOrder) -> SortInputItem {
    (calc(expr, None).unwrap(), order).into()
}
fn calculated(records: &[Record], name: &str) -> Vec<Value> {
    records.iter().map(|record| record.calculations.get(&name.into()).cloned().unwrap()).collect()
}

#[test]
fn best_and_worst_users() {
    for (name, active, score, streak) in [
        ("best", true, 10, 1),
        ("losing", true, 9, -1),
        ("good", true, 8, 0),
        ("middle", true, 5, 0),
        ("bad", true, 2, 0),
        ("winning", true, 1, 1),
        ("worst", true, 0, -1),
        ("inactive", false, 4, 0),
    ] {
        create(User, map! { name: name, active: active, score: score, streak: streak });
    }
    let query = users().for_read("best_and_worst_users", (), ());
    assert_eq!(read_sorted(query.clone(), "name"), texts(["bad", "best", "good", "worst"]));
    assert_eq!(ash::count(query, ()).unwrap(), 4);
}

#[test]
fn values_of_combinations() {
    for name in ["bar", "baz"] {
        let organization = create(Organization, map! { name: name });
        let user = format!("user of {name}");
        create(User, map! { name: user, organization_id: organization["id"].clone() });
    }
    let part = |part: Combination, name: &str| {
        part.filter(expr!(organization.name == ^name))
            .calculate("domain", text(expr!(^name)))
            .calculate("full_name", text(expr!(name <> "@" <> ^name)))
    };
    let query = users()
        .combination_of(vec![
            part(Combination::base(), "bar"),
            part(Combination::union_all(), "baz"),
        ])
        .calculate("email_domain", "string", expr!(^combinations(:domain)), ())
        .calculate("display_name", "string", expr!(^combinations(:full_name)), ())
        .sort("name");
    let records = ash::read(query, ()).unwrap();
    assert_eq!(calculated(&records, "email_domain"), texts(["bar", "baz"]));
    let names = ["user of bar@bar", "user of baz@baz"];
    assert_eq!(calculated(&records, "display_name"), texts(names));
}

#[test]
fn sorting_and_distinct() {
    for name in ["fred", "alice", "bert", "john"] {
        create(User, map! { name: name });
    }
    let query = users()
        .combination_of(vec![
            Combination::base().calculate("sort_order", number(3)),
            Combination::union_all()
                .filter(expr!(name == "alice"))
                .calculate("sort_order", number(1)),
            Combination::union_all()
                .filter(expr!(name == "john"))
                .calculate("sort_order", number(2)),
        ])
        .sort([by(expr!(^combinations(:sort_order)), SortOrder::Asc), "name".into()])
        .distinct("name");
    assert_eq!(read(query, "name"), texts(["alice", "john", "bert", "fred"]));
}

#[test]
fn search_across_fields() {
    for (name, email) in [("fred", "x"), ("x", "fred@a"), ("alfred", "alfred@a"), ("x", "x")] {
        create(User, map! { name: name, email: email });
    }
    let term = "fred";
    let query = users()
        .combination_of(vec![
            Combination::base()
                .filter(expr!(contains(name, ^term)))
                .calculate("match_type", text(expr!("name")))
                .sort("name")
                .limit(10),
            Combination::union()
                .filter(expr!(contains(email, ^term)))
                .calculate("match_type", text(expr!("email")))
                .sort("name")
                .limit(10),
        ])
        .sort("email")
        .calculate("matched_in", "string", expr!(^combinations(:match_type)), ());
    let records = ash::read(query, ()).unwrap();
    let mut found: Vec<(Value, Value)> = records
        .iter()
        .zip(calculated(&records, "matched_in"))
        .map(|(record, matched_in)| (record.value("email"), matched_in))
        .collect();
    found.sort();
    let expected =
        [("alfred@a", "email"), ("alfred@a", "name"), ("fred@a", "email"), ("x", "name")];
    assert_eq!(found, expected.map(|(email, field)| (email.into(), field.into())));
}

#[test]
fn intersections() {
    let now = UtcDateTime::now();
    for (name, role, days) in [("a", "admin", 1), ("b", "admin", 60), ("c", "user", 1)] {
        let last_login = now - SignedDuration::from_hours(24 * days);
        create(User, map! { name: name, role: role, last_login: last_login });
    }
    let one_month_ago = now - SignedDuration::from_hours(720);
    let query = users().combination_of(vec![
        Combination::base().filter(expr!(role == "admin")),
        Combination::intersect().filter(expr!(last_login > ^one_month_ago)),
    ]);
    assert_eq!(read(query, "name"), texts(["a"]));
}

#[test]
fn rules() {
    create(User, map! { name: "a" });
    let without_base = users().combination_of(vec![Combination::union()]);
    assert!(ash::read(without_base, ()).is_err());
    let untyped = calc(expr!(name), None).unwrap();
    let query = users()
        .combination_of(vec![Combination::base().calculate("untyped", untyped)])
        .calculate("x", "string", expr!(^combinations(:untyped)), ());
    let error = ash::read(query, ()).unwrap_err();
    assert!(error.to_string().contains("must be added with a type"), "{error}");
}
