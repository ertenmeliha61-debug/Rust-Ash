//! Comparisons that PostgreSQL would make in another way on its own.

use crate::needs_database;
use crate::support::*;
use ash::prelude::*;
use ash::value::decimal;
use ash_postgres::Postgres;

domain! { pub Values; resources { allow_unregistered? true } }

macro_rules! sample {
    ($name:ident, $data_layer:ident, $($section:tt)*) => {
resource! {
    pub $name, domain: Values, data_layer: $data_layer;
    $($section)*
    attributes {
        uuid_primary_key :id
        attribute :int, :integer, public?: true
        attribute :float, :float, public?: true
        attribute :decimal, :decimal, public?: true
        attribute :text, :string, public?: true
        attribute :ci, :ci_string, public?: true
        attribute :flag, :boolean, public?: true
        attribute :at, :utc_datetime, public?: true
        attribute :at_usec, :utc_datetime_usec, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :owner, :uuid, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}
    };
}
sample!(Sample, Postgres, postgres { table "values_samples" });
sample!(InMemory, Ets, ets { private? true });

#[test]
fn comparisons_mean_the_same_as_in_ash() {
    needs_database!();
    create_table(Sample);
    let at = |text: &str| -> chrono::DateTime<chrono::Utc> { text.parse().unwrap() };
    let owner = "6b2f5a0e-93c3-4a6f-8a52-00000000000a";
    let input = map! {
        int: 5, float: 0.1 + 0.2, decimal: "1.50", text: "Straße", ci: "HeLLo",
        at: at("2024-01-01T00:00:00Z"), at_usec: at("2024-01-01T00:00:00.5Z"), tags: ["a", "b"],
        owner: owner,
    };
    ash::create_input(InMemory, input.clone(), ()).unwrap();
    let sample = ash::create_input(Sample, input, ()).unwrap();
    let matches = |filter: Expr| {
        let found =
            |resource: Resource| ash::exists(Query::new(resource).filter(filter.clone()), ());
        let found = (found(Sample.into()).unwrap(), found(InMemory.into()).unwrap());
        assert_eq!(found.0, found.1, "{filter:?} does not mean the same");
        found.0
    };
    let d = |text: &str| Value::from(decimal::parse(text).unwrap());

    // `flag` is `nil`.
    for unknown in [
        expr!(flag),
        expr!(flag == true),
        expr!(flag != true),
        expr!(flag in [true, false]),
        expr!(flag and true),
        expr!(flag == ^Value::Nil),
        expr!(int != ^Value::Nil),
    ] {
        assert!(!matches(unknown.clone()), "{unknown:?}");
        assert!(!matches(unknown.clone().not()), "not {unknown:?}");
    }
    for (holds, expr) in [
        (false, expr!(flag or int == 6)),
        (true, expr!(int in [5, nil])),
        (false, expr!(int in [6, nil])),
        (true, expr!(is_nil(flag))),
        (true, expr!(is_distinct_from(flag, true))),
        // Numbers of different types.
        (true, expr!(int == 5.0)),
        (true, expr!(int < 5.5)),
        (true, expr!(int == ^d("5.00"))),
        (true, expr!(int / 2 == 2.5)),
        (false, expr!(float == ^d("0.3"))),
        (true, expr!(float == ^d("0.30000000000000004"))),
        (true, expr!(float > decimal - 1.2)),
        (true, expr!(decimal == 1.5)),
        (true, expr!(int * 9_223_372_036_854_775_807 > 9_223_372_036_854_775_807)),
        // Texts.
        (true, expr!(ci == "hello")),
        (true, expr!(contains(ci, "ELL"))),
        (true, expr!(contains(text, ^Value::ci_string("STRA")))),
        (false, expr!(contains(text, "STRA"))),
        (true, expr!(string_length(text) == 6)),
        (true, expr!(string_length(text, :bytes) == 7)),
        (false, expr!(int == "5 apples")),
        // UUIDs are texts in Ash.
        (true, expr!(owner == ^owner)),
        (false, expr!(owner == "nobody")),
        (true, expr!(owner != "nobody")),
        // An instant is not the second that it is in.
        (false, expr!(at == ^at("2024-01-01T00:00:00.5Z"))),
        (true, expr!(at_usec < ^at("2024-01-01T00:00:00.500001Z"))),
        (true, expr!(at_usec - at == 0)),
        (true, expr!(at == datetime_add(at_usec, 0, :second))),
        (true, expr!(at < ago(1, :day) and at > ago(100, :year))),
        (true, expr!("a" in tags and has(tags, "b") and length(tags) == 2)),
        (true, expr!(tags == ["a", "b"])),
        (false, expr!(tags == ["b", "a"])),
    ] {
        assert_eq!(matches(expr.clone()), holds, "{expr:?}");
        assert_eq!(matches(expr.clone().not()), !holds, "not {expr:?}");
    }

    // Many digits, which are not lost on the way.
    let exact = d("12345678901234567890.123456789");
    let input = map! { decimal: exact.clone() };
    assert_eq!(ash::create_input(Sample, input, ()).unwrap()["decimal"], exact);
    assert!(ash::exists(Query::new(Sample).filter(expr!(decimal == ^exact)), ()).unwrap());

    // Seconds are cut off, not rounded.
    let changeset = Changeset::for_update(&sample, "update", (), ());
    let updated = ash::update(changeset.atomic_update("at", expr!(at_usec)), ()).unwrap();
    assert_eq!(updated["at"], sample["at"]);
    // What does not fit is an error, and nothing changes.
    let changeset = Changeset::for_update(&sample, "update", (), ());
    let large = changeset.atomic_update("int", expr!(int * 9_223_372_036_854_775_807));
    assert_error(ash::update(large, ()), "out of range");
    let changeset = Changeset::for_update(&sample, "update", (), ());
    assert_error(
        ash::update(changeset.atomic_update("int", expr!(int / 2)), ()),
        "int: is invalid",
    );
    assert!(matches(expr!(int == 5)));
}

#[test]
fn numbers_in_maps_stay_what_they_are() {
    needs_database!();
    resource! {
        pub Document, domain: Values, data_layer: Postgres;
        postgres { table "values_documents" }
        attributes { uuid_primary_key :id  attribute :data, :map, public?: true }
        actions { defaults [:read, create: :*] }
    }
    create_table(Document);
    let numbers = vec![
        Value::Int(i128::MAX),
        Value::Int(-(1 << 70)),
        Value::Int(u64::MAX.into()),
        1e16.into(),
        1e300.into(),
        1.0.into(),
        1.into(),
        5e-324.into(),
        0.1.into(),
        123_456_789.123_456_79.into(),
    ];
    let data =
        map! { ("numbers"): numbers.clone(), ("in"): map! { ("a \"key\""): numbers[0].clone() } };
    let created = ash::create_input(Document, map! { data: data }, ()).unwrap();
    let read = ash::get(Document, created["id"].clone(), ()).unwrap();
    for document in [&created, &read] {
        let stored = document["data"].field("numbers").into_list().unwrap();
        // `==` tells floats from integers here, and `1` from `1.0`.
        assert_eq!(stored, numbers);
        for (stored, number) in stored.iter().zip(&numbers) {
            assert_eq!(stored.kind(), number.kind(), "{number:?}");
        }
        assert_eq!(document["data"].field("in").field("a \"key\""), numbers[0]);
    }
    let found = |filter: Expr| ash::count(Query::new(Document).filter(filter), ()).unwrap();
    assert_eq!(found(expr!(data[:numbers][3] == 1e16 and data[:numbers][-4] == 1.0)), 1);
}

#[test]
fn leap_seconds_are_refused_before_anything_is_written() {
    needs_database!();
    resource! {
        pub Appointment, domain: Values, data_layer: Postgres;
        postgres { table "values_appointments" }
        attributes {
            uuid_primary_key :id
            attribute :time, :time, public?: true
            attribute :time_usec, :time_usec, public?: true
            attribute :at, :utc_datetime, public?: true
            attribute :at_usec, :utc_datetime_usec, public?: true
            attribute :naive, :naive_datetime, public?: true
            attribute :times, {:array, :time}, public?: true
        }
        actions { defaults [:read, create: :*] }
    }
    create_table(Appointment);
    let time: chrono::NaiveTime = "23:59:60".parse().unwrap();
    let naive = chrono::NaiveDate::from_ymd_opt(2016, 12, 31).unwrap().and_time(time);
    for (name, value) in [
        ("time", Value::from(time)),
        ("time_usec", time.into()),
        ("at", naive.and_utc().into()),
        ("at_usec", naive.and_utc().into()),
        ("naive", naive.into()),
        ("times", list![time]),
    ] {
        let created = ash::create_input(Appointment, map! { (name): value }, ());
        assert_error(created, "PostgreSQL can not store a leap second");
    }
    assert!(ash::read(Appointment, ()).unwrap().into_records().is_empty());
}
