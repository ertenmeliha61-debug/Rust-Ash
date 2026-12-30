use super::*;
use ash::resource::Attribute;
use ash::types::typed_struct::define_struct;
use ash::value::StructValue;
use ash::{Record, Resource, ResourceRef, atom, kw, list, map};
use std::sync::LazyLock;

const METADATA: &str = "types_composite.Metadata";

/// A struct with the fields `foo`, `bar` and `not_nil_by_default`.
fn metadata(foo: impl Into<Value>, bar: impl Into<Value>) -> StructValue {
    let mut value = StructValue::new(METADATA);
    value.fields.insert(atom!("foo"), foo.into());
    value.fields.insert(atom!("bar"), bar.into());
    value.fields.insert(atom!("not_nil_by_default"), "foo".into());
    value
}
fn instance_of(constraints: Keyword) -> Keyword {
    define_struct(METADATA, metadata((), ()).fields);
    init("struct", constraints.with("instance_of", atom!("types_composite.Metadata")))
}
fn constraints() -> Keyword {
    instance_of(kw! { fields: kw!{
        foo: kw!{ type: "string", "allow_nil?": false },
        bar: kw!{ type: "integer", constraints: kw!{ min: 0 } },
    } })
}
static EMBEDDED: LazyLock<Resource> = LazyLock::new(|| {
    let required =
        |name| Attribute { allow_nil: false, public: true, ..Attribute::new(name, "string") };
    ash::resource::ResourceDsl::new("types_composite.Embedded")
        .tap(|dsl| dsl.embedded = true)
        .add(required("name"))
        .add(required("title"))
        .add(Attribute {
            public: true,
            constraints: kw! { fields: kw!{ key: kw!{ type: "string" } } },
            ..Attribute::new("metadata", "tuple")
        })
        .build()
        .unwrap()
});

fn cast(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast(&"struct".into(), value.into(), constraints)
}
fn stored(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::cast_stored(&"struct".into(), value.into(), constraints)
}
fn dump(value: impl Into<Value>, constraints: &Keyword) -> TypeResult {
    types::dump_to_native(&"struct".into(), value.into(), constraints)
}

#[test]
fn builds_structs_from_maps() {
    let constraints = constraints();
    let input = map! { ("foo"): "bar", bar: "2", extra: "field" };
    assert_eq!(cast(input, &constraints), Ok(metadata("bar", 2).into()));
    assert_eq!(cast(map! { foo: "bar" }, &constraints), Ok(metadata("bar", ()).into()));
    assert_eq!(cast(r#"{"foo": "bar"}"#, &constraints), Ok(metadata("bar", ()).into()));
    assert_eq!(cast(metadata("a", "3"), &constraints), Ok(metadata("a", 3).into()));
    assert_eq!(cast((), &constraints), Ok(Value::Nil));
    assert_eq!(cast("", &constraints), Ok(Value::Nil));
}

#[test]
fn collects_errors() {
    assert_eq!(
        details(cast(map! { bar: -1 }, &constraints()).unwrap_err()),
        [
            detail("field must be present", kw! { field: atom!("foo") }),
            detail("must be greater than or equal to %{min}", kw! { min: 0, field: atom!("bar") }),
        ]
    );
    let failing = instance_of(kw! {
        fields: kw!{ foo: kw!{ type: exception_error() }, bar: kw!{ type: exception_error() } }
    });
    let TypeError::Errors(errors) = cast(map! { foo: "a", bar: "b" }, &failing).unwrap_err() else {
        panic!("expected complete errors")
    };
    let fields: Vec<_> = errors.iter().map(AshError::get_field).collect();
    assert_eq!(fields, [Some(atom!("foo")), Some(atom!("bar"))]);

    let array = TypeRef::array("struct");
    let items = init(&array, kw! { items: failing });
    let values = list![map! {}, map! { foo: "a" }];
    let error = types::apply_constraints(&array, values, &items).unwrap_err();
    let TypeError::Errors(errors) = error else { panic!("expected complete errors") };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].get_field(), Some(atom!("foo")));
    assert_eq!(errors[0].path(), [Value::Int(1)]);
}

#[test]
fn only_accepts_instances_without_fields() {
    let without_fields = instance_of(kw! {});
    let value = metadata("a", "b");
    assert_eq!(cast(value.clone(), &without_fields), Ok(value.clone().into()));
    assert_eq!(cast(map! { foo: "a" }, &without_fields), Err("is invalid".into()));

    let other = init("struct", kw! { instance_of: atom!("types_composite.Unknown") });
    assert_eq!(cast(value.clone(), &other), Err("is invalid".into()));

    let any = init("struct", kw! {});
    assert_eq!(cast(value.clone(), &any), Ok(value.into()));
    assert_eq!(cast(map! {}, &any), Err("is invalid".into()));
}

#[test]
fn structs_that_were_not_defined_have_the_declared_fields() {
    let constraints = init(
        "struct",
        kw! { instance_of: "types_composite.Open", fields: kw!{ a: kw!{ type: "integer" } } },
    );
    let mut expected = StructValue::new("types_composite.Open");
    expected.fields.insert(atom!("a"), 1.into());
    assert_eq!(cast(map! { a: "1", b: 2 }, &constraints), Ok(expected.into()));
}

#[test]
fn resources_declare_their_attributes() {
    let constraints = init("struct", kw! { instance_of: *EMBEDDED });
    let input = map! { ("name"): "fred", title: "title" };
    let expected = Record::build(*EMBEDDED, map! { name: "fred", title: "title" });
    assert_eq!(cast(input.clone(), &constraints), Ok(expected.clone().into()));
    assert_eq!(cast(expected.clone(), &constraints), Ok(expected.clone().into()));
    assert_eq!(details(cast(map! {}, &constraints).unwrap_err()).len(), 2);
    let mut loaded = expected.clone();
    loaded.state = ash::value::RecordState::Loaded;
    let cast_again = cast(loaded, &constraints).unwrap();
    assert_eq!(cast_again.as_record().unwrap().state, ash::value::RecordState::Loaded);

    let lazy = Value::opaque(ResourceRef::Lazy(|| *EMBEDDED));
    let constraints = init("struct", kw! { instance_of: lazy });
    assert_eq!(cast(input, &constraints), Ok(expected.clone().into()));
    let dumped = dump(expected.clone(), &constraints).unwrap();
    assert_eq!(dumped, map! { name: "fred", title: "title", metadata: () }.into());
    assert_eq!(stored(string_keys(&dumped), &constraints), Ok(expected.into()));
}

#[test]
fn stored_nil_values_do_not_replace_defaults() {
    let fields = kw! { not_nil_by_default: kw!{ type: "string" } };
    let input = map! { ("not_nil_by_default"): () };
    let constraints = instance_of(kw! { fields: fields.clone() });
    let loaded = stored(input.clone(), &constraints).unwrap();
    assert_eq!(loaded.field("not_nil_by_default"), "foo".into());
    let constraints = instance_of(kw! { fields: fields, "preserve_nil_values?": true });
    let loaded = stored(input, &constraints).unwrap();
    assert_eq!(loaded.field("not_nil_by_default"), Value::Nil);
}

#[test]
fn stores_maps_with_nil_fields() {
    let constraints = instance_of(kw! {
        fields: kw!{ foo: kw!{ type: dump_test() }, bar: kw!{ type: "integer" } }
    });
    let dumped = map! { foo: "embedded:hello", bar: () };
    assert_eq!(dump(metadata("hello", ()), &constraints), Ok(dumped.clone().into()));
    let embedded =
        types::dump_to_embedded(&"struct".into(), metadata("hello", ()).into(), &constraints);
    assert_eq!(embedded, Ok(dumped.clone().into()));
    assert_eq!(stored(string_keys(&dumped.into()), &constraints), Ok(metadata("hello", ()).into()));
    assert_eq!(dump((), &constraints), Ok(Value::Nil));
    assert_eq!(dump("string", &constraints), Err(TypeError::Invalid));
    assert_eq!(stored("string", &constraints), Err(TypeError::Invalid));

    let fields = || kw! { fields: kw!{ foo: kw!{ type: "string" } } };
    for preserve in [true, false] {
        let constraints = instance_of(fields().with("preserve_nil_values?", preserve));
        assert_eq!(dump(metadata((), ()), &constraints), Ok(map! { foo: () }.into()));
    }
    let anonymous = init("struct", fields());
    assert_eq!(dump(metadata("a", ()), &anonymous), Ok(map! { foo: "a" }.into()));
    assert_eq!(stored(map! { foo: "a" }, &anonymous), Ok(map! { foo: "a" }.into()));
    let nothing = init("struct", kw! {});
    assert_eq!(dump(metadata("a", ()), &nothing), Err(TypeError::Invalid));
    assert_eq!(stored(map! { foo: "a" }, &nothing), Err(TypeError::Invalid));
}

#[test]
fn matches_instances() {
    let matches = |value: Value, constraints: &Keyword| {
        types::matches_type(&"struct".into(), &value, constraints)
    };
    assert!(matches(metadata((), ()).into(), &constraints()));
    assert!(!matches(StructValue::new("other").into(), &constraints()));
    assert!(matches(StructValue::new("other").into(), &kw! {}));
    assert!(!matches(map! {}.into(), &kw! {}));
}
