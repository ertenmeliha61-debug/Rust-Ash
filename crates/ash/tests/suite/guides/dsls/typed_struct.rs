//! `documentation/dsls/DSL-Ash.TypedStruct.md`, and the examples of `Ash.TypedStruct`

use super::*;
use ash::types::{TypedStructDef, TypedStructField};

typed_struct! {
    /// What a user tells about themselves.
    pub UserProfile {
        field :username, :string, allow_nil?: false
        field :email, :string, constraints: [match: r"@"]
        field :age, :integer, constraints: [min: 0, max: 150]
        field :bio, :string {
            default ""
            description "Some words"
            constraints [allow_empty?: true]
        }
        field :verified, :boolean, default: false
    }
}
resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :profile, UserProfile, public?: true
        attribute :former_profiles, {:array, UserProfile}, public?: true
    }
}

#[test]
fn new() {
    let profile = UserProfile::new(map! { username: "john", email: "john@example.com" }).unwrap();
    assert_eq!(profile["username"], "john".into());
    assert_eq!((&profile["bio"], &profile["verified"]), (&"".into(), &false.into()));
    assert_eq!(profile["age"], Value::Nil);
    let profile = UserProfile::new(map! { username: "jane", age: 25 }).unwrap();
    assert_eq!(profile["age"], 25.into());

    for (input, message) in [
        (map! {}, "username"),
        (map! { username: "x", email: "nope" }, "email"),
        (map! { username: "x", age: 151 }, "age"),
    ] {
        let error = UserProfile::new(input).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[test]
fn as_a_type() {
    let input = map! {
        profile: map! { username: "ted", age: "30" },
        former_profiles: list![UserProfile::new(map! { username: "old" }).unwrap()],
    };
    let user = ash::create_input(User, input, ()).unwrap();
    assert_eq!(user["profile"].field("age"), 30.into());
    let user = ash::read_one(User, ()).unwrap().unwrap_or(user);
    assert_eq!(user["profile"].field("username"), "ted".into());
    assert_eq!(user["former_profiles"].as_list().unwrap()[0].field("username"), "old".into());
    let error = ash::create_input(User, map! { profile: map! { username: "x", age: -1 } }, ());
    let error = error.unwrap_err().to_string();
    assert!(error.contains("must be greater than or equal to 0"), "{error}");
    let query = Query::new(User::resource()).filter(expr!(profile[:username] == "ted"));
    assert_eq!(ash::read(query, ()).unwrap().len(), 1);
}

#[test]
fn preparing_the_input_of_new() {
    let fields = vec![
        TypedStructField { allow_nil: false, ..TypedStructField::new("name", "string") },
        TypedStructField::new("created_at", "utc_datetime"),
    ];
    let custom = TypedStructDef::new("guides.CustomStruct", fields).into_type_with(|input| {
        match input.has_name("created_at") {
            true => input,
            false => input.with("created_at", Value::now()),
        }
    });
    let value = ash::types::cast_input(&custom, map! { name: "x" }.into(), &kw! {}).unwrap();
    assert!(!value.field("created_at").is_nil(), "{value:?}");
    let def = TypedStructDef::of(&custom).unwrap();
    assert_eq!(def.field_names(), ["name", "created_at"]);
}
