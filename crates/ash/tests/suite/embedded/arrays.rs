use super::*;
use ash::error::TypeError;
use ash::resource::{Accept, Action, Argument, DefaultValue, Identity};
use ash::{ErrorKind, atom, list, map};
use std::sync::atomic::{AtomicI64, Ordering};

fn valid() -> Map {
    map! { id: ash::uuid::generate(), quantity: "1" }
}
fn with(mut input: Map, name: &str, value: impl Into<Value>) -> Map {
    input.put(name, value);
    input
}
fn cast_errors(type_: impl Into<TypeRef>, value: Value) -> Vec<AshError> {
    match cast(type_, value).unwrap_err() {
        TypeError::Errors(errors) => errors,
        other => panic!("expected complete errors, got {other:?}"),
    }
}
fn simple() -> TypeRef {
    TypeRef::array(*SIMPLE)
}

#[test]
fn items_are_created() {
    let values = cast(simple(), list![valid(), valid()]).unwrap();
    let values = values.as_list().unwrap();
    assert_eq!(values.len(), 2);
    assert!(values.iter().all(|value| value.field("quantity") == 1.into()));
    let mixed = list![valid(), values[0].clone(), valid(), values[1].clone()];
    let mixed = cast(simple(), mixed).unwrap();
    let mixed = mixed.as_list().unwrap();
    assert_eq!((&mixed[1], &mixed[3]), (&values[0], &values[1]));
    assert_eq!(cast(simple(), list![]), Ok(list![]));
    assert_eq!(cast(simple(), ()), Ok(Value::Nil));
}

#[test]
fn items_with_validations_are_created() {
    let input = list![map! { name: "trainer", score: 10 }, map! { name: "human", score: 100 }];
    let author = create(*AUTHOR, map! { tags: input }).unwrap();
    let names: Vec<Value> =
        author["tags"].as_list().unwrap().iter().map(|tag| tag.field("name")).collect();
    assert_eq!(names, ["trainer".into(), "human".into()]);
}

/// Errors of a bulk action count the items that it creates.
#[test]
fn positions_in_errors_include_items_that_exist_already() {
    let tag = cast(*TAG, map! { name: "existing", score: 1 }).unwrap();
    let valid = map! { name: "valid", score: 1 };
    let input = list![tag.clone(), valid.clone(), tag.clone(), map! { name: "invalid" }];
    let errors = cast_errors(TypeRef::array(*TAG), input);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].get_field(), Some(atom!("score")));
    assert_eq!(errors[0].path(), [Value::Int(3)]);
    let values = cast(TypeRef::array(*TAG), list![tag.clone(), valid, tag.clone()]).unwrap();
    let values = values.as_list().unwrap();
    assert_eq!((&values[0], &values[2]), (&tag, &tag));
    assert_eq!(values[1].field("name"), "valid".into());
}

#[test]
fn casting_does_not_queue_notifications() {
    use ash::actions::helpers;
    assert!(helpers::start_transaction());
    for _ in 0..3 {
        cast(*TAG, map! { score: 1 }).unwrap();
        cast(TypeRef::array(*TAG), list![map! { score: 1 }]).unwrap();
        cast(simple(), list![valid()]).unwrap();
    }
    assert!(helpers::take_queued_notifications().is_empty());
    helpers::end_transaction();
}

#[test]
fn errors_have_the_index_of_the_item() {
    for (field, input) in [
        ("id", with(valid(), "id", "not-a-uuid")),
        ("quantity", with(valid(), "quantity", "not-a-number")),
    ] {
        let errors = cast_errors(simple(), list![valid(), input.clone()]);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].kind(), ErrorKind::InvalidAttribute);
        assert_eq!(errors[0].get_field(), Some(Atom::new(field)));
        assert_eq!(errors[0].get_message(), Some("is invalid"));
        assert_eq!(errors[0].get("value"), input.get_name(field));
        assert_eq!(errors[0].path(), [Value::Int(1)]);
    }
    let casted = cast(*SIMPLE, valid()).unwrap();
    let errors = cast_errors(simple(), list![casted, valid(), with(valid(), "quantity", 0)]);
    assert_eq!(errors[0].path(), [Value::Int(2)]);
    let errors = cast_errors(simple(), list![valid(), map! {}]);
    assert_eq!(errors[0].kind(), ErrorKind::Required);
    assert_eq!(errors[0].get_field(), Some(atom!("id")));
    assert_eq!(errors[0].path(), [Value::Int(1)]);
}

/// Items are created without a changeset when possible, which must not make a difference.
#[test]
fn errors_are_the_same_as_the_ones_of_a_changeset() {
    for (field, value) in [
        ("id", Value::from("not-a-uuid")),
        ("quantity", "not-a-number".into()),
        ("quantity", 0.into()),
        ("metadata", map! { count: 0 }.into()),
        ("metadata", map! { count: "not-an-integer" }.into()),
    ] {
        let invalid = with(valid(), field, value);
        let changeset = Changeset::for_create(*SIMPLE, "create", invalid.clone(), ());
        let expected: Vec<AshError> =
            changeset.errors.iter().map(|error| error.clone().at_path(&[1.into()])).collect();
        assert_eq!(cast_errors(simple(), list![valid(), invalid]), expected);
    }
}

#[test]
fn the_name_of_the_attribute_is_added_to_the_path() {
    let container = embedded("Container")
        .add(public("entries", simple()))
        .add(Action::create("create").tap(|action| {
            action.accept = Some(Accept::Names(vec![atom!("entries")]));
            action.arguments = vec![Argument::new("entry_inputs", simple())];
        }))
        .build()
        .unwrap();
    for name in ["entries", "entry_inputs"] {
        let input = map! { (name): list![valid(), with(valid(), "quantity", "0")] };
        let changeset = Changeset::for_create(container, "create", input, ());
        let [error] = &changeset.errors[..] else { panic!("{:?}", changeset.errors) };
        assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
        assert_eq!(error.get_field(), Some(atom!("quantity")));
        assert_eq!(error.path(), [Value::atom(name), 1.into()]);
        assert_eq!(error.get_message(), Some("must be greater than or equal to %{min}"));
        assert_eq!(error.get("value"), Some(&"0".into()));
        assert_eq!(error.data().vars.fetch("min"), 1.into());
    }
}

#[test]
fn the_number_of_items_can_be_limited() {
    let error = errors(create(*AUTHOR, map! { limited: list![valid(), valid(), valid()] }));
    assert_eq!(error[0].get_message(), Some("must have %{max} or fewer items"));
    let error = errors(create(*AUTHOR, map! { limited: list![] }));
    assert_eq!(error[0].get_message(), Some("must have %{min} or more items"));
}

#[test]
fn defaults_are_applied_to_every_item() {
    static COUNTER: AtomicI64 = AtomicI64::new(0);
    let next = || COUNTER.fetch_add(1, Ordering::Relaxed);
    let resource = embedded("Defaults")
        .add(public("name", "string"))
        .add(Attribute {
            default: Some(DefaultValue::lazy("next", next)),
            ..public("own", "integer")
        })
        .add(Attribute {
            default: Some(DefaultValue::lazy("next", next)),
            match_other_defaults: true,
            ..public("shared", "integer")
        })
        .add(Attribute { default: Some("x".into()), ..public("fixed", "string") })
        .build()
        .unwrap();
    let values = cast(TypeRef::array(resource), list![map! {}, map! { own: 50 }, map! {}]).unwrap();
    let field = |name: &str| -> Vec<Value> {
        values.as_list().unwrap().iter().map(|value| value.field(name)).collect()
    };
    let own = field("own");
    assert_ne!(own[0], own[2]);
    assert_eq!(own[1], 50.into());
    let shared = field("shared");
    assert!(shared.iter().all(|value| *value == shared[0] && !value.is_nil()));
    assert!(field("fixed").iter().all(|value| *value == "x".into()));
}

#[test]
fn unknown_inputs_of_items_can_be_skipped() {
    let read_only = Attribute { writable: false, ..public("name", "string") };
    let resource = embedded("ReadOnly").add(read_only).build().unwrap();
    let array = TypeRef::array(resource);
    let errors = cast_errors(&array, list![map! { ("name"): "x" }]);
    assert_eq!(errors[0].kind(), ErrorKind::NoSuchInput);
    let constraints = init(&array, kw! { items: kw!{ skip_unknown_inputs: list![atom!("*")] } });
    let values = types::cast_input(&array, list![map! { ("name"): "x" }], &constraints).unwrap();
    assert_eq!(values.as_list().unwrap()[0].field("name"), Value::Nil);
}

#[test]
fn items_are_matched_by_primary_key() {
    let input = map! { tags_with_id: list![map! { name: "trainer", score: 10 }] };
    let author = create(*AUTHOR, input).unwrap();
    let tag = author["tags_with_id"].as_list().unwrap()[0].clone();
    let with_score = |score: i64| {
        map! { tags_with_id: list![map! { ("id"): tag.field("id"), ("score"): score }] }
    };
    let error = errors(update(&author, with_score(1)));
    assert_eq!(error[0].get_field(), Some(atom!("score")));
    assert_eq!(error[0].get_message(), Some("must be increasing"));
    assert_eq!(error[0].path(), [Value::atom("tags_with_id"), 0.into()]);

    let updated = update(&author, with_score(100)).unwrap();
    let updated = updated["tags_with_id"].as_list().unwrap()[0].clone();
    assert_eq!(updated.field("id"), tag.field("id"));
    assert_eq!(updated.field("name"), "trainer".into());
    assert_eq!(updated.field("score"), 100.into());
    // Removing the tag is not allowed because it has a score.
    let error = errors(update(&author, map! { tags_with_id: list![] }));
    assert_eq!(error[0].get_message(), Some("must be absent"));
    let error = errors(update(&author, map! { tags_with_id: () }));
    assert_eq!(error[0].get_message(), Some("must be absent"));
}

#[test]
fn members_of_unions_are_matched_by_primary_key() {
    let member = kw! { type: *TAG_WITH_ID, tag: atom!("type"), tag_value: atom!("tag_with_id") };
    let union = Attribute {
        constraints: kw! { items: kw!{ types: kw!{ tag: member } } },
        ..public("union_tags", TypeRef::array("union"))
    };
    let author = parent("WithUnions", vec![union]);
    let tags = |tag: Map| map! { union_tags: list![with(tag, "type", "tag_with_id")] };
    let tag_of = |author: &Record| {
        author["union_tags"].as_list().unwrap()[0].as_union().unwrap().value.clone()
    };
    let author = create(author, tags(map! { name: "trainer", score: 10 })).unwrap();
    let tag = tag_of(&author);
    let updated = update(&author, tags(map! { id: tag.field("id"), score: 100 })).unwrap();
    let updated = tag_of(&updated);
    assert_eq!(updated.field("id"), tag.field("id"));
    assert_eq!((updated.field("name"), updated.field("score")), ("trainer".into(), 100.into()));
}

#[test]
fn items_without_primary_key_are_destroyed_and_created_again() {
    let author = create(*AUTHOR, map! { tags: list![map! { name: "a", score: 10 }] }).unwrap();
    let error = errors(update(&author, map! { tags: list![map! { name: "b" }] }));
    assert_eq!(error[0].get_message(), Some("must be present"));
    assert_eq!(error[0].path(), [Value::atom("tags"), 0.into()]);
    let error = errors(update(&author, map! { tags: list![map! { name: "b", score: 1 }] }));
    assert_eq!(error[0].get_message(), Some("must be absent"));
}

#[test]
fn items_are_unique() {
    let resource = embedded("Unique")
        .add(writable_id())
        .add(public("name", "ci_string"))
        .add(public("code", "string"))
        .add(Identity::new("unique_name", &["name"]))
        .add(Identity { nils_distinct: false, ..Identity::new("unique_code", &["code"]) })
        .build()
        .unwrap();
    let array = TypeRef::array(resource);
    let constraints = init(&array, kw! {});
    let check = |items: Value| {
        let values = types::cast_input(&array, items, &constraints).unwrap();
        types::apply_constraints(&array, values, &constraints)
    };
    let message = |items: Value| match check(items).unwrap_err() {
        TypeError::Details(details) => {
            ash::AshError::from(TypeError::Details(details)).message_text()
        }
        other => panic!("{other:?}"),
    };
    let id = ash::uuid::generate();
    let same_id = list![map! { id: id.clone(), code: "a" }, map! { id: id, code: "b" }];
    let error = message(same_id);
    assert!(error.contains("items must be unique on primary key with keys \"id\""), "{error}");
    let same_name = list![map! { name: "a", code: "1" }, map! { name: "A", code: "2" }];
    let error = message(same_name);
    assert!(error.contains("items must be unique on identity with keys \"name\""), "{error}");
    // `nil` names are different from each other, `nil` codes are not.
    assert!(check(list![map! { code: "1" }, map! { code: "2" }]).is_ok());
    let error = message(list![map! { name: "a" }, map! { name: "b" }]);
    assert!(error.contains("with keys \"code\""), "{error}");
}
