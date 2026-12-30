use super::*;
use ash::error::{ErrorDetail, TypeError};
use ash::types::{StorageType, Type};
use ash::{ErrorKind, atom, list, map};

/// Fails in a way that the value describes.
struct FailingType;
fn fail(value: Value) -> TypeResult {
    match value.as_str() {
        Some("fail_bare") => Err(TypeError::Invalid),
        Some("fail_message") => Err("custom error message".into()),
        Some("fail_detail") => {
            Err(TypeError::detail("keyword error", kw! { custom: atom!("data") }))
        }
        _ => Ok(value),
    }
}
impl Type for FailingType {
    fn name(&self) -> Atom {
        "embedded.FailingType".into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        fail(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        fail(value)
    }
}
static WITH_FAILING: LazyLock<Resource> = LazyLock::new(|| {
    embedded("WithFailing")
        .add(public("name", "string"))
        .add(public("failing_field", TypeRef::new(&FailingType)))
        .build()
        .unwrap()
});
fn detail(result: TypeResult) -> ErrorDetail {
    match result.unwrap_err() {
        TypeError::Details(mut details) if details.len() == 1 => details.remove(0),
        other => panic!("expected one detail, got {other:?}"),
    }
}
fn record(value: &str) -> Value {
    Record::build(*WITH_FAILING, map! { name: "test", failing_field: value }).into()
}

#[test]
fn storage_errors_name_the_field() {
    let type_ = TypeRef::from(*WITH_FAILING);
    for (value, message) in [
        ("fail_bare", "is invalid"),
        ("fail_message", "custom error message"),
        ("fail_detail", "keyword error"),
    ] {
        let stored = map! { ("name"): "test", ("failing_field"): value };
        let loaded = detail(types::cast_stored(&type_, stored.into(), &kw! {}));
        let dumped = detail(types::dump_to_native(&type_, record(value), &kw! {}));
        for error in [loaded, dumped] {
            assert_eq!(error.message, message);
            assert_eq!(error.vars.fetch("field"), Value::atom("failing_field"));
            assert_eq!(error.vars.has_key("custom"), value == "fail_detail");
        }
    }
}

#[test]
fn storage_errors_in_arrays_have_the_index() {
    let array = TypeRef::array(*WITH_FAILING);
    for (index, values, message) in [
        (1, ["valid", "fail_bare"], "is invalid"),
        (1, ["valid", "fail_message"], "custom error message"),
        (1, ["valid", "fail_detail"], "keyword error"),
        (0, ["fail_bare", "valid"], "is invalid"),
    ] {
        let is_detailed = values[1] == "fail_detail";
        let values = Value::list(values.map(record));
        let error = detail(types::dump_to_native(&array, values, &kw! {}));
        assert_eq!(error.vars.fetch("index"), index.into());
        assert_eq!(error.vars.fetch("field"), Value::atom("failing_field"));
        assert_eq!(error.message, message);
        assert_eq!(error.vars.has_key("custom"), is_detailed);
    }
}

/// Returns the errors that its input describes.
struct CastErrorType;
impl Type for CastErrorType {
    fn name(&self) -> Atom {
        "embedded.CastErrorType".into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        let nested = kw! { path: list![atom!("nested")] };
        Err(match value.as_str() {
            None => return Ok(value),
            Some("fields") => TypeError::detail(
                "invalid child",
                nested.with("fields", list![atom!("first"), atom!("second")]),
            ),
            Some("path") => TypeError::detail("invalid value", nested),
            Some("several") => TypeError::Mixed(vec![
                Ok(ErrorDetail { message: "invalid format".into(), vars: kw! {} }),
                Err(AshError::invalid_argument("quantity", "must be at least %{minimum}")
                    .value("bad")
                    .var("minimum", 2)
                    .at_path(&[Value::atom("nested")])),
            ]),
            Some(_) => TypeError::Errors(vec![ash::error::to_error_class(
                AshError::invalid_argument("quantity", "no").at_path(&[Value::atom("nested")]),
            )]),
        })
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}

#[test]
fn details_of_errors_are_kept() {
    let resource =
        embedded("CastErrors").add(public("custom", TypeRef::new(&CastErrorType))).build().unwrap();
    let array = TypeRef::array(resource);
    let errors_of = |kind: &str| match cast(&array, list![map! {}, map! { custom: kind }]) {
        Err(TypeError::Errors(errors)) => errors,
        other => panic!("{other:?}"),
    };
    let at = |names: &[&str]| -> Vec<Value> { [vec![1.into()], path(names)].concat() };

    let errors = errors_of("fields");
    let fields: Vec<_> = errors.iter().map(AshError::get_field).collect();
    assert_eq!(fields, [Some(atom!("first")), Some(atom!("second"))]);
    assert!(errors.iter().all(|error| error.path() == at(&["custom", "nested"])));

    let errors = errors_of("path");
    assert_eq!(errors[0].get_field(), Some(atom!("custom")));

    let errors = errors_of("several");
    assert_eq!(errors[0].get_field(), Some(atom!("custom")));
    assert_eq!(errors[0].path(), at(&[]));
    assert_eq!(errors[0].get("value"), Some(&"several".into()));
    assert_eq!(errors[1].kind(), ErrorKind::InvalidArgument);
    assert_eq!(errors[1].get("value"), Some(&"bad".into()));
    assert_eq!(errors[1].path(), at(&["custom", "nested"]));

    let errors = errors_of("class");
    assert_eq!(errors[0].kind(), ErrorKind::InvalidArgument);
    assert_eq!(errors[0].path(), at(&["custom", "nested"]));

    for kind in ["fields", "path", "several", "class"] {
        let changeset = Changeset::for_create(resource, "create", map! { custom: kind }, ());
        let expected: Vec<AshError> =
            changeset.errors.iter().map(|error| error.clone().at_path(&[1.into()])).collect();
        assert_eq!(errors_of(kind), expected, "{kind}");
    }
}
