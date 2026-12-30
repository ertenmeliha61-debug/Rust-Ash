//! Scalar types as attributes of a resource: through changesets, and through a data layer.

use super::*;
use ash::data_layer::ets::Ets;
use ash::expr::Expr;
use ash::prelude::*;
use ash::types::builtin::{EncryptionKey, HmacKey, encryption_keys, hmac_key, register_function};
use ash::value::FunctionValue;

fn keys() -> Value {
    encryption_keys("types_scalar.resource", || vec![EncryptionKey::aes_256("v1", [3; 32])])
}
fn lookup_key() -> Value {
    hmac_key("types_scalar.resource", || HmacKey::sha256([7; 32]))
}

domain! {
    pub TypesDomain;
    resources { allow_unregistered? true }
}

resource! {
    pub TypesPost, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.Post";

    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :short, :string { public? true  constraints [min_length: 3, max_length: 6] }
        attribute :kind, :atom { public? true  constraints [one_of: [:value_a, :value_b]] }
        attribute :any_atom, :atom, public?: true
        attribute :new_atom, :atom, public?: true, constraints: [unsafe_to_atom?: true]
        attribute :positive, :decimal { public? true  constraints [greater_than: 0] }
        attribute :amount, :decimal, public?: true
        attribute :no_dates, :utc_datetime { public? true  constraints [cast_dates_as: :error] }
        attribute :scores, {:array, :integer} { public? true  constraints [items: [max: 10]] }
        attribute :stay, :range { public? true  constraints [inner_type: :integer, lower: [limit: 10]] }
        attribute :callback, :function { public? true  constraints [mfa: true, arity: 1] }
        attribute :ssn, :encrypted { public? true  sensitive? true  constraints [keys: (keys())] }
        attribute :ssn_lookup, :hmac {
            public? true
            sensitive? true
            constraints [key: (lookup_key())]
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

fn create(params: Map) -> ash::Result<Record> {
    ash::create(Changeset::for_create(TypesPost::resource(), "create", params, ()), ())
}
fn error(params: Map) -> String {
    let error = create(params).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    error.to_string()
}

#[test]
fn valid_values_are_cast() {
    let post = create(map! {
        short: "  1234  ",
        kind: "value_a",
        positive: 1.5,
        scores: list!["1", 2],
        no_dates: "2022-04-17T08:30:15.5Z",
    })
    .unwrap();
    assert_eq!(post["short"], "1234".into());
    assert_eq!(post["kind"], Value::atom("value_a"));
    assert_eq!(post["positive"], decimal("1.5"));
    assert_eq!(post["scores"], list![1, 2]);
    assert_eq!(post["no_dates"], utc("2022-04-17T08:30:15Z"));
    assert_eq!(post["any_atom"], Value::Nil);
}

#[test]
fn errors_name_the_attribute() {
    let closure = FunctionValue::new("types_scalar.not_registered", 1, |_| Ok(Value::Nil));
    for (params, message) in [
        (map! { short: "12" }, "short: length must be greater than or equal to 3"),
        (map! { short: "1234567" }, "short: length must be less than or equal to 6"),
        (map! { kind: atom!("value_c") }, "kind: atom must be one of"),
        (map! { any_atom: "types_scalar_unknown_atom" }, "Invalid value provided for any_atom"),
        (map! { positive: 0 }, "positive: must be greater than"),
        (map! { positive: "NaN" }, "Invalid value provided for positive"),
        (map! { amount: "Infinity" }, "Invalid value provided for amount"),
        (map! { amount: "-Inf" }, "Invalid value provided for amount"),
        (map! { callback: closure }, "callback: anonymous functions and closures cannot be stored"),
        (map! { no_dates: date("2022-04-17") }, "no_dates: must be a datetime, got a date"),
        (map! { stay: map! { lower: 5, upper: 20 } }, "bound must be within its limit 10"),
    ] {
        let error = error(params);
        assert!(error.contains(message), "{error} does not contain {message}");
    }
    let changeset =
        Changeset::for_create(TypesPost::resource(), "create", map! { scores: list![1, 20] }, ());
    assert_eq!(changeset.errors.len(), 1);
    assert_eq!(changeset.errors[0].get_field(), Some(atom!("scores")));
    assert_eq!(changeset.errors[0].data().vars, kw! { max: 10, index: 1 });
}

#[test]
fn values_are_the_same_after_a_read() {
    let callback =
        register_function(FunctionValue::new("types_scalar.echo", 1, |args| Ok(args[0].clone())));
    let post = create(map! {
        short: "1234",
        kind: atom!("value_b"),
        positive: "2.50",
        stay: map! { lower: 10, upper: 20, bounds: "[]" },
        callback: callback,
        ssn: "123-45-6789",
        ssn_lookup: "123-45-6789",
    })
    .unwrap();
    let read = ash::get(TypesPost::resource(), post["id"].clone(), ()).unwrap();
    let Value::Function(echo) = &read["callback"] else { panic!("{:?}", read["callback"]) };
    assert_eq!(echo.call(&["hello".into()]).unwrap(), "hello".into());
    for field in ["short", "kind", "positive", "stay", "callback", "ssn", "ssn_lookup"] {
        assert_eq!(read[field], post[field], "{field}");
    }
    assert_eq!(read["stay"], ash::value::Range::new(10, 21).into());
    assert_eq!(read["ssn"], "123-45-6789".into());
    let expected = HmacKey::sha256([7; 32]).hash(b"123-45-6789");
    assert!(matches!(&read["ssn_lookup"], Value::Hmac(hmac) if hmac.hash == expected));

    // The hash is not hashed again
    let copy = create(map! { ssn_lookup: read["ssn_lookup"].clone() }).unwrap();
    assert_eq!(copy["ssn_lookup"], read["ssn_lookup"]);
}

#[test]
fn decimals_can_be_divided() {
    create(map! { amount: 2.5, positive: 1.0 }).unwrap();
    let half = decimal("0.5");
    let query = [
        ("by_field", expr!(amount / positive)),
        ("by_integer", expr!(amount / 2)),
        ("by_literal", expr!(amount / ^half)),
    ]
    .into_iter()
    .fold(Query::new(TypesPost::resource()), |query, (name, expr)| {
        query.calculate(name, "decimal", expr, ())
    });
    let post = ash::read(query, ()).unwrap()[0].clone();
    let result = |name: &str| post.calculations.get(&name.into()).cloned();
    assert_eq!(result("by_field"), Some(decimal("2.5")));
    assert_eq!(result("by_integer"), Some(decimal("1.25")));
    assert_eq!(result("by_literal"), Some(decimal("5")));
}

#[test]
fn hashes_can_be_filtered_by_plain_values() {
    let post = create(map! { ssn_lookup: "111" }).unwrap();
    create(map! { ssn_lookup: "222" }).unwrap();
    let read = |filter: Expr| {
        let results = ash::read(Query::new(TypesPost::resource()).filter(filter), ()).unwrap();
        results.into_iter().map(|record| record["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(read(expr!(ssn_lookup == "111")), [post["id"].clone()]);
    assert_eq!(read(expr!(ssn_lookup in ["111", "x"])), [post["id"].clone()]);
    let hash = post["ssn_lookup"].clone();
    assert_eq!(read(expr!(ssn_lookup == ^hash)), [post["id"].clone()]);
    assert!(read(expr!(ssn_lookup == "999")).is_empty());
}

#[test]
fn filtering_atoms_by_strings_does_not_create_atoms() {
    let post = create(map! { kind: atom!("value_a") }).unwrap();
    let read = |value: &str| {
        let query = Query::new(TypesPost::resource()).filter(expr!(kind == ^value));
        ash::read(query, ()).unwrap().into_iter().map(|r| r["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(read("value_a"), [post["id"].clone()]);
    assert!(read("value_b").is_empty());
    assert!(read("types_scalar_filter_atom").is_empty());
    assert_eq!(Atom::existing("types_scalar_filter_atom"), None);
}

#[test]
fn only_input_creates_atoms_that_are_not_known() {
    let post = create(map! { new_atom: "types_scalar_new_atom" }).unwrap();
    let atom = Atom::existing("types_scalar_new_atom").expect("the atom was created");
    assert_eq!(post["new_atom"], Value::Atom(atom));
    let read = |value: &str| {
        let query = Query::new(TypesPost::resource()).filter(expr!(new_atom == ^value));
        ash::read(query, ()).unwrap().into_iter().map(|r| r["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(read("types_scalar_new_atom"), [post["id"].clone()]);
    for i in 0..100 {
        let unknown = format!("types_scalar_filter_{i}");
        assert!(read(&unknown).is_empty());
        assert_eq!(Atom::existing(&unknown), None);
    }
}

mod ranges {
    use super::*;

    resource! {
        pub TypesBooking, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.Booking";
        attributes {
            uuid_primary_key :id
            attribute :required, :range {
                public? true
                constraints [inner_type: :integer, lower: [required?: true]]
            }
            attribute :inclusive, :range {
                public? true
                constraints [inner_type: :naive_datetime, upper: [inclusive?: true]]
            }
            attribute :gridded, :range {
                public? true
                constraints [inner_type: :integer, resolution: 5]
            }
            attribute :limited, :range {
                public? true
                constraints [inner_type: :integer, lower: [limit: 10]]
            }
        }
        actions { defaults [create: :*] }
    }

    #[test]
    fn errors_name_the_bound() {
        let days =
            map! { lower: naive("2026-01-01T00:00:00"), upper: naive("2026-01-02T00:00:00") };
        for (name, input, message, vars) in [
            (
                "required",
                map! { lower: (), upper: 5 },
                "range must have a :lower bound",
                kw! { bound: atom!("lower") },
            ),
            (
                "inclusive",
                days,
                r#"range :upper bound must be "inclusive""#,
                kw! { bound: atom!("upper"), required: "inclusive" },
            ),
            (
                "gridded",
                map! { lower: 3, upper: 10 },
                "range :lower bound must be on the grid",
                kw! { bound: atom!("lower"), resolution: 5 },
            ),
            (
                "limited",
                map! { lower: 5, upper: 20 },
                "range :lower bound must be within its limit 10",
                kw! { bound: atom!("lower"), limit: 10 },
            ),
        ] {
            let input = Map::new().with(name, input);
            let changeset = Changeset::for_create(TypesBooking::resource(), "create", input, ());
            let [error] = &changeset.errors[..] else { panic!("{:?}", changeset.errors) };
            assert_eq!(error.get_field(), Some(Atom::new(name)));
            assert_eq!(error.data().vars, vars);
            assert!(error.to_string().contains(message), "{error}");
        }
    }
}

mod encrypted {
    use super::*;

    resource! {
        pub TypesPerson, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.Person";

        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :ssn, :encrypted { public? true  sensitive? true  constraints [keys: (keys())] }
            attribute :note, :encrypted {
                sensitive? true
                constraints [keys: (keys()), decrypt?: false]
            }
            attribute :born_on, :encrypted {
                public? true
                sensitive? true
                constraints [keys: (keys()), inner_type: :date]
            }
            attribute :ssns, {:array, :encrypted} {
                public? true
                sensitive? true
                constraints [items: [keys: (keys())]]
            }
        }
        calculations {
            calculate :ssn_length, :integer, expr(string_length(ssn))
            calculate :ssn_has_dash?, :boolean, expr(contains(ssn, "-"))
            calculate :born_this_millennium?, :boolean, expr(born_on >= type("2000-01-01", :date))
            calculate :note_length, :integer, expr(string_length(note))
        }
        actions {
            defaults [:read, create: [:ssn, :note, :born_on, :ssns]]
            update :require_note {
                require_atomic? false
                validate attribute_equals(:note, "hello")
            }
        }
    }
    fn create(params: Map) -> Record {
        let changeset = Changeset::for_create(TypesPerson::resource(), "create", params, ());
        ash::create(changeset, ()).unwrap()
    }

    #[test]
    fn values_are_decrypted_when_read() {
        let person = create(map! {
            ssn: "secret",
            born_on: "2026-12-03",
            ssns: list!["a", "b"],
            note: "hello",
        });
        let read = ash::get(TypesPerson::resource(), person["id"].clone(), ()).unwrap();
        assert_eq!(read["ssn"], "secret".into());
        assert_eq!(read["born_on"], date("2026-12-03"));
        assert_eq!(read["ssns"], list!["a", "b"]);
        let Value::Encrypted(note) = &read["note"] else { panic!("the note is decrypted") };
        assert_eq!(note.decrypt(), Ok("hello".into()));
    }

    #[test]
    fn calculations_run_on_decrypted_values() {
        create(map! { ssn: "123-45-6789", born_on: date("2001-02-03") });
        let query = Query::new(TypesPerson::resource()).load([
            "ssn_length",
            "ssn_has_dash?",
            "born_this_millennium?",
        ]);
        let people: Vec<Record> = ash::read(query, ()).unwrap().into_iter().collect();
        assert_eq!(people.len(), 1);
        assert_eq!(people[0]["ssn_length"], 11.into());
        assert_eq!(people[0]["ssn_has_dash?"], true.into());
        assert_eq!(people[0]["born_this_millennium?"], true.into());
    }

    #[test]
    fn values_that_are_not_decrypted_can_not_be_used() {
        let person = create(map! { note: "hello" });
        let query = Query::new(TypesPerson::resource()).load("note_length");
        let error = ash::read(query, ()).unwrap_err().to_string();
        assert!(error.contains("`string_length` cannot be applied to `note`"), "{error}");
        let changeset = Changeset::for_update(&person, "require_note", map! {}, ());
        let error = ash::update(changeset, ()).unwrap_err().to_string();
        assert!(error.contains("Cannot compare a value that is not decrypted"), "{error}");
    }
}

mod durations {
    use super::*;
    use ash::value::Duration;

    resource! {
        pub TypesTimes, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.Times";

        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :hour, :duration, public?: true
            attribute :half, :duration, public?: true
            attribute :tiny, :duration, public?: true
            attribute :year, :duration, public?: true
            attribute :hours_only, :duration, public?: true, constraints: [units: [:hour]]
            attribute :date, :date, public?: true
            attribute :datetime, :utc_datetime, public?: true
            attribute :precise, :utc_datetime_usec, public?: true
            attribute :naive, :naive_datetime, public?: true
            attribute :time, :time, public?: true
            attribute :precise_time, :time_usec, public?: true
        }
        calculations {
            calculate :sum, :duration, expr(hour + half)
            calculate :difference, :duration, expr(half - hour)
            calculate :tripled, :duration, expr(half * 3)
            calculate :negated, :duration, expr(-hour)
            calculate :date_later, :date, expr(date + year)
            calculate :date_earlier, :date, expr(date - year)
            calculate :datetime_later, :utc_datetime, expr(datetime + hour)
            calculate :datetime_earlier, :utc_datetime, expr(datetime - half)
            calculate :precise_later, :utc_datetime_usec, expr(precise + tiny)
            calculate :naive_later, :naive_datetime, expr(naive + hour)
            calculate :time_later, :time, expr(time + hour)
            calculate :time_earlier, :time, expr(time - half)
            calculate :doubled, :duration, expr(2 * half)
            calculate :date_of_later, :date, expr(datetime + year)
            calculate :date_of_earlier, :date, expr(datetime - year)
            calculate :precise_earlier, :utc_datetime_usec, expr(precise - tiny)
            calculate :naive_earlier, :naive_datetime, expr(naive - half)
            calculate :precise_time_later, :time_usec, expr(precise_time + tiny)
            calculate :precise_time_earlier, :time_usec, expr(precise_time - tiny)
        }
        actions { defaults [:read, create: :*, update: :*] }
    }

    #[test]
    fn arithmetic_with_dates_and_times() {
        let day = "2024-02-29";
        let at = |time: &str| format!("{day}T{time}");
        let params = map! {
            hour: "PT1H",
            half: "PT30M",
            tiny: "PT0.001S",
            year: "P1Y",
            date: day,
            datetime: at("10:00:00Z"),
            precise: at("10:00:00.5Z"),
            naive: at("10:00:00"),
            time: "23:30:00",
            precise_time: "23:59:59.999500",
        };
        let changeset = Changeset::for_create(TypesTimes::resource(), "create", params, ());
        let record = ash::create(changeset, ()).unwrap();
        assert_eq!((&record["hour"], &record["half"]), (&duration("PT1H"), &duration("PT30M")));
        assert_eq!(record["hours_only"], Value::Nil);
        let time = |text: &str| Value::from(iso8601::parse_time(text).unwrap());
        let expected = [
            ("sum", duration("PT1H30M")),
            ("difference", duration("PT-30M")),
            ("tripled", duration("PT1H30M")),
            ("negated", duration("PT-1H")),
            ("date_later", date("2025-02-28")),
            ("date_earlier", date("2023-02-28")),
            ("datetime_later", utc(&at("11:00:00Z"))),
            ("datetime_earlier", utc(&at("09:30:00Z"))),
            ("precise_later", utc(&at("10:00:00.501Z"))),
            ("naive_later", naive(&at("11:00:00"))),
            ("time_later", time("00:30:00")),
            ("time_earlier", time("23:00:00")),
            ("doubled", duration("PT1H")),
            ("date_of_later", date("2025-02-28")),
            ("date_of_earlier", date("2023-02-28")),
            ("precise_earlier", utc(&at("10:00:00.499Z"))),
            ("naive_earlier", naive(&at("09:30:00"))),
            ("precise_time_later", time("00:00:00.000500")),
            ("precise_time_earlier", time("23:59:59.998500")),
        ];
        let names: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
        let loaded = ash::load(record, names, ()).unwrap();
        for (name, value) in expected {
            assert!(ash::comparable::equal(&loaded[name], &value), "{name}: {:?}", loaded[name]);
        }
    }

    #[test]
    fn writes_and_reads_give_the_same_duration() {
        let create = |hours_only: Duration| {
            let params = map! { hours_only: hours_only };
            let changeset = Changeset::for_create(TypesTimes::resource(), "create", params, ());
            ash::create(changeset, ())
        };
        let of = |amount, unit| Duration::of(amount, unit).unwrap();
        assert!(create(of(90, "minute")).is_err());
        let record = create(of(120, "minute")).unwrap();
        assert_eq!(record["hours_only"], duration("PT2H"));
        let changeset = Changeset::for_update(&record, "update", map! { hour: of(10, "day") }, ());
        let updated = ash::update(changeset, ()).unwrap();
        assert_eq!(updated["hour"], duration("P1W3D"));
        let read = ash::get(TypesTimes::resource(), record["id"].clone(), ()).unwrap();
        assert_eq!((&read["hour"], &read["hours_only"]), (&updated["hour"], &record["hours_only"]));
        // Expressions are not checked, but normalized when they are read
        let days = of(10, "day");
        let changeset = Changeset::for_update(&record, "update", map! {}, ())
            .atomic_update("half", expr!(^days));
        assert_eq!(ash::update(changeset, ()).unwrap()["half"], duration("P1W3D"));
        let input = map! { hours_only: of(180, "minute") };
        let changeset = Changeset::for_update(&record, "update", input, ());
        assert_eq!(ash::update(changeset, ()).unwrap()["hours_only"], duration("PT3H"));
        let read = ash::get(TypesTimes::resource(), record["id"].clone(), ()).unwrap();
        assert_eq!(read["half"], duration("P1W3D"));
        assert_eq!(read["hours_only"], duration("PT3H"));
    }
}

mod embedded_durations {
    use super::*;

    resource! {
        pub TypesSpan, domain: TypesDomain, embedded: true, name: "TypesScalar.Span";
        attributes {
            attribute :duration, :duration, public?: true
            attribute :hours_only, :duration, public?: true, constraints: [units: [:hour]]
        }
        actions { defaults [:read, create: :*, update: :*] }
    }
    resource! {
        pub TypesSpanHolder, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.SpanHolder";
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :span, TypesSpan, public?: true
        }
        actions { defaults [:read, create: :*] }
    }

    #[test]
    fn writes_and_reads_give_the_same_duration() {
        for (span, name, expected) in [
            (map! { duration: duration("P1W") }, "duration", duration("P1W")),
            (map! { duration: duration("P10D") }, "duration", duration("P1W3D")),
            (map! { duration: () }, "duration", Value::Nil),
            (map! { hours_only: duration("PT120M") }, "hours_only", duration("PT2H")),
        ] {
            let holder = ash::create_input(TypesSpanHolder, map! { span: span }, ()).unwrap();
            assert_eq!(holder["span"].field(name), expected);
            let read = ash::get(TypesSpanHolder::resource(), holder["id"].clone(), ()).unwrap();
            assert_eq!(read["span"].field(name), expected);
        }
        let span = map! { hours_only: duration("PT90M") };
        assert!(ash::create_input(TypesSpanHolder, map! { span: span }, ()).is_err());
    }
}

mod hashes {
    use super::*;
    use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides};
    use std::sync::LazyLock;

    /// Removes separators, so that differently written numbers have the same hash.
    struct Digits;
    impl NewTypeOverrides for Digits {
        fn cast_input(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
            let value = match value.as_str() {
                Some(text) => text.replace(['-', ' '], "").into(),
                None => value,
            };
            base.cast_input(value, c)
        }
    }
    static NORMALIZED: LazyLock<TypeRef> = LazyLock::new(|| {
        static DIGITS: LazyLock<TypeRef> = LazyLock::new(|| {
            let def = NewTypeDef::new("TypesScalar.Digits", || "string".into(), || kw! {});
            TypeRef::from_dynamic(def.into_type_with(Digits))
        });
        let constraints = || kw! { key: lookup_key(), inner_type: DIGITS.clone() };
        let def = NewTypeDef::new("TypesScalar.SsnLookup", || "hmac".into(), constraints);
        TypeRef::from_dynamic(def.into_type())
    });
    pub struct Normalized;
    impl ash::types::AsType for Normalized {
        fn type_ref() -> TypeRef {
            NORMALIZED.clone()
        }
    }

    resource! {
        pub TypesLookup, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.Lookup";
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :ssn, Normalized, public?: true, sensitive?: true
            attribute :number, :hmac {
                public? true
                sensitive? true
                constraints [key: (lookup_key()), inner_type: :integer]
            }
            attribute :day, :hmac {
                public? true
                sensitive? true
                constraints [key: (lookup_key()), inner_type: :date]
            }
        }
        actions { defaults [:read, create: :*, update: :*] }
    }

    #[test]
    fn filters_cast_values_with_the_inner_type() {
        let input = map! {
            name: "a", ssn: "123-45-6789", number: 42, day: date("2026-12-03"),
        };
        let person = ash::create_input(TypesLookup, input, ()).unwrap();
        let hash = |value: &str| HmacKey::sha256([7; 32]).hash(value.as_bytes());
        let is_hash =
            |value: &Value, of: &str| matches!(value, Value::Hmac(hmac) if hmac.hash == hash(of));
        assert!(is_hash(&person["ssn"], "123456789"));
        assert!(is_hash(&person["number"], "42"));
        let constraints = &TypesLookup::resource().attribute("ssn").unwrap().constraints;
        let cast = types::cast_input(&NORMALIZED, "123-45 6789".into(), constraints);
        assert_eq!(cast, Ok("123456789".into()));
        assert!(ash::comparable::equal(&person["ssn"], &"123 45 6789".into()));

        let day = date("2026-12-03");
        for (filter, found) in [
            (expr!(ssn == "123 45 6789"), true),
            (expr!(ssn == "123456780"), false),
            (expr!(number == 42), true),
            (expr!(number == "42"), true),
            (expr!(number == 43), false),
            (expr!(day == ^day), true),
            (expr!(day == "2026-12-03"), true),
            (expr!(day == "2026-12-04"), false),
        ] {
            let query = Query::new(TypesLookup::resource()).filter(filter.clone());
            let results = ash::read(query, ()).unwrap();
            assert_eq!(results.len(), usize::from(found), "{filter:?}");
        }
        // Other changes leave the hash alone
        ash::update_input(&person, map! { name: "b" }, ()).unwrap();
        let read = ash::get(TypesLookup::resource(), person["id"].clone(), ()).unwrap();
        assert_eq!(read["name"], "b".into());
        assert!(is_hash(&read["ssn"], "123456789"));
    }
}

mod files {
    use super::*;
    use ash::types::file::{File, FileSource, Upload};
    use std::io::{self, Read};
    use std::path::PathBuf;

    struct Greeting;
    impl FileSource for Greeting {
        fn open(&self) -> io::Result<Box<dyn Read + Send>> {
            Ok(Box::new(&b"hello"[..]))
        }
        fn path(&self) -> Option<PathBuf> {
            Some("greeting".into())
        }
    }

    resource! {
        pub TypesImport, domain: TypesDomain, name: "TypesScalar.Import";
        attributes { uuid_primary_key :id }
        actions {
            action :import, :file {
                argument :file, :file, allow_nil?: false
                run |input, _| Ok(input.get_argument("file"))
            }
        }
    }

    #[test]
    fn files_are_arguments_and_results() {
        let import = |file: Value| {
            let input = ash::ActionInput::for_action(
                TypesImport::resource(),
                "import",
                map! { file: file },
                (),
            );
            ash::run_action(input, ())
        };
        let file = Value::from(File::from_bytes(*b"contents"));
        assert_eq!(import(file.clone()).unwrap(), file);
        let on_disk = Value::from(File::from_path("Cargo.toml"));
        assert_eq!(import(on_disk.clone()).unwrap(), on_disk);
        let path = |file: &Value| match file {
            Value::File(file) => file.path(),
            file => panic!("{file:?} is not a file"),
        };
        let upload = Upload {
            path: "Cargo.toml".into(),
            filename: "upload.toml".into(),
            content_type: None,
        };
        assert_eq!(path(&import(Value::opaque(upload)).unwrap()), Some("Cargo.toml".into()));
        // Anything that can be read
        let imported = import(File::new(Greeting).into()).unwrap();
        assert_eq!(path(&imported), Some("greeting".into()));
        let Value::File(greeting) = imported else { unreachable!() };
        assert_eq!(greeting.read().unwrap(), b"hello");
        for invalid in [Value::now(), "/etc/passwd".into()] {
            let error = import(invalid).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Invalid);
            assert_eq!(error.leaves()[0].kind(), ash::ErrorKind::InvalidActionArgument);
            assert_eq!(error.leaves()[0].get_field(), Some(atom!("file")));
        }
    }
}

mod unsafe_attributes {
    use super::*;

    resource! {
        TypesUnsafe, domain: TypesDomain, data_layer: Ets, name: "TypesScalar.Unsafe";
        attributes {
            uuid_primary_key :id
            attribute :ssn, :encrypted, public?: true, constraints: [keys: (keys()), decrypt?: false]
            attribute :born_on, :encrypted {
                sensitive? true
                filterable? false
                sortable? false
                constraints [keys: (keys()), inner_type: :date]
            }
        }
    }

    #[test]
    fn encrypted_attributes_that_leak_values_are_reported() {
        let warnings = &TypesUnsafe::resource().verification().warnings;
        for expected in ["ssn: set `sensitive? true`", "ssn: do not make the attribute public"] {
            assert!(warnings.iter().any(|w| w.contains(expected)), "{expected}: {warnings:?}");
        }
        assert!(!warnings.iter().any(|w| w.contains("born_on")), "{warnings:?}");
    }
}

/// Keys that are equal without being the same.
mod case_insensitive_keys {
    use super::*;
    use std::collections::BTreeMap;

    macro_rules! keyed {
        ($name:ident, $full:literal, $($sections:tt)*) => {
            resource! {
                pub $name, domain: TypesDomain, data_layer: Ets, name: $full;
                ets { private? true }
                actions {
                    defaults [:read, create: :*]
                    read :paginated { pagination offset?: true, default_limit: 100, countable: true }
                }
                $($sections)*
            }
        };
    }
    keyed!(CiParent, "TypesScalar.CiParent",
        attributes { attribute :id, :ci_string, primary_key?: true, allow_nil?: false, public?: true }
        relationships {
            has_many :children, CiChild, destination_attribute: :parent_id, public?: true
            many_to_many :tags, CiTag {
                through CiParentTag
                source_attribute_on_join_resource :parent_id
                destination_attribute_on_join_resource :tag_id
                public? true
            }
        }
    );
    keyed!(CiTag, "TypesScalar.CiTag",
        attributes { attribute :id, :ci_string, primary_key?: true, allow_nil?: false, public?: true }
    );
    keyed!(CiChild, "TypesScalar.CiChild",
        attributes {
            uuid_primary_key :id
            attribute :label, :string, public?: true
        }
        relationships { belongs_to :parent, CiParent, attribute_type: :ci_string, public?: true }
    );
    keyed!(CiParentTag, "TypesScalar.CiParentTag",
        attributes { uuid_primary_key :id }
        identities { identity :unique_pair, [:parent_id, :tag_id], pre_check_with: TypesDomain }
        relationships {
            belongs_to :parent, CiParent, attribute_type: :ci_string, public?: true
            belongs_to :tag, CiTag, attribute_type: :ci_string, public?: true
        }
    );

    fn setup() -> Vec<Record> {
        for id in ["ALPHA", "Beta", "Gamma"] {
            ash::create_input(CiParent, map! { id: id }, ()).unwrap();
        }
        for id in ["Red", "Blue", "Green"] {
            ash::create_input(CiTag, map! { id: id }, ()).unwrap();
        }
        for (parent, label) in
            [("alpha", "a1"), ("ALPHA", "a2"), ("aLpHa", "a3"), ("BETA", "b1"), ("beta", "b2")]
        {
            let input = map! { parent_id: parent, label: label };
            ash::create_input(CiChild, input, ()).unwrap();
        }
        for (parent, tag) in [("alpha", "red"), ("ALPHA", "BLUE"), ("beta", "rEd")] {
            let input = map! { parent_id: parent, tag_id: tag };
            ash::create_input(CiParentTag, input, ()).unwrap();
        }
        ash::read(CiParent::resource(), ()).unwrap().into_iter().collect()
    }
    /// A field of the related records, by parent.
    fn related(parents: &[Record], name: &str, field: &str) -> BTreeMap<String, Vec<String>> {
        let fields = |value: &Value| -> Vec<String> {
            let records = match value {
                Value::List(records) => records.to_vec(),
                Value::Opaque(page) => {
                    let page = page.downcast_ref::<ash::page::Page>().unwrap();
                    page.results.iter().map(Value::from).collect()
                }
                value => panic!("not loaded: {value:?}"),
            };
            let mut fields: Vec<String> =
                records.iter().map(|record| record.field(field).to_string()).collect();
            fields.sort();
            fields
        };
        parents.iter().map(|parent| (parent["id"].to_string(), fields(&parent[name]))).collect()
    }
    fn expected(entries: [(&str, &[&str]); 3]) -> BTreeMap<String, Vec<String>> {
        let owned = |names: &[&str]| names.iter().map(ToString::to_string).collect();
        entries.into_iter().map(|(id, names)| (id.to_owned(), owned(names))).collect()
    }

    #[test]
    fn related_records_are_found_in_any_case() {
        let parents = setup();
        let children =
            expected([("ALPHA", &["a1", "a2", "a3"]), ("Beta", &["b1", "b2"]), ("Gamma", &[])]);
        let tags = expected([("ALPHA", &["Blue", "Red"]), ("Beta", &["Red"]), ("Gamma", &[])]);
        let loaded = ash::load(parents.clone(), ["children", "tags"], ()).unwrap();
        assert_eq!(related(&loaded, "children", "label"), children);
        assert_eq!(related(&loaded, "tags", "id"), tags);
        let loaded = ash::load(loaded, ["children", "tags"], opts! { lazy: true }).unwrap();
        assert_eq!(related(&loaded, "children", "label"), children);
    }

    /// Pages of related records are loaded with a lateral join.
    #[test]
    fn pages_of_related_records_are_found_in_any_case() {
        let parents = setup();
        let page = |resource: Resource| {
            let page = ash::page::PageOpts::new().limit(100);
            Query::new(resource).for_read("paginated", map! {}, ()).page(page)
        };
        let (children, tags) = (page(CiChild::resource()), page(CiTag::resource()));
        let loaded = ash::load(parents, load![children: (children), tags: (tags)], ()).unwrap();
        let children =
            expected([("ALPHA", &["a1", "a2", "a3"]), ("Beta", &["b1", "b2"]), ("Gamma", &[])]);
        let tags = expected([("ALPHA", &["Blue", "Red"]), ("Beta", &["Red"]), ("Gamma", &[])]);
        assert_eq!(related(&loaded, "children", "label"), children);
        assert_eq!(related(&loaded, "tags", "id"), tags);
    }
}
