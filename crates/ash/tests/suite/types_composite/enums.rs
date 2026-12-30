use super::*;
use ash::types::Atomic;
use ash::types::enums::{EnumDef, EnumType, EnumValue, enum_type, match_values};
use ash::{Expr, atom, kw};

fn status() -> TypeRef {
    let values = ["open", "Closed", "NeverHappened", "Always_Was"];
    let values = values.map(|name| EnumValue::new(Atom::new(name))).to_vec();
    EnumDef::new("types_composite.Status", values).into_type()
}
fn cast(type_: &TypeRef, value: impl Into<Value>) -> TypeResult {
    types::cast_input(type_, value.into(), &kw! {})
}

#[test]
fn matches_values_and_their_text_in_any_case() {
    let status = status();
    let open = Ok(Value::atom("open"));
    for input in [Value::atom("open"), "open".into(), "OpEn".into(), Value::atom("OPEN")] {
        assert_eq!(cast(&status, input), open);
    }
    assert_eq!(cast(&status, "nEveRHAppened"), Ok(Value::atom("NeverHappened")));
    assert_eq!(cast(&status, "always_was"), Ok(Value::atom("Always_Was")));
    assert_eq!(cast(&status, ()), Ok(Value::Nil));
    assert_eq!(cast(&status, "what"), Err(TypeError::Invalid));
    assert_eq!(cast(&status, ash::list![1]), Err(TypeError::Invalid));
    assert!(types::matches_type(&status, &Value::atom("Closed"), &kw! {}));
    assert!(!types::matches_type(&status, &"Closed".into(), &kw! {}));
}

#[test]
fn stores_strings() {
    let status = status();
    assert_eq!(types::storage_type(&status, &kw! {}), StorageType::String);
    let dumped = types::dump_to_native(&status, Value::atom("Closed"), &kw! {});
    assert_eq!(dumped, Ok("Closed".into()));
    assert_eq!(types::dump_to_native(&status, Value::Nil, &kw! {}), Ok(Value::Nil));
    let loaded = types::cast_stored(&status, "Closed".into(), &kw! {});
    assert_eq!(loaded, Ok(Value::atom("Closed")));
    let untrusted = types::cast_from_untrusted_embedded(&status, "Closed".into(), &kw! {});
    assert_eq!(untrusted, Ok(Value::atom("Closed")));
}

#[test]
fn values_can_be_strings() {
    let values = vec![EnumValue::new("first one"), EnumValue::new(atom!("second"))];
    let mixed = EnumDef::new("types_composite.Mixed", values).into_type();
    assert_eq!(cast(&mixed, "First One"), Ok("first one".into()));
    assert_eq!(cast(&mixed, "second"), Ok(Value::atom("second")));
}

#[test]
fn labels_and_descriptions() {
    let definition = EnumDef::new(
        "types_composite.Descriptive",
        vec![
            EnumValue::new(atom!("foo")).description("Clearly a foo"),
            EnumValue::new(atom!("a_thing_with_no_description")),
            EnumValue::new(atom!("with_details"))
                .description("Look I have a description")
                .label("I have a label"),
        ],
    );
    let type_ = definition.into_type();
    let definition = type_.module().unwrap().enum_type().unwrap();
    let label = |name| definition.label(&Value::atom(name));
    let description = |name| definition.description(&Value::atom(name));
    let values: Vec<Value> = definition.values().into_iter().map(|value| value.value).collect();
    let expected = ["foo", "a_thing_with_no_description", "with_details"];
    assert_eq!(values, expected.map(Value::atom));
    assert_eq!(label("foo").as_deref(), Some("Foo"));
    assert_eq!(description("foo").as_deref(), Some("Clearly a foo"));
    let expected = "A thing with no description";
    assert_eq!(label("a_thing_with_no_description").as_deref(), Some(expected));
    assert_eq!(description("a_thing_with_no_description"), None);
    assert_eq!(label("with_details").as_deref(), Some("I have a label"));
    assert_eq!(description("with_details").as_deref(), Some("Look I have a description"));
    assert_eq!(label("unknown"), None);
}

/// Accepts more input than the values.
struct GlassState;
impl EnumType for GlassState {
    fn values(&self) -> Vec<EnumValue> {
        ["empty", "half_full", "full"].map(|name| EnumValue::new(Atom::new(name))).to_vec()
    }
    fn match_value(&self, input: &Value) -> Option<Value> {
        match input.as_text() {
            Some("half_empty") => Some(Value::atom("half_full")),
            _ => match_values(&self.values(), input),
        }
    }
    fn label(&self, value: &Value) -> Option<String> {
        match value.as_text() {
            Some("full") => Some("Very full".into()),
            _ => EnumDef::new("types_composite.GlassState", self.values()).label(value),
        }
    }
    fn description(&self, value: &Value) -> Option<String> {
        (*value == Value::atom("empty")).then(|| "Drink something".into())
    }
}

#[test]
fn behaviour_can_be_customized() {
    let type_ = enum_type("types_composite.GlassState", GlassState);
    assert_eq!(cast(&type_, "half_empty"), Ok(Value::atom("half_full")));
    assert_eq!(cast(&type_, "FULL"), Ok(Value::atom("full")));
    assert_eq!(cast(&type_, "HaLf_emPty"), Err(TypeError::Invalid));
    let definition = type_.module().unwrap().enum_type().unwrap();
    let label = |name| definition.label(&Value::atom(name));
    assert_eq!(label("full").as_deref(), Some("Very full"));
    assert_eq!(label("half_full").as_deref(), Some("Half full"));
    let description = |name| definition.description(&Value::atom(name));
    assert_eq!(description("empty").as_deref(), Some("Drink something"));
    assert_eq!(description("full"), None);
}

#[test]
fn values_can_be_listed_and_matched() {
    let type_ = status();
    let definition = type_.module().unwrap().enum_type().unwrap();
    let values: Vec<Value> = definition.values().into_iter().map(|value| value.value).collect();
    assert_eq!(values, ["open", "Closed", "NeverHappened", "Always_Was"].map(Value::atom));
    assert_eq!(definition.match_value(&"OPEN".into()), Some(Value::atom("open")));
    assert!(definition.match_value(&Value::atom("always_was")).is_some());
    assert_eq!(definition.match_value(&"what".into()), None);
}

#[test]
fn atomic_updates() {
    let lower = EnumDef::new(
        "types_composite.Lower",
        vec![EnumValue::new(atom!("open")), EnumValue::new(atom!("closed"))],
    )
    .into_type();
    let atomic = |type_: &TypeRef, value: Expr| {
        types::cast_atomic(type_, value, &kw! {}).map(|atomic| match atomic {
            Atomic::Atomic(value) => format!("{value:?}"),
            Atomic::NotAtomic(reason) => panic!("{reason}"),
        })
    };
    assert_eq!(atomic(&lower, Expr::value("OPEN")).unwrap(), ":open");
    assert!(atomic(&lower, Expr::value("nope")).is_err());
    assert_eq!(atomic(&lower, Expr::field("other")).unwrap(), "string_downcase(other)");
    assert_eq!(atomic(&status(), Expr::field("other")).unwrap(), "other");
    let checked = types::apply_atomic_constraints(&lower, Expr::field("other"), &kw! {}).unwrap();
    let checked = format!("{checked:?}");
    assert!(checked.contains("must be one of %{values}"), "{checked}");
    assert!(checked.contains("open, closed"), "{checked}");
}
