use super::*;
use ash::types::Atomic;
use ash::{atom, list, map};

fn cast_atomic(type_: impl Into<TypeRef>, value: impl Into<Expr>, constraints: Keyword) -> Atomic {
    let type_ = type_.into();
    let constraints = init(&type_, constraints);
    types::cast_atomic(&type_, value.into(), &constraints).unwrap()
}
fn is_atomic(atomic: Atomic) -> bool {
    matches!(atomic, Atomic::Atomic(Expr::Value(_)))
}

#[test]
fn complete_values_of_plain_resources_are_atomic() {
    let resource = embedded("Address")
        .add(Attribute { allow_nil: false, ..public("street", "string") })
        .add(public("city", "string"))
        .build()
        .unwrap();
    let full = map! { street: "1 Main St", city: "Springfield" };
    assert!(is_atomic(cast_atomic(resource, full.clone(), kw! {})));
    assert!(is_atomic(cast_atomic(resource, (), kw! {})));
    // What is not given would have to be taken from the existing value.
    assert!(!is_atomic(cast_atomic(resource, map! { street: "a" }, kw! {})));
    let replace = kw! { on_update: atom!("replace") };
    assert!(is_atomic(cast_atomic(resource, map! { street: "a" }, replace)));

    let array = TypeRef::array(resource);
    assert!(is_atomic(cast_atomic(&array, Expr::value(list![full.clone()]), kw! {})));
    let expected = Atomic::NotAtomic(
        "Embedded attributes do not support atomic updates with expressions, only literal values."
            .into(),
    );
    assert_eq!(cast_atomic(resource, Expr::field("other"), kw! {}), expected);
    assert_eq!(cast_atomic(&array, Expr::field("other"), kw! {}), expected);
}

#[test]
fn values_whose_actions_do_something_are_not_atomic() {
    let input = map! { first_name: "a", last_name: "b", counter: 1 };
    let Atomic::NotAtomic(reason) = cast_atomic(*PROFILE, input, kw! {}) else {
        panic!("should not be atomic")
    };
    assert!(reason.starts_with("Embedded attributes do not support atomic updates unless one of"));
    assert!(types::may_support_atomic_update(&(*PROFILE).into(), &kw! {}));
    assert!(!types::may_support_atomic_update(&(*PROFILE_WITH_ID).into(), &kw! {}));
    let array = TypeRef::array(*PROFILE_WITH_ID);
    assert!(!is_atomic(cast_atomic(&array, Expr::value(list![]), kw! {})));
}
