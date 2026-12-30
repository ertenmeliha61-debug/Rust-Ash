//! Values of the types in attributes and arguments of resources.

use super::*;
use ash::domain::DomainDsl;
use ash::resource::change::builtins::atomic_update;
use ash::resource::change::change_fn;
use ash::resource::{
    Accept, Action, ActionStep, ActionType, Argument, Attribute, ChangeDef, DefaultAction,
    ResourceDsl,
};
use ash::types::enums::{EnumDef, EnumValue};
use ash::types::{TypedStructDef, TypedStructField};
use ash::{Changeset, Domain, Map, Record, Resource, atom, kw, list, map};
use std::sync::LazyLock;

pub static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    DomainDsl::new("types_composite.Domain")
        .tap(|dsl| dsl.allow_unregistered = true)
        .build()
        .unwrap()
});
fn attribute(name: &str, type_: impl Into<TypeRef>, constraints: Keyword) -> Attribute {
    Attribute { public: true, constraints, ..Attribute::new(name, type_) }
}
fn definition(name: &str) -> ResourceDsl {
    let all = |type_| DefaultAction { type_, accept: Some(Accept::All) };
    ResourceDsl::new(format!("types_composite.{name}"))
        .tap(|dsl| dsl.domain = Some((*DOMAIN).into()))
        .add(Attribute::uuid_primary_key("id"))
        .add(all(ActionType::Create))
        .add(all(ActionType::Update))
}
fn changeset(resource: Resource, input: Map) -> Changeset {
    Changeset::for_create(resource, "create", input, ())
}
fn create(resource: Resource, input: Map) -> Record {
    ash::create(changeset(resource, input), ()).unwrap()
}
fn update(record: &Record, input: Map) -> ash::Result<Record> {
    ash::update(Changeset::for_update(record, "update", input, ()), ())
}

fn metadata() -> Keyword {
    kw! { fields: kw!{
        foo: kw!{ type: "string", "allow_nil?": false },
        bar: kw!{ type: "integer", constraints: kw!{ min: 0 } },
    } }
}
const METADATA: &str = "types_composite.AttributeMetadata";
static POST: LazyLock<Resource> = LazyLock::new(|| {
    let user = TypedStructDef::new(
        "types_composite.AttributeUser",
        vec![
            TypedStructField { allow_nil: false, ..TypedStructField::new("name", "string") },
            TypedStructField {
                default: Some(true.into()),
                ..TypedStructField::new("active", "boolean")
            },
        ],
    );
    let status = ["open", "closed"].map(|name| EnumValue::new(Atom::new(name))).to_vec();
    let definition = definition("Post")
        .add(attribute("map", "map", metadata()))
        .add(attribute("keyword", "keyword", metadata()))
        .add(attribute("struct", "struct", metadata().with("instance_of", METADATA)))
        .add(attribute("tuple", "tuple", metadata()))
        .add(attribute("other", "map", kw! {}))
        .add(attribute("user", user.into_type(), kw! {}))
        .add(attribute(
            "status",
            EnumDef::new("types_composite.PostStatus", status).into_type(),
            kw! {},
        ));
    definition.build().unwrap()
});

#[test]
fn fields_are_cast() {
    let post = create(
        *POST,
        map! {
            map: map!{ ("bar"): "2", foo: "bar", extra: 1 },
            keyword: map!{ ("bar"): (), foo: "bar" },
            struct: map!{ ("foo"): "bar", bar: "2", extra: "field" },
            tuple: map!{ ("bar"): "2", foo: "bar" },
            other: map!{ extra: "field" },
            user: map!{ name: "Ann" },
            status: "OPEN",
        },
    );
    assert_eq!(post["map"], map! { foo: "bar", bar: 2 }.into());
    assert_eq!(post["keyword"], kw! { foo: "bar", bar: () }.into());
    let struct_ = post["struct"].as_struct().unwrap();
    assert_eq!(struct_.name, Atom::new(METADATA));
    assert_eq!(struct_.fields, [(atom!("foo"), "bar".into()), (atom!("bar"), 2.into())].into());
    assert_eq!(post["tuple"], ("bar", 2).into());
    assert_eq!(post["other"], map! { extra: "field" }.into());
    assert_eq!(post["user"].field("active"), true.into());
    assert_eq!(post["status"], Value::atom("open"));
    assert!(changeset(*POST, map! {}).valid);
    let nil = map! { map: (), keyword: (), struct: (), tuple: (), user: () };
    assert!(changeset(*POST, nil).valid);
    // Fields that can be nil do not have to be there
    for name in ["map", "keyword", "struct"] {
        assert!(changeset(*POST, Map::new().with(name, map! { foo: "bar" })).valid);
        let changeset = changeset(*POST, Map::new().with(name, map! { foo: "bar", ("bar"): () }));
        let value = changeset.get_attribute(name);
        assert_eq!((value.field("foo"), value.field("bar")), ("bar".into(), Value::Nil));
    }
}

#[test]
fn errors_name_the_field_and_the_attribute() {
    for name in ["map", "keyword", "struct"] {
        let input = Value::from(map! { bar: -1 });
        let changeset = changeset(*POST, Map::new().with(name, input.clone()));
        let [missing, negative] = &changeset.errors[..] else {
            panic!("expected two errors, got {:?}", changeset.errors)
        };
        for (error, field) in [(missing, "foo"), (negative, "bar")] {
            assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
            assert_eq!(error.get_field(), Some(Atom::new(field)));
            assert_eq!(error.path(), [Value::atom(name)]);
            assert_eq!(error.get("value"), Some(&input));
        }
        assert_eq!(missing.get_message(), Some("field must be present"));
        assert!(missing.data().vars.is_empty());
        assert_eq!(negative.get_message(), Some("must be greater than or equal to %{min}"));
        assert_eq!(negative.data().vars, kw! { min: 0 });
    }
    // One error, with its field, message and variables
    let nil = ("foo", "value must not be nil", kw! {});
    let negative = || ("bar", "must be greater than or equal to %{min}", kw! { min: 0 });
    let maps = ["map", "keyword", "struct"].into_iter().flat_map(|name| {
        [
            (name, map! { ("foo"): "", bar: "2" }.into(), nil.clone()),
            (name, map! { foo: "hello", bar: -1 }.into(), negative()),
            (
                name,
                map! { foo: "hello", bar: "x" }.into(),
                ("bar", "is invalid", kw! { value: "x" }),
            ),
        ]
    });
    let tuples = [
        ("tuple", Value::from(((), 1)), nil.clone()),
        ("tuple", ("", "2").into(), nil.clone()),
        ("tuple", map! { ("bar"): 1 }.into(), nil.clone()),
        ("tuple", ("hello", -1).into(), negative()),
    ];
    for (name, input, (field, message, vars)) in maps.chain(tuples) {
        let changeset = changeset(*POST, Map::new().with(name, input.clone()));
        let [error] = &changeset.errors[..] else { panic!("{name}: {:?}", changeset.errors) };
        assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
        assert_eq!(error.get_field(), Some(Atom::new(field)));
        assert_eq!(error.get_message(), Some(message));
        assert_eq!(error.data().vars, vars);
        assert_eq!(error.path(), [Value::atom(name)]);
        assert_eq!(error.get("value"), Some(&input));
    }
    let errors = changeset(*POST, map! { tuple: ((), "x") }).errors;
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|error| error.path() == [Value::atom("tuple")]));
    let errors = changeset(*POST, map! { user: map!{ active: false } }).errors;
    assert_eq!(errors[0].get_field(), Some(atom!("name")));
    assert_eq!(errors[0].path(), [Value::atom("user")]);
    let errors = changeset(*POST, map! { status: "nope" }).errors;
    assert_eq!(errors[0].get_field(), Some(atom!("status")));
    assert_eq!(errors[0].get_message(), Some("is invalid"));
}

#[test]
fn errors_of_arguments_are_argument_errors() {
    let argument = Argument {
        constraints: kw! { instance_of: atom!("types_composite.NonExisting") },
        ..Argument::new("metadata", "struct")
    };
    let create = Action::create("create").tap(|action| {
        action.primary = true;
        action.arguments = vec![argument];
    });
    let resource = ResourceDsl::new("types_composite.InvalidPost")
        .tap(|dsl| dsl.domain = Some((*DOMAIN).into()))
        .add(Attribute::uuid_primary_key("id"))
        .add(create)
        .build()
        .unwrap();
    let other = ash::value::StructValue::new("types_composite.OtherStruct");
    let errors = changeset(resource, map! { metadata: other }).errors;
    assert_eq!(errors[0].kind(), ErrorKind::InvalidArgument);
    assert_eq!(errors[0].get_field(), Some(atom!("metadata")));
    assert_eq!(errors[0].get_message(), Some("is invalid"));
    assert!(errors[0].path().is_empty());
    assert!(changeset(resource, map! { metadata: () }).valid);
}

// Unions of embedded resources

fn member(name: &str) -> Resource {
    ResourceDsl::new(format!("types_composite.{name}"))
        .tap(|dsl| dsl.embedded = true)
        .add(attribute(name, "string", kw! { match: name }))
        .add(Attribute {
            writable: false,
            default: Some(name.into()),
            ..attribute("type", "string", kw! {})
        })
        .build()
        .unwrap()
}
static FOO: LazyLock<Resource> = LazyLock::new(|| member("foo"));
static BAR: LazyLock<Resource> = LazyLock::new(|| member("bar"));
fn foo_or_bar() -> Keyword {
    let tagged = |resource: Resource, tag: &str| {
        kw! { type: resource, "cast_tag?": false, tag: atom!("type"), tag_value: Atom::new(tag) }
    };
    kw! { types: kw!{ foo: tagged(*FOO, "foo"), bar: tagged(*BAR, "bar") } }
}
static EXAMPLE: LazyLock<Resource> = LazyLock::new(|| {
    let add_thing = Action::update("add_thing").tap(|action| {
        action.require_atomic = false;
        action.arguments = vec![Argument {
            allow_nil: false,
            constraints: foo_or_bar(),
            ..Argument::new("new_thing", "union")
        }];
        let append = |changeset: Changeset, _: &ash::Context| {
            let mut things = changeset.get_attribute("things").wrap_list();
            things.push(changeset.get_argument("new_thing"));
            changeset.change_attribute("things", things)
        };
        action.steps.push(ActionStep::Change(ChangeDef::new(change_fn(append))));
    });
    definition("Example")
        .add(attribute("thing", "union", foo_or_bar()))
        .add(attribute("things", TypeRef::array("union"), kw! { items: foo_or_bar() }))
        .add(add_thing)
        .build()
        .unwrap()
});
fn assert_is(value: &Value, member: &str) {
    let union = value.as_union().unwrap();
    assert_eq!(union.type_name, Atom::new(member));
    assert_eq!(union.value.field("type"), member.into());
    assert_eq!(union.value.field(member), member.into());
}

#[test]
fn embedded_members_are_created() {
    let input = map! { thing: map!{ type: atom!("foo"), foo: "foo" } };
    assert_is(&create(*EXAMPLE, input)["thing"], "foo");
    let input = map! { things: list![
        map! { type: "foo", foo: "foo" },
        Value::union("bar", map! { type: "bar", bar: "bar" }),
    ] };
    let example = create(*EXAMPLE, input);
    let things = example["things"].as_list().unwrap();
    assert_is(&things[0], "foo");
    assert_is(&things[1], "bar");

    let input =
        map! { things: list![map! { type: "bar", bar: "bar" }, map! { type: "foo", foo: "x" }] };
    let errors = changeset(*EXAMPLE, input).errors;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].get_field(), Some(atom!("foo")));
    assert_eq!(errors[0].path(), [Value::atom("things"), 1.into()]);
    assert_eq!(errors[0].get_message(), Some("must match the pattern %{regex}"));
}

#[test]
fn the_member_can_change() {
    let example = create(*EXAMPLE, map! { thing: map!{ type: "foo", foo: "foo" } });
    let example = update(&example, map! { thing: map!{ type: "bar", bar: "bar" } }).unwrap();
    assert_is(&example["thing"], "bar");
    let foo = Record::build(*FOO, map! { type: "foo", foo: "foo" });
    let example = update(&example, map! { thing: foo }).unwrap();
    assert_is(&example["thing"], "foo");
}

#[test]
fn members_change_between_values_and_records() {
    let mut types = foo_or_bar().get_keyword("types").unwrap().clone();
    types.put("bar", kw! { type: "string" });
    let constraints = init("union", kw! { types: types });
    let foo = Value::union("foo", Record::build(*FOO, map! { foo: "foo" }));
    let bar = Value::union("bar", "bar");
    let prepared = types::prepare_change(&"union".into(), &foo, "bar".into(), &constraints);
    assert_eq!(prepared, Ok(bar.clone()));
    let handled = types::handle_change(&"union".into(), &foo, bar.clone(), &constraints);
    assert_eq!(handled, Ok(bar));
}

/// With the storage `map_with_tag`.
#[test]
fn members_of_embedded_resources_are_stored_with_their_tag() {
    let baz = ResourceDsl::new("types_composite.Baz")
        .tap(|dsl| dsl.embedded = true)
        .add(Attribute { allow_nil: false, ..attribute("count", "integer", kw! {}) })
        .build()
        .unwrap();
    let foo = kw! { type: baz, tag: atom!("type"), tag_value: atom!("baz") };
    let constraints = kw! { storage: atom!("map_with_tag"), types: kw!{ foo: foo } };
    let example = ResourceDsl::new("types_composite.MapWithTagExample")
        .tap(|dsl| dsl.embedded = true)
        .add(attribute("thing", "union", constraints))
        .build()
        .unwrap();
    let type_ = TypeRef::from(example);
    let input = map! { thing: map!{ type: atom!("baz"), count: 100 } };
    let value = types::cast_input(&type_, input.clone().into(), &kw! {}).unwrap();
    assert_eq!(value.field("thing").field("value").field("count"), 100.into());
    let dumped = types::dump_to_native(&type_, value.clone(), &kw! {}).unwrap();
    assert_eq!(dumped, input.into());
    let loaded = types::cast_stored(&type_, through_json(&dumped), &kw! {}).unwrap();
    assert!(types::equal(&type_, &loaded, &value, &kw! {}));
}

#[test]
fn union_arguments_can_be_added_to_lists() {
    let as_union = Value::union("foo", map! { type: atom!("foo"), foo: "foo" });
    for start in [map! {}, map! { things: list![] }] {
        for new_thing in [Value::from(map! { type: "foo", foo: "foo" }), as_union.clone()] {
            let example = create(*EXAMPLE, start.clone());
            let input = map! { new_thing: new_thing };
            let changeset = Changeset::for_update(&example, "add_thing", input, ());
            let example = ash::update(changeset, ()).unwrap();
            assert_is(&example["things"].as_list().unwrap()[0], "foo");
        }
        let input = map! { things: list![as_union.clone()] };
        let example = update(&create(*EXAMPLE, start), input).unwrap();
        assert_is(&example["things"].as_list().unwrap()[0], "foo");
    }
}

/// Members with a primary key are updated in place.
#[test]
fn members_in_lists_are_matched_by_primary_key() {
    let tag = ResourceDsl::new("types_composite.UnionTag")
        .tap(|dsl| dsl.embedded = true)
        .add(Attribute { writable: true, ..Attribute::uuid_primary_key("id") })
        .add(attribute("type", "string", kw! {}))
        .add(attribute("name", "string", kw! {}))
        .add(attribute("score", "integer", kw! {}))
        .build()
        .unwrap();
    let types = kw! { types: kw!{
        tag: kw!{ type: tag, tag: atom!("type"), tag_value: atom!("tag") },
        text: kw!{ type: "string" },
    } };
    let resource = definition("Tagged")
        .add(attribute("tags", TypeRef::array("union"), kw! { items: types }))
        .build()
        .unwrap();
    let input = list!["text", map! { name: "trainer", score: 10, type: "tag" }];
    let tagged = create(resource, map! { tags: input });
    let original = tagged["tags"].as_list().unwrap()[1].field("value");
    let changed = map! { id: original.field("id"), score: 100, type: "tag" };
    let tagged = update(&tagged, map! { tags: list![changed, "other"] }).unwrap();
    let tags = tagged["tags"].as_list().unwrap();
    assert_eq!(tags[0].field("value").field("id"), original.field("id"));
    assert_eq!(tags[0].field("value").field("name"), "trainer".into());
    assert_eq!(tags[0].field("value").field("score"), 100.into());
    assert_eq!(tags[1], Value::union("text", "other"));
}

#[test]
fn equal_unions_are_not_a_change() {
    let circle = || {
        let circle = Resource::lookup("types_composite.Circle").unwrap_or_else(|| {
            ResourceDsl::new("types_composite.Circle")
                .tap(|dsl| dsl.embedded = true)
                .add(Attribute {
                    writable: false,
                    default: Some(atom!("circle").into()),
                    ..attribute("type", "atom", kw! {})
                })
                .add(Attribute { allow_nil: false, ..attribute("radius", "integer", kw! {}) })
                .build()
                .unwrap()
        });
        kw! {
            storage: atom!("map_with_tag"),
            types: kw!{ circle: kw!{ type: circle, tag: atom!("type"), tag_value: atom!("circle") } },
        }
    };
    let new_type = ash::types::new_type::NewTypeDef::new(
        "types_composite.Shape",
        || "union".into(),
        || kw! {},
    );
    let resource = definition("Drawing")
        .add(attribute("shape", "union", circle()))
        .add(attribute("new_type_shape", TypeRef::from_dynamic(new_type.into_type()), circle()))
        .add(attribute("shapes", TypeRef::array("union"), kw! { items: circle() }))
        .build()
        .unwrap();
    let shape = |radius: i32| Value::from(map! { type: atom!("circle"), radius: radius });
    let input = |radius| {
        map! { shape: shape(radius), new_type_shape: shape(radius), shapes: list![shape(radius)] }
    };
    let drawing = create(resource, input(5));
    let changes = |radius| {
        let changeset = Changeset::for_update(&drawing, "update", input(radius), ());
        assert!(changeset.valid, "{:?}", changeset.errors);
        ["shape", "new_type_shape", "shapes"].map(|name| changeset.changing_attribute(name))
    };
    assert_eq!(changes(5), [false; 3]);
    assert_eq!(changes(6), [true; 3]);
}

#[test]
fn members_can_change_between_values_and_lists() {
    let types = kw! { types: kw!{
        string: kw!{ type: "string" },
        strings: kw!{ type: TypeRef::array("string") },
        integers: kw!{ type: TypeRef::array("integer") },
    } };
    let resource = definition("Lists").add(attribute("thing", "union", types)).build().unwrap();
    let mut record = create(resource, map! { thing: Value::union("string", "Hello") });
    for value in [
        Value::union("strings", list!["Hello", "World"]),
        Value::union("integers", list![123, 456]),
        Value::union("string", "Hello"),
    ] {
        record = update(&record, map! { thing: value.clone() }).unwrap();
        assert_eq!(record["thing"], value);
    }
}

/// The data layer stores the dumped values, and updates run as an atomic update when they can.
#[test]
fn stored_unions_can_change_their_member() {
    let address = ResourceDsl::new("types_composite.Address")
        .tap(|dsl| dsl.embedded = true)
        .add(Attribute { allow_nil: false, ..attribute("street", "string", kw! {}) })
        .add(attribute("city", "string", kw! {}))
        .build()
        .unwrap();
    let types = kw! { types: kw!{
        text: kw!{ type: "string" }, number: kw!{ type: "integer" }, address: kw!{ type: address },
    } };
    let resource = definition("Widget")
        .tap(|dsl| {
            dsl.data_layer = Some(&ash::data_layer::ets::Ets);
            dsl.default_actions.push(DefaultAction { type_: ActionType::Read, accept: None });
        })
        .add(attribute("content", "union", types))
        .add(Action::update("update_record").tap(|action| {
            action.require_atomic = false;
            action.accept = Some(Accept::All);
        }))
        .build()
        .unwrap();
    let constraints = &resource.attribute("content").unwrap().constraints;
    let street = || map! { street: "1 Main St", city: "Springfield" };
    for action in ["update", "update_record"] {
        let mut widget = create(resource, map! { content: Value::union("text", "a") });
        for (input, member, value) in [
            (Value::from(10), "number", Value::from(10)),
            (Value::union("address", street()), "address", Record::build(address, street()).into()),
            (Value::from("b"), "text", Value::from("b")),
        ] {
            let changeset = Changeset::for_update(&widget, action, map! { content: input }, ());
            widget = ash::update(changeset, ()).unwrap();
            let read = ash::get(resource, widget["id"].clone(), ()).unwrap();
            let expected = Value::union(member, value);
            for content in [&widget["content"], &read["content"]] {
                assert_eq!(content.as_union().unwrap().type_name, Atom::new(member));
                let equal = types::equal(&"union".into(), content, &expected, constraints);
                assert!(equal, "{action}: {content:?} is not {expected:?}");
            }
        }
    }
}

/// Setting an enum to an expression checks the value when the update runs.
#[test]
fn enums_can_be_updated_atomically() {
    let lower = ["active", "archived"].map(|name| EnumValue::new(Atom::new(name))).to_vec();
    let mixed = ["open", "Closed"].map(|name| EnumValue::new(Atom::new(name))).to_vec();
    let lower = EnumDef::new("types_composite.AtomicLower", lower).into_type();
    let mixed = EnumDef::new("types_composite.AtomicMixed", mixed).into_type();
    let copy = |action: &str, from: &str| {
        Action::update(action).tap(|action| {
            action.require_atomic = true;
            action.accept = Some(Accept::Names(vec![]));
            for name in ["state", "status"] {
                let source = ash::Expr::field(&*format!("{from}_{name}"));
                let change = atomic_update(name, source, kw! {});
                action.steps.push(ActionStep::Change(ChangeDef::new(change)));
            }
        })
    };
    let resource = definition("AtomicEnums")
        .tap(|dsl| {
            dsl.data_layer = Some(&ash::data_layer::ets::Ets);
            dsl.default_actions.push(DefaultAction { type_: ActionType::Read, accept: None });
        })
        .add(attribute("state", &lower, kw! {}))
        .add(attribute("status", &mixed, kw! {}))
        .add(attribute("previous_state", lower, kw! {}))
        .add(attribute("previous_status", mixed, kw! {}))
        .add(attribute("raw_state", "string", kw! {}))
        .add(attribute("raw_status", "string", kw! {}))
        .add(copy("copy", "raw"))
        .add(copy("copy_previous", "previous"))
        .build()
        .unwrap();
    // From attributes of the same type
    let previous = map! { previous_state: "archived", previous_status: "Closed" };
    for (previous, state, status) in [
        (previous, Value::atom("archived"), Value::atom("Closed")),
        (map! {}, Value::Nil, Value::Nil),
    ] {
        let record = create(resource, previous.with("state", "active").with("status", "open"));
        let changeset = Changeset::for_update(&record, "copy_previous", map! {}, ());
        let record = ash::update(changeset, ()).unwrap();
        assert_eq!((&record["state"], &record["status"]), (&state, &status));
    }
    let copied = |state: Value, status: Value| {
        let input = map! { state: "active", raw_state: state, raw_status: status };
        ash::update(Changeset::for_update(create(resource, input), "copy", map! {}, ()), ())
    };
    let record = copied("ARCHIVED".into(), "closed".into()).unwrap();
    assert_eq!(record["state"], Value::atom("archived"));
    assert_eq!(record["status"], Value::atom("Closed"));
    let record = copied(Value::Nil, Value::Nil).unwrap();
    assert_eq!((&record["state"], &record["status"]), (&Value::Nil, &Value::Nil));
    for (state, status) in [("nope", "open"), ("active", "nope")] {
        let error = copied(state.into(), status.into()).unwrap_err().to_string();
        assert!(error.contains("must be one of"), "{error}");
    }
}
