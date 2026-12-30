use super::*;
use ash::{atom, kw, map};

fn constraints(fields: Keyword) -> Keyword {
    init("keyword", kw! { fields: fields })
}
fn names() -> Keyword {
    constraints(kw! { name: kw!{ type: dump_test() }, count: kw!{ type: "integer" } })
}
fn metadata() -> Keyword {
    constraints(kw! {
        foo: kw!{ type: "string", "allow_nil?": false },
        bar: kw!{ type: "integer", constraints: kw!{ min: 0 } },
    })
}
fn cast(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast(&"keyword".into(), value.into(), constraints)
}
fn stored(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_stored(&"keyword".into(), value.into(), constraints)
}
fn dump(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_native(&"keyword".into(), value.into(), constraints)
}

#[test]
fn casts_keywords_and_maps() {
    let constraints = metadata();
    let expected = Ok(kw! { foo: "bar", bar: 2 }.into());
    assert_eq!(cast(kw! { bar: "2", foo: "bar", extra: 1 }, &constraints), expected);
    assert_eq!(cast(map! { ("bar"): "2", foo: "bar" }, &constraints), expected);
    assert_eq!(cast(r#"{"foo": "bar", "bar": 2}"#, &constraints), expected);
    assert_eq!(cast(map! { ("bar"): (), foo: "a" }, &constraints), {
        Ok(kw! { foo: "a", bar: () }.into())
    });
    let tuples = Value::list([(atom!("foo"), Value::from("bar"))]);
    assert_eq!(cast(tuples, &constraints), Ok(kw! { foo: "bar" }.into()));
    assert_eq!(cast((), &constraints), Ok(Value::Nil));
    assert_eq!(cast("", &constraints), Ok(Value::Nil));
    assert_eq!(cast(1, &constraints), Err(TypeError::Invalid));
    assert_eq!(cast(ash::list![1], &constraints), Err(TypeError::Invalid));
}

#[test]
fn collects_errors() {
    assert_eq!(
        details(cast(kw! { bar: -1 }, &metadata()).unwrap_err()),
        [
            detail("field must be present", kw! { field: atom!("foo") }),
            detail("must be greater than or equal to %{min}", kw! { min: 0, field: atom!("bar") }),
        ]
    );
    assert_eq!(
        details(cast(kw! { foo: "", bar: "x" }, &metadata()).unwrap_err()),
        [
            detail("value must not be nil", kw! { field: atom!("foo") }),
            detail("is invalid", kw! { field: atom!("bar"), value: "x" }),
        ]
    );
}

/// The storage format of some types would allow input to do more than it should.
#[test]
fn input_is_not_cast_like_stored_values() {
    let constraints = constraints(kw! { val: kw!{ type: dump_test() } });
    let input = map! { ("val"): "embedded:test" };
    assert_eq!(cast(input, &constraints), Ok(kw! { val: "embedded:test" }.into()));

    let echo =
        ash::value::FunctionValue::new("types_composite.echo", 1, |args| Ok(args[0].clone()));
    ash::types::builtin::register_function(echo);
    let constraints = init("keyword", kw! { fields: kw!{ cb: kw!{ type: "function" } } });
    let input = map! { ("cb"): "&types_composite.echo/1" };
    assert!(stored(input.clone(), &constraints).is_ok());
    assert!(cast(input, &constraints).is_err());
    let constraints = init("keyword", kw! { fields: kw!{ blob: kw!{ type: "term" } } });
    let blob = Value::binary([131, 116, 0, 0, 0, 0]);
    let input = map! { ("blob"): blob.clone() };
    assert_eq!(cast(input, &constraints), Ok(kw! { blob: blob }.into()));
}

#[test]
fn loads_stored_maps() {
    let constraints = names();
    let loaded = Ok(kw! { name: "hello", count: 42 }.into());
    assert_eq!(stored(map! { ("name"): "embedded:hello", ("count"): 42 }, &constraints), loaded);
    assert_eq!(stored(map! { name: "embedded:hello", count: 42 }, &constraints), loaded);
    assert_eq!(stored(map! { ("name"): "hello" }, &constraints), Ok(kw! { name: "hello" }.into()));
    assert_eq!(stored((), &constraints), Ok(Value::Nil));
    assert_eq!(stored("string", &constraints), Err(TypeError::Invalid));
    assert_eq!(stored(map! { foo: "bar" }, &kw! {}), Ok(kw! {}.into()));
    let atoms = init("keyword", kw! { fields: kw!{ status: kw!{ type: "atom" } } });
    let active = Value::atom("active");
    assert_eq!(stored(map! { ("status"): "active" }, &atoms), Ok(kw! { status: active }.into()));
}

#[test]
fn dumps_to_maps() {
    let constraints = names();
    let dumped = Ok(map! { name: "embedded:hello", count: 42 }.into());
    assert_eq!(dump(kw! { name: "hello", count: 42, extra: 1 }, &constraints), dumped);
    assert_eq!(dump(map! { name: "hello", count: 42 }, &constraints), dumped);
    let dump_embedded = |value: Value, constraints: &Keyword| {
        types::dump_to_embedded(&"keyword".into(), value, constraints)
    };
    assert_eq!(dump_embedded(map! { name: "hello", count: 42 }.into(), &constraints), dumped);
    assert_eq!(dump_embedded(kw! { foo: "bar" }.into(), &kw! {}), Ok(map! { foo: "bar" }.into()));
    assert_eq!(dump(kw! { count: 1 }, &constraints), Ok(map! { count: 1 }.into()));
    assert_eq!(dump(kw! { foo: "bar" }, &kw! {}), Ok(map! { foo: "bar" }.into()));
    assert_eq!(dump(map! { foo: "bar" }, &kw! {}), Ok(map! { foo: "bar" }.into()));
    assert_eq!(dump((), &constraints), Ok(Value::Nil));
    assert_eq!(dump("invalid", &constraints), Err(TypeError::Invalid));
    assert_eq!(dump(123, &constraints), Err(TypeError::Invalid));
}

#[test]
fn round_trips_through_json() {
    let constraints = constraints(kw! { id: kw!{ type: "uuid_v7" }, data: kw!{ type: "binary" } });
    let value =
        Value::from(kw! { id: ash::uuid::generate_v7(), data: Value::binary([1, 254, 207]) });
    let dumped = dump(value.clone(), &constraints).unwrap();
    assert_eq!(stored(through_json(&dumped), &constraints), Ok(value));
}

#[test]
fn requires_fields() {
    let error = types::init(&"keyword".into(), kw! {}).unwrap_err();
    assert_eq!(error.message_text(), "required :fields option not found, received options: []");
}

#[test]
fn generates_valid_keywords() {
    let constraints = metadata();
    let generator = types::generator(&"keyword".into(), &constraints).unwrap();
    for value in generator.sample_seeded(1, 20) {
        assert!(types::matches_type(&"keyword".into(), &value, &constraints));
    }
}

#[test]
fn embedded_resources_in_fields_are_created_with_their_action() {
    let nested = ash::resource::ResourceDsl::new("types_composite.KeywordEmbed")
        .tap(|dsl| dsl.embedded = true)
        .add(ash::resource::Attribute {
            public: true,
            default: Some("default".into()),
            ..ash::resource::Attribute::new("origin", "string")
        })
        .build()
        .unwrap();
    let constraints = constraints(kw! { nested: kw!{ type: nested } });
    let value = cast(map! { ("nested"): map!{} }, &constraints).unwrap();
    let nested_value = value.as_keyword().unwrap().fetch("nested");
    assert_eq!(nested_value.as_record().unwrap()["origin"], "default".into());
    assert!(cast(map! { ("nested"): map!{ ("unknown"): 1 } }, &constraints).is_err());
}
