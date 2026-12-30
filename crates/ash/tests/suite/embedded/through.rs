//! Loading through values that contain embedded resources, also for calculations that depend on it.

use super::*;
use ash::policy::checks::{always, never};
use ash::policy::{FieldPolicy, Policy, PolicyAuthorizer, PolicyEntry};
use ash::resource::Argument;
use ash::resource::calculation::Calculation;
use ash::types::new_type::NewTypeDef;
use ash::{CalculationContext, LoadStatement, Query, atom, list, map, opts};

fn text(name: &str, value: &str) -> Attribute {
    Attribute { default: Some(value.into()), ..public(name, "string") }
}
/// Greets with an argument.
fn greeting() -> CalculationDef {
    let greeting = Expr::op("<>", Expr::arg("greeting"), Expr::field("name"));
    CalculationDef {
        public: true,
        arguments: vec![Argument {
            default: Some("hello:".into()),
            ..Argument::new("greeting", "string")
        }],
        ..CalculationDef::new("greet", "string", greeting)
    }
}
/// Hides `secret` and `secret_name` from everyone.
fn bio(name: &str) -> Resource {
    let secret_name = CalculationDef {
        public: true,
        ..CalculationDef::new("secret_name", "string", Expr::field("name"))
    };
    embedded(name)
        .tap(|dsl| {
            dsl.authorizers = vec![&PolicyAuthorizer];
            dsl.policies.entries =
                vec![PolicyEntry::Policy(Policy::new(vec![always()]).authorize_if(always()))];
            dsl.policies.field_policies = vec![
                FieldPolicy::new("*", vec![]).authorize_if(always()),
                FieldPolicy::new("secret", vec![]).authorize_if(never()),
                FieldPolicy::new("secret_name", vec![]).authorize_if(never()),
            ];
        })
        .add(public("name", "string"))
        .add(public("secret", "string"))
        .add(text("type", name))
        .add(greeting())
        .add(secret_name)
        .build()
        .unwrap()
}
static BIO: LazyLock<Resource> = LazyLock::new(|| bio("bio"));
static OTHER_BIO: LazyLock<Resource> = LazyLock::new(|| bio("other_bio"));
static CONTENT: LazyLock<TypeRef> = LazyLock::new(|| {
    let constraints = || {
        let tagged = |resource: Resource, tag: &str| {
            kw! { type: resource, tag: atom!("type"), tag_value: tag }
        };
        let texts = TypeRef::array(*BIO);
        kw! { types: kw!{
            bio: tagged(*BIO, "bio"),
            other_bio: tagged(*OTHER_BIO, "other_bio"),
            bios: kw!{ type: texts.clone() },
            grouped: kw!{ type: TypeRef::array(texts) },
            note: kw!{ type: "string" },
        } }
    };
    let def = NewTypeDef::new("embedded.Content", || "union".into(), constraints);
    TypeRef::from_dynamic(def.into_type())
});

/// Loads a greeting on the values of other fields, and returns the ones it finds.
struct Greetings {
    greeting: &'static str,
}
impl Calculation for Greetings {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        let greet = LoadStatement::from([("greet", map! { greeting: self.greeting })]);
        LoadStatement::from(vec![
            ("bio", greet.clone()),
            ("content", LoadStatement::from([("bio", greet.clone())])),
            ("record", greet),
        ])
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let greetings = |record: &Record| {
            let content = record["content"].field("value").field("greet");
            list![record["bio"].field("greet"), content, record["record"].field("greet")]
        };
        Ok(Some(records.iter().map(greetings).collect()))
    }
}
static AUTHOR: LazyLock<Resource> = LazyLock::new(|| {
    let greetings = |name: &str, greeting| {
        let type_ = TypeRef::array("string");
        CalculationDef { public: true, ..CalculationDef::new(name, type_, Greetings { greeting }) }
    };
    let content = CalculationDef {
        public: true,
        ..CalculationDef::new("same_content", &*CONTENT, Expr::field("content"))
    };
    let instance_of = kw! { instance_of: *BIO };
    ResourceDsl::new("embedded.ThroughAuthor")
        .tap(|dsl| {
            dsl.domain = Some((*DOMAIN).into());
            dsl.data_layer = Some(&ash::data_layer::ets::Ets);
        })
        .add(Attribute::uuid_primary_key("id"))
        .add(DefaultAction { type_: ActionType::Create, accept: Some(ash::resource::Accept::All) })
        .add(DefaultAction { type_: ActionType::Read, accept: None })
        .add(public("bio", *BIO))
        .add(public("content", &*CONTENT))
        .add(Attribute { constraints: instance_of, ..public("record", "struct") })
        .add(greetings("polite", "good day:"))
        .add(greetings("rude", "hey:"))
        .add(content)
        .build()
        .unwrap()
});
fn bio_input(name: &str) -> Map {
    map! { type: "bio", name: name, secret: "x" }
}
fn load(record: Record, load: impl Into<LoadStatement>) -> Record {
    ash::load(record, load, ()).unwrap()
}
fn greet(greeting: &str) -> LoadStatement {
    LoadStatement::from([("greet", map! { greeting: greeting })])
}

#[test]
fn primitive_members_have_nothing_to_load() {
    let author = create(*AUTHOR, map! { content: "Just a note" }).unwrap();
    let statement = LoadStatement::from(vec![("bio", greet("hi:")), ("unknown", greet("hi:"))]);
    let author = load(author, ("content", statement));
    assert_eq!(author["content"], Value::union("note", "Just a note"));
}

#[test]
fn every_member_or_some_can_be_loaded() {
    for type_ in ["bio", "other_bio"] {
        let input = map! { type: type_, name: "ash" };
        let author = create(*AUTHOR, map! { content: input }).unwrap();
        let every = LoadStatement::from([("*", greet("hi:"))]);
        let loaded = load(author.clone(), ("content", every));
        assert_eq!(loaded["content"].field("value").field("greet"), "hi:ash".into());
        let both = LoadStatement::from([("bio", greet("a:")), ("other_bio", greet("b:"))]);
        let loaded = load(author, ("content", both));
        let expected = if type_ == "bio" { "a:ash" } else { "b:ash" };
        assert_eq!(loaded["content"].field("value").field("greet"), expected.into());
    }
}

#[test]
fn members_that_are_lists_keep_their_items() {
    let greetings = |bios: &Value| -> Vec<Value> {
        bios.as_list().unwrap().iter().map(|bio| bio.field("greet")).collect()
    };
    let bios = list![bio_input("a"), bio_input("b"), bio_input("c")];
    let author = create(*AUTHOR, map! { content: Value::union("bios", bios) }).unwrap();
    let author = load(author, ("content", LoadStatement::from([("bios", greet("x:"))])));
    let value = author["content"].field("value");
    assert_eq!(greetings(&value), ["x:a".into(), "x:b".into(), "x:c".into()]);

    let groups = list![list![bio_input("a"), bio_input("b")], list![], list![bio_input("c")]];
    let author = create(*AUTHOR, map! { content: Value::union("grouped", groups) }).unwrap();
    let author = load(author, ("content", LoadStatement::from([("grouped", greet("x:"))])));
    let value = author["content"].field("value");
    let groups: Vec<Vec<Value>> = value.as_list().unwrap().iter().map(greetings).collect();
    assert_eq!(groups, [vec!["x:a".into(), "x:b".into()], vec![], vec!["x:c".into()]]);
}

#[test]
fn field_policies_apply_to_what_is_loaded() {
    let author = create(*AUTHOR, map! { content: bio_input("ash") }).unwrap();
    let names = LoadStatement::from(["greet", "secret_name"]);
    let every = LoadStatement::from([("*", names)]);
    let opts = opts! { actor: map!{ name: "someone" }, authorize: true };
    for field in ["content", "same_content"] {
        let author = ash::load(author.clone(), (field, every.clone()), opts.clone()).unwrap();
        let bio = author[field].field("value");
        assert_eq!(bio.field("greet"), "hello:ash".into(), "{field}");
        assert!(bio.field("secret").is_forbidden_field(), "{field}: {bio:?}");
        assert!(bio.field("secret_name").is_forbidden_field(), "{field}: {bio:?}");
    }
}

/// Calculations load the same thing with other arguments than each other and the caller.
#[test]
fn dependencies_of_calculations_do_not_get_in_each_others_way() {
    let input = map! {
        bio: bio_input("ash"), content: bio_input("brock"), record: bio_input("misty"),
    };
    let author = create(*AUTHOR, input).unwrap();
    let statement = LoadStatement::from(vec![
        ("polite", LoadStatement::new()),
        ("rude", LoadStatement::new()),
        ("bio", greet("hi:")),
        ("content", LoadStatement::from([("bio", greet("yo:"))])),
    ]);
    let author = load(author, statement);
    let polite = list!["good day:ash", "good day:brock", "good day:misty"];
    assert_eq!(author["polite"], polite);
    assert_eq!(author["rude"], list!["hey:ash", "hey:brock", "hey:misty"]);
    assert_eq!(author["bio"].field("greet"), "hi:ash".into());
    assert_eq!(author["content"].field("value").field("greet"), "yo:brock".into());
}
