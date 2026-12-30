//! Loading through the declared fields and members of values. Records inside of them that are
//! instances of a resource with field policies have the policies applied, even when nothing is
//! loaded.

use super::*;
use ash::domain::DomainDsl;
use ash::load::{LoadItem, LoadStatement, LoadedOpts};
use ash::policy::checks::{actor_attribute_equals, always};
use ash::policy::{FieldPolicy, Policy, PolicyAuthorizer, PolicyEntry};
use ash::resource::{Attribute, CalculationDef, ResourceDsl};
use ash::types::TypeLoadContext;
use ash::{Expr, Record, Resource, atom, kw, list, map};
use std::sync::{Arc, LazyLock};

static DOC: LazyLock<Resource> = LazyLock::new(|| {
    let public = |name| Attribute { public: true, ..Attribute::new(name, "string") };
    let length = Expr::call("string_length", vec![Expr::field("public_note")]);
    ResourceDsl::new("types_composite.NestedDoc")
        .tap(|dsl| {
            dsl.embedded = true;
            dsl.authorizers = vec![&PolicyAuthorizer];
            dsl.policies.entries =
                vec![PolicyEntry::Policy(Policy::new(vec![always()]).authorize_if(always()))];
            dsl.policies.field_policies = vec![
                FieldPolicy::new("admin_note", vec![])
                    .authorize_if(actor_attribute_equals("admin", true)),
                FieldPolicy::new("*", vec![]).authorize_if(always()),
            ];
        })
        .add(Attribute::uuid_primary_key("id"))
        .add(public("public_note"))
        .add(public("admin_note"))
        .add(CalculationDef {
            public: true,
            ..CalculationDef::new("note_length", "integer", length)
        })
        .build()
        .unwrap()
});
fn doc() -> Value {
    let id = ash::uuid::generate();
    Record::build(*DOC, map! { id: id, public_note: "visible", admin_note: "secret" }).into()
}
fn context(admin: bool) -> TypeLoadContext {
    static DOMAIN: LazyLock<ash::Domain> = LazyLock::new(|| {
        DomainDsl::new("types_composite.LoadingDomain")
            .tap(|dsl| dsl.allow_unregistered = true)
            .build()
            .unwrap()
    });
    TypeLoadContext {
        domain: Some(*DOMAIN),
        actor: Some(map! { admin: admin }.into()),
        authorize: Some(true),
        ..Default::default()
    }
}
fn doc_field() -> Keyword {
    kw! { type: "struct", constraints: kw!{ instance_of: *DOC } }
}
fn nested() -> Keyword {
    kw! { fields: kw!{ nested: doc_field(), count: kw!{ type: "integer" } } }
}
fn load(
    type_: impl Into<TypeRef>,
    values: Vec<Value>,
    load: impl Into<LoadStatement>,
    constraints: Keyword,
    admin: bool,
) -> ash::Result<Vec<Value>> {
    let type_ = type_.into();
    types::load(&type_, values, &load.into(), &init(&type_, constraints), &context(admin))
}
fn nothing() -> LoadStatement {
    LoadStatement::new()
}
fn is_hidden(doc: &Value) -> bool {
    assert_eq!(doc.field("public_note"), "visible".into());
    match doc.field("admin_note") {
        Value::ForbiddenField(field) => {
            assert_eq!(field.field, atom!("admin_note"));
            true
        }
        value => {
            assert_eq!(value, "secret".into());
            false
        }
    }
}

#[test]
fn types_can_be_loaded_on_when_a_field_can() {
    let without = kw! { fields: kw!{ count: kw!{ type: "integer" } } };
    for type_ in ["map", "keyword", "tuple"] {
        assert!(types::can_load(&type_.into(), &init(type_, nested())));
        assert!(!types::can_load(&type_.into(), &init(type_, without.clone())));
    }
    assert!(types::can_load(&"struct".into(), &kw! { instance_of: *DOC }));
    assert!(!types::can_load(&"struct".into(), &kw! {}));
    let union = |member: Keyword| init("union", kw! { types: kw!{ member: member } });
    assert!(types::can_load(&"union".into(), &union(doc_field())));
    assert!(!types::can_load(&"union".into(), &union(kw! { type: "integer" })));
}

#[test]
fn forbidden_fields_are_hidden_in_maps() {
    let values = || {
        vec![
            map! { nested: doc(), extra: "passthrough" }.into(),
            map! { extra: "passthrough" }.into(),
            Value::Nil,
        ]
    };
    let loaded = load("map", values(), nothing(), nested(), false).unwrap();
    assert!(is_hidden(&loaded[0].field("nested")));
    assert_eq!(loaded[0].field("extra"), "passthrough".into());
    assert_eq!(loaded[1..], values()[1..]);
    let loaded = load("map", values(), nothing(), nested(), true).unwrap();
    assert!(!is_hidden(&loaded[0].field("nested")));
    let several: Vec<Value> = (0..5).map(|_| map! { nested: doc() }.into()).collect();
    let loaded = load("map", several, nothing(), nested(), false).unwrap();
    assert_eq!(loaded.len(), 5);
    assert!(loaded.iter().all(|value| is_hidden(&value.field("nested"))));
}

#[test]
fn forbidden_fields_are_hidden_in_keywords() {
    let values = vec![kw! { extra: "first", nested: doc() }.into(), kw! { extra: 1 }.into()];
    let loaded = load("keyword", values.clone(), nothing(), nested(), false).unwrap();
    let keyword = loaded[0].as_keyword().unwrap();
    assert_eq!(keyword.keys().collect::<Vec<_>>(), [atom!("extra"), atom!("nested")]);
    assert!(is_hidden(&keyword.fetch("nested")));
    assert_eq!(loaded[1], values[1]);
}

#[test]
fn forbidden_fields_are_hidden_in_tuples() {
    let fields = kw! { fields: kw!{ label: kw!{ type: "string" }, doc: doc_field() } };
    let loaded = load("tuple", vec![("hello", doc()).into()], nothing(), fields, false).unwrap();
    let elements = loaded[0].as_tuple().unwrap();
    assert_eq!(elements[0], "hello".into());
    assert!(is_hidden(&elements[1]));
}

#[test]
fn forbidden_fields_are_hidden_in_unions() {
    let types = kw! { types: kw!{
        doc: doc_field(),
        docs: kw!{
            type: TypeRef::array("struct"),
            constraints: kw!{ items: kw!{ instance_of: *DOC } },
        },
        number: kw!{ type: "integer" },
    } };
    let values = vec![
        Value::union("number", 1),
        Value::union("doc", doc()),
        Value::union("docs", list![doc(), doc()]),
        Value::union("docs", list![]),
        Value::union("doc", doc()),
        Value::union("docs", list![doc()]),
    ];
    let loaded = load("union", values.clone(), nothing(), types, false).unwrap();
    assert_eq!(loaded[0], values[0]);
    assert_eq!(loaded[3], values[3]);
    assert!(is_hidden(&loaded[1].field("value")) && is_hidden(&loaded[4].field("value")));
    for (index, count) in [(2, 2), (5, 1)] {
        let value = loaded[index].field("value");
        let docs = value.as_list().unwrap();
        assert_eq!(docs.len(), count);
        assert!(docs.iter().all(is_hidden));
        let original = values[index].field("value");
        assert_eq!(docs[0].field("id"), original.as_list().unwrap()[0].field("id"));
    }
}

#[test]
fn lists_in_fields_keep_their_items() {
    let items = kw! { items: kw!{ instance_of: *DOC } };
    let fields =
        kw! { fields: kw!{ docs: kw!{ type: TypeRef::array("struct"), constraints: items } } };
    let values: Vec<Value> = vec![
        map! { docs: list![doc(), doc()] }.into(),
        map! { docs: () }.into(),
        map! { docs: list![doc()] }.into(),
    ];
    let loaded = load("map", values, nothing(), fields, false).unwrap();
    assert_eq!(loaded[0].field("docs").as_list().unwrap().len(), 2);
    assert_eq!(loaded[1].field("docs"), Value::Nil);
    assert!(is_hidden(&loaded[2].field("docs").as_list().unwrap()[0]));
}

/// Such as the ones of a list with items that a policy has hidden.
#[test]
fn values_that_are_no_records_are_left_alone() {
    use ash::value::{ForbiddenField, NotLoaded, NotLoadedType};
    let (field, kind) = (atom!("admin_note"), NotLoadedType::Attribute);
    let forbidden =
        Value::ForbiddenField(Arc::new(ForbiddenField { field, kind, original_value: Value::Nil }));
    let not_loaded = Value::NotLoaded(Arc::new(NotLoaded { field, kind, resource: None }));
    let values = vec![forbidden.clone(), Value::Nil, doc(), not_loaded.clone()];
    for (type_, constraints) in
        [(TypeRef::from(*DOC), kw! {}), (TypeRef::from("struct"), kw! { instance_of: *DOC })]
    {
        for statement in [nothing(), "note_length".into()] {
            let loaded = load(type_.clone(), values.clone(), statement, constraints.clone(), true);
            let loaded = loaded.unwrap();
            assert_eq!(loaded[0], forbidden);
            assert_eq!(loaded[1], Value::Nil);
            assert!(!is_hidden(&loaded[2]));
            assert_eq!(loaded[3], not_loaded);
        }
    }
}

#[test]
fn unknown_fields_can_not_be_loaded() {
    let error = load("map", vec![map! {}.into()], "unknown", nested(), false).unwrap_err();
    assert_eq!(
        error.message_text(),
        "cannot load [:unknown]: not declared fields. Declared fields: [:nested, :count]"
    );
}

#[test]
fn calculations_are_loaded_on_nested_records() {
    for admin in [true, false] {
        let statement = LoadStatement::from([("nested", ["note_length"])]);
        let values = vec![map! { nested: doc() }.into()];
        let loaded = load("map", values, statement, nested(), admin).unwrap();
        let doc = loaded[0].field("nested");
        assert_eq!(doc.field("note_length"), 7.into());
        assert_eq!(is_hidden(&doc), !admin);
    }
}

#[test]
fn calculations_are_loaded_on_members() {
    let types = || {
        kw! { types: kw!{ doc: doc_field(), other: doc_field(), number: kw!{ type: "integer" } } }
    };
    let values = || {
        vec![Value::union("doc", doc()), Value::union("number", 1), Value::union("other", doc())]
    };
    let one = LoadStatement::from([("doc", ["note_length"])]);
    let loaded = load("union", values(), one.clone(), types(), true).unwrap();
    assert_eq!(loaded[0].field("value").field("note_length"), 7.into());
    assert!(loaded[2].field("value").field("note_length").is_not_loaded());

    let constraints = init("union", types());
    let path = |segments: &[&str]| segments.iter().map(|s| Atom::new(s)).collect::<Vec<_>>();
    let is_loaded = |value: &Value, segments: &[&str], request: bool| {
        let opts = LoadedOpts { request, ..Default::default() };
        types::loaded(&"union".into(), value, &path(segments), &constraints, &opts)
    };
    assert!(is_loaded(&loaded[0], &["doc", "note_length"], true));
    assert!(is_loaded(&loaded[0], &["value", "note_length"], false));
    assert!(!is_loaded(&loaded[2], &["other", "note_length"], true));
    // A request for another member does not concern the value.
    assert!(is_loaded(&loaded[2], &["doc", "note_length"], true));
    assert!(!is_loaded(&loaded[2], &["unknown"], true));

    let every = LoadStatement::from([("*", ["note_length"])]);
    let values = vec![Value::union("doc", doc()), Value::union("other", doc())];
    let loaded = load("union", values, every, types(), true).unwrap();
    for value in loaded {
        assert_eq!(value.field("value").field("note_length"), 7.into());
    }
}

#[test]
fn statements_for_unions_are_merged_by_member() {
    let constraints = init(
        "union",
        kw! { types: kw!{ doc: doc_field(), other: doc_field(), number: kw!{ type: "integer" } } },
    );
    let left = LoadStatement::from([("doc", ["note_length"])]);
    let right = LoadStatement::from([("*", ["public_note"])]);
    let context = Default::default();
    let merged = types::merge_load(&"union".into(), &left, &right, &constraints, &context).unwrap();
    let nested = |name: &str| {
        let member = merged.iter().find(|item| item.name() == Some(name.into()));
        let Some(LoadItem::Field { nested, .. }) = member else { panic!("{name} is not loaded") };
        nested.names()
    };
    assert_eq!(merged.names(), ["doc", "other", "number"]);
    // Loading on a record keeps its attributes.
    assert_eq!(nested("doc"), ["note_length", "admin_note", "id", "public_note"]);
    assert_eq!(nested("other"), ["public_note"]);
    assert_eq!(nested("number"), ["public_note"]);
}
