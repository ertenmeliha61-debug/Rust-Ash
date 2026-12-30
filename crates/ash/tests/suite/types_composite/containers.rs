//! What maps, keywords, structs and tuples have in common.

use super::*;
use ash::types::TypeLoadContext;
use ash::types::typed_struct::define_struct;
use ash::value::StructValue;
use ash::{Map, atom, kw, map};

const TYPES: [&str; 4] = ["map", "keyword", "struct", "tuple"];
/// The struct of the fields that a test declares.
const STRUCT: &str = "types_composite.Container";

fn constraints(type_: &str, fields: Keyword) -> Keyword {
    let mut constraints = kw! { fields: fields };
    if type_ == "struct" {
        constraints = constraints.with("instance_of", STRUCT);
    }
    init(type_, constraints)
}
/// A value of the type with the fields, in the order that they are declared in.
fn value(type_: &str, fields: Keyword) -> Value {
    match type_ {
        "map" => as_map(fields).into(),
        "keyword" => fields.into(),
        "tuple" => Value::tuple(fields.0.into_iter().map(|(_, value)| value).collect::<Vec<_>>()),
        _ => {
            let mut struct_ = StructValue::new(STRUCT);
            struct_.fields = fields.0.into_iter().collect();
            struct_.into()
        }
    }
}
fn as_map(fields: Keyword) -> Map {
    fields.0.into_iter().map(|(name, value)| (Value::Atom(name), value)).collect()
}
type Convert = fn(&TypeRef, Value, &Keyword) -> TypeResult;
/// How values get into the data layer and back, on their own and as a part of something else.
const STORAGE: [(Convert, Convert); 2] = [
    (types::dump_to_native, types::cast_stored),
    (types::dump_to_embedded, types::cast_from_embedded),
];

#[test]
fn stored_fields_have_the_embedded_format() {
    for type_ in TYPES {
        let fields = kw! { name: kw!{ type: dump_test() }, count: kw!{ type: "integer" } };
        let constraints = constraints(type_, fields);
        let original = value(type_, kw! { name: "hello", count: 42 });
        let stored = Value::from(map! { name: "embedded:hello", count: 42 });
        for (dump, load) in STORAGE {
            let dumped = dump(&type_.into(), original.clone(), &constraints);
            assert_eq!(dumped, Ok(stored.clone()), "{type_}");
            for stored in [stored.clone(), string_keys(&stored)] {
                let loaded = load(&type_.into(), stored, &constraints);
                assert_eq!(loaded, Ok(original.clone()), "{type_}");
            }
            for convert in [dump, load] {
                assert_eq!(convert(&type_.into(), Value::Nil, &constraints), Ok(Value::Nil));
                for invalid in [Value::from("string"), 123.into()] {
                    let result = convert(&type_.into(), invalid, &constraints);
                    assert_eq!(result, Err(TypeError::Invalid), "{type_}");
                }
            }
        }
    }
}

#[test]
fn values_are_the_same_after_they_were_stored() {
    let plain = kw! { name: "hello", count: 42 };
    let binary = Value::binary([1, 158, 179, 13, 254, 207]);
    let bytes = kw! { id: ash::uuid::generate_v7(), data: binary };
    for type_ in TYPES {
        for (fields, input) in [
            (kw! { name: kw!{ type: "string" }, count: kw!{ type: "integer" } }, &plain),
            (kw! { id: kw!{ type: "uuid_v7" }, data: kw!{ type: "binary" } }, &bytes),
        ] {
            let constraints = constraints(type_, fields);
            let original = value(type_, input.clone());
            for (dump, load) in STORAGE {
                let dumped = dump(&type_.into(), original.clone(), &constraints).unwrap();
                for stored in [dumped.clone(), string_keys(&dumped), through_json(&dumped)] {
                    let loaded = load(&type_.into(), stored, &constraints);
                    assert_eq!(loaded, Ok(original.clone()), "{type_}");
                }
            }
        }
    }
}

#[test]
fn only_the_given_fields_of_maps_are_stored() {
    let fields = || kw! { name: kw!{ type: "string" }, age: kw!{ type: "integer" } };
    for (dump, _) in STORAGE {
        for type_ in ["map", "keyword"] {
            let dump = |fields: Keyword, constraints: &Keyword| {
                dump(&type_.into(), value(type_, fields), constraints)
            };
            let given = kw! { name: "hello" };
            let constraints = constraints(type_, fields());
            assert_eq!(dump(given.clone(), &constraints), Ok(as_map(given.clone()).into()));
            let extra = kw! { name: "hello", extra: "dropped" };
            assert_eq!(dump(extra, &constraints), Ok(as_map(given).into()));
        }
        // The fields of structs and tuples always are there
        let defined = "types_composite.DefinedContainer";
        define_struct(defined, [(atom!("name"), Value::Nil), (atom!("age"), Value::Nil)].into());
        let of_struct = init("struct", kw! { fields: fields(), instance_of: defined });
        for (type_, constraints) in
            [("struct", of_struct), ("tuple", constraints("tuple", fields()))]
        {
            let given = map! { ("name"): "hello" };
            let given = types::cast(&type_.into(), given.into(), &constraints).unwrap();
            let dumped = dump(&type_.into(), given, &constraints);
            assert_eq!(dumped, Ok(map! { name: "hello", age: () }.into()), "{type_}");
        }
    }
}

/// Checks which fields have an error, and a part of each message. Tuples have no missing fields.
fn assert_errors(fields: Keyword, input: Keyword, expected: &[(&str, &str)]) {
    for type_ in ["map", "keyword", "struct"] {
        let constraints = constraints(type_, fields.clone());
        let shape = if type_ == "keyword" { "keyword" } else { "map" };
        let input = value(shape, input.clone());
        let direct = types::apply_constraints(&type_.into(), input.clone(), &constraints);
        let cast = types::cast(&type_.into(), input, &constraints);
        for result in [direct, cast] {
            let errors = details(result.unwrap_err());
            assert_eq!(errors.len(), expected.len(), "{type_}: {errors:?}");
            for (error, (field, message)) in errors.iter().zip(expected) {
                assert_eq!(error.vars.fetch("field"), Value::atom(*field), "{type_}");
                assert!(error.message.contains(message), "{type_}: {}", error.message);
            }
        }
    }
}

#[test]
fn every_error_is_reported() {
    let email = || kw! { type: "string", "allow_nil?": false, constraints: kw!{ match: "@" } };
    let person = kw! {
        name: kw!{ type: "string", "allow_nil?": false, constraints: kw!{ min_length: 3 } },
        age: kw!{ type: "integer", "allow_nil?": false, constraints: kw!{ min: 0, max: 150 } },
        email: email(),
    };
    assert_errors(
        person,
        kw! { name: "ab", age: -5, email: "invalid" },
        &[("name", "length"), ("age", "greater than"), ("email", "must match")],
    );
    let mixed = kw! {
        required_string: kw!{ type: "string", "allow_nil?": false },
        positive_int: kw!{ type: "integer", constraints: kw!{ min: 1 } },
        valid_email: email(),
        optional_field: kw!{ type: "string" },
    };
    assert_errors(
        mixed,
        kw! { positive_int: 0, valid_email: "no-at-sign" },
        &[
            ("required_string", "field must be present"),
            ("positive_int", "greater than"),
            ("valid_email", "must match"),
        ],
    );
    let failing_casts = kw! {
        required_field: kw!{ type: "string", "allow_nil?": false },
        integer_field: kw!{ type: "integer", "allow_nil?": false },
        boolean_field: kw!{ type: "boolean" },
    };
    assert_errors(
        failing_casts,
        kw! { integer_field: "not_an_integer", boolean_field: "not_a_boolean" },
        &[
            ("required_field", "field must be present"),
            ("integer_field", "is invalid"),
            ("boolean_field", "is invalid"),
        ],
    );
}

#[test]
fn fields_have_unique_names() {
    let string = || Value::from(kw! { type: "string" });
    for type_ in TYPES {
        let twice = Keyword(vec![(atom!("a"), string()), (atom!("a"), string())]);
        let given = kw! { fields: twice, instance_of: STRUCT };
        let given = if type_ == "struct" { given } else { given.take(&["fields"]) };
        let error = types::init(&type_.into(), given).unwrap_err().message_text();
        assert_eq!(error, "fields must have unique names, got duplicates `[:a]`", "{type_}");
    }
}

#[test]
fn only_declared_fields_can_be_loaded() {
    for type_ in ["map", "keyword", "tuple"] {
        let constraints = constraints(type_, kw! { foo: kw!{ type: "string" } });
        let values = vec![value(type_, kw! { foo: "bar" })];
        let context = TypeLoadContext::default();
        let type_ = TypeRef::from(type_).module().unwrap();
        let error = type_.load(values, &"unknown".into(), &constraints, &context);
        let message = error.unwrap_err().message_text();
        assert!(message.starts_with("cannot load [:unknown]"), "{message}");
    }
}
