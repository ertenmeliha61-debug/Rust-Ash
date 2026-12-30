//! Embedded values of records in a data layer.

use super::*;
use ash::error::{ErrorClass, TypeError};
use ash::types::{StorageType, Type};
use ash::{LoadStatement, Query, atom, list, map};

fn stored(name: &str, attributes: Vec<Attribute>) -> Resource {
    let all = |type_| DefaultAction { type_, accept: Some(ash::resource::Accept::All) };
    let dsl = ResourceDsl::new(format!("embedded.{name}"))
        .tap(|dsl| {
            dsl.domain = Some((*DOMAIN).into());
            dsl.data_layer = Some(&ash::data_layer::ets::Ets);
        })
        .add(Attribute::uuid_primary_key("id"))
        .add(all(ActionType::Create))
        .add(DefaultAction { type_: ActionType::Read, accept: None })
        .add(all(ActionType::Update));
    attributes.into_iter().fold(dsl, |dsl, attribute| dsl.add(attribute)).build().unwrap()
}
fn reload(record: &Record) -> Record {
    ash::get(record.resource, record["id"].clone(), ()).unwrap()
}

#[test]
fn values_survive_storage() {
    let tag = map! { name: "a", score: 1 };
    let attributes = vec![public("profile", *PROFILE), public("tags", TypeRef::array(*TAG))];
    let resource = stored("StoredAuthor", attributes);
    let profile = map! { first_name: "ash", last_name: "ketchum" };
    let record = create(resource, map! { profile: profile, tags: list![tag] }).unwrap();
    let loaded = reload(&record);
    for name in ["profile", "tags"] {
        let type_ = &resource.attribute(name).unwrap().type_;
        assert!(types::equal(type_, &loaded[name], &record[name], &kw! {}), "{:?}", loaded[name]);
    }
    let updated = update(&loaded, map! { profile: map!{ counter: 5 } }).unwrap();
    assert_eq!(updated["profile"].field("counter"), 5.into());
    assert_eq!(reload(&updated)["profile"].field("counter"), 5.into());
}

#[test]
fn nested_values_are_compared_without_metadata() {
    let inner = embedded("ComparedInner").add(public("value", "integer")).build().unwrap();
    let outer = embedded("ComparedOuter").add(public("inner", inner)).build().unwrap();
    let resource = stored("Compared", vec![public("items", TypeRef::array(outer))]);
    let items = |value: Value| map! { items: list![map! { inner: value }] };
    let one = || Value::from(map! { value: 1 });
    let record = reload(&create(resource, items(one())).unwrap());
    let changes = |record: &Record, value: Value| {
        Changeset::for_update(record, "update", items(value), ()).changing_attribute("items")
    };
    assert!(!changes(&record, one()));
    assert!(changes(&record, map! { value: 2 }.into()));
    let record = reload(&create(resource, items(Value::Nil)).unwrap());
    assert!(!changes(&record, Value::Nil));
    assert!(changes(&record, one()));
}

#[test]
fn queries_load_through_embedded_values() {
    let members = kw! { types: kw!{
        profile: kw!{ type: *PROFILE, tag: atom!("kind"), tag_value: "profile", "cast_tag?": false },
        text: kw!{ type: "string" },
    } };
    let resource = stored(
        "LoadedAuthor",
        vec![
            public("profile", *PROFILE),
            public("profiles", TypeRef::array(*PROFILE)),
            Attribute { constraints: members, ..public("either", "union") },
        ],
    );
    let profile = map! { first_name: "ash", last_name: "ketchum" };
    let tagged = map! { kind: "profile", first_name: "ash", last_name: "ketchum" };
    create(resource, map! { profile: profile.clone(), profiles: list![profile], either: tagged })
        .unwrap();
    create(resource, map! { either: "text" }).unwrap();

    let through = |name| (name, LoadStatement::from("full_name"));
    let load = LoadStatement::from(vec![
        through("profile"),
        through("profiles"),
        ("either", LoadStatement::from([("profile", ["full_name"])])),
    ]);
    let records = ash::read(Query::new(resource).load(load), ()).unwrap();
    assert_eq!(records.len(), 2);
    let name = Value::from("ash ketchum");
    let with_profile = records.iter().find(|record| !record["profile"].is_nil()).unwrap();
    assert_eq!(with_profile["profile"].field("full_name"), name);
    assert_eq!(with_profile["profiles"].as_list().unwrap()[0].field("full_name"), name);
    assert_eq!(with_profile["either"].field("value").field("full_name"), name);
    let text = records.iter().find(|record| record["profile"].is_nil()).unwrap();
    assert_eq!(text["either"], Value::union("text", "text"));

    let error = ash::read(Query::new(resource).load([("profile", ["nope"])]), ()).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
}

/// Stores something that it can not load again.
struct Corrupted;
impl Type for Corrupted {
    fn name(&self) -> Atom {
        "embedded.Corrupted".into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, _: Value, _: &Keyword) -> TypeResult {
        Err(TypeError::Invalid)
    }
    fn dump_to_native(&self, _: Value, _: &Keyword) -> TypeResult {
        Ok("raw_stored_value".into())
    }
}

#[test]
fn invalid_stored_values_are_reported_without_showing_them() {
    let embed =
        embedded("Corruptible").add(public("score", TypeRef::new(&Corrupted))).build().unwrap();
    let resource = stored("WithCorruptible", vec![public("profile", embed)]);
    let created = create(resource, map! { profile: map!{ score: 42 } });
    let error = created.and_then(|_| ash::read(resource, ())).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert!(!error.to_string().contains("raw_stored_value"), "{error}");
}
