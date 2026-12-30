use super::*;
use ash::types::TypeLoadContext;
use ash::{LoadStatement, atom, list, map};

fn ketchum() -> Map {
    map! { first_name: "ash", last_name: "ketchum" }
}

#[test]
fn calculations_are_loaded_when_casting() {
    let author = create(*AUTHOR, map! { loaded_profile: ketchum() }).unwrap();
    assert_eq!(author["loaded_profile"].field("full_name"), "ash ketchum".into());

    let constraints = init(*PROFILE, kw! { load: list![atom!("full_name")] });
    let stored = map! { ("first_name"): "ash", ("last_name"): "ketchum" };
    let loaded = types::cast_stored(&(*PROFILE).into(), stored.into(), &constraints).unwrap();
    assert_eq!(loaded.field("full_name"), "ash ketchum".into());
}

#[test]
fn calculations_can_be_loaded_on_a_record() {
    let profile = cast(*PROFILE, ketchum()).unwrap().into_record().unwrap();
    for opts in [ash::opts! {}, ash::opts! { domain: *DOMAIN }] {
        let profile = ash::load(profile.clone(), "full_name", opts).unwrap();
        assert_eq!(profile["full_name"], "ash ketchum".into());
    }
}

#[test]
fn values_can_be_loaded_through() {
    let type_ = TypeRef::array(*PROFILE);
    let values = cast(&type_, list![ketchum(), ketchum()]).unwrap();
    let load = LoadStatement::from("full_name");
    let context = TypeLoadContext::default();
    let loaded = types::load(&type_, vec![Value::Nil, values], &load, &kw! {}, &context).unwrap();
    assert_eq!(loaded[0], Value::Nil);
    for value in loaded[1].as_list().unwrap() {
        assert_eq!(value.field("full_name"), "ash ketchum".into());
    }
}

#[test]
fn lists_can_be_sorted_when_casting() {
    let resource = embedded("Sorted").add(public("name", "string")).build().unwrap();
    let array = TypeRef::array(resource);
    let constraints = init(&array, kw! { items: kw!{ sort: kw!{ name: atom!("desc") } } });
    let input = list![map! { name: "a" }, map! { name: "c" }, map! { name: "b" }];
    let values = types::cast(&array, input, &constraints).unwrap();
    let names: Vec<Value> =
        values.as_list().unwrap().iter().map(|value| value.field("name")).collect();
    assert_eq!(names, ["c".into(), "b".into(), "a".into()]);
}
