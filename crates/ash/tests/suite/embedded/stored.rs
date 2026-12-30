use super::*;
use ash::error::TypeError;
use ash::types::StorageStability;
use ash::value::{ForbiddenField, NotLoadedType};
use ash::{atom, map};

#[test]
fn values_are_stored_as_maps() {
    let type_ = TypeRef::from(*TAG);
    let record = Record::build(*TAG, map! { name: "a", score: 1, key: "foo" });
    let dumped = types::dump_to_native(&type_, record.clone().into(), &kw! {}).unwrap();
    assert_eq!(dumped, map! { name: "a", score: 1, different_key: "foo" }.into());
    let stored = map! { ("name"): "a", ("score"): 1, ("different_key"): "foo", ("other"): 1 };
    assert_eq!(types::cast_stored(&type_, stored.into(), &kw! {}), Ok(record.into()));
    // Validations do not run on stored values.
    let empty = Record::new(*TAG);
    assert_eq!(types::cast_stored(&type_, map! {}.into(), &kw! {}), Ok(empty.into()));
    for value in [Value::from("a"), 1.into()] {
        assert_eq!(types::cast_stored(&type_, value.clone(), &kw! {}), Err(TypeError::Invalid));
        assert_eq!(types::dump_to_native(&type_, value, &kw! {}), Err(TypeError::Invalid));
    }
    assert_eq!(types::cast_stored(&type_, Value::Nil, &kw! {}), Ok(Value::Nil));
}

#[test]
fn nil_values_can_be_left_out() {
    let resource = embedded("NoNils")
        .tap(|dsl| dsl.embed_nil_values = false)
        .add(public("name", "string"))
        .add(public("score", "integer"))
        .build()
        .unwrap();
    let record = Record::build(resource, map! { name: "foo" });
    let dumped = types::dump_to_embedded(&resource.into(), record.into(), &kw! {});
    assert_eq!(dumped, Ok(map! { name: "foo" }.into()));
}

#[test]
fn forbidden_fields_are_stored_with_their_value() {
    let mut record = Record::build(*TAG, map! { score: 1 });
    record.put(
        "name",
        Value::ForbiddenField(std::sync::Arc::new(ForbiddenField {
            field: atom!("name"),
            kind: NotLoadedType::Attribute,
            original_value: "secret".into(),
        })),
    );
    let dumped = types::dump_to_native(&(*TAG).into(), record.into(), &kw! {}).unwrap();
    assert_eq!(dumped.field("name"), "secret".into());
}

#[test]
fn nested_values_are_stored() {
    let inner = embedded("StoredInner").add(public("data", "binary")).build().unwrap();
    let outer =
        embedded("StoredOuter").add(public("inners", TypeRef::array(inner))).build().unwrap();
    let type_ = TypeRef::from(outer);
    let data = Value::binary([1, 254, 207]);
    let value = cast(outer, map! { inners: ash::list![map! { data: data }] }).unwrap();
    let dumped = types::dump_to_native(&type_, value.clone(), &kw! {}).unwrap();
    let json = Value::from(dumped.to_json());
    let loaded = types::cast_stored(&type_, json, &kw! {}).unwrap();
    assert!(types::equal(&type_, &loaded, &value, &kw! {}));
}

#[test]
fn stability_depends_on_the_attributes() {
    let stability = types::storage_stability(&(*TAG).into(), &kw! {});
    assert_eq!(stability, StorageStability::Stable);
}

ash::resource! {
    pub Compact, data_layer: :embedded, embed_nil_values?: false;
    attributes {
        attribute :name, :string, public?: true
        attribute :score, :integer, public?: true
    }
}

#[test]
fn nil_values_can_be_left_out_with_an_option_of_the_macro() {
    let type_ = TypeRef::from(<Compact as ash::ResourceModule>::resource());
    let value = types::cast_input(&type_, map! { name: "foo" }.into(), &kw! {}).unwrap();
    let dumped = types::dump_to_embedded(&type_, value, &kw! {});
    assert_eq!(dumped, Ok(map! { name: "foo" }.into()));
}
