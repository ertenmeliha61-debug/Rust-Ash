//! Functions that work on every type: arrays, constraints and lookup.

use super::*;
use ash::expr::Expr;
use ash::load::LoadStatement;
use ash::resource::{Attribute, ResourceDsl};
use ash::types::new_type::NewTypeDef;
use ash::types::{
    Atomic, ConstraintKind, ConstraintSpec, StorageStability, StorageType, Type, TypeLoadContext,
};
use ash::value::{ForbiddenField, NotLoaded, NotLoadedType};
use ash::{Atom, ErrorKind, atom};
use parking_lot::Mutex;
use std::sync::Arc;

fn strings() -> TypeRef {
    TypeRef::array("string")
}
fn default_constraints() -> Keyword {
    kw! { "nil_items?": false, "remove_nil_items?": false, empty_values: list![""] }
}

#[test]
fn every_built_in_type_is_found_by_both_names() {
    for (short, type_) in types::registry::short_names() {
        assert_eq!(TypeRef::from(short), type_);
        assert_eq!(types::get_type(&type_.name()), Some(type_.clone()));
        assert!(type_.is(&short) && type_.is(&type_.name()), "{short}");
        assert!(types::registry::is_builtin(&type_));
    }
    assert!(types::get_type("does_not_exist").is_none());
    assert_eq!(types::get_type("{:array, Ash.Type.String}"), Some(strings()));
    assert_eq!(strings().name(), "{:array, Ash.Type.String}");
}

#[test]
fn unknown_and_invalid_constraints() {
    assert_eq!(
        init_error("string", kw! { foo: 1 }),
        "unknown options [:foo], valid options are: [:max_length, :min_length, :length_count, \
         :match, :trim?, :allow_empty?]"
    );
    assert_eq!(
        init_error("integer", kw! { min: "a" }),
        "invalid value for :min option: must be an integer"
    );
    assert_eq!(
        init_error("string", kw! { max_length: -1 }),
        "invalid value for :max_length option: expected non negative integer, got: -1"
    );
    assert_eq!(
        init_error("float", kw! { max: "a" }),
        "invalid value for :max option: cannot be casted to float"
    );
    assert!(init_error("string", kw! { match: "(" }).contains("could not compile regex"));
    let array = types::init(&strings(), kw! { items: Value::from(kw! { foo: 1 }) });
    assert!(array.unwrap_err().message_text().starts_with("unknown options [:foo]"));
    let array = types::init(&strings(), kw! { max: 1 }).unwrap_err();
    assert!(array.message_text().starts_with("unknown options [:max]"));
}

#[test]
fn defaults_are_filled_in() {
    let constraints = types::init(&strings(), kw! { max_length: 2 }).unwrap();
    assert_eq!(constraints.get_int("max_length"), Some(2));
    assert_eq!(constraints.get_bool("nil_items?"), Some(false));
    let items = constraints.get_keyword("items").unwrap();
    assert_eq!(items.get_bool("trim?"), Some(true));
}

mod arrays {
    use super::*;

    #[test]
    fn nil_items_are_errors() {
        for nil in [Value::Nil, "".into()] {
            let values = list!["something", nil];
            let result = types::apply_constraints(&strings(), values, &default_constraints());
            assert_eq!(result, Err(TypeError::detail("no nil values", kw! { index: 1 })));
        }
    }

    #[test]
    fn nil_items_can_be_removed_or_allowed() {
        let values = list!["something", (), (), "something else"];
        let constraints = default_constraints().with("remove_nil_items?", true);
        let result = types::apply_constraints(&strings(), values.clone(), &constraints);
        assert_eq!(result, Ok(list!["something", "something else"]));
        let constraints = default_constraints().with("nil_items?", true);
        assert_eq!(types::apply_constraints(&strings(), values.clone(), &constraints), Ok(values));
    }

    #[test]
    fn length() {
        let constraints =
            default_constraints().with("remove_nil_items?", true).with("min_length", 1);
        let result = types::apply_constraints(&strings(), list![""], &constraints);
        assert_eq!(
            result,
            Err(TypeError::detail("must have %{min} or more items", kw! { min: 1 }))
        );
        let constraints = default_constraints().with("max_length", 1);
        let result = types::apply_constraints(&strings(), list!["a", "b"], &constraints);
        assert_eq!(
            result,
            Err(TypeError::detail("must have %{max} or fewer items", kw! { max: 1 }))
        );
        let result = types::apply_constraints(&strings(), "a".into(), &constraints);
        assert_eq!(result, Err("must be a list".into()));
    }

    #[test]
    fn every_item_is_checked() {
        let constraints = kw! { items: Value::from(kw! { max: 1 }) };
        let result =
            types::apply_constraints(&TypeRef::array("integer"), list![1, 2, 3], &constraints);
        let Err(TypeError::Details(details)) = result else { panic!() };
        let indexes: Vec<Value> = details.iter().map(|d| d.vars.fetch("index")).collect();
        assert_eq!(indexes, [2.into(), 1.into()]);
        assert_eq!(details[0].message, "must be less than or equal to %{max}");
    }

    #[test]
    fn nested_arrays() {
        let nested = TypeRef::array(strings());
        let apply = |value: Value, constraints: Keyword| {
            types::apply_constraints(&nested, value, &constraints)
        };
        assert_eq!(apply(Value::Nil, kw! { max_length: 2 }), Ok(Value::Nil));
        assert!(apply(list![["a"], ["b"], ["c"]], kw! { max_length: 2 }).is_err());
        assert!(apply(list![["a"], ()], kw! { "nil_items?": false }).is_err());
        let valid = list![["a"], ["b"]];
        assert_eq!(apply(valid.clone(), kw! { max_length: 2 }), Ok(valid.clone()));
        assert_eq!(types::cast_input(&nested, valid.clone(), &kw! {}), Ok(valid.clone()));
        assert_eq!(types::dump_to_native(&nested, valid.clone(), &kw! {}), Ok(valid.clone()));
        assert_eq!(types::cast_stored(&nested, valid.clone(), &kw! {}), Ok(valid.clone()));
        assert!(types::matches_type(&nested, &valid, &kw! {}));
        assert!(!types::matches_type(&strings(), &valid, &kw! {}));
    }

    #[test]
    fn casting() {
        let integers = TypeRef::array("integer");
        let cast = |value: Value| types::cast_input(&integers, value, &default_constraints());
        assert_eq!(cast(list!["1", 2]), Ok(list![1, 2]));
        assert_eq!(cast(Value::Nil), Ok(Value::Nil));
        assert_eq!(cast("".into()), Ok(Value::list(Vec::<Value>::new())));
        assert_eq!(cast(1.into()), Err("is invalid".into()));
        // Maps of items to positions
        assert_eq!(cast(ash::map! { ("5"): 1, ("7"): 0 }.into()), Ok(list![7, 5]));
        let error = cast(list![1, "a", "b"]).unwrap_err();
        assert_eq!(error, TypeError::detail("is invalid", kw! { index: 1, path: list![1] }));
    }

    #[test]
    fn indexed_maps() {
        let value = Value::from(ash::map! { ("10"): "b", ("2"): "a" });
        assert_eq!(types::handle_indexed_maps(&strings(), value.clone()), list!["a", "b"]);
        assert_eq!(types::handle_indexed_maps(&TypeRef::from("map"), value.clone()), value);
        let other = Value::from(ash::map! { ("x"): "b" });
        assert_eq!(types::handle_indexed_maps(&strings(), other.clone()), other);
    }

    #[test]
    fn equality() {
        let ci = TypeRef::array("ci_string");
        let equal = |a: Value, b: Value| types::equal(&ci, &a, &b, &kw! {});
        assert!(equal(list!["A", "b"], list!["a", "B"]));
        assert!(!equal(list!["A"], list!["a", "B"]));
        assert!(!equal(list![], Value::Nil));
        assert!(equal(Value::Nil, Value::Nil));
    }

    #[test]
    fn atomics() {
        let expr = Expr::field("tags");
        let result = types::cast_atomic(&strings(), expr, &kw! {});
        assert_eq!(
            result,
            Ok(Atomic::NotAtomic("Cannot cast a non-literal list atomically".into()))
        );
        let result = types::cast_atomic(&strings(), list![" a "].into(), &kw! {});
        assert_eq!(result, Ok(Atomic::Atomic(Expr::from(list!["a"]))));
        let items = Expr::List(vec![Expr::from("a"), Expr::field("title")]);
        let result = types::cast_atomic(&TypeRef::array("integer"), items.clone(), &kw! {});
        assert_eq!(result, Ok(Atomic::Atomic(items)));
        let nested = TypeRef::array(strings());
        assert!(matches!(
            types::cast_atomic(&nested, Expr::field("tags"), &kw! {}),
            Ok(Atomic::NotAtomic(_))
        ));
    }

    #[test]
    fn generator() {
        let constraints = kw! { min_length: 1, max_length: 3 };
        let constraints = types::init(&strings(), constraints).unwrap();
        for value in generate(&strings(), &constraints, 50) {
            assert!(types::cast(&strings(), value.clone(), &constraints).is_ok(), "{value:?}");
        }
    }
}

mod custom {
    use super::*;

    /// A type that uses only the required methods, and some constraints.
    struct PostTitle;
    impl Type for PostTitle {
        fn name(&self) -> Atom {
            atom!("TypesScalarTest.PostTitle")
        }
        fn storage_type(&self, constraints: &Keyword) -> StorageType {
            match constraints.get_bool("as_binary") {
                Some(true) => StorageType::Binary,
                _ => StorageType::String,
            }
        }
        fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
            match constraints.get_bool("as_binary") {
                Some(true) => StorageStability::Opaque,
                _ => StorageStability::Stable,
            }
        }
        fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
            match constraints.get_int("max_length") {
                Some(max) if value.as_str().is_some_and(|text| text.len() as i128 >= max) => {
                    Err(TypeError::detail(
                        "is too long, max_length is %{max_length}",
                        kw! { max_length: max },
                    ))
                }
                _ => Ok(value),
            }
        }
        fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            match value {
                Value::Str(_) => Ok(value),
                _ => Err(TypeError::Invalid),
            }
        }
        fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
            self.cast_input(value, constraints)
        }
        fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
            self.cast_input(value, constraints)
        }
    }
    static TITLE: PostTitle = PostTitle;

    #[test]
    fn casts_and_checks() {
        let title = TypeRef::new(&TITLE);
        let constraints = kw! { max_length: 10 };
        assert_eq!(types::cast(&title, "foobar".into(), &constraints), Ok("foobar".into()));
        let error = types::cast(&title, "foobarbazbuzbiz".into(), &constraints);
        assert_eq!(messages(error), ["is too long, max_length is 10"]);
        assert_eq!(types::describe(&title, &kw! {}).unwrap(), "TypesScalarTest.PostTitle");
        assert_eq!(types::describe(&strings(), &kw! {}).unwrap(), "String[]");
        assert!(!types::casts_from_untrusted_embedded(&title));
        let untrusted = types::cast_from_untrusted_embedded(&title, "a".into(), &kw! {});
        assert_eq!(untrusted, Err(TypeError::Invalid));
    }

    #[test]
    fn item_constraints_reach_the_inner_type() {
        let titles = TypeRef::array(TypeRef::new(&TITLE));
        let constraints = kw! { items: Value::from(kw! { as_binary: true }) };
        let array_of = |inner| StorageType::Array(Box::new(inner));
        assert_eq!(types::storage_type(&titles, &constraints), array_of(StorageType::Binary));
        assert_eq!(types::storage_type(&titles, &kw! {}), array_of(StorageType::String));
        assert_eq!(types::storage_stability(&titles, &constraints), StorageStability::Opaque);
        assert_eq!(types::storage_stability(&titles, &kw! {}), StorageStability::Stable);
    }

    #[test]
    fn expressions_are_not_atomic_by_default() {
        let title = TypeRef::new(&TITLE);
        assert_eq!(
            types::cast_atomic(&title, Expr::field("title"), &kw! {}),
            Ok(Atomic::NotAtomic(
                "Type `TypesScalarTest.PostTitle` does not support atomic updates with expressions"
                    .into()
            ))
        );
        let literal = types::cast_atomic(&title, "a".into(), &kw! {});
        assert_eq!(literal, Ok(Atomic::Atomic("a".into())));
    }

    /// Casts everything to a handle that can not be written down, and has a default that can change.
    struct Handle;
    static PREFIX: Mutex<&str> = Mutex::new("a");
    impl Type for Handle {
        fn name(&self) -> Atom {
            atom!("TypesScalarTest.Handle")
        }
        fn storage_type(&self, _constraints: &Keyword) -> StorageType {
            StorageType::Map
        }
        fn constraints(&self) -> Vec<ConstraintSpec> {
            vec![ConstraintSpec::new("prefix", ConstraintKind::String, "").default(*PREFIX.lock())]
        }
        fn cast_input(&self, _value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(Value::opaque(Mutex::new(0)))
        }
        fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
    }

    #[test]
    fn defaults_can_be_any_value() {
        let resource = ResourceDsl::new("TypesScalarTest.Widget")
            .tap(|dsl| dsl.data_layer = Some(&ash::data_layer::ets::Ets))
            .add(Attribute::uuid_primary_key("id"))
            .add(Attribute {
                default: Some(Value::atom("anything").into()),
                ..Attribute::new("probe", TypeRef::new(&Handle))
            })
            .build()
            .unwrap();
        let widget = ash::seed::seed(resource, ash::map! {}, ()).unwrap();
        let Value::Opaque(handle) = &widget["probe"] else { panic!("{:?}", widget["probe"]) };
        assert!(handle.downcast_ref::<Mutex<i32>>().is_some());
    }

    #[test]
    fn constraints_are_asked_for_every_time() {
        let init = || types::init(&TypeRef::new(&Handle), kw! {}).unwrap();
        assert_eq!(init(), kw! { prefix: "a" });
        *PREFIX.lock() = "b";
        assert_eq!(init(), kw! { prefix: "b" });
    }

    /// Contains itself through its `inner` constraint.
    struct Recursive;
    impl Type for Recursive {
        fn name(&self) -> Atom {
            atom!("TypesScalarTest.Recursive")
        }
        fn storage_type(&self, _constraints: &Keyword) -> StorageType {
            StorageType::Map
        }
        fn referenced_types(&self, _constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
            let via = Value::tuple([Value::atom("field"), Value::atom("child"), Value::atom("me")]);
            vec![(TypeRef::array(TypeRef::new(&RECURSIVE)), kw! {}, via)]
        }
        fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
        fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
            Ok(value)
        }
    }
    static RECURSIVE: Recursive = Recursive;

    #[test]
    fn recursive_types_are_detected() {
        let error = types::init(&TypeRef::new(&RECURSIVE), kw! {}).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidDsl);
        let message = error.message_text();
        assert!(message.starts_with("Recursive type cycle detected:"), "{message}");
        assert!(message.contains("└─ field :child (type: :me) -> TypesScalarTest.Recursive"));
    }
}

#[test]
fn defaults_are_cast_when_they_are_defined() {
    let integer = TypeRef::from("integer");
    assert_eq!(types::cast_default(&integer, "1".into(), &kw! {}).unwrap(), Value::from(1));
    let error = types::cast_default(&integer, "a".into(), &kw! {}).unwrap_err();
    assert_eq!(error.message_text(), "Could not cast \"a\" to Ash.Type.Integer");
}

#[test]
fn not_loaded_and_forbidden_values_pass_through() {
    let not_loaded = Value::NotLoaded(Arc::new(NotLoaded {
        field: atom!("things"),
        kind: NotLoadedType::Attribute,
        resource: None,
    }));
    let forbidden = Value::ForbiddenField(Arc::new(ForbiddenField {
        field: atom!("things"),
        kind: NotLoadedType::Attribute,
        original_value: Value::Nil,
    }));
    for value in [not_loaded, forbidden] {
        assert_eq!(types::rewrite(&strings(), value.clone(), &[], &kw! {}), value);
        let values = vec![value, Value::Nil];
        let load = LoadStatement::from("x");
        let context = TypeLoadContext::default();
        let loaded = types::load(&strings(), values.clone(), &load, &kw! {}, &context).unwrap();
        assert_eq!(loaded, values);
        let error = types::load(&strings(), vec![list!["a"]], &load, &kw! {}, &context);
        assert_eq!(error.unwrap_err().kind(), ErrorKind::InvalidLoad);
    }
}

#[test]
fn errors_for_fields() {
    let error = |vars: Keyword| {
        let error = TypeError::detail("is wrong", vars);
        let value = Value::from(1);
        types::errors_for_field(error, atom!("tags"), ErrorKind::InvalidArgument, Some(&value))
    };
    let errors = error(kw! { index: 1, path: list![1] });
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].kind(), ErrorKind::InvalidArgument);
    assert_eq!(errors[0].get_field(), Some(atom!("tags")));
    assert_eq!(errors[0].path(), [Value::from(1)]);
    assert_eq!(errors[0].get("value"), Some(&Value::from(1)));
    assert_eq!(errors[0].data().vars, kw! { index: 1 });

    let errors = error(kw! { fields: list![atom!("a"), atom!("b")] });
    let fields: Vec<_> = errors.iter().map(|e| e.get_field().unwrap()).collect();
    assert_eq!(fields, [atom!("a"), atom!("b")]);
    assert_eq!(errors[1].path(), [Value::atom("tags")]);

    let invalid = types::errors_for_field(
        TypeError::Invalid,
        atom!("tags"),
        ErrorKind::InvalidAttribute,
        None,
    );
    assert_eq!(invalid[0].get_message(), Some("is invalid"));
    assert_eq!(invalid[0].get("value"), None);
}

#[test]
fn equality_without_casting() {
    let comparable = |type_: &str| types::simple_equality_comparable(&TypeRef::from(type_));
    assert!(comparable("string") && comparable("integer") && comparable("uuid"));
    assert!(comparable("ci_string"));
    for inner in ["ci_string", "string"] {
        assert!(types::simple_equality_comparable(&TypeRef::array(inner)));
    }
    assert!(!types::simple_equality(&TypeRef::from("ci_string")));
    let convert = |value: Value| {
        types::to_simple_equality_comparable(&TypeRef::from("ci_string"), value).unwrap()
    };
    for same in ["FoO".into(), "foo".into(), Value::ci_string("FoO"), Value::ci_string("foo")] {
        assert_eq!(convert(same), "foo".into());
    }
    assert_eq!(convert(Value::Nil), Value::Nil);
    for (type_, value) in [("string", Value::from("FoO")), ("integer", 42.into())] {
        assert_eq!(types::to_simple_equality_comparable(&type_.into(), value.clone()), Some(value));
    }
    // Unions are compared by the type of their member
    let union = Value::union("a", 1);
    assert!(!comparable("union"));
    assert_eq!(types::to_simple_equality_comparable(&"union".into(), union.clone()), None);

    let wrap = |name: &str, subtype: fn() -> TypeRef| {
        TypeRef::from_dynamic(NewTypeDef::new(name, subtype, || kw! {}).into_type())
    };
    let ci = wrap("TypesScalarTest.CiNewType", || "ci_string".into());
    assert!(types::simple_equality_comparable(&ci));
    assert_eq!(types::to_simple_equality_comparable(&ci, "FoO".into()), Some("foo".into()));
    let of_union = wrap("TypesScalarTest.UnionNewType", || "union".into());
    assert!(!types::simple_equality_comparable(&of_union));
    assert_eq!(types::to_simple_equality_comparable(&of_union, union), None);
    let array = types::to_simple_equality_comparable(
        &TypeRef::array("ci_string"),
        list!["Foo", Value::ci_string("BAR")],
    );
    assert_eq!(array, Some(list!["foo", "bar"]));
}

#[test]
fn primary_keys_that_can_be_compared() {
    let resource = |name: &str, keys: &[&str]| {
        let key = |(i, type_): (usize, &&str)| Attribute {
            primary_key: true,
            allow_nil: false,
            constraints: match *type_ {
                "union" => kw! { types: kw!{ int: kw!{ type: "integer" } } },
                _ => kw! {},
            },
            ..Attribute::new(format!("key_{i}").as_str(), *type_)
        };
        let dsl = ResourceDsl::new(format!("TypesScalarTest.{name}").as_str());
        keys.iter().enumerate().map(key).fold(dsl, ResourceDsl::add).build().unwrap()
    };
    let parent = resource("CiKey", &["ci_string"]);
    assert!(parent.primary_key_simple_equality_comparable());
    assert!(!parent.primary_key_simple_equality());
    assert!(
        resource("CompositeKey", &["ci_string", "integer"])
            .primary_key_simple_equality_comparable()
    );
    let union = resource("UnionKey", &["integer", "union"]);
    assert!(!union.primary_key_simple_equality_comparable());
    // Unlike in Elixir, decimals are equal when their values are
    let decimal = resource("DecimalKey", &["decimal"]);
    assert!(decimal.primary_key_simple_equality());
}

#[test]
fn type_parameters() {
    let (array, constraints) = types::with_type_parameter(
        &TypeRef::array("string"),
        kw! {},
        ("integer".into(), kw! { max: 1 }),
    );
    assert_eq!(array, TypeRef::array("integer"));
    assert_eq!(
        types::type_parameter(&array, &constraints),
        Some(("integer".into(), kw! { max: 1 }))
    );
    let range = TypeRef::from("range");
    let (_, constraints) = types::with_type_parameter(&range, kw! {}, ("date".into(), kw! {}));
    assert_eq!(types::type_parameter(&range, &constraints), Some(("date".into(), kw! {})));
    assert_eq!(types::type_parameter(&"string".into(), &kw! {}), None);
}

#[test]
fn acts_as() {
    let acts_as = |type_: &TypeRef| types::acts_as(type_, &kw! {});
    assert_eq!(acts_as(&"atom".into()), Some("string".into()));
    assert_eq!(acts_as(&"ci_string".into()), Some("string".into()));
    assert_eq!(acts_as(&"utc_datetime_usec".into()), Some("utc_datetime".into()));
    assert_eq!(acts_as(&"string".into()), None);
    assert_eq!(acts_as(&TypeRef::array("atom")), Some(strings()));
}

#[test]
fn inference() {
    assert_eq!(types::infer(&1.into()), Some("integer".into()));
    assert_eq!(types::infer(&list![1, (), 2]), Some(TypeRef::array("integer")));
    assert_eq!(types::infer(&list![1, "a"]), None);
    assert_eq!(types::infer(&Value::Nil), None);
    assert_eq!(types::infer(&date("2020-01-01")), Some("date".into()));
}
