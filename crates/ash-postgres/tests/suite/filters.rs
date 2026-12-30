//! Filters that are easy to translate to something that means almost the same. Each of them is compared
//! with ETS, also inside of `not` and `is_nil`.

use crate::needs_database;
use crate::support::*;
use ash::prelude::*;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;
use ash::sort::SortOrder;
use ash::types::builtin::{HmacKey, hmac_key};
use ash::value::Duration;
use ash_postgres::Postgres;

domain! { pub Filters; resources { allow_unregistered? true } }

const KEY: [u8; 32] = [7; 32];
const OTHER_KEY: [u8; 32] = [8; 32];

macro_rules! thing {
    ($name:ident, $data_layer:ident, $($section:tt)*) => {
        resource! {
            pub $name, domain: Filters, data_layer: $data_layer;
            $($section)*
            attributes {
                uuid_primary_key :id, writable?: true
                attribute :name, :string, public?: true
                attribute :text, :string, public?: true
                attribute :mark, :atom, public?: true, constraints: [one_of: [true, false, :other]]
                attribute :marks, {:array, :atom}, public?: true
                attribute :flag, :boolean, public?: true
                attribute :int, :integer, public?: true
                attribute :float, :float, public?: true
                attribute :decimal, :decimal, public?: true
                attribute :ci, :ci_string, public?: true
                attribute :date, :date, public?: true
                attribute :at, :utc_datetime, public?: true
                attribute :time, :time, public?: true
                attribute :duration, :duration, public?: true
                attribute :tags, {:array, :string}, public?: true
                attribute :meta, :map, public?: true
                attribute :binary, :binary, public?: true
                attribute :hash, :hmac, public?: true, sensitive?: true, constraints: [
                    key: (hmac_key("filters", || HmacKey::sha256(KEY))),
                ]
                attribute :same_hash, :hmac, public?: true, sensitive?: true, constraints: [
                    key: (hmac_key("filters", || HmacKey::sha256(KEY))),
                ]
                attribute :other_hash, :hmac, public?: true, sensitive?: true, constraints: [
                    key: (hmac_key("filters.other", || HmacKey::sha256(OTHER_KEY))),
                ]
            }
            actions { defaults [:read, create: :*, update: :*] }
        }
    };
}
/// The resource for a test, in memory and in PostgreSQL.
macro_rules! things {
    ($ets:ident, $postgres:ident, $table:literal) => {{
        thing!($ets, Ets, ets { private? true });
        thing!($postgres, Postgres, postgres { table $table });
        create_table($postgres);
        [Resource::from($ets), Resource::from($postgres)]
    }};
}
fn create(both: [Resource; 2], name: &str, input: Map) {
    for resource in both {
        ash::create_input(resource, input.clone().with("name", name), ()).unwrap();
    }
}
fn found(resource: Resource, filter: &Expr) -> Result<Vec<String>> {
    let query = Query::new(resource).filter(filter.clone()).sort("name");
    let records = ash::read(query, ())?.into_records();
    Ok(records.iter().map(|record| record.value("name").to_string()).collect())
}
/// Checks which records a filter matches in both data layers.
#[track_caller]
fn check(both: [Resource; 2], filter: Expr, expected: &[&str]) {
    let [ets, postgres] = both;
    assert_eq!(found(ets, &filter).unwrap(), expected, "ETS: {filter:?}");
    let is_nil = Expr::op("is_nil", filter.clone().not(), true);
    for filter in [filter.clone(), filter.clone().not(), is_nil, filter.or(expr!(int == 1))] {
        assert_eq!(found(postgres, &filter).unwrap(), found(ets, &filter).unwrap(), "{filter:?}");
    }
}
#[track_caller]
fn refused(resource: Resource, filter: Expr, reason: &str) {
    let error = found(resource, &filter).unwrap_err().to_string();
    assert!(error.contains("can not translate") && error.contains(reason), "{error}");
}

#[test]
fn false_is_not_true_in_any_type() {
    needs_database!();
    let both = things!(EtsTruth, Truth, "filters_truth");
    let meta = |value: Value| -> Map {
        map! { ("on"): value }
    };
    create(
        both,
        "false",
        map! { mark: false, meta: meta(false.into()), marks: [false], flag: false },
    );
    create(both, "nil", map! { meta: meta(Value::Nil) });
    // Only the atom is false.
    let text = map! { mark: "other", meta: meta("false".into()), text: "false", marks: ["other"] };
    create(both, "text", text);
    create(both, "true", map! { mark: true, meta: meta(true.into()), marks: [true], flag: true });

    for condition in [expr!(mark), expr!(meta[:on]), expr!(at(marks, 0))] {
        check(both, condition.clone(), &["text", "true"]);
        check(both, condition.clone().not(), &["false"]);
        check(both, condition.clone().and(true), &["text", "true"]);
        check(both, condition.clone().or(false), &["text", "true"]);
        check(both, condition.clone().or(expr!(name == "nil")), &["nil", "text", "true"]);
        let chosen = Expr::call("if", vec![condition.clone(), "a".into(), "b".into()]);
        check(both, chosen.eq("b"), &["false", "nil"]);
        let and_then = Expr::op("&&", condition.clone(), condition.clone());
        check(both, and_then.clone(), &["text", "true"]);
        check(both, and_then.not(), &["false"]);
    }
    check(both, expr!((mark || :other) == :other), &["false", "nil", "text"]);
    check(both, expr!((mark && :other) == :other), &["text", "true"]);
    check(both, expr!((mark && :other) == false), &["false"]);
    check(both, expr!((meta[:on] || "none") == "none"), &["false", "nil"]);
    check(both, expr!((meta[:on] && 1) == 1), &["text", "true"]);
    check(both, expr!(if(flag, mark, :other)), &["false", "nil", "text", "true"]);
    check(both, expr!(text), &["text"]);
    check(both, expr!(type(text, :atom)), &["text"]);
    check(both, expr!(type(mark, :string)), &["false", "text", "true"]);
    // A column can not tell the atom from the text any more.
    check(both, expr!(if(flag, mark, text)), &["text", "true"]);
    refused(both[1], expr!(mark || text), "a text or the atom `false`");
}

#[test]
fn the_value_of_or_is_not_always_a_boolean() {
    needs_database!();
    let both = things!(EtsOr, Or, "filters_or");
    create(both, "a", map! { text: "a", flag: false, int: 1 });
    create(both, "b", map! { flag: true });
    create(both, "c", map! { flag: false, int: 2 });
    create(both, "d", map! {});
    refused(both[1], expr!((text or flag) == true), "the value of `or` with a text");
    refused(both[1], expr!(is_nil((int or flag) == true)), "the value of `or`");
    check(both, expr!(is_nil(text or flag)), &["d"]);
    check(both, expr!(text or flag), &["a", "b"]);
    check(both, expr!((flag or text) == true), &["a", "b"]);
    check(both, expr!((flag and int) == false), &["a", "c"]);
    check(both, expr!((int > 1 or flag) == true), &["b", "c"]);
}

#[test]
fn hashes_are_only_equal_to_what_was_hashed() {
    needs_database!();
    let both = things!(EtsHashes, Hashes, "filters_hashes");
    let hash = HmacKey::sha256(KEY).hash(b"123");
    let input = map! {
        hash: "123", same_hash: "123", other_hash: "123", binary: Value::binary(hash.clone()), text: "123",
    };
    create(both, "a", input);
    create(both, "b", map! { hash: "456", same_hash: "123", binary: "123" });
    create(both, "c", map! {});
    let hash = Value::binary(hash);
    check(both, expr!(hash == "123"), &["a"]);
    check(both, expr!(hash == ^hash.clone()), &[]);
    check(both, expr!(hash != ^hash.clone()), &["a", "b"]);
    check(both, expr!(hash in ["123", "789"]), &["a"]);
    check(both, expr!(hash == 5), &[]);
    check(both, expr!(hash == same_hash), &["a"]);
    for other in ["binary", "text", "other_hash"] {
        refused(both[1], Expr::field("hash").eq(Expr::field(other)), "a hash with something else");
    }
    refused(both[1], expr!(if(flag, hash, binary) == ^hash), "a hash in the same place");
}

#[test]
fn large_integers_are_not_equal_to_the_nearest_float() {
    needs_database!();
    let both = things!(EtsFloats, Floats, "filters_floats");
    let large = (1i64 << 53) + 1;
    create(both, "above", map! { int: large, float: (large - 1) as f64 });
    create(both, "equal", map! { int: large - 1, float: (large - 1) as f64 });
    create(both, "negative", map! { int: -large, float: -(large - 1) as f64 });
    create(both, "largest", map! { int: i64::MAX, float: i64::MAX as f64 });
    create(both, "small", map! { int: 3, float: 3.0 });
    create(both, "smallest", map! { int: i64::MIN, float: i64::MIN as f64 });
    create(both, "fraction", map! { int: 3, float: 3.1 });
    create(both, "huge", map! { int: 3, float: 1e300 });
    check(both, expr!(int == float), &["equal", "small", "smallest"]);
    check(both, expr!(int > float), &["above"]);
    check(both, expr!(float > int), &["fraction", "huge", "largest", "negative"]);
    check(both, expr!(float in [int, 3.1]), &["equal", "fraction", "small", "smallest"]);
    check(
        both,
        expr!(is_distinct_from(int, float)),
        &["above", "fraction", "huge", "largest", "negative"],
    );
    // Integers in between can be larger than the ones in columns.
    check(both, expr!(int * 1024 == float * 1024), &["equal", "small", "smallest"]);
    check(both, expr!(int * 1024 > float * 1024), &["above"]);
    check(both, expr!(float == ^large), &[]);
    check(both, expr!(float < ^large), &["fraction", "negative", "small", "smallest"]);
}

#[test]
fn paths_tell_lists_from_maps() {
    needs_database!();
    let both = things!(EtsPaths, Paths, "filters_paths");
    let object = map! { ("0"): "zero", ("a"): map! { ("b"): 1 } };
    create(both, "object", map! { meta: map! { ("x"): object } });
    create(both, "list", map! { meta: map! { ("x"): ["zero", "one"] } });
    create(both, "scalar", map! { meta: map! { ("x"): "zero" } });
    create(both, "nothing", map! { meta: map! {} });
    create(both, "nil", map! {});
    check(both, expr!(meta[:x][0] == "zero"), &["list"]);
    check(both, expr!(meta[:x][-1] == "one"), &["list"]);
    check(both, expr!(meta[:x]["0"] == "zero"), &["object"]);
    check(both, expr!(meta[:x][:a][:b] == 1), &["object"]);
    // Nobody knows what is inside of a text.
    check(both, expr!(is_nil(meta[:x][0])), &["nil", "nothing", "object"]);
    check(both, expr!(is_nil(meta[:x]["0"])), &["nil", "nothing"]);
    check(both, expr!(is_nil(meta[:x][:a][:b])), &["nil", "nothing"]);
    check(both, expr!(is_distinct_from(meta[:x][:a][:b], 1)), &["nil", "nothing"]);
    // So the record does not match, unless something before it decides about that.
    check(both, expr!(is_nil(meta[:x][:a]) or name != ""), &["nil", "nothing", "object"]);
    check(both, expr!(name == "scalar" or is_nil(meta[:x][:a])), &["nil", "nothing", "scalar"]);
    check(
        both,
        expr!(if(name == "list", meta[:x][:a], true)),
        &["nil", "nothing", "object", "scalar"],
    );
    check(both, expr!(if(meta[:x][:a] == 1, false, true)), &["nil", "nothing", "object"]);
    check(both, expr!((meta[:x][:a] || 1) == 1), &["nil", "nothing"]);
    check(both, expr!((name && meta[:x][0]) == "zero"), &["list"]);
    // Both sides of `||` are evaluated, and those of `or` are not.
    check(both, expr!((name != "") || is_nil(meta[:x][:a])), &["nil", "nothing", "object"]);
    check(both, expr!(true || is_nil(meta[:x][:a])), &["nil", "nothing", "object"]);
    check(both, expr!(name != "" or meta[:x][:a]), &["list", "nil", "nothing", "object", "scalar"]);
    check(both, expr!(is_nil(meta["a\0"])), &["list", "nil", "nothing", "object", "scalar"]);
    // It is sorted like `nil`.
    let sorted = both.map(|resource| {
        let query = Query::new(resource).sort((expr!(is_nil(meta[:x][:a])), SortOrder::Asc));
        ash::list(query.sort("name"), "name", ()).unwrap()
    });
    assert_eq!(sorted[1], sorted[0]);
    assert_eq!(sorted[0], ["object", "nil", "nothing", "list", "scalar"].map(Value::from));
}

#[test]
fn booleans_in_maps_are_equal_to_their_text() {
    needs_database!();
    let both = things!(EtsJson, Json, "filters_json");
    let values: [(&str, Value, Value); 5] = [
        ("false", false.into(), "false".into()),
        ("nil", Value::Nil, true.into()),
        ("text", "true".into(), true.into()),
        ("true", true.into(), true.into()),
        ("word", "word".into(), "word".into()),
    ];
    for (name, value, other) in values {
        create(both, name, map! { meta: map! { ("a"): value, ("b"): other } });
    }
    check(both, expr!(meta[:a] == true), &["text", "true"]);
    check(both, expr!(meta[:a] != true), &["false", "word"]);
    check(both, expr!(meta[:a] == "true"), &["text", "true"]);
    check(both, expr!(meta[:a] in [true, "word"]), &["text", "true", "word"]);
    check(both, expr!(is_distinct_from(meta[:a], true)), &["false", "nil", "word"]);
    check(both, expr!(is_not_distinct_from(meta[:a], "false")), &["false"]);
    check(both, expr!(meta[:a] == meta[:b]), &["false", "text", "true", "word"]);
}

#[test]
fn json_null_is_nil() {
    needs_database!();
    let both = things!(EtsNull, Null, "filters_null");
    create(both, "map", map! { meta: map! { ("a"): 1 } });
    create(both, "nil", map! {});
    client().batch_execute("UPDATE filters_null SET meta = 'null' WHERE meta IS NULL").unwrap();
    check(both, expr!(is_nil(meta)), &["nil"]);
    check(both, expr!(meta == %{("a"): 1}), &["map"]);
    check(both, expr!(meta), &["map"]);
    let count = |resource: Resource| {
        let count = AggregateOpts::new().field("meta");
        ash::aggregate(resource, vec![(atom!("count"), AggregateKind::Count, count)], ()).unwrap()
    };
    assert_eq!(count(both[0]), count(both[1]));
}

#[test]
fn values_of_other_types_and_out_of_range_can_be_compared() {
    needs_database!();
    let both = things!(EtsRanges, Ranges, "filters_ranges");
    let input = map! { decimal: "1.5", flag: true, date: "2024-02-29", at: "2024-02-29T00:00:00Z" };
    create(both, "one", input);
    create(both, "two", map! {});
    check(both, expr!(decimal != "abc"), &["one"]);
    check(both, expr!(decimal == "abc"), &[]);
    check(both, expr!(decimal == "1.50"), &["one"]);
    check(both, expr!(flag == "true"), &["one"]);
    check(both, expr!(flag != "abc"), &["one"]);
    let old = chrono::NaiveDate::from_ymd_opt(-9000, 1, 1).unwrap();
    let old_time = old.and_hms_opt(1, 2, 3).unwrap().and_utc();
    check(both, expr!(date > ^old), &["one"]);
    check(both, expr!(date != ^old and not (date in [^old])), &["one"]);
    check(both, expr!(at < ^old_time), &[]);
    // It can not be stored, though.
    for (name, value) in [("date", Value::from(old)), ("at", old_time.into())] {
        assert_error(ash::create_input(both[1], map! { (name): value }, ()), "is out of range");
    }
}

#[test]
fn uuids_are_equal_to_their_text() {
    needs_database!();
    let both = things!(EtsUuids, Uuids, "filters_uuids");
    let id = "6b2f5a0e-93c3-4a6f-8a52-00000000000a";
    create(both, "same", map! { id: id, text: id, ci: id.to_uppercase() });
    create(both, "upper", map! { text: "6B2F5A0E" });
    create(both, "nil", map! {});
    check(both, expr!(id == text), &["same"]);
    check(both, expr!(id != text), &["upper"]);
    check(both, expr!(ci == id), &["same"]);
    check(both, expr!((text || id) == id), &["nil", "same"]);
}

#[test]
fn errors_that_can_be_expected_do_not_end_the_transaction() {
    needs_database!();
    let both = things!(EtsErrors, Errors, "filters_errors");
    let input = map! {
        int: 0, float: 1e10, date: "2024-02-29", tags: ["a"], meta: map! {}, duration: "P1M",
    };
    create(both, "one", input);
    let postgres = both[1];
    transact(postgres, || {
        let day = Value::atom("day");
        for filter in [
            expr!(10 / int > 1),
            expr!(float * 1e300 > 1),
            expr!(float * 1e-300 * 1e-300 > 1),
            expr!(count_nils([10 / int]) == 0),
            expr!(is_nil(10 / int)),
            expr!(date_add(date, 2_000_000_000, ^day) > date),
            expr!(duration * 3_000_000_000 > duration),
        ] {
            assert!(found(postgres, &filter).is_err(), "{filter:?}");
        }
        assert_eq!(found(postgres, &expr!(tags in [["a"], ["b", "c"]]))?, ["one"]);
        assert_eq!(found(postgres, &expr!(is_nil(meta["\0"])))?, ["one"]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn what_is_too_large_for_a_statement_is_refused() {
    needs_database!();
    let both = things!(EtsLarge, Large, "filters_large");
    create(both, "one", map! { int: 1, flag: true });
    let chain =
        |length: i64| (0..length).map(|n| expr!(int == ^n and flag)).reduce(Expr::or).unwrap();
    assert_eq!(found(both[1], &chain(5000)).unwrap(), ["one"]);
    refused(both[1], chain(70_000), "more than 65535 values");
    let nested = |depth: usize| {
        (0..depth)
            .fold(expr!(flag), |expr, n| expr!(int == ^(n + 2)).or(expr.not()).and(expr!(int)))
    };
    // Dropping them needs a large stack.
    let check = move || {
        assert_eq!(found(both[1], &nested(200)).unwrap(), ["one"]);
        refused(both[1], nested(600), "nests more than");
    };
    std::thread::Builder::new().stack_size(1 << 29).spawn(check).unwrap().join().unwrap();
}

#[test]
fn distinct_values_are_counted_like_in_ash() {
    needs_database!();
    let both = things!(EtsDistinct, Distinct, "filters_distinct");
    let month = |amount, unit| Value::from(Duration::of(amount, unit).unwrap());
    create(both, "a", map! { ci: "Ada", duration: month(1, "month"), int: 1, decimal: "1.0" });
    create(both, "b", map! { ci: "ADA", duration: month(30, "day"), int: 1, decimal: "1.00" });
    create(both, "c", map! { ci: "bob", duration: month(720, "hour"), int: 2, decimal: "2" });
    // A column without `citext` knows the case.
    client().batch_execute("ALTER TABLE filters_distinct ALTER ci TYPE text").unwrap();
    let count = |resource: Resource| {
        let count = |name: &str| {
            (Atom::new(name), AggregateKind::Count, AggregateOpts::new().field(name).uniq(true))
        };
        let counts = ["ci", "duration", "int", "decimal"].map(count).to_vec();
        ash::aggregate(resource, counts, ()).unwrap()
    };
    assert_eq!(count(both[1]), count(both[0]));
    assert_eq!(count(both[1]).get_atom("ci"), Some(&2.into()));
}

/// Ash compares the results of such an `if` with case or without, depending on the branch.
#[test]
fn a_ci_string_and_a_text_in_the_same_place_keep_their_case() {
    needs_database!();
    let both = things!(EtsCase, Case, "filters_case");
    let [_, postgres] = both;
    create(both, "ci", map! { ci: "ada", text: "ADA", flag: true, tags: ["ada"] });
    create(both, "text", map! { ci: "ada", text: "ADA", flag: false, tags: ["ada"] });
    create(both, "nil", map! { text: "ADA", flag: true, tags: ["ada"] });
    let reason = "a value that can be a :ci_string or another text";
    for filter in [
        expr!(if(flag, ci, "ADA") == "ada"),
        expr!(if(flag, ci, text) != "ada"),
        expr!(if(flag, "ADA", ci) < "ada"),
        expr!((ci || "ADA") in ["ada", "bob"]),
        expr!((ci || text) == name),
        expr!((ci || text) in tags),
        expr!(if(flag, name, ^Value::ci_string("Ada")) == "ada"),
        expr!(if(flag, if(is_nil(text), text, ci), ci) == "ada"),
        expr!(contains(ci || text, "d")),
        expr!((string_downcase(ci || text) <> "!") == "ada!"),
    ] {
        refused(postgres, filter, reason);
    }
    // There it does not matter, or the type says what it is.
    check(both, expr!((ci || "") == "ADA"), &["ci", "text"]);
    check(both, expr!((ci || "") == ""), &["nil"]);
    check(both, expr!((ci || text) == ^Value::ci_string("Ada")), &["ci", "nil", "text"]);
    check(both, expr!(is_nil(if(flag, ci, text))), &["nil"]);
    check(both, expr!(type(ci || text, :ci_string) == "Ada"), &["ci", "nil", "text"]);
    check(both, expr!(type(if(flag, ci, text), :string) == "ada"), &["ci"]);
}

resource! {
    pub Mail, embedded: true, name: "Filters.Mail";
    attributes { attribute :to, :ci_string, public?: true }
}
resource! {
    pub Street, embedded: true, name: "Filters.Street";
    attributes { attribute :name, :string, public?: true }
}
macro_rules! contact {
    ($name:ident, $data_layer:ident, $($section:tt)*) => {
        resource! {
            pub $name, domain: Filters, data_layer: $data_layer;
            $($section)*
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
                attribute :int, :integer, public?: true
                attribute :mail, Mail, public?: true
                attribute :other, Mail, public?: true
                attribute :mails, {:array, Mail}, public?: true
                attribute :fields, :map, public?: true, constraints: [fields: [to: [type: :ci_string]]]
                attribute :home, Street, public?: true
                attribute :work, Street, public?: true
            }
            actions { defaults [:read, create: :*] }
        }
    };
}
contact!(EtsContact, Ets, ets { private? true });
contact!(Contact, Postgres, postgres { table "filters_contacts" });

/// They are compared as JSON, which knows the case of every text.
#[test]
fn embedded_resources_with_a_ci_string_can_not_be_compared() {
    needs_database!();
    create_table(Contact);
    let both = [Resource::from(EtsContact), Resource::from(Contact)];
    let mail = |to: &str| map! { to: to };
    let street = |name: &str| map! { name: name };
    let same = map! {
        mail: mail("Ada"), other: mail("ADA"), mails: list![mail("ada")], fields: mail("ada"),
        home: street("a"), work: street("a"),
    };
    create(both, "same", same);
    create(both, "other", map! { mail: mail("Ada"), home: street("a"), work: street("A") });
    for filter in [
        expr!(mail == other),
        expr!(mail != other),
        expr!(not(mail == other)),
        expr!(is_distinct_from(mail, other)),
        expr!(mail in mails),
        expr!(mail in [other]),
        expr!(fields == ^Value::from(mail("ADA"))),
    ] {
        refused(both[1], filter, "which has a :ci_string");
    }
    check(both, expr!(home == work), &["same"]);
    check(both, expr!(is_nil(other)), &["other"]);
    check(both, expr!(mail[:to] == "ADA"), &["other", "same"]);
}
