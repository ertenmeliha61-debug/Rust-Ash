//! Types that overload operators, and custom expressions. They are part of the configuration, which
//! is global, so these tests are on their own, and run one after the other.

use ash::config::{self, Config, LengthCount};
use ash::expr::function::Evaluated;
use ash::expr::{CustomExpression, Operator, OperatorExpr};
use ash::prelude::*;
use ash::types::resolver::find_overload;
use ash::types::{StorageType, TypeResult};
use parking_lot::{Mutex, MutexGuard};

/// The configuration for one test.
struct Configured(#[allow(dead_code)] MutexGuard<'static, ()>);
fn configure(f: impl FnOnce(&mut Config)) -> Configured {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock();
    config::set(Config::default());
    config::update(f);
    Configured(guard)
}

/// Numbers for which more is less.
struct Inverted;
/// Numbers with an overload that nothing implements.
struct Declared;
/// Lists of numbers, for which `in` is a function of the data layer.
struct IntList;

macro_rules! simple_type {
    ($type_:ident, $storage:expr, $matches:expr, { $($rest:tt)* }) => {
        impl Type for $type_ {
            fn name(&self) -> Atom {
                Atom::new(concat!("KnownTypes.", stringify!($type_)))
            }
            fn storage_type(&self, _: &Keyword) -> StorageType {
                $storage
            }
            fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
                match value.is_nil() || self.matches_type(&value, constraints) {
                    true => Ok(value),
                    false => Err("is invalid".into()),
                }
            }
            fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
                self.cast_input(value, constraints)
            }
            fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
                Ok(value)
            }
            fn matches_type(&self, value: &Value, _: &Keyword) -> bool {
                let matches: fn(&Value) -> bool = $matches;
                matches(value)
            }
            $($rest)*
        }
    };
}
simple_type!(Inverted, StorageType::Integer, |value| value.as_int().is_some(), {
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        let this = TypeRef::new(&Inverted);
        vec![(Operator::GreaterThan, [this.clone(), this.clone()], this)]
    }
    fn evaluate_operator(&self, _: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
        Ok((left.as_int() < right.as_int()).into())
    }
});
simple_type!(Declared, StorageType::Integer, |value| value.as_int().is_some(), {
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        let this = TypeRef::new(&Declared);
        vec![(Operator::GreaterThan, [this.clone(), this], "boolean".into())]
    }
});
simple_type!(
    IntList,
    StorageType::Array(Box::new(StorageType::Integer)),
    |value| value.as_list().is_some_and(|items| items.iter().all(|item| item.as_int().is_some())),
    {
        fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
            let this = TypeRef::new(&IntList);
            vec![(Operator::In, ["integer".into(), this.clone()], this)]
        }
        fn evaluate_operator(&self, _: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
            Ok(right.as_list().is_some_and(|items| items.contains(left)).into())
        }
        fn operator_expression(&self, operator: &OperatorExpr) -> Option<Expr> {
            let (left, right) = (&operator.left, &operator.right);
            (operator.op == Operator::In)
                .then(|| Expr::call("known_types_in", vec![left.clone(), right.clone()]))
        }
    }
);

/// `known_types_in(value, list)`
struct CustomIn;
impl CustomExpression for CustomIn {
    fn name(&self) -> Atom {
        atom!("known_types_in")
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        vec![vec![("integer".into(), kw! {}), ("term".into(), kw! {})]]
    }
    fn expression(&self, data_layer: Atom, arguments: &[Expr]) -> Option<Expr> {
        fn is_in(args: &[Value]) -> bool {
            args[1].as_list().is_some_and(|items| items.contains(&args[0]))
        }
        let [value, list] = arguments else { return None };
        ["Ash.DataLayer.Ets", "Ash.DataLayer.Simple"]
            .contains(&data_layer.as_str())
            .then(|| expr!(fragment(is_in, ^value, ^list)))
    }
}
/// `similarity(text, text)`: how many characters are the same, from 0 to 1.
struct Similarity;
fn similarity(left: &str, right: &str) -> f64 {
    let same = left.chars().zip(right.chars()).filter(|(a, b)| a == b).count();
    same as f64 / left.chars().count().max(right.chars().count()).max(1) as f64
}
impl CustomExpression for Similarity {
    fn name(&self) -> Atom {
        atom!("similarity")
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        vec![vec![("string".into(), kw! {}), ("string".into(), kw! {})]]
    }
    fn expression(&self, _: Atom, arguments: &[Expr]) -> Option<Expr> {
        fn compare(args: &[Value]) -> Option<f64> {
            Some(similarity(args[0].as_str()?, args[1].as_str()?))
        }
        let [left, right] = arguments else { return None };
        Some(expr!(fragment(compare, ^left, ^right)))
    }
}

domain! { pub Known; resources { allow_unregistered? true } }
resource! {
    pub Author, domain: Known, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string }
    actions { defaults [:read] }
}
resource! {
    pub Item, domain: Known, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false
        attribute :score, :integer, allow_nil?: false, default: 0
    }
    relationships { belongs_to :author, Author }
    actions {
        defaults [:read, create: [:name, :score]]
        read :matches_query_with_calc {
            argument :query, :string, allow_nil?: false
            filter expr(matches_query?(query: ^arg(:query)))
        }
        read :matches_query_with_explicit_filter {
            argument :query, :string, allow_nil?: false
            filter expr(similarity(name, ^arg(:query)) >= 0.6)
        }
    }
    calculations {
        calculate :matches_query?, :boolean, expr(similarity(name, ^arg(:query)) >= 0.6) {
            argument :query, :string, allow_nil?: false
        }
        calculate :author_name, :string, expr(author.name)
    }
}
fn create(name: &str, score: i64) {
    ash::create_input(Item, map! { name: name, score: score }, ()).unwrap();
}
fn names(query: Query) -> Vec<String> {
    let records = ash::read(query.sort("name"), ()).unwrap();
    records.iter().map(|record| record["name"].to_string()).collect()
}
fn items() -> Query {
    Query::new(Item::resource())
}

fn greater(left: i64, right: i64) -> Evaluated {
    Operator::GreaterThan.evaluate(&left.into(), &right.into()).unwrap()
}

#[test]
fn types_evaluate_operators() {
    let configured = configure(|config| config.known_types = vec![TypeRef::new(&Inverted)]);
    assert_eq!(greater(1, 2), true.into());
    assert_eq!(greater(2, 1), false.into());
    // Changes of the configuration are seen
    config::update(|config| config.known_types.clear());
    assert_eq!(greater(1, 2), false.into());
    config::update(|config| config.known_types = vec![TypeRef::new(&Inverted); 2]);
    assert_eq!(greater(1, 2), true.into());
    drop(configured);
}
#[test]
fn operators_evaluate_what_types_do_not() {
    let _configured = configure(|config| config.known_types = vec![TypeRef::new(&Declared)]);
    let operator = OperatorExpr { op: Operator::GreaterThan, left: 1.into(), right: 2.into() };
    let overload = find_overload(&operator).expect("the type overloads the operator");
    assert_eq!(overload.name(), "KnownTypes.Declared");
    assert_eq!(greater(1, 2), false.into());
    assert_eq!(greater(2, 1), true.into());
}
#[test]
fn types_replace_operators_by_expressions() {
    let _configured = configure(|config| {
        config.known_types = vec![TypeRef::new(&IntList)];
        config.custom_expressions = vec![&CustomIn];
    });
    for (name, score) in [("a", 25), ("b", 5), ("c", 50)] {
        create(name, score);
    }
    let range: Vec<i64> = (20..=30).collect();
    let query = items().filter(expr!(score in ^&range));
    let filter = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
    assert!(matches!(filter, Some(Expr::Custom(_))), "{filter:?}");
    assert_eq!(names(query), ["a"]);

    config::update(|config| config.known_types.clear());
    assert_eq!(names(items().filter(expr!(score in ^range))), ["a"]);
    assert_eq!(names(items().filter(expr!(score in [5, 50]))), ["b", "c"]);
}
#[test]
fn custom_expressions() {
    let _configured = configure(|config| config.custom_expressions = vec![&Similarity]);
    let evaluated = ash::eval(&expr!(similarity("foo", "fop")), &Default::default()).unwrap();
    assert_eq!(evaluated, similarity("foo", "fop").into());
    create("foo", 0);
    create("bar", 0);
    for action in ["matches_query_with_calc", "matches_query_with_explicit_filter"] {
        assert_eq!(names(items().for_read(action, map! { query: "fop" }, ())), ["foo"], "{action}");
    }

    let paths = |filter: Expr| {
        let filter = Filter::parse(Item::resource(), filter).unwrap();
        ash::filter::relationship_paths(filter.expression.as_ref().unwrap(), false)
    };
    let author = vec![atom!("author")];
    assert_eq!(paths(expr!(similarity(author.name, "zach") >= 0.9)), std::slice::from_ref(&author));
    assert!(paths(expr!(similarity(author_name, "zach") >= 0.9)).contains(&author));
}
#[test]
fn length_of_strings() {
    let combining = format!("a{}", "\u{301}".repeat(10));
    let length = || ash::eval(&expr!(string_length(^&combining)), &Default::default()).unwrap();
    for (count, expected) in
        [(LengthCount::Graphemes, 1), (LengthCount::Codepoints, 11), (LengthCount::Bytes, 21)]
    {
        let _configured = configure(|config| config.default_string_length_count = count);
        assert_eq!(length(), expected.into(), "{count:?}");
    }
}

/// The local time in a time zone, as in the guide about expressions.
mod time_zones {
    use super::*;
    use ash::UtcDateTime;
    use jiff::civil::DateTime;
    use jiff::tz::TimeZone;
    use jiff::{SignedDuration, Timestamp};

    /// `at_zone(datetime, time_zone)`
    struct AtZone;
    fn at_zone(args: &[Value]) -> Option<DateTime> {
        let zone = TimeZone::get(args[1].as_str()?).ok()?;
        match &args[0] {
            Value::DateTime(datetime) => {
                Some(zone.to_datetime(Timestamp::try_from(*datetime).ok()?))
            }
            _ => None,
        }
    }
    impl CustomExpression for AtZone {
        fn name(&self) -> Atom {
            atom!("at_zone")
        }
        fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
            let datetime = ("datetime".into(), kw! { precision: atom!("microsecond") });
            vec![vec![datetime, ("string".into(), kw! {})]]
        }
        fn expression(&self, _: Atom, arguments: &[Expr]) -> Option<Expr> {
            let [datetime, zone] = arguments else { return None };
            Some(expr!(fragment(at_zone, ^datetime, ^zone)))
        }
    }

    resource! {
        pub Venue, domain: Known, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read] }
        attributes { uuid_primary_key :id  attribute :time_zone, :string }
        calculations {
            calculate :local_now, :naive_datetime, expr(at_zone(now(), time_zone))
            calculate :local_today, :date, expr(type(at_zone(now(), time_zone), :date))
        }
    }
    resource! {
        pub Event, domain: Known, data_layer: Ets;
        ets { private? true }
        actions {
            defaults [:read]
            read :today {
                // By the calendar of the venue
                filter expr(
                    type(at_zone(starts_at, venue.time_zone), :date) ==
                        type(at_zone(now(), venue.time_zone), :date)
                )
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :name, :string
            attribute :starts_at, :utc_datetime
            attribute :local_deadline, :naive_datetime
        }
        relationships { belongs_to :venue, Venue }
        calculations {
            calculate :local_starts_at, :naive_datetime, expr(at_zone(starts_at, venue.time_zone))
        }
    }

    #[test]
    fn local_times() {
        let _configured = configure(|config| config.custom_expressions = vec![&AtZone]);
        let seed = |resource: Resource, input: Map| ash::seed::seed(resource, input, ()).unwrap();
        let zone = "Pacific/Auckland";
        let venue = seed(Venue::resource(), map! { time_zone: zone });
        let now = UtcDateTime::now();
        let local = |at: UtcDateTime| at_zone(&[at.into(), zone.into()]).unwrap();
        for (name, starts_at) in [("now", now), ("later", now + SignedDuration::from_hours(48))] {
            let input = map! {
                name: name,
                starts_at: starts_at,
                local_deadline: local(starts_at),
                venue_id: venue["id"].clone(),
            };
            seed(Event::resource(), input);
        }

        let loaded = ash::load(venue, ["local_now", "local_today"], ()).unwrap();
        let shown: DateTime = loaded.get_as("local_now").unwrap();
        assert!(shown.duration_since(local(now)).as_mins() < 5);
        assert!(matches!(loaded["local_today"], Value::Date(_)));

        let names = |query: Query| {
            let events = ash::read(query.sort("name"), ()).unwrap();
            events.iter().map(|event| event["name"].to_string()).collect::<Vec<_>>()
        };
        let events = || Query::new(Event::resource());
        if local(now).date() == local(UtcDateTime::now()).date() {
            assert_eq!(names(events().for_read("today", (), ())), ["now"]);
        }
        let after = expr!(local_deadline > at_zone(from_now(1, :day), venue.time_zone));
        assert_eq!(names(events().filter(after)), ["later"]);
        let starts = ash::read(events().load("local_starts_at").sort("starts_at"), ()).unwrap();
        let first: DateTime = starts[0].get_as("local_starts_at").unwrap();
        assert!(first.duration_since(local(now)).as_secs().abs() <= 1);
    }
}
