use super::*;
use ash::types::{TypedStructDef, TypedStructField};
use ash::value::StructValue;
use ash::{atom, kw, list, map};
use std::sync::LazyLock;

fn field(name: &str, type_: impl Into<TypeRef>) -> TypedStructField {
    TypedStructField::new(name, type_)
}
fn required(name: &str, type_: &str) -> TypedStructField {
    TypedStructField { allow_nil: false, ..field(name, type_) }
}
fn with_default(name: &str, type_: &str, default: impl Into<Value>) -> TypedStructField {
    TypedStructField { default: Some(default.into().into()), ..field(name, type_) }
}
static USER: LazyLock<TypeRef> = LazyLock::new(|| {
    let fields = vec![
        required("id", "uuid"),
        required("name", "string"),
        TypedStructField {
            constraints: kw! { match: "@" },
            description: Some("the user's email address, must contain a @".into()),
            ..field("email", "string")
        },
        TypedStructField { constraints: kw! { min: 0, max: 150 }, ..field("age", "integer") },
        with_default("active", "boolean", true),
    ];
    TypedStructDef::new("types_composite.User", fields).into_type()
});
const ID: &str = "123e4567-e89b-12d3-a456-426614174000";

fn user(input: ash::Map) -> ash::Result<StructValue> {
    TypedStructDef::of(&USER).unwrap().new_value(input)
}

#[test]
fn creates_instances() {
    let value = user(map! { id: ID, name: "John", ("email"): "john@example.com", age: "30" });
    let value = Value::from(value.unwrap());
    assert_eq!(value.as_struct().unwrap().name, atom!("types_composite.User"));
    assert_eq!(value.field("age"), 30.into());
    assert_eq!(value.field("active"), true.into());
    let inactive = user(map! { id: ID, name: "John", active: false }).unwrap();
    assert_eq!(inactive.get("active"), Some(&false.into()));
    assert_eq!(inactive.get("email"), Some(&Value::Nil));
}

#[test]
fn validates_input() {
    let error = user(map! { id: ID, name: "John", age: 200 }).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
    assert_eq!(error.get_field(), Some(atom!("age")));
    let error = user(map! { id: ID, email: "invalid" }).unwrap_err();
    let fields: Vec<_> = error.leaves().iter().map(|error| error.get_field()).collect();
    assert_eq!(fields, [Some(atom!("name")), Some(atom!("email"))]);
}

#[test]
fn defaults_can_be_collections() {
    let def = TypedStructDef::new(
        "types_composite.Defaults",
        vec![
            TypedStructField { allow_nil: false, ..with_default("name", "string", "John") },
            TypedStructField {
                default: Some(list!["a", "b"].into()),
                ..field("tags", TypeRef::array("string"))
            },
            with_default("config", "map", map! { key: "value" }),
        ],
    );
    let value = def.new_value(map! {}).unwrap();
    assert_eq!(value.get("name"), Some(&"John".into()));
    assert_eq!(value.get("tags"), Some(&list!["a", "b"]));
    assert_eq!(value.get("config"), Some(&map! { key: "value" }.into()));
    let value = def.new_value(map! { tags: list![], config: map!{} }).unwrap();
    assert_eq!(value.get("tags"), Some(&list![]));
    assert_eq!(value.get("config"), Some(&map! {}.into()));
}

#[test]
fn typed_structs_can_be_nested() {
    let reward =
        TypedStructDef::new("types_composite.Reward", vec![field("name", "string")]).into_type();
    let balance = TypedStructDef::new(
        "types_composite.Balance",
        vec![
            field("points", "float"),
            TypedStructField {
                default: Some(list![].into()),
                ..field("rewards", TypeRef::array(reward))
            },
        ],
    );
    let input = map! { ("points"): 150.0, ("rewards"): list![map! { ("name"): "Free Coffee" }] };
    let value = balance.new_value(input).unwrap();
    let rewards = value.get("rewards").unwrap().as_list().unwrap();
    assert_eq!(rewards[0].as_struct().unwrap().name, atom!("types_composite.Reward"));
    assert_eq!(rewards[0].field("name"), "Free Coffee".into());
}

#[test]
fn work_as_types() {
    let constraints = types::init(&USER, kw! {}).unwrap();
    let cast = |value: Value| types::cast_input(&USER, value, &constraints);
    let value = cast(map! { id: ID, name: "bar" }.into()).unwrap();
    assert_eq!(value.field("active"), true.into());
    assert_eq!(cast(value.clone()), Ok(value.clone()));
    assert_eq!(cast(Value::Nil), Ok(Value::Nil));
    assert_eq!(cast("".into()), Ok(Value::Nil));
    assert_eq!(cast(format!(r#"{{"id": "{ID}", "name": "bar"}}"#).into()), Ok(value.clone()));
    assert_eq!(cast(kw! { id: ID, name: "bar" }.into()), Ok(value.clone()));
    assert_eq!(cast(1.into()), Err(TypeError::Invalid));
    let error = cast(map! { id: ID }.into()).unwrap_err();
    let errors = types::errors_for_field(error, atom!("user"), ErrorKind::InvalidAttribute, None);
    assert_eq!(errors[0].get_field(), Some(atom!("name")));
    assert_eq!(errors[0].path(), [Value::atom("user")]);

    let dumped = types::dump_to_native(&USER, value.clone(), &constraints).unwrap();
    let loaded = types::cast_stored(&USER, through_json(&dumped), &constraints);
    assert_eq!(loaded, Ok(value));
}

#[test]
fn input_can_be_prepared() {
    let trim = |mut input: ash::Map| {
        let name = input.remove_name("name").unwrap_or_default();
        input.put("name", name.as_str().unwrap_or_default().trim());
        input
    };
    let type_ = TypedStructDef::new("types_composite.Trimmed", vec![required("name", "string")])
        .into_type_with(trim);
    let def = TypedStructDef::of(&type_).unwrap();
    let value = def.new_value(map! { ("name"): "  Ann  " }).unwrap();
    assert_eq!(value.get("name"), Some(&"Ann".into()));
}

#[test]
fn introspection() {
    let def = TypedStructDef::of(&USER).unwrap();
    let names: Vec<String> = def.field_names().iter().map(Atom::to_string).collect();
    assert_eq!(names, ["id", "name", "email", "age", "active"]);
    assert!(def.field("email").unwrap().description.is_some());
    assert!(def.field("nope").is_none());
    assert!(TypedStructDef::of(&"string".into()).is_none());
    assert!(types::new_type::is_new_type(&USER));
    assert_eq!(types::new_type::unwrap(&USER, &kw! {}).0, "struct".into());
}

#[test]
fn defaults_can_contain_collections() {
    let def = TypedStructDef::new(
        "types_composite.NestedDefaults",
        vec![
            TypedStructField {
                default: Some(list![list![]].into()),
                ..field("nested_list", TypeRef::array(TypeRef::array("string")))
            },
            TypedStructField {
                default: Some(list![map! {}].into()),
                ..field("maps", TypeRef::array("map"))
            },
            with_default("config", "map", map! { nested: map!{ key: "value" } }),
        ],
    );
    let value = def.new_value(map! {}).unwrap();
    assert_eq!(value.get("nested_list"), Some(&list![list![]]));
    assert_eq!(value.get("maps"), Some(&list![map! {}]));
    assert_eq!(value.get("config"), Some(&map! { nested: map!{ key: "value" } }.into()));
    let given = map! {
        nested_list: list![list!["a", "b"], list!["c"]],
        maps: list![map! { a: 1 }, map! { b: 2 }],
        config: map!{ custom: "map" },
    };
    let value = def.new_value(given.clone()).unwrap();
    for (name, expected) in given.iter() {
        assert_eq!(value.get(name.as_atom().unwrap()), Some(expected));
    }
}

/// What several typed structs have in common is a function that returns fields.
#[test]
fn fields_can_be_shared() {
    let event = |name: &str, own: Vec<TypedStructField>| {
        let base = vec![required("platform", "atom")];
        TypedStructDef::new(name, [base, own].concat())
    };
    let followed = event("types_composite.Followed", vec![required("follower_id", "string")]);
    let raided = event("types_composite.Raided", vec![required("raider_id", "string")]);
    let input = map! { platform: Value::atom("twitch"), follower_id: "123" };
    let value = followed.new_value(input).unwrap();
    assert_eq!(value.name, atom!("types_composite.Followed"));
    assert_eq!(value.get("platform"), Some(&Value::atom("twitch")));
    assert_eq!(value.get("follower_id"), Some(&"123".into()));
    let missing = |input: ash::Map| raided.new_value(input).unwrap_err().get_field().unwrap();
    assert_eq!(missing(map! { raider_id: "123" }), "platform");
    assert_eq!(missing(map! { platform: Value::atom("twitch") }), "raider_id");
}

mod as_attributes {
    use super::*;
    use ash::prelude::*;

    typed_struct! {
        pub Person {
            field :id, :uuid, allow_nil?: false
            field :name, :string, allow_nil?: false
            field :active, :boolean, default: true
        }
    }
    typed_struct! {
        pub Settings {
            field :name, :string, default: "John"
            field :tags, {:array, :string}, default: []
            field :metadata, :map, default: %{}
            field :options, {:array, :atom}, default: [:option1, :option2]
        }
    }
    domain! {
        pub HolderDomain, name: "types_composite.HolderDomain";
        resources { resource Holder }
    }
    resource! {
        pub Holder, name: "types_composite.Holder", domain: HolderDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :person, Person, public?: true
            attribute :settings, Settings, public?: true
        }
    }
    fn create(input: Map) -> Changeset {
        Changeset::for_create(Holder, "create", input, ())
    }

    #[test]
    fn maps_become_structs() {
        let changeset = create(map! { person: map! { id: ID, name: "bar" } });
        assert_eq!(changeset.errors, []);
        assert_eq!(changeset.get_attribute("person").field("active"), true.into());
        assert!(create(map! {}).valid && create(map! { person: () }).valid);
        assert!(!create(map! { person: map! { id: ID } }).valid);
    }

    #[test]
    fn defaults_are_applied() {
        let settings = |input: Map| {
            let changeset = create(map! { settings: input });
            assert_eq!(changeset.errors, []);
            let value = changeset.get_attribute("settings");
            ["name", "tags", "metadata", "options"].map(|name| value.field(name))
        };
        let options = list![Value::atom("option1"), Value::atom("option2")];
        let defaults = ["John".into(), list![], map! {}.into(), options.clone()];
        assert_eq!(settings(map! {}), defaults);
        let tags = list!["tag1", "tag2"];
        let metadata = map! { key: "value" };
        let input = map! { name: "Custom", tags: &tags, metadata: metadata.clone() };
        assert_eq!(settings(input), ["Custom".into(), tags, metadata.into(), options]);
    }
}
