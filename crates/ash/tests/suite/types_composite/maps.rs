use super::*;
use ash::{atom, kw, list, map};

fn fields(fields: Keyword) -> Keyword {
    init("map", kw! { fields: fields })
}
fn strings_and_counts() -> Keyword {
    fields(kw! { name: kw!{ type: "string" }, count: kw!{ type: "integer" } })
}
fn metadata() -> Keyword {
    fields(kw! {
        foo: kw!{ type: atom!("string"), "allow_nil?": false },
        integer_min_0: kw!{ type: atom!("integer"), constraints: kw!{ min: 0 } },
        string_min_3: kw!{ type: atom!("string"), constraints: kw!{ min_length: 3 } },
        string_max_3: kw!{ type: atom!("string"), constraints: kw!{ max_length: 3 } },
        string_match: kw!{ type: atom!("string"), constraints: kw!{ match: "a_A" } },
    })
}
fn cast(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast(&"map".into(), value.into(), constraints)
}
fn stored(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_stored(&"map".into(), value.into(), constraints)
}
fn from_embedded(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_from_embedded(&"map".into(), value.into(), constraints)
}
fn dump(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_native(&"map".into(), value.into(), constraints)
}
fn dump_embedded(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_embedded(&"map".into(), value.into(), constraints)
}

#[test]
fn casts_fields_and_drops_the_others() {
    let constraints = metadata();
    let input = map! { foo: "bar", integer_min_0: "2" };
    assert_eq!(cast(input, &constraints), Ok(map! { foo: "bar", integer_min_0: 2 }.into()));
    let input = map! { ("integer_min_0"): (), foo: "bar" };
    assert_eq!(cast(input, &constraints), Ok(map! { foo: "bar", integer_min_0: () }.into()));
    let input = map! { ("foo"): "bar", extra: "field" };
    assert_eq!(cast(input, &constraints), Ok(map! { foo: "bar" }.into()));
    assert_eq!(cast((), &constraints), Ok(Value::Nil));
    assert_eq!(cast("", &constraints), Ok(Value::Nil));
}

#[test]
fn maps_without_fields_are_left_as_they_are() {
    let constraints = init("map", kw! {});
    let input = map! { extra: "field", ("other"): 1 };
    assert_eq!(cast(input.clone(), &constraints), Ok(input.into()));
}

#[test]
fn casts_json() {
    let constraints = init("map", kw! {});
    assert_eq!(cast(r#"{"a": [1, null]}"#, &constraints), {
        Ok(map! { ("a"): list![1, ()] }.into())
    });
    assert_eq!(cast("nope", &constraints), Err(TypeError::Invalid));
    assert_eq!(cast("1", &constraints), Err(TypeError::Invalid));
    assert_eq!(cast(1, &constraints), Err(TypeError::Invalid));
}

#[test]
fn reports_missing_and_nil_fields() {
    let constraints = metadata();
    assert_eq!(
        details(cast(map! { integer_min_0: 1 }, &constraints).unwrap_err()),
        [detail("field must be present", kw! { field: atom!("foo") })]
    );
    assert_eq!(
        details(cast(map! { ("foo"): "", integer_min_0: "2" }, &constraints).unwrap_err()),
        [detail("value must not be nil", kw! { field: atom!("foo") })]
    );
}

#[test]
fn reports_the_errors_of_every_field() {
    let input = map! {
        integer_min_0: -5, string_min_3: "ab", string_max_3: "abcde", string_match: "xyz",
    };
    let errors = details(cast(input, &metadata()).unwrap_err());
    let found: Vec<(String, &str)> =
        errors.iter().map(|e| (e.vars.fetch("field").to_string(), e.message.as_str())).collect();
    assert_eq!(
        found,
        [
            ("foo".into(), "field must be present"),
            ("integer_min_0".into(), "must be greater than or equal to %{min}"),
            ("string_min_3".into(), "length must be greater than or equal to %{min}"),
            ("string_max_3".into(), "length must be less than or equal to %{max}"),
            ("string_match".into(), "must match the pattern %{regex}"),
        ]
    );
    assert_eq!(errors[1].vars.fetch("min"), Value::Int(0));
    assert_eq!(errors[2].vars.fetch("min"), Value::Int(3));
    assert_eq!(errors[3].vars.fetch("max"), Value::Int(3));
    assert_eq!(errors[4].vars.fetch("regex"), "~r/a_A/".into());
}

#[test]
fn stored_nil_values_are_dropped_unless_preserved() {
    let constraints = fields(kw! { foo: kw!{ type: "string" } });
    assert_eq!(stored(map! { ("foo"): "bar" }, &constraints), Ok(map! { foo: "bar" }.into()));
    let input = map! { ("foo"): () };
    assert_eq!(stored(input.clone(), &constraints), Ok(map! {}.into()));
    assert_eq!(from_embedded(input.clone(), &constraints), Ok(map! {}.into()));
    assert_eq!(dump(input.clone(), &constraints), Ok(map! {}.into()));
    assert_eq!(dump_embedded(input.clone(), &constraints), Ok(map! {}.into()));

    let preserving = init(
        "map",
        kw! { fields: kw!{ foo: kw!{ type: "string" } }, "preserve_nil_values?": true },
    );
    assert_eq!(stored(input.clone(), &preserving), Ok(map! { foo: () }.into()));
    assert_eq!(from_embedded(input.clone(), &preserving), Ok(map! { foo: () }.into()));
    assert_eq!(dump(input.clone(), &preserving), Ok(map! { foo: () }.into()));
    assert_eq!(dump_embedded(input, &preserving), Ok(map! { foo: () }.into()));
}

#[test]
fn dumps_and_loads_fields_in_the_embedded_format() {
    let constraints = fields(kw! { name: kw!{ type: dump_test() }, count: kw!{ type: "integer" } });
    let dumped = map! { name: "embedded:hello", count: 42 };
    for input in [
        map! { name: "hello", count: 42, extra: "dropped" },
        map! { ("name"): "hello", ("count"): 42 },
    ] {
        assert_eq!(dump(input.clone(), &constraints), Ok(dumped.clone().into()));
        assert_eq!(dump_embedded(input, &constraints), Ok(dumped.clone().into()));
    }
    for input in [Value::from(&dumped), string_keys(&dumped.into())] {
        let loaded = Ok(map! { name: "hello", count: 42 }.into());
        assert_eq!(stored(input.clone(), &constraints), loaded);
        assert_eq!(from_embedded(input, &constraints), loaded);
    }
    assert_eq!(dump(map! { name: "a" }, &constraints), Ok(map! { name: "embedded:a" }.into()));
    assert_eq!(dump((), &constraints), Ok(Value::Nil));
    assert_eq!(from_embedded((), &constraints), Ok(Value::Nil));
    for value in [Value::from("string"), Value::from(123)] {
        assert_eq!(dump(value.clone(), &constraints), Err(TypeError::Invalid));
        assert_eq!(dump_embedded(value.clone(), &constraints), Err(TypeError::Invalid));
        assert_eq!(from_embedded(value, &constraints), Err(TypeError::Invalid));
    }
}

#[test]
fn without_fields_everything_is_stored() {
    let constraints = init("map", kw! {});
    let value = map! { anything: "goes" };
    assert_eq!(dump(value.clone(), &constraints), Ok(value.clone().into()));
    assert_eq!(dump_embedded(value.clone(), &constraints), Ok(value.clone().into()));
    for convert in [dump, dump_embedded, from_embedded] {
        assert_eq!(convert(Value::Nil, &constraints), Ok(Value::Nil));
    }
    assert_eq!(from_embedded(value.clone(), &constraints), Ok(value.into()));
}

#[test]
fn dumped_maps_can_be_encoded_as_json() {
    let constraints = fields(
        kw! { previous: kw!{ type: "uuid_v7", "allow_nil?": false }, data: kw!{ type: "binary" } },
    );
    let value = map! { previous: ash::uuid::generate_v7(), data: Value::binary([1, 158, 179, 13, 254, 207]) };
    let cast = cast(value.clone(), &constraints).unwrap();
    let dumped = dump(cast, &constraints).unwrap();
    assert_eq!(stored(through_json(&dumped), &constraints), Ok(value.into()));
}

#[test]
fn round_trips() {
    let constraints = strings_and_counts();
    let original = Value::from(map! { name: "hello", count: 42 });
    let native = dump(original.clone(), &constraints).unwrap();
    assert_eq!(stored(native.clone(), &constraints), Ok(original.clone()));
    assert_eq!(stored(string_keys(&native), &constraints), Ok(original.clone()));
    let embedded = dump_embedded(original.clone(), &constraints).unwrap();
    assert_eq!(from_embedded(embedded.clone(), &constraints), Ok(original.clone()));
    assert_eq!(from_embedded(string_keys(&embedded), &constraints), Ok(original));
}

#[test]
fn complete_errors_get_the_field_or_a_path() {
    let constraints = fields(kw! { a: kw!{ type: exception_constraint() } });
    let TypeError::Errors(errors) = cast(map! { a: "x" }, &constraints).unwrap_err() else {
        panic!("expected complete errors")
    };
    assert_eq!(errors[0].get_field(), Some(atom!("a")));
    assert_eq!(errors[0].get_message(), Some("rejected"));

    let array = TypeRef::array("map");
    let constraints =
        init(&array, kw! { items: kw!{ fields: kw!{ a: kw!{ type: exception_constraint() } } } });
    let value = list![map! { a: "x" }];
    let error = types::apply_constraints(&array, value, &constraints).unwrap_err();
    let TypeError::Errors(errors) = error else { panic!("expected complete errors") };
    assert_eq!(errors[0].get_field(), Some(atom!("a")));
    assert_eq!(errors[0].path(), [Value::Int(0)]);

    let constraints = fields(kw! { a: kw!{ type: runtime_error() } });
    let TypeError::Errors(errors) = cast(map! { a: "x" }, &constraints).unwrap_err() else {
        panic!("expected complete errors")
    };
    assert_eq!(errors[0].kind(), ErrorKind::UnknownError);
    assert_eq!(errors[0].get_field(), Some(atom!("a")));
}

#[test]
fn different_kinds_of_errors_are_collected() {
    let constraints =
        fields(kw! { a: kw!{ type: exception_constraint() }, b: kw!{ type: "integer" } });
    let error = cast(map! { a: "x", b: "y" }, &constraints).unwrap_err();
    assert_eq!(error.clone().into_details().len(), 2);
    let errors =
        types::errors_for_field(error, atom!("data"), ErrorKind::InvalidArgument, Some(&1.into()));
    assert_eq!(errors[0].kind(), ErrorKind::InvalidAttribute);
    assert_eq!(errors[1].kind(), ErrorKind::InvalidArgument);
    assert_eq!(errors[1].get_field(), Some(atom!("b")));
    assert!(errors.iter().all(|error| error.path() == [Value::atom("data")]));
}

#[test]
fn nested_errors_keep_their_field_and_get_a_path() {
    let constraints = fields(kw! { outer: kw!{ type: fields_constraint() } });
    let errors = details(cast(map! { outer: "x" }, &constraints).unwrap_err());
    let expected = kw! { fields: list![atom!("inner")], path: list![atom!("outer")] };
    assert_eq!(errors, [detail("rejected", expected)]);

    let inner = kw! { fields: kw!{ inner: kw!{ type: "integer", constraints: kw!{ min: 5 } } } };
    let constraints = fields(kw! { outer: kw!{ type: "map", constraints: inner } });
    let errors = details(cast(map! { outer: map!{ inner: 1 } }, &constraints).unwrap_err());
    assert_eq!(errors[0].vars.fetch("field"), Value::atom("inner"));
    assert_eq!(errors[0].vars.fetch("path"), list![atom!("outer")]);
    assert_eq!(errors[0].vars.fetch("min"), Value::Int(5));
}

#[test]
fn cast_errors_name_the_field() {
    let constraints = fields(kw! { a: kw!{ type: "integer" } });
    assert_eq!(
        details(cast(map! { a: "x" }, &constraints).unwrap_err()),
        [detail("is invalid", kw! { field: atom!("a"), value: "x" })]
    );
    let constraints = fields(kw! { a: kw!{ type: text_constraint() } });
    assert_eq!(
        details(cast(map! { a: "x" }, &constraints).unwrap_err()),
        [detail("too_long", kw! { field: atom!("a"), value: "x" })]
    );
    let constraints = fields(kw! { a: kw!{ type: TypeRef::array("integer") } });
    let errors = details(cast(map! { a: list!["x"] }, &constraints).unwrap_err());
    assert_eq!(errors[0].message, "is invalid");
    assert_eq!(errors[0].vars.fetch("field"), Value::atom("a"));
    assert_eq!(errors[0].vars.fetch("path"), list![0]);
}

#[test]
fn invalid_field_declarations() {
    let message =
        |constraints: Keyword| types::init(&"map".into(), constraints).unwrap_err().message_text();
    assert_eq!(
        types::MapType.init(kw! { fields: map!{ a: 1 } }),
        Err("fields must be a list, got `%{a: 1}`".into())
    );
    assert_eq!(
        message(kw! { fields: kw!{ a: kw!{ type: "string", instance_of: "x" } } }),
        "unknown options [:instance_of], valid options are: \
         [:type, :allow_nil?, :description, :labels, :constraints, :init?] (in options [:fields, :a])"
    );
    assert_eq!(
        message(kw! { fields: kw!{ a: kw!{ type: "string" } }, something: atom!("invalid") }),
        "unknown options [:something], valid options are: [:preserve_nil_values?, :fields]"
    );
    let nested = kw! { type: "string", constraints: kw!{ something: atom!("invalid") } };
    assert_eq!(
        message(kw! { fields: kw!{ a: nested } }),
        "unknown options [:something], valid options are: \
         [:max_length, :min_length, :length_count, :match, :trim?, :allow_empty?]"
    );
    assert_eq!(
        message(kw! { fields: kw!{ a: kw!{ description: "x" } } }),
        "required :type option not found, received options: [:description] \
         (in options [:fields, :a])"
    );
    let string = || Value::from(kw! { type: "string" });
    let twice = Keyword(vec![(atom!("a"), string()), (atom!("a"), string())]);
    assert_eq!(
        message(kw! { fields: twice }),
        "fields must have unique names, got duplicates `[:a]`"
    );
}

#[test]
fn field_constraints_are_initialized() {
    let constraints = fields(kw! {
        a: kw!{ type: atom!("string") },
        b: kw!{ type: atom!("string"), "init?": false },
    });
    let fields = constraints.get_keyword("fields").unwrap();
    let a = fields.get_keyword("a").unwrap();
    assert_eq!(a.fetch("type"), Value::Type("string".into()));
    assert_eq!(a.fetch("allow_nil?"), Value::Bool(true));
    assert_eq!(a.get_keyword("constraints").unwrap().fetch("trim?"), Value::Bool(true));
    assert!(fields.get_keyword("b").unwrap().get_keyword("constraints").unwrap().is_empty());
}

#[test]
fn generates_valid_maps() {
    let constraints = fields(kw! {
        name: kw!{ type: "string", "allow_nil?": false, constraints: kw!{ min_length: 1 } },
        age: kw!{ type: "integer", constraints: kw!{ min: 0, max: 5 } },
    });
    let generator = types::generator(&"map".into(), &constraints).unwrap();
    let values = generator.sample_seeded(1, 50);
    for value in &values {
        cast(value.clone(), &constraints).unwrap();
    }
    assert!(values.iter().any(|value| value.get_field("age").is_none()));
    assert!(values.iter().any(|value| value.get_field("age").is_some()));
}
