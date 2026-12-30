//! Strings, atoms, UUIDs, binaries, and other types that are stored as text or bytes.

use super::*;
use ash::error::ErrorDetail;
use ash::expr::Expr;
use ash::types::builtin::{register_function, register_module};
use ash::types::{Atomic, StorageType};
use ash::value::{CiString, FunctionValue};
use ash::{Atom, DomainModule, ResourceModule, atom, domain, enum_type, new_type, resource};

fn check(type_: &str, value: &str, constraints: Keyword) -> TypeResult {
    types::cast(&TypeRef::from(type_), value.into(), &init(type_, constraints))
}

/// An "a" with a thousand accents: a single grapheme.
fn combining() -> String {
    format!("a{}", "\u{301}".repeat(1000))
}
fn count(unit: &str) -> Keyword {
    kw! { length_count: Value::atom(unit) }
}

mod string {
    use super::*;

    #[test]
    fn trimming_and_empty_values() {
        let cases = [
            (kw! {}, "foo".into(), Value::Nil),
            (kw! { "trim?": false }, "  foo  ".into(), Value::Nil),
            (kw! { "allow_empty?": true }, "foo".into(), Value::from("")),
            (kw! { "allow_empty?": true, "trim?": false }, "  foo  ".into(), Value::from(" ")),
        ];
        for (constraints, foo, blank) in cases {
            assert_eq!(check("string", "  foo  ", constraints.clone()), Ok(foo));
            assert_eq!(check("string", " ", constraints), Ok(blank));
        }
    }

    #[test]
    fn length() {
        let trimmed = kw! { min_length: 3, max_length: 6 };
        let untrimmed = trimmed.clone().with("trim?", false);
        for valid in ["123", "123456", " 123456 "] {
            assert!(check("string", valid, trimmed.clone()).is_ok());
        }
        for valid in [" 2 ", "123456", "  34  "] {
            assert!(check("string", valid, untrimmed.clone()).is_ok());
        }
        let too_short = ["length must be greater than or equal to 3"];
        assert_eq!(messages(check("string", "   45   ", trimmed.clone())), too_short);
        assert_eq!(messages(check("string", "12", untrimmed.clone())), too_short);
        let too_long = ["length must be less than or equal to 6"];
        assert_eq!(messages(check("string", "1234567", trimmed)), too_long);
        assert_eq!(messages(check("string", "   45   ", untrimmed)), too_long);
    }

    #[test]
    fn patterns() {
        let constraints = kw! { max_length: 3, match: r"^\d+$" };
        assert_eq!(check("string", "123", constraints.clone()), Ok("123".into()));
        // The regex does not run on strings that are too long
        assert_eq!(
            messages(check("string", "abcd", constraints.clone())),
            ["length must be less than or equal to 3"]
        );
        assert_eq!(
            messages(check("string", "abc", constraints)),
            [r"must match the pattern ~r/^\d+$/"]
        );
        let ignore_case = Value::tuple(["^a+$", "i"]);
        assert!(check("string", "aA", kw! { match: ignore_case }).is_ok());
    }

    #[test]
    fn units_of_length() {
        let text = combining();
        let max = |max: i32, unit| kw! { max_length: max }.merge(&count(unit));
        assert!(check("string", &text, max(2, "graphemes")).is_ok());
        assert!(check("string", &text, max(2, "codepoints")).is_err());
        assert!(check("string", &text, max(2, "bytes")).is_err());
        assert!(check("string", "héllo", max(5, "codepoints")).is_ok());
        assert!(check("string", "héllo", max(5, "bytes")).is_err());
        assert!(check("string", "héllo", max(6, "bytes")).is_ok());
        let min = kw! { min_length: 6 }.merge(&count("codepoints"));
        assert!(check("string", "héllo", min).is_err());
        // Codepoints, unless the configuration says otherwise
        for type_ in ["string", "ci_string"] {
            assert!(check(type_, &text, kw! { max_length: 2 }).is_err());
            assert!(check(type_, "héllo", kw! { max_length: 5 }).is_ok());
        }
    }

    #[test]
    fn casting() {
        let none = kw! {};
        assert_eq!(cast("string", atom!("title"), &none), Ok("title".into()));
        assert_eq!(cast("string", CiString::new("Foo"), &none), Ok("Foo".into()));
        assert_eq!(cast("string", Value::binary(*b"foo"), &none), Ok("foo".into()));
        assert_eq!(cast("string", Value::binary([255]), &none), Err(TypeError::Invalid));
        assert_eq!(cast("string", 1, &none), Err(TypeError::Invalid));
        for (value, text) in [
            (Value::from(10), "10"),
            (1.5.into(), "1.5"),
            (true.into(), "true"),
            (decimal("1.50"), "1.50"),
            (date("2020-01-31"), "2020-01-31"),
            (utc("2020-01-31T10:00:00Z"), "2020-01-31 10:00:00Z"),
        ] {
            assert_eq!(coerce("string", value, &none), Ok(text.into()));
        }
        assert_eq!(coerce("string", ash::map! {}, &none), Err("could not be coerced".into()));
    }

    #[test]
    fn atomics() {
        let string = TypeRef::from("string");
        let field = Expr::field("title");
        let cast = |value: Expr, constraints: Keyword| {
            types::cast_atomic(&string, value, &constraints).unwrap()
        };
        let max = kw! { max_length: 2 };
        let reason = |atomic| match atomic {
            Atomic::NotAtomic(reason) => reason,
            Atomic::Atomic(expr) => panic!("{expr:?} is atomic"),
        };
        let graphemes = max.clone().merge(&count("graphemes"));
        assert!(reason(cast(field.clone(), graphemes)).contains("graphemes"));
        let graphemes = kw! { min_length: 2 }.merge(&count("graphemes"));
        assert!(reason(cast(field.clone(), graphemes)).contains("graphemes"));
        assert!(reason(cast(field.clone(), kw! { match: "a" })).contains("`match`"));
        for constraints in [max.clone(), kw! {}, max.clone().merge(&count("bytes"))] {
            assert!(matches!(cast(field.clone(), constraints), Atomic::Atomic(_)));
        }
        assert_eq!(cast("ab".into(), max.clone()), Atomic::Atomic("ab".into()));

        let apply = |value: Expr| types::apply_atomic_constraints(&string, value, &max);
        assert_eq!(apply("ab".into()), Ok("ab".into()));
        assert!(apply("abc".into()).is_err());
        assert!(apply(combining().into()).is_err());
        assert!(apply(field).unwrap().is_expr());
    }

    #[test]
    fn generators_respect_the_constraints() {
        for type_ in ["string", "ci_string"] {
            for unit in ["graphemes", "codepoints", "bytes"] {
                for trim in [true, false] {
                    let constraints = kw! { min_length: 2, max_length: 5, "trim?": trim };
                    let constraints = init(type_, constraints.merge(&count(unit)));
                    for value in generate(&type_.into(), &constraints, 50) {
                        let result = apply(type_, value.clone(), &constraints);
                        assert!(result.is_ok(), "{value:?} violates {constraints:?}");
                    }
                }
            }
        }
    }
}

mod ci_string {
    use super::*;

    #[test]
    fn values_keep_their_case_but_compare_without_it() {
        let value = check("ci_string", "  Foo  ", kw! {}).unwrap();
        assert_eq!(value.as_str(), Some("Foo"));
        assert!(ash::comparable::equal(&value, &"fOO".into()));
        assert!(types::equal(&"ci_string".into(), &value, &"foo".into(), &kw! {}));
        assert_eq!(check("ci_string", " ", kw! {}), Ok(Value::Nil));
        assert_eq!(dump("ci_string", value, &kw! {}), Ok("Foo".into()));
    }

    #[test]
    fn constraints_are_the_same_as_for_strings() {
        for (constraints, foo, blank) in [
            (kw! {}, Some("Foo"), None),
            (kw! { "trim?": false }, Some("  Foo  "), None),
            (kw! { "allow_empty?": true }, Some("Foo"), Some("")),
            (kw! { "allow_empty?": true, "trim?": false }, Some("  Foo  "), Some(" ")),
        ] {
            let text = |input: &str| check("ci_string", input, constraints.clone()).unwrap();
            assert_eq!(text("  Foo  ").as_str(), foo);
            assert_eq!(text(" ").as_str(), blank);
        }
        let length = kw! { min_length: 3, max_length: 6 };
        let untrimmed = length.clone().with("trim?", false);
        for (constraints, valid, short, long) in
            [(length, " 123456 ", "   45   ", "1234567"), (untrimmed, " 2 ", "12", "   45   ")]
        {
            assert!(check("ci_string", valid, constraints.clone()).is_ok());
            let error = messages(check("ci_string", short, constraints.clone()));
            assert_eq!(error, ["length must be greater than or equal to 3"]);
            let error = messages(check("ci_string", long, constraints));
            assert_eq!(error, ["length must be less than or equal to 6"]);
        }
        let max = |unit| kw! { max_length: 2 }.merge(&count(unit));
        assert!(check("ci_string", &combining(), max("graphemes")).is_ok());
        for constraints in [max("codepoints"), max("bytes")] {
            assert!(check("ci_string", &combining(), constraints).is_err());
        }
        let five = |unit| check("ci_string", "héllo", kw! { max_length: 5 }.merge(&count(unit)));
        assert!(five("codepoints").is_ok() && five("bytes").is_err());
    }

    #[test]
    fn casing() {
        let upper = kw! { casing: atom!("upper"), max_length: 3 };
        assert_eq!(check("ci_string", "foo", upper.clone()).unwrap().as_str(), Some("FOO"));
        // Three characters, but six after folding
        assert!(check("ci_string", "ßßß", upper).is_err());
        let lower = kw! { casing: atom!("lower") };
        assert_eq!(check("ci_string", "FOO", lower).unwrap().as_str(), Some("foo"));
    }

    #[test]
    fn patterns() {
        let constraints = kw! { match: Value::tuple(["^string_[a-z]+$", "i"]) };
        assert!(check("ci_string", "string_a", constraints.clone()).is_ok());
        for invalid in ["string_1", "string"] {
            assert!(check("ci_string", invalid, constraints.clone()).is_err());
        }
    }
}

mod atoms {
    use super::*;

    #[test]
    fn one_of() {
        let constraints = kw! { one_of: list![atom!("value_a"), atom!("value_b")] };
        assert_eq!(check("atom", "value_a", constraints.clone()), Ok(Value::atom("value_a")));
        let _ = Atom::new("value_c");
        assert_eq!(
            check("atom", "value_c", constraints),
            Err(TypeError::Details(vec![ErrorDetail {
                message: "atom must be one of %{atom_list}, got: %{value}".into(),
                vars: kw! { atom_list: "value_a, value_b", value: atom!("value_c") },
            }]))
        );
    }

    #[test]
    fn input_does_not_create_atoms() {
        let unknown = "scalar_test_this_atom_does_not_exist";
        assert_eq!(cast("atom", unknown, &kw! {}), Err(TypeError::Invalid));
        assert_eq!(coerce("atom", unknown, &kw! {}), Ok(unknown.into()));
        assert_eq!(Atom::existing(unknown), None);
        let created = cast("atom", unknown, &kw! { "unsafe_to_atom?": true });
        assert_eq!(created, Ok(Value::Atom(Atom::existing(unknown).unwrap())));
        let stored = "scalar_test_this_atom_is_only_stored";
        assert_eq!(load("atom", stored, &kw! {}), Err(TypeError::Invalid));
        let loaded = load("atom", stored, &kw! { "unsafe_to_atom?": true });
        assert_eq!(loaded, Ok(Value::Atom(Atom::existing(stored).unwrap())));
        assert_eq!(load("atom", "true", &kw! {}), Ok(true.into()));
        assert_eq!(cast("atom", "", &kw! {}), Ok(Value::Nil));
        assert_eq!(cast("atom", 1, &kw! {}), Err(TypeError::Invalid));
    }
}

mod uuids {
    use super::*;

    const V4: &str = "a7cec9ba-15de-4c56-99e4-c2abc91a2209";
    const V7: &str = "01903fa1-2523-7580-a9d6-84620dcbf2ba";

    #[test]
    fn raw_bytes() {
        for (type_, uuid) in [("uuid", V4), ("uuid_v7", V7)] {
            let raw = dump(type_, uuid, &kw! {}).unwrap();
            assert!(matches!(&raw, Value::Binary(bytes) if bytes.len() == 16));
            assert_eq!(cast(type_, raw.clone(), &kw! {}), Ok(uuid.into()));
            assert_eq!(coerce(type_, raw.clone(), &kw! {}), Ok(uuid.into()));
            assert_eq!(load(type_, raw, &kw! {}), Ok(uuid.into()));
        }
    }

    #[test]
    fn text() {
        let upper = format!(" {} ", V4.to_uppercase());
        assert_eq!(cast("uuid", upper, &kw! {}), Ok(V4.into()));
        for type_ in ["uuid", "uuid_v7"] {
            // 16 bytes of text are not a UUID, unless there is no doubt that one is meant
            assert_eq!(cast(type_, "abcdefghabcdefgh", &kw! {}), Err(TypeError::Invalid));
            let encoded = coerce(type_, "abcdefghabcdefgh", &kw! {});
            assert_eq!(encoded, Ok("61626364-6566-6768-6162-636465666768".into()));
            assert_eq!(cast(type_, V4.replace('-', ""), &kw! {}), Err(TypeError::Invalid));
            assert_eq!(cast(type_, V7, &kw! {}), Ok(V7.into()));
            for text in [V4.to_string(), V4.to_uppercase()] {
                let same = [
                    Value::from(&*text),
                    Value::from(CiString::new(&*text)),
                    Value::binary(text.as_bytes()),
                ];
                for value in same {
                    let cast = cast(type_, value.clone(), &kw! {}).unwrap();
                    assert!(
                        matches!(&cast, Value::Str(uuid) if **uuid == *V4),
                        "{value:?}: {cast:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn storage_and_generators() {
        for type_ in ["uuid", "uuid_v7"] {
            let type_ = TypeRef::from(type_);
            assert_eq!(types::storage_type(&type_, &kw! {}), StorageType::Uuid);
            for value in generate(&type_, &kw! {}, 5) {
                assert_eq!(types::cast_input(&type_, value.clone(), &kw! {}), Ok(value));
            }
        }
    }

    #[test]
    fn version_7_is_only_enforced_when_strict() {
        assert_eq!(cast("uuid_v7", V4, &kw! {}), Ok(V4.into()));
        let raw = dump("uuid_v7", V4, &kw! {}).unwrap();
        assert_eq!(cast("uuid_v7", raw.clone(), &kw! {}), Err(TypeError::Invalid));
        assert_eq!(load("uuid_v7", raw, &kw! {}), Ok(V4.into()));
        let strict = kw! { "strict?": true };
        assert_eq!(apply("uuid_v7", V4, &strict), Err("must be a version 7 UUID".into()));
        assert_eq!(apply("uuid_v7", V7, &strict), Ok(V7.into()));
        assert_eq!(apply("uuid_v7", (), &strict), Ok(Value::Nil));
        assert_eq!(apply("uuid_v7", V4, &kw! {}), Ok(V4.into()));
    }
}

mod binaries {
    use super::*;

    #[test]
    fn embedded_values_are_base64() {
        let value = Value::binary([0, 255, 1]);
        for type_ in ["binary", "url_encoded_binary"] {
            assert_eq!(dump_embedded(type_, value.clone(), &kw! {}), Ok("AP8B".into()));
            assert_eq!(load_embedded(type_, "AP8B", &kw! {}), Ok(value.clone()));
            assert_eq!(dump_embedded(type_, (), &kw! {}), Ok(Value::Nil));
            assert_eq!(load_embedded(type_, (), &kw! {}), Ok(Value::Nil));
            assert_eq!(dump(type_, value.clone(), &kw! {}), Ok(value.clone()));
            assert_eq!(load(type_, value.clone(), &kw! {}), Ok(value.clone()));
        }
        let plain = load_embedded("binary", "plain text", &kw! {});
        assert_eq!(plain, Ok(Value::binary(*b"plain text")));
        // Of any length, with padding
        let type_ = TypeRef::array("binary");
        let values = list![value, Value::binary([0, 255, 1, 254]), Value::binary([7; 32])];
        let dumped = types::dump_to_embedded(&type_, values.clone(), &kw! {}).unwrap();
        let seven = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
        assert_eq!(dumped, list!["AP8B", "AP8B/g==", seven]);
        assert_eq!(types::cast_from_embedded(&type_, dumped, &kw! {}), Ok(values));
        for convert in [types::dump_to_embedded, types::cast_from_embedded] {
            assert_eq!(convert(&type_, Value::Nil, &kw! {}), Ok(Value::Nil));
        }
    }

    #[test]
    fn url_encoded_input_is_decoded() {
        let value = Value::binary([0, 255, 1, 254]);
        for text in ["AP8B_g", "AP8B_g=="] {
            assert_eq!(cast("url_encoded_binary", text, &kw! {}), Ok(value.clone()));
        }
        let plain = Value::binary(*b"not base64!");
        assert_eq!(cast("url_encoded_binary", "not base64!", &kw! {}), Ok(plain));
    }
}

mod functions {
    use super::*;

    fn double() -> FunctionValue {
        FunctionValue::new("types_scalar.double", 1, |args| {
            Ok((args[0].as_int().unwrap_or_default() * 2).into())
        })
    }

    #[test]
    fn any_function_by_default() {
        let anonymous = FunctionValue::new("anonymous", 1, |_| Ok(Value::Nil));
        assert!(cast("function", anonymous.clone(), &kw! {}).is_ok());
        assert_eq!(cast("function", "not a function", &kw! {}), Err(TypeError::Invalid));
        let registered = register_function(double());
        for function in [anonymous.clone(), registered] {
            assert_eq!(apply("function", function.clone(), &kw! {}), Ok(function.clone().into()));
            let dumped = dump("function", function.clone(), &kw! {}).unwrap();
            assert_eq!(load("function", dumped.clone(), &kw! {}), Ok(function.clone().into()));
            // Still when the constraint is added later
            assert_eq!(load("function", dumped, &kw! { mfa: true }), Ok(function.into()));
        }
        let arity = apply("function", anonymous, &kw! { arity: 2 });
        assert_eq!(messages(arity), ["Expected a function of arity 2"]);
    }

    #[test]
    fn registered_functions_are_stored_by_name() {
        let by_name = init("function", kw! { mfa: true, arity: 1 });
        let anonymous = FunctionValue::new("types_scalar.closure", 1, |_| Ok(Value::Nil));
        let offset = by_name.len() as i64;
        let capturing = FunctionValue::new("types_scalar.capturing", 1, move |args| {
            Ok((args[0].as_int().unwrap_or_default() + i128::from(offset)).into())
        });
        for closure in [anonymous, capturing] {
            let error = apply("function", closure.clone(), &by_name);
            assert!(messages(error)[0].contains("cannot be stored"));
            assert_eq!(dump("function", closure, &by_name), Err(TypeError::Invalid));
        }

        let function = register_function(double());
        let Ok(Value::Function(checked)) = apply("function", function.clone(), &by_name) else {
            panic!("the function is known by its name")
        };
        assert_eq!(checked.call(&[4.into()]).unwrap(), 8.into());
        assert!(apply("function", function.clone(), &kw! { mfa: true }).is_ok());
        let arity = apply("function", function.clone(), &kw! { mfa: true, arity: 2 });
        assert_eq!(messages(arity), ["Expected a function of arity 2"]);
        let stored = dump("function", function, &by_name).unwrap();
        assert_eq!(stored, "&types_scalar.double/1".into());
        let Ok(Value::Function(loaded)) = load("function", stored, &by_name) else { panic!() };
        assert_eq!(loaded.call(&[2.into()]).unwrap(), 4.into());
        for unknown in [
            "&types_scalar.nope/1",
            "&types_scalar.double/2",
            "&types_scalar.double",
            "&not a capture",
        ] {
            assert_eq!(load("function", unknown, &by_name), Err(TypeError::Invalid));
        }
        let storage = |constraints: Keyword| types::storage_type(&"function".into(), &constraints);
        assert_eq!(storage(by_name), StorageType::String);
        for by_value in [kw! {}, kw! { mfa: false }] {
            assert_eq!(storage(by_value), StorageType::Custom(atom!("term")));
        }
    }
}

#[test]
fn modules() {
    let string = Value::from(TypeRef::from("string"));
    assert_eq!(cast("module", "Ash.Type.String", &kw! {}), Ok(string.clone()));
    assert_eq!(cast("module", atom!("Ash.Type.String"), &kw! {}), Ok(string.clone()));
    assert_eq!(cast("module", "string", &kw! {}), Err(TypeError::Invalid));
    assert_eq!(cast("module", "", &kw! {}), Ok(Value::Nil));
    assert_eq!(dump("module", string.clone(), &kw! {}), Ok("Ash.Type.String".into()));
    assert_eq!(load("module", "Ash.Type.String", &kw! {}), Ok(string.clone()));
    assert!(apply("module", string, &kw! { behaviour: atom!("Ash.Type") }).is_ok());

    let stinky = register_module("TypesScalarTest.Stinky", &["StinkyBehaviour"]);
    let generic = register_module("TypesScalarTest.Generic", &[]);
    assert_eq!(cast("module", "TypesScalarTest.Stinky", &kw! {}), Ok(stinky.clone()));
    for kind in ["behaviour", "protocol"] {
        let constraints = Keyword::new().with(kind, atom!("StinkyBehaviour"));
        assert!(apply("module", stinky.clone(), &constraints).is_ok());
        assert_eq!(
            messages(apply("module", generic.clone(), &constraints)),
            [format!(
                "module TypesScalarTest.Generic does not implement the StinkyBehaviour {kind}"
            )]
        );
    }
}

enum_type! { pub Shade { :light, :dark } }
new_type! { pub Title, subtype_of: :string }
resource! {
    pub Plain, domain: Modules;
    attributes { uuid_primary_key :id }
}
resource! {
    pub Inner, data_layer: :embedded;
    attributes { attribute :name, :string }
}
domain! { pub Modules; resources { resource Plain } }

#[test]
fn definitions_implement_the_behaviour_of_their_kind() {
    let all = ["Ash.Type", "Ash.Type.Enum", "Ash.Type.NewType", "Ash.Resource", "Ash.Domain"];
    let cases: [(Value, &[&str]); 6] = [
        (TypeRef::from("string").into(), &["Ash.Type"]),
        (TypeRef::of::<Shade>().into(), &["Ash.Type", "Ash.Type.Enum"]),
        (TypeRef::of::<Title>().into(), &["Ash.Type", "Ash.Type.NewType"]),
        (Plain::resource().into(), &["Ash.Resource"]),
        (Inner::resource().into(), &["Ash.Type", "Ash.Resource"]),
        (Modules::domain().into(), &["Ash.Domain"]),
    ];
    for (module, expected) in cases {
        let implemented = all.map(|name| {
            apply("module", module.clone(), &kw! { behaviour: Value::atom(name) }).is_ok()
        });
        assert_eq!(implemented, all.map(|name| expected.contains(&name)), "{module:?}");
    }
}

#[test]
fn vectors() {
    let vector = cast("vector", list![1.0, 2.0, 3], &kw! {}).unwrap();
    assert!(matches!(&vector, Value::Vector(vector) if vector.0 == [1.0, 2.0, 3.0]));
    assert_eq!(dump("vector", list![1, 2, 3], &kw! {}), Ok(vector.clone()));
    assert_eq!(dump("vector", vector.clone(), &kw! {}), Ok(vector.clone()));
    for f in [cast, load, dump] {
        assert_eq!(f("vector", Value::Nil, &kw! {}), Ok(Value::Nil));
    }
    let dimensions = kw! { dimensions: 2 };
    assert_eq!(cast("vector", vector, &dimensions), Err("must have 2 dimensions".into()));
    assert_eq!(cast("vector", list!["a"], &kw! {}), Err(TypeError::Invalid));
    // The length is stored in 16 bits
    let of_length = |length: usize| Value::list(vec![1.0; length]);
    let longest = cast("vector", of_length(65_535), &kw! {}).unwrap();
    assert!(matches!(&longest, Value::Vector(vector) if vector.0.len() == 65_535));
    assert_eq!(cast("vector", of_length(65_536), &kw! {}), Err(TypeError::Invalid));
}

#[test]
fn terms() {
    let value = Value::tuple([Value::atom("a"), Value::from(ash::map! { a: 1 })]);
    let dumped = dump("term", value.clone(), &kw! {}).unwrap();
    assert_eq!(load("term", dumped, &kw! {}), Ok(value));
}
