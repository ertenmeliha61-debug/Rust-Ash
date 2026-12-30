use super::*;
use ash::error::TypeError;
use ash::resource::{Accept, Action, Argument};
use ash::{ErrorKind, atom, list, map};

fn ketchum() -> Map {
    map! { first_name: "ash", last_name: "ketchum" }
}

#[test]
fn input_is_created_with_the_create_action() {
    let value = cast(*PROFILE, ketchum()).unwrap();
    let record = value.as_record().unwrap();
    assert_eq!(record.resource, *PROFILE);
    assert_eq!(record["first_name"], "ash".into());
    assert_eq!(record["counter"], 0.into());
    assert_eq!(cast(*PROFILE, value.clone()), Ok(value));
    assert_eq!(cast(*PROFILE, ()), Ok(Value::Nil));
    assert_eq!(cast(*PROFILE, ""), Ok(Value::Nil));
    assert_eq!(cast(*PROFILE, 1), Err(TypeError::Invalid));
    let string_keys = map! { ("first_name"): "ash", ("last_name"): "ketchum", ("counter"): "3" };
    assert_eq!(cast(*PROFILE, string_keys).unwrap().field("counter"), 3.into());
}

#[test]
fn validations_run_on_create() {
    let error = errors(create(*AUTHOR, map! { profile: map!{ first_name: "ash" } }));
    assert_eq!(error.len(), 1);
    assert_eq!(error[0].kind(), ErrorKind::InvalidAttribute);
    assert_eq!(error[0].get_field(), Some(atom!("last_name")));
    assert_eq!(error[0].get_message(), Some("must be present"));
    assert_eq!(error[0].path(), path(&["profile"]));
}

#[test]
fn the_action_can_be_chosen() {
    let resource = embedded("Chosen")
        .add(public("name", "string"))
        .add(Action::create("create").tap(|action| action.primary = true))
        .add(Action::create("import").tap(|action| {
            action.accept = Some(Accept::Names(vec![]));
            action.arguments =
                vec![Argument { allow_nil: false, ..Argument::new("full", "string") }];
            let change = |changeset: Changeset, _: &ash::Context| {
                let full = changeset.get_argument("full");
                changeset.force_change_attribute("name", full)
            };
            action.steps.push(ash::resource::ActionStep::Change(ash::resource::ChangeDef::new(
                ash::resource::change::change_fn(change),
            )));
        }))
        .build()
        .unwrap();
    let constraints = init(resource, kw! { create_action: atom!("import") });
    let cast = |input: Map| types::cast_input(&resource.into(), input.into(), &constraints);
    assert_eq!(cast(map! { full: "Ash" }).unwrap().field("name"), "Ash".into());
    assert!(cast(map! {}).is_err());
    let unknown = init(resource, kw! { create_action: atom!("nope") });
    let error = types::cast_input(&resource.into(), map! {}.into(), &unknown).unwrap_err();
    assert!(
        matches!(error, TypeError::Errors(errors) if errors[0].kind() == ErrorKind::NoSuchAction)
    );
}

#[test]
fn unknown_inputs_can_be_skipped() {
    let input = || {
        let mut input = ketchum();
        input.insert("extra", 1);
        input
    };
    let error = errors(create(*AUTHOR, map! { profile: input() }));
    assert_eq!(error[0].kind(), ErrorKind::NoSuchInput);
    for skipped in [list![atom!("*")], list!["extra"], Value::atom("extra")] {
        let constraints = init(*PROFILE, kw! { skip_unknown_inputs: skipped });
        let value = types::cast_input(&(*PROFILE).into(), input().into(), &constraints);
        assert_eq!(value.unwrap().field("first_name"), "ash".into());
    }
    let loose = kw! { skip_unknown_inputs: list![atom!("*")] };
    let tag = embedded("LooseTag").add(public("name", "string")).build().unwrap();
    let holder = embedded("LooseTagHolder")
        .add(Attribute { constraints: loose.clone(), ..public("tag", tag) })
        .add(Attribute { constraints: kw! { items: loose }, ..public("tags", TypeRef::array(tag)) })
        .add(public("strict_tag", tag))
        .build()
        .unwrap();
    let extra = |name: &str| map! { ("name"): name, ("extra"): 1 };
    let value = cast(holder, map! { ("tag"): extra("x"), ("tags"): list![extra("y"), extra("z")] });
    let value = value.unwrap();
    assert_eq!(value.field("tag").field("name"), "x".into());
    let names: Vec<Value> =
        value.field("tags").as_list().unwrap().iter().map(|tag| tag.field("name")).collect();
    assert_eq!(names, ["y".into(), "z".into()]);
    assert!(cast(holder, map! { ("strict_tag"): extra("x") }).is_err());

    // The primary key may always be given, even when it can not be set.
    let resource = embedded("ReadOnlyId")
        .add(Attribute::uuid_primary_key("id"))
        .add(public("name", "string"))
        .build()
        .unwrap();
    let id = ash::uuid::generate();
    let value = cast(resource, map! { ("id"): id.clone(), name: "a" }).unwrap();
    assert_ne!(value.field("id"), id.into());
}

#[test]
fn embedded_resources_can_be_nested() {
    let inner = embedded("NestedInner").add(public("value", "integer")).build().unwrap();
    let outer = embedded("NestedOuter").add(public("inner", inner)).build().unwrap();
    let value = cast(outer, map! { inner: map!{ value: "1" } }).unwrap();
    assert_eq!(value.field("inner").field("value"), 1.into());

    let author = parent("NestedParent", vec![public("outer", outer)]);
    let error = errors(create(author, map! { outer: map!{ inner: map!{ value: "x" } } }));
    assert_eq!(error[0].get_field(), Some(atom!("value")));
    assert_eq!(error[0].path(), path(&["outer", "inner"]));
}

#[test]
fn values_are_compared_by_their_attributes() {
    let type_ = TypeRef::from(*PROFILE);
    let equal = |left: &Value, right: &Value| types::equal(&type_, left, right, &kw! {});
    let one = cast(*PROFILE, ketchum()).unwrap();
    let mut same = one.as_record().unwrap().clone();
    same.put_metadata("something", 1);
    same.state = ash::value::RecordState::Loaded;
    assert!(equal(&one, &same.clone().into()));
    same.put("counter", 5);
    assert!(!equal(&one, &same.into()));
    assert!(!equal(&one, &Value::Nil));
    assert!(!types::simple_equality(&type_));
}

#[test]
fn types_are_the_same_for_every_reference() {
    let type_ = TypeRef::from(*PROFILE);
    assert_eq!(type_, TypeRef::from(*PROFILE));
    assert!(types::embedded(&TypeRef::array(&type_)));
    assert_eq!(type_.module().unwrap().embedded_resource(), Some(*PROFILE));
    assert!(types::matches_type(&type_, &cast(*PROFILE, ketchum()).unwrap(), &kw! {}));
    assert!(!types::matches_type(&type_, &cast(*TAG, map! { score: 1 }).unwrap(), &kw! {}));
}

#[test]
fn generates_input() {
    let generator = types::generator(&(*PROFILE).into(), &init(*PROFILE, kw! {})).unwrap();
    for input in generator.sample_seeded(1, 10) {
        assert!(input.as_map().is_some(), "{input:?}");
    }
    // Resources that contain themselves are not nested without end.
    static NODE: LazyLock<Resource> = LazyLock::new(|| {
        let child =
            types::embedded::type_for("embedded.Node".into(), ash::ResourceRef::Lazy(|| *NODE));
        embedded("Node").add(public("children", TypeRef::array(child))).build().unwrap()
    });
    let generator = types::generator(&(*NODE).into(), &init(*NODE, kw! {})).unwrap();
    assert!(generator.sample_many(5).iter().all(|input| input.field("children").is_nil()));
    let tree = map! { children: list![map! { children: list![map! {}] }] };
    let tree = cast(*NODE, tree).unwrap();
    let child = tree.field("children").as_list().unwrap()[0].clone();
    assert_eq!(child.field("children").as_list().unwrap().len(), 1);
}
