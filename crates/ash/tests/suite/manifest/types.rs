use super::*;
use ash::manifest::generator::{is_named_type, resolve_definition, resolve_type, unwrap_new_type};
use ash::types::structs::InstanceOf;

fn resolve(type_: impl Into<TypeRef>) -> Type {
    resolve_type(&type_.into(), &kw! {})
}

/// Every built in type, with what upstream calls it.
#[test]
fn built_in_types() {
    use TypeKind::*;
    let scalar = [
        ("string", "Ash.Type.String", String, "String"),
        ("ci_string", "Ash.Type.CiString", CiString, "CiString"),
        ("integer", "Ash.Type.Integer", Integer, "Integer"),
        ("float", "Ash.Type.Float", Float, "Float"),
        ("decimal", "Ash.Type.Decimal", Decimal, "Decimal"),
        ("boolean", "Ash.Type.Boolean", Boolean, "Boolean"),
        ("uuid", "Ash.Type.UUID", Uuid, "UUID"),
        ("uuid_v7", "Ash.Type.UUIDv7", Uuid, "UUIDv7"),
        ("date", "Ash.Type.Date", Date, "Date"),
        ("time", "Ash.Type.Time", Time, "Time"),
        ("time_usec", "Ash.Type.TimeUsec", TimeUsec, "TimeUsec"),
        ("datetime", "Ash.Type.DateTime", DateTime, "DateTime"),
        ("utc_datetime", "Ash.Type.UtcDatetime", UtcDatetime, "UtcDateTime"),
        ("utc_datetime_usec", "Ash.Type.UtcDatetimeUsec", UtcDatetimeUsec, "UtcDateTimeUsec"),
        ("naive_datetime", "Ash.Type.NaiveDatetime", NaiveDatetime, "NaiveDateTime"),
        ("duration", "Ash.Type.Duration", Duration, "Duration"),
        ("binary", "Ash.Type.Binary", Binary, "Binary"),
        ("url_encoded_binary", "Ash.Type.UrlEncodedBinary", Binary, "UrlEncodedBinary"),
        ("term", "Ash.Type.Term", Term, "Term"),
        ("atom", "Ash.Type.Atom", Atom, "Atom"),
        ("module", "Ash.Type.Module", Atom, "Module"),
        ("file", "Ash.Type.File", Term, "File"),
        ("function", "Ash.Type.Function", Term, "Function"),
        ("vector", "Ash.Type.Vector", Term, "Vector"),
        ("duration_name", "Ash.Type.DurationName", TypeRef, "DurationName"),
        ("map", "Ash.Type.Map", Map, "Map"),
        ("keyword", "Ash.Type.Keyword", Keyword, "Keyword"),
        ("tuple", "Ash.Type.Tuple", Tuple, "Tuple"),
        ("struct", "Ash.Type.Struct", Struct, "Struct"),
        ("union", "Ash.Type.Union", Union, "Union"),
        ("range", "Ash.Type.Range", Unknown, "Range"),
        ("encrypted", "Ash.Type.Encrypted", Unknown, "Encrypted"),
        ("hmac", "Ash.Type.HMAC", Unknown, "HMAC"),
    ];
    for (short, module, kind, name) in scalar {
        for type_ in [resolve(short), resolve(module)] {
            assert_eq!((type_.kind, type_.name.as_str()), (kind, name), "{short}");
            assert_eq!(type_.effective_module().unwrap(), module);
        }
    }
    assert_eq!(scalar.len(), ash::types::registry::short_names().len());
}

#[test]
fn arrays() {
    let strings = resolve(TypeRef::array("string"));
    assert_eq!((strings.kind, strings.name.as_str()), (TypeKind::Array, "Array"));
    assert_eq!(strings.module, None);
    assert_eq!(strings.item_type.unwrap().kind, TypeKind::String);
    let numbers = resolve_type(&TypeRef::array("integer"), &kw! { items: kw! { min: 0 } });
    assert_eq!(numbers.item_type.unwrap().constraints, kw! { min: 0 });
}

#[test]
fn enums() {
    let status = resolve(TodoStatus);
    assert_eq!((status.kind, status.name.as_str()), (TypeKind::TypeRef, "TodoStatus"));
    assert_eq!(status.module, Some(TypeRef::from(TodoStatus)));

    let values = list![atom!("low"), atom!("medium"), atom!("high")];
    let priority = resolve_type(&"atom".into(), &kw! { one_of: values.clone() });
    assert_eq!((priority.kind, priority.name.as_str()), (TypeKind::Enum, "Enum"));
    assert_eq!(priority.values, Some(values.wrap_list()));
}

#[test]
fn unions() {
    let text = kw! {
        type: "string".into_type(), description: "Plain text content", tag: atom!("kind"),
        tag_value: "text"
    };
    let constraints =
        kw! { types: kw! { text: text, number: kw! { type: "integer".into_type() } } };
    let union = resolve_type(&"union".into(), &constraints);
    assert_eq!(union.members.as_ref().unwrap().len(), 2);
    let text = union.find_member("text").unwrap();
    assert_eq!(text.type_.kind, TypeKind::String);
    assert_eq!(text.description.as_deref(), Some("Plain text content"));
    assert_eq!((text.tag, &text.tag_value), (Some(atom!("kind")), &Some("text".into())));
    let number = union.find_member("number").unwrap();
    assert_eq!((&number.description, number.tag, &number.tag_value), (&None, None, &None));
    assert!(union.find_member("nope").is_none());
}
trait IntoType {
    fn into_type(self) -> TypeRef;
}
impl IntoType for &str {
    fn into_type(self) -> TypeRef {
        TypeRef::from(self)
    }
}

#[test]
fn composite_types() {
    let fields = kw! {
        name: kw! {
            type: "string".into_type(), "allow_nil?": false, description: "Display name"
        },
        age: kw! { type: "integer".into_type() }
    };
    let constraints = kw! { fields: fields };
    for (short, kind) in [
        ("map", TypeKind::Map),
        ("keyword", TypeKind::Keyword),
        ("struct", TypeKind::Struct),
        ("tuple", TypeKind::Tuple),
    ] {
        let type_ = resolve_type(&short.into(), &constraints);
        assert_eq!(type_.kind, kind);
        assert_eq!(type_.element_types.is_some(), short == "tuple");
        assert_eq!(type_.fields.is_some(), short != "tuple");
        assert_eq!(type_.nested_fields().len(), 2);
        let name = type_.find_field("name").unwrap();
        assert!(!name.allow_nil);
        assert_eq!(name.type_.kind, TypeKind::String);
        assert_eq!(name.description.as_deref(), Some("Display name"));
        let age = type_.find_field("age").unwrap();
        assert!(age.allow_nil && age.description.is_none());
        assert_eq!(type_.find_field_type("age").unwrap().kind, TypeKind::Integer);
        assert!(type_.find_field("nope").is_none());

        let untyped = resolve(short);
        assert!(untyped.fields.is_none() && untyped.element_types.is_none());
        assert!(!untyped.has_fields());
    }
}

#[test]
fn resources_and_structs() {
    let instance_of = |module: Value| resolve_type(&"struct".into(), &kw! { instance_of: module });
    let user = instance_of(User::resource().into());
    assert_eq!((user.kind, user.name.as_str()), (TypeKind::Resource, "User"));
    assert_eq!(user.resource_module, Some(User::resource()));
    assert_eq!(user.effective_resource(), Some(User::resource()));
    assert_eq!(user.effective_module(), Some(User::resource().name()));
    assert_eq!(user.module, Some("struct".into()));

    for metadata in
        [instance_of(TodoMetadata::resource().into()), resolve(TodoMetadata::type_ref())]
    {
        assert_eq!(metadata.kind, TypeKind::EmbeddedResource);
        assert_eq!(metadata.resource_module, Some(TodoMetadata::resource()));
        assert!(metadata.is_resource() && metadata.resource.is_none());
    }

    let other = instance_of(Value::atom("App.Money"));
    assert_eq!((other.kind, other.name.as_str()), (TypeKind::Struct, "Money"));
    assert_eq!(other.instance_of, Some(InstanceOf::Struct(atom!("App.Money"))));
    assert_eq!(other.effective_resource(), None);
}

#[test]
fn custom_types_are_unknown() {
    let type_ = resolve(CustomIdentifier::type_ref());
    assert_eq!((type_.kind, type_.name.as_str()), (TypeKind::Unknown, "CustomIdentifier"));
    assert_eq!(type_.effective_module(), Some(atom!("App.CustomIdentifier")));
}

#[test]
fn new_types_are_unwrapped() {
    let (type_, constraints) = unwrap_new_type(&CustomMetadata.into(), &kw! {});
    assert_eq!(type_, "map".into());
    assert_eq!(constraints.get_keyword("fields").unwrap().len(), 3);
    let (type_, constraints) = unwrap_new_type(&"utc_datetime_usec".into(), &kw! {});
    assert_eq!(type_, "datetime".into());
    assert_eq!(constraints.get_atom("precision"), Some(atom!("microsecond")));
    // Anything else stays as it is.
    assert_eq!(unwrap_new_type(&TodoStatus.into(), &kw! {}), (TodoStatus.into(), kw! {}));
    assert_eq!(unwrap_new_type(&"string".into(), &kw! {}), ("string".into(), kw! {}));
}

new_type! { pub ShortEmail, subtype_of: EmailString, constraints: [max_length: 20] }
new_type! { pub Emails, subtype_of: {:array, :string}, constraints: [min_length: 1] }

#[test]
fn definitions_of_named_types() {
    let status = resolve_definition(&TodoStatus.into());
    assert_eq!((status.kind, status.name.as_str()), (TypeKind::Enum, "TodoStatus"));
    assert_eq!(status.values.unwrap()[0], Value::atom("pending"));
    let duration = resolve_definition(&"duration_name".into());
    assert_eq!(duration.kind, TypeKind::Enum);
    assert_contains(&duration.values.unwrap(), &[Value::atom("year")]);

    let metadata = resolve_definition(&CustomMetadata.into());
    assert_eq!((metadata.kind, metadata.name.as_str()), (TypeKind::Map, "CustomMetadata"));
    assert_eq!(metadata.module, Some(CustomMetadata.into()));
    assert_eq!(metadata.nested_fields().len(), 3);
    // References to other named types stay references.
    let settings = resolve_definition(&parsing::DeepNestedSettings.into());
    assert_eq!(settings.find_field_type("inner_config").unwrap().kind, TypeKind::TypeRef);

    // New types can be based on each other, and on arrays.
    let email = resolve_definition(&ShortEmail.into());
    assert_eq!((email.kind, email.name.as_str()), (TypeKind::String, "ShortEmail"));
    assert_eq!(email.constraints.get_int("max_length"), Some(20));
    let emails = resolve_definition(&Emails.into());
    assert_eq!((emails.kind, emails.name.as_str()), (TypeKind::Array, "Emails"));
    assert_eq!(emails.item_type.unwrap().kind, TypeKind::String);
    // The instance of a typed struct has the name of the type.
    let stats = resolve_definition(&TaskStats.into());
    assert_eq!((stats.kind, stats.nested_fields().len()), (TypeKind::Struct, 4));
    assert_eq!(stats.effective_module(), Some(TypeRef::from(TaskStats).name()));

    // Types that have no name are described as usual.
    assert_eq!(resolve_definition(&"string".into()).kind, TypeKind::String);
}

#[test]
fn named_types() {
    let named: [TypeRef; 5] = [
        TodoStatus.into(),
        Percentage.into(),
        TaskStats.into(),
        "duration_name".into(),
        "utc_datetime".into(),
    ];
    let others: [TypeRef; 4] =
        ["string".into(), "integer".into(), TodoMetadata::type_ref(), TypeRef::array(TodoStatus)];
    assert!(named.iter().all(is_named_type));
    assert!(!others.iter().any(is_named_type));
}
