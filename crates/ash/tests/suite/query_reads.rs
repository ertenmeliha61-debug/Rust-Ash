//! Tests of queries that run: aggregates with their own read actions, lists in filters, and what
//! queries and records look like in messages.

use ash::expr::RefField;
use ash::expr::calc;
use ash::prelude::*;
use ash::query::{AggregateOpts, Combination};
use ash::resource::AggregateKind;
use ash::sort::{SortInputItem, SortOrder};

domain! {
    pub QueryReads;
    resources { allow_unregistered? true }
}
resource! {
    pub Bio, data_layer: :embedded;
    attributes {
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
    }
    calculations {
        calculate :full_name, :string, expr(first_name <> " " <> last_name), public?: true
    }
}
resource! {
    pub Author, domain: QueryReads, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :bio, Bio, public?: true }
    calculations { calculate :bio_copy, Bio, expr(bio), public?: true }
}
resource! {
    pub User, domain: QueryReads, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :list, {:array, :string}, public?: true
        attribute :name, :string, public?: true
        attribute :email, :string, sensitive?: true, public?: true
    }
    relationships {
        belongs_to :best_friend, User, public?: true, attribute_public?: true
        has_many :comments, NoPrimaryReadComment { read_action :list }
    }
}
resource! {
    pub NoPrimaryReadComment, domain: QueryReads, data_layer: Ets;
    ets { private? true }
    actions { defaults [create: [:user_id]]  read :list }
    attributes { uuid_primary_key :id  attribute :user_id, :uuid }
}

fn create(input: Map) -> Record {
    ash::create_input(User, input, ()).unwrap()
}
fn users() -> Query {
    Query::new(User::resource())
}
fn names(query: Query) -> Vec<String> {
    let records = ash::read(query, ()).unwrap();
    records.iter().map(|record| record["name"].to_string()).collect()
}

mod messages {
    use super::*;

    #[test]
    fn show_nested_loads() {
        let author = || Query::new(Author::resource());
        for query in [
            author().load(("bio", "full_name")),
            author().load(load![bio_copy: { %{}, [full_name] }]),
        ] {
            assert_eq!(query.errors, []);
            let text = format!("{query:?}");
            assert!(text.contains("full_name"), "{text}");
        }
    }
    #[test]
    fn hide_sensitive_values() {
        let query = users().filter(expr!(email <> "-fred" == "a@b.com-fred"));
        let text = format!("{query:?}");
        assert!(!text.contains("fred") && text.contains("**redacted**"), "{text}");
        let user = Record::build(User::resource(), map! { name: "george", email: "fred" });
        let text = format!("{user:?}");
        assert!(text.contains(r#"name: "george""#), "{text}");
        assert!(!text.contains("email") && !text.contains("fred"), "{text}");
    }
}

#[test]
fn lists_as_values() {
    let list = ["a", "b", "c"];
    create(map! { name: "all", list: list });
    create(map! { name: "some", list: ["a", "b"] });
    assert_eq!(names(users().filter(kw! { list: list })), ["all"]);
    assert_eq!(names(users().filter(expr!(list == ^list))), ["all"]);
}

mod aggregates {
    use super::*;

    #[test]
    fn of_lists() {
        let first = create(map! { name: "1", list: () });
        let second = create(map! { name: "2", list: ["a", "b", "c"] });
        for friend in [&first, &second] {
            create(map! { name: "3", best_friend_id: friend["id"].clone() });
        }
        let field = Some(RefField::Name(atom!("list")));
        let opts = AggregateOpts { field, ..Default::default() };
        let query = users().aggregate("lists", AggregateKind::First, &["best_friend"], opts);
        for user in ash::read(query, ()).unwrap() {
            let expected = match user["best_friend_id"] == second["id"] {
                true => list!["a", "b", "c"],
                false => Value::Nil,
            };
            assert_eq!(user.aggregates.get(&"lists".into()), Some(&expected));
        }
    }
    #[test]
    fn of_resources_without_a_primary_read_action() {
        let user = create(map! { name: "1" });
        let comment = map! { user_id: user["id"].clone() };
        ash::create_input(NoPrimaryReadComment, comment, ()).unwrap();
        let read_action = Some(atom!("list"));
        let opts = AggregateOpts { read_action, ..Default::default() };
        let query = users().aggregate("count", AggregateKind::Count, &["comments"], opts);
        let user = ash::read_one(query, ()).unwrap().unwrap();
        assert_eq!(user.aggregates.get(&"count".into()), Some(&1.into()));
    }
}

/// The value of a combination decides which of several equal records is kept.
#[test]
fn distinct_combinations() {
    for name in ["fred", "alice", "john"] {
        create(map! { name: name });
    }
    let order = |order: i64| calc(order.into(), Some("integer".into())).unwrap();
    let part = |name: &str, position| {
        Combination::union_all().filter(expr!(name == ^name)).calculate("order", order(position))
    };
    let by_order: SortInputItem =
        (calc(expr!(^combinations(:order)), None).unwrap(), SortOrder::Asc).into();
    let query = users()
        .combination_of(vec![
            Combination::base().calculate("order", order(3)),
            part("alice", 1),
            part("john", 2),
        ])
        .sort([by_order, "name".into()])
        .distinct("name");
    assert_eq!(names(query), ["alice", "john", "fred"]);
}
