use super::*;
use ash::{atom, kw, list, map};

fn union(types: Keyword) -> Keyword {
    init("union", kw! { types: types })
}
fn with_storage(storage: &str, types: Keyword) -> Keyword {
    init("union", kw! { storage: Atom::new(storage), types: types })
}
fn tagged_maps() -> Keyword {
    kw! {
        foo: kw!{ type: "map", tag: atom!("type"), tag_value: atom!("foo") },
        bar: kw!{ type: "map", tag: atom!("type"), tag_value: atom!("bar") },
    }
}
fn cast(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_input(&"union".into(), value.into(), constraints)
}
fn dump(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_native(&"union".into(), value.into(), constraints)
}
fn stored(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_stored(&"union".into(), value.into(), constraints)
}
fn message(error: TypeError) -> String {
    details(error)[0].message.clone()
}

#[test]
fn the_first_member_that_fits_wins() {
    let constraints = union(kw! {
        int: kw!{ type: "integer", constraints: kw!{ max: 10 } },
        string: kw!{ type: "string" },
    });
    assert_eq!(cast(1, &constraints), Ok(Value::union("int", 1)));
    assert_eq!(cast("1", &constraints), Ok(Value::union("int", 1)));
    assert_eq!(cast("a", &constraints), Ok(Value::union("string", "a")));
    assert_eq!(cast((), &constraints), Ok(Value::Nil));
    let expected = "No union type matched\n  string: \"is invalid\"\n  \
                    int: [[message: \"must be less than or equal to %{max}\", max: 10]]";
    assert_eq!(message(cast(11, &constraints).unwrap_err()), expected);

    let constraints = union(kw! { id: kw!{ type: "uuid" }, slug: kw!{ type: "string" } });
    let uuid = ash::uuid::generate();
    assert_eq!(cast(uuid.clone(), &constraints), Ok(Value::union("id", uuid)));
}

#[test]
fn tags_select_the_member() {
    let constraints = union(tagged_maps());
    let input = map! { type: atom!("foo"), bar: 1 };
    assert_eq!(cast(input.clone(), &constraints), Ok(Value::union("foo", input)));
    let input = map! { ("type"): "bar", bar: 1 };
    assert_eq!(cast(input.clone(), &constraints), Ok(Value::union("bar", input)));
    let error = message(cast(map! { type: atom!("baz") }, &constraints).unwrap_err());
    let expected = "No union type matched\n  bar: \"type does not equal bar\"\n  \
                    foo: \"type does not equal foo\"";
    assert_eq!(error, expected);
    let error = message(cast(1, &constraints).unwrap_err());
    assert!(error.ends_with("foo: \"is not a map\""), "{error}");
}

#[test]
fn tags_can_be_left_out_of_the_value() {
    let fields = kw! { fields: kw!{ count: kw!{ type: "integer", constraints: kw!{ min: 1 } } } };
    let constraints = union(kw! {
        foo: kw!{
            type: "map", tag: atom!("type"), tag_value: "foo", "cast_tag?": false,
            constraints: fields,
        },
        any: kw!{ type: "map", tag: atom!("type"), tag_value: (), "cast_tag?": false },
        text: kw!{ type: "string" },
    });
    let input = map! { ("type"): "foo", ("count"): "2" };
    assert_eq!(cast(input, &constraints), Ok(Value::union("foo", map! { count: 2 })));
    // The error of the member with the right tag is reported as it is.
    let error = details(cast(map! { type: "foo", count: 0 }, &constraints).unwrap_err());
    assert_eq!(error[0].vars.fetch("field"), Value::atom("count"));
    // A tag of `nil` matches input without the tag.
    let input = map! { other: 1 };
    assert_eq!(cast(input.clone(), &constraints), Ok(Value::union("any", input)));
    assert_eq!(cast("hello", &constraints), Ok(Value::union("text", "hello")));
}

#[test]
fn input_can_name_the_member() {
    let constraints = union(kw! { int: kw!{ type: "integer" }, text: kw!{ type: "string" } });
    let ten = Ok(Value::union("text", "10"));
    assert_eq!(cast("10", &constraints), Ok(Value::union("int", 10)));
    assert_eq!(cast(Value::union("text", "10"), &constraints), ten);
    let input = map! { ("_union_type"): "text", ("_union_value"): "10" };
    assert_eq!(cast(input, &constraints), ten);
    assert_eq!(cast(Value::union("int", "x"), &constraints), Err(TypeError::Invalid));

    let constraints = union(tagged_maps());
    let input = map! { ("_union_type"): "bar", ("content"): "Hello" };
    let expected = Value::union("bar", map! { ("content"): "Hello" });
    assert_eq!(cast(input, &constraints), Ok(expected));
}

#[test]
fn stores_type_and_value() {
    let constraints = union(kw! {
        custom: kw!{ type: dump_test() }, int: kw!{ type: "integer" }, bin: kw!{ type: "binary" },
    });
    let value = Value::union("custom", "hello");
    let dumped = map! { ("type"): atom!("custom"), ("value"): "embedded:hello" };
    assert_eq!(dump(value.clone(), &constraints), Ok(dumped.clone().into()));
    let embedded = types::dump_to_embedded(&"union".into(), value.clone(), &constraints);
    assert_eq!(embedded, Ok(dumped.into()));
    let input = map! { ("type"): "custom", ("value"): "embedded:hello" };
    assert_eq!(stored(input.clone(), &constraints), Ok(value.clone()));
    let loaded = types::cast_from_embedded(&"union".into(), input.into(), &constraints);
    assert_eq!(loaded, Ok(value));

    // Both formats are the same
    let int = Value::union("int", 42);
    for dump in [types::dump_to_native, types::dump_to_embedded] {
        let dumped = dump(&"union".into(), int.clone(), &constraints).unwrap();
        for load in [types::cast_stored, types::cast_from_embedded] {
            assert_eq!(load(&"union".into(), dumped.clone(), &constraints), Ok(int.clone()));
        }
    }
    let converters = [
        types::dump_to_native,
        types::dump_to_embedded,
        types::cast_stored,
        types::cast_from_embedded,
    ];
    for convert in converters {
        assert_eq!(convert(&"union".into(), Value::Nil, &constraints), Ok(Value::Nil));
        let error = convert(&"union".into(), "string".into(), &constraints);
        assert_eq!(error, Err(TypeError::Invalid));
    }

    let binary = Value::union("bin", Value::binary([1, 158, 207]));
    let dumped = dump(binary.clone(), &constraints).unwrap();
    assert_eq!(stored(through_json(&dumped), &constraints), Ok(binary));

    let unknown = map! { ("type"): "never_a_member", ("value"): 1 };
    assert_eq!(stored(unknown, &constraints), Err(TypeError::Invalid));
}

#[test]
fn stores_maps_with_tags() {
    let constraints = with_storage("map_with_tag", tagged_maps());
    let value = cast(map! { type: atom!("foo"), bar: 1 }, &constraints).unwrap();
    let dumped = Value::from(map! { type: atom!("foo"), bar: 1 });
    assert_eq!(dump(value.clone(), &constraints), Ok(dumped.clone()));
    let embedded = types::dump_to_embedded(&"union".into(), value.clone(), &constraints);
    assert_eq!(embedded, Ok(dumped.clone()));
    for load in [types::cast_stored, types::cast_from_embedded] {
        let input = map! { ("type"): "foo", ("data"): "test" };
        let loaded = load(&"union".into(), input.into(), &constraints).unwrap();
        assert_eq!(loaded.as_union().unwrap().type_name, atom!("foo"));
    }
    // Unless the storage says so, the type is stored next to the value
    let explicit = map! { ("type"): atom!("foo"), ("value"): dumped };
    assert_eq!(dump(value, &union(tagged_maps())), Ok(explicit.into()));
    assert_eq!(stored(map! { ("type"): "baz" }, &constraints), Err(TypeError::Invalid));

    let untagged = with_storage("map_with_tag", kw! { foo: kw!{ type: "map" } });
    let error = dump(Value::union("foo", map! {}), &untagged).unwrap_err();
    assert!(format!("{error:?}").contains("Found a type without a tag"));
}

/// Otherwise a value could turn into another member when it is loaded.
#[test]
fn the_tag_of_the_member_is_stored() {
    let constraints = with_storage(
        "map_with_tag",
        kw! {
            user: kw!{ type: "map", tag: atom!("type"), tag_value: "user" },
            admin: kw!{ type: "map", tag: atom!("type"), tag_value: "admin" },
        },
    );
    let input = map! { ("_union_type"): "user", ("type"): "admin", ("name"): "eve" };
    let value = cast(input, &constraints).unwrap();
    assert_eq!(value.as_union().unwrap().type_name, atom!("user"));
    let loaded = stored(dump(value, &constraints).unwrap(), &constraints).unwrap();
    assert_eq!(loaded.as_union().unwrap().type_name, atom!("user"));
}

#[test]
fn changes_between_members() {
    let constraints = union(kw! { foo: kw!{ type: "integer" }, bar: kw!{ type: "string" } });
    let type_ = TypeRef::from("union");
    let (foo, bar) = (Value::union("foo", 1), Value::union("bar", "bar"));
    let prepare =
        |old: &Value, new: Value| types::prepare_change(&type_, old, new, &constraints).unwrap();
    assert_eq!(prepare(&foo, "bar".into()), bar);
    assert_eq!(prepare(&foo, "2".into()), Value::union("foo", 2));
    assert_eq!(prepare(&foo, bar.clone()), bar);
    assert_eq!(prepare(&Value::Nil, "bar".into()), bar);
    assert_eq!(prepare(&foo, Value::Nil), Value::Nil);
    assert_eq!(prepare(&foo, list![1]), list![1]);
    let handle =
        |old: &Value, new: Value| types::handle_change(&type_, old, new, &constraints).unwrap();
    assert_eq!(handle(&foo, bar.clone()), bar);
    assert_eq!(handle(&Value::Nil, bar.clone()), bar);
    assert_eq!(handle(&bar, Value::union("bar", "bar2")), Value::union("bar", "bar2"));
    assert_eq!(handle(&bar, Value::Nil), Value::union("bar", ()));
    assert_eq!(handle(&Value::Nil, Value::Nil), Value::Nil);
}

#[test]
fn members_are_compared_by_their_type() {
    let constraints = union(kw! { ci: kw!{ type: "ci_string" }, int: kw!{ type: "integer" } });
    let equal = |left, right| types::equal(&"union".into(), &left, &right, &constraints);
    let ci = |text: &str| Value::union("ci", Value::ci_string(text));
    assert!(equal(ci("A"), ci("a")));
    assert!(!equal(ci("A"), ci("b")));
    assert!(!equal(Value::union("int", 1), ci("1")));
    assert!(equal(Value::union("unknown", 1), Value::union("unknown", 1)));
    assert!(!types::simple_equality(&"union".into()));
}

#[test]
fn members_can_be_arrays() {
    let constraints = union(kw! {
        string: kw!{ type: "string" },
        strings: kw!{ type: TypeRef::array("string") },
        integers: kw!{ type: TypeRef::array("integer") },
    });
    assert_eq!(cast(list!["a"], &constraints), Ok(Value::union("strings", list!["a"])));
    let integers = Value::union("integers", list![1, 2]);
    assert_eq!(cast(integers.clone(), &constraints), Ok(integers.clone()));
    let dumped = dump(integers.clone(), &constraints).unwrap();
    assert_eq!(stored(through_json(&dumped), &constraints), Ok(integers));
}

#[test]
fn errors_in_arrays_have_a_path() {
    let array = TypeRef::array("union");
    let pattern = |pattern: &str| kw! { fields: kw!{ foo: kw!{ type: "string", constraints: kw!{ match: pattern } } } };
    let constraints = init(
        &array,
        kw! { items: kw!{ types: kw!{
            foo: kw!{ type: "map", tag: atom!("type"), tag_value: atom!("foo"), constraints: pattern("foo") },
        } } },
    );
    let input = list![map! { type: atom!("foo"), foo: "bar" }];
    let errors = details(types::cast_input(&array, input, &constraints).unwrap_err());
    assert_eq!(errors[0].message, "must match the pattern %{regex}");
    assert_eq!(errors[0].vars.fetch("field"), Value::atom("foo"));
    assert_eq!(errors[0].vars.fetch("index"), 0.into());
    assert_eq!(errors[0].vars.fetch("path"), list![0]);
}

#[test]
fn members_are_initialized() {
    let constraints = union(kw! {
        text: kw!{ type: atom!("string") },
        skipped: kw!{ type: atom!("string"), "init?": false },
    });
    assert_eq!(constraints.fetch("storage"), Value::atom("type_and_value"));
    assert_eq!(constraints.fetch("include_source?"), true.into());
    let types = constraints.get_keyword("types").unwrap();
    let nested = |name| types.get_keyword(name).unwrap().get_keyword("constraints").unwrap();
    assert_eq!(nested("text").fetch("trim?"), true.into());
    assert!(nested("skipped").is_empty());

    let message = |types: Value| {
        types::init(&"union".into(), kw! { types: types }).unwrap_err().message_text()
    };
    assert_eq!(message(1.into()), "types must be a list, got `1`");
    assert_eq!(
        message(kw! { a: kw!{ type: atom!("nope") } }.into()),
        "Unknown type in union type \"a\": :nope"
    );
    let invalid = kw! { a: kw!{ type: "string", constraints: kw!{ nope: 1 } } };
    assert!(message(invalid.into()).starts_with("unknown options [:nope]"));
}

#[test]
fn generates_members() {
    let constraints = union(kw! { int: kw!{ type: "integer" }, flag: kw!{ type: "boolean" } });
    let generator = types::generator(&"union".into(), &constraints).unwrap();
    for value in generator.sample_seeded(3, 20) {
        assert!(types::matches_type(&"union".into(), &value, &constraints), "{value:?}");
    }
}

/// Has two constraints that must be given, and one with a default.
struct Demanding;
impl Type for Demanding {
    fn name(&self) -> Atom {
        "types_composite.Demanding".into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Binary
    }
    fn constraints(&self) -> Vec<types::ConstraintSpec> {
        let integer = |name| types::ConstraintSpec::new(name, types::ConstraintKind::Integer, "");
        let required = |name| integer(name).required();
        vec![required("first"), required("second"), integer("defaulted").default(9001)]
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        match constraints.get_int("first") {
            Some(first) if first > 100 => Err("first is too high!".into()),
            _ => Ok(constraints),
        }
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}

#[test]
fn constraints_of_members_can_be_required() {
    let with = |given: Keyword| {
        let member = kw! { type: TypeRef::new(&Demanding), constraints: given };
        types::init(&"union".into(), kw! { types: kw!{ single: member } })
    };
    let error = |given: Keyword| with(given).unwrap_err().message_text();
    assert!(error(kw! { first: 1 }).starts_with("required :second option not found"));
    assert_eq!(error(kw! { first: 101, second: 2 }), "first is too high!");
    // Definitions with invalid members are refused
    for (given, message) in [
        (kw! { first: 1 }, "required :second option not found"),
        (kw! { first: 101, second: 2 }, "first is too high!"),
    ] {
        let member = kw! { type: TypeRef::new(&Demanding), constraints: given };
        let attribute = ash::resource::Attribute {
            constraints: kw! { types: kw!{ single: member } },
            ..ash::resource::Attribute::new("untagged", "union")
        };
        let resource = ash::resource::ResourceDsl::new("types_composite.FailingExample")
            .tap(|dsl| dsl.embedded = true)
            .add(attribute);
        let error = resource.build().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidDsl);
        assert!(error.message_text().contains(message), "{error}");
    }
    let constraints = with(kw! { first: 1, second: 2 }).unwrap();
    let member = constraints.get_keyword("types").unwrap().get_keyword("single").unwrap();
    assert_eq!(member.get_keyword("constraints").unwrap().get_int("defaulted"), Some(9001));

    // A new type can give them
    let def = types::new_type::NewTypeDef::new(
        "types_composite.Satisfied",
        || TypeRef::new(&Demanding),
        || kw! { first: 1, second: 2 },
    );
    let satisfied = TypeRef::from_dynamic(def.into_type());
    let constraints = union(kw! { single: kw!{ type: satisfied } });
    assert_eq!(cast(1, &constraints), Ok(Value::union("single", 1)));
}

/// Members can be structs that are not stored as such.
#[test]
fn stores_members_that_are_structs() {
    let fields = kw! { fields: kw!{ count: kw!{ type: "integer" } } };
    let constraints = fields.with("instance_of", atom!("types_composite.UnionStruct"));
    let constraints = union(kw! { baz: kw!{ type: "struct", constraints: constraints } });
    let loaded = stored(map! { ("type"): "baz", ("value"): map!{ ("count"): 42 } }, &constraints);
    let loaded = loaded.unwrap();
    let value = &loaded.as_union().unwrap().value;
    assert_eq!(value.as_struct().unwrap().name, atom!("types_composite.UnionStruct"));
    assert_eq!(value.field("count"), 42.into());
    let dumped = dump(loaded.clone(), &constraints).unwrap();
    assert_eq!(stored(through_json(&dumped), &constraints), Ok(loaded));
}
