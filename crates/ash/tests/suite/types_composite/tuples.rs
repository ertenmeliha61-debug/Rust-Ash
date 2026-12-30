use super::*;
use ash::types::new_type::NewTypeDef;
use ash::{atom, kw, map};

fn constraints(fields: Keyword) -> Keyword {
    init("tuple", kw! { fields: fields })
}
fn metadata() -> Keyword {
    constraints(kw! {
        foo: kw!{ type: "string", "allow_nil?": false },
        integer_min_0: kw!{ type: "integer", constraints: kw!{ min: 0 } },
    })
}
fn names() -> Keyword {
    constraints(kw! { name: kw!{ type: dump_test() }, count: kw!{ type: "integer" } })
}
fn cast(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast(&"tuple".into(), value.into(), constraints)
}
fn stored(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_stored(&"tuple".into(), value.into(), constraints)
}
fn dump(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_native(&"tuple".into(), value.into(), constraints)
}

#[test]
fn casts_tuples_and_maps() {
    let constraints = metadata();
    assert_eq!(cast(("bar", "2"), &constraints), Ok(("bar", 2).into()));
    assert_eq!(cast(("bar", ()), &constraints), Ok(("bar", ()).into()));
    let input = map! { ("integer_min_0"): "2", foo: "bar", other: 1 };
    assert_eq!(cast(input, &constraints), Ok(("bar", 2).into()));
    assert_eq!(cast(map! { ("foo"): "bar" }, &constraints), Ok(("bar", ()).into()));
    assert_eq!(cast((), &constraints), Ok(Value::Nil));
    let date = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
    assert_eq!(cast(date, &constraints), Err(TypeError::Invalid));
    assert_eq!(cast("x", &constraints), Err(TypeError::Invalid));

    let single = || kw! { fields: kw!{ foo: kw!{ type: "string", "allow_nil?": false } } };
    let single = NewTypeDef::new("types_composite.SingleTuple", || "tuple".into(), single);
    let single = TypeRef::from_dynamic(single.into_type());
    let constraints = super::init(&single, kw! {});
    for input in [Value::tuple(["bar"]), map! { foo: "bar" }.into()] {
        let cast = types::cast_input(&single, input, &constraints);
        assert_eq!(cast, Ok(Value::tuple(["bar"])));
    }
}

#[test]
fn collects_errors() {
    let constraints = metadata();
    let nil = detail("value must not be nil", kw! { field: atom!("foo") });
    assert_eq!(details(cast(((), 1), &constraints).unwrap_err()), std::slice::from_ref(&nil));
    assert_eq!(details(cast(("", "2"), &constraints).unwrap_err()), std::slice::from_ref(&nil));
    let input = map! { ("integer_min_0"): 1 };
    assert_eq!(details(cast(input, &constraints).unwrap_err()), [nil]);
    assert_eq!(
        details(cast(("hello", -1), &constraints).unwrap_err()),
        [detail(
            "must be greater than or equal to %{min}",
            kw! { min: 0, field: atom!("integer_min_0") }
        )]
    );
    let two = kw! { a: kw!{ type: "integer" }, b: kw!{ type: "integer" } };
    let two = super::init("tuple", kw! { fields: two });
    assert_eq!(
        details(cast(("x", "y"), &two).unwrap_err()),
        [
            detail("is invalid", kw! { field: atom!("a"), value: "x" }),
            detail("is invalid", kw! { field: atom!("b"), value: "y" }),
        ]
    );
}

#[test]
fn checks_the_number_of_elements() {
    let constraints = metadata();
    let expected = [detail(
        "Expected %{expected_length} elements, got %{value_length}",
        kw! { expected_length: 2, value_length: 1 },
    )];
    let single = Value::tuple(["x"]);
    assert_eq!(details(cast(single.clone(), &constraints).unwrap_err()), expected);
    let error = types::apply_constraints(&"tuple".into(), single.clone(), &constraints);
    assert_eq!(details(error.unwrap_err()), expected);
    assert_eq!(dump(single.clone(), &constraints), Err(TypeError::Invalid));
    let embedded = types::dump_to_embedded(&"tuple".into(), single, &constraints);
    assert_eq!(embedded, Err(TypeError::Invalid));
}

#[test]
fn stores_maps() {
    let constraints = names();
    let dumped = map! { name: "embedded:hello", count: 42 };
    assert_eq!(dump(("hello", 42), &constraints), Ok(dumped.clone().into()));
    assert_eq!(dump(((), ()), &constraints), Ok(map! { name: (), count: () }.into()));
    assert_eq!(dump((), &constraints), Ok(Value::Nil));
    assert_eq!(dump("string", &constraints), Err(TypeError::Invalid));
    assert_eq!(dump(map! { name: "map" }, &constraints), Err(TypeError::Invalid));
    assert_eq!(stored(string_keys(&dumped.into()), &constraints), Ok(("hello", 42).into()));
    assert_eq!(stored((), &constraints), Ok(Value::Nil));
    assert_eq!(stored("string", &constraints), Err(TypeError::Invalid));
}

#[test]
fn missing_stored_fields_keep_the_positions() {
    let constraints = constraints(kw! {
        a: kw!{ type: "string", "allow_nil?": false },
        b: kw!{ type: "integer" },
        c: kw!{ type: "string" },
    });
    let a = stored(map! { ("b"): 1, ("c"): "z" }, &constraints);
    assert_eq!(a, Ok(((), 1, "z").into()));
    for load in [types::cast_stored, types::cast_from_embedded] {
        let load = |value: ash::Map| load(&"tuple".into(), value.into(), &constraints);
        assert_eq!(load(map! { a: "x", c: "z" }), Ok(("x", (), "z").into()));
        assert_eq!(load(map! { ("a"): "x", ("b"): 1 }), Ok(("x", 1, ()).into()));
        let invalid = map! { ("a"): "x", ("b"): "abc", ("c"): "z" };
        assert_eq!(load(invalid), Err(TypeError::Invalid));
    }
    let error = types::apply_constraints(&"tuple".into(), a.unwrap(), &constraints);
    assert_eq!(
        details(error.unwrap_err()),
        [detail("value must not be nil", kw! { field: atom!("a") })]
    );
}

#[test]
fn round_trips_through_json() {
    let constraints = constraints(kw! { id: kw!{ type: "uuid_v7" }, data: kw!{ type: "binary" } });
    let value = Value::from((ash::uuid::generate_v7(), Value::binary([1, 254, 207])));
    let dumped = dump(value.clone(), &constraints).unwrap();
    assert_eq!(stored(through_json(&dumped), &constraints), Ok(value));
}
