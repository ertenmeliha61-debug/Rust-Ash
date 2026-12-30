use super::*;
use ash::kw;
use ash::resource::{Attribute, ResourceDsl};
use ash::types::StorageStability::{self, Opaque, Runtime, Stable};
use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides};

/// Stored in another way every time.
struct Scrambled;
impl Type for Scrambled {
    fn name(&self) -> Atom {
        "types_composite.Scrambled".into()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn constraints(&self) -> Vec<types::ConstraintSpec> {
        vec![types::ConstraintSpec::new("opaque?", types::ConstraintKind::Bool, "")]
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        if constraints.get_bool("opaque?") == Some(true) { Opaque } else { Runtime }
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}
fn scrambled() -> TypeRef {
    TypeRef::new(&Scrambled)
}
fn stability(type_: impl Into<TypeRef>, constraints: Keyword) -> StorageStability {
    let type_ = type_.into();
    types::storage_stability(&type_, &init(&type_, constraints))
}

#[test]
fn containers_are_as_stable_as_their_least_stable_value() {
    let stable = || kw! { fields: kw!{ name: kw!{ type: "string" } } };
    let unstable =
        || kw! { fields: kw!{ name: kw!{ type: "string" }, secret: kw!{ type: scrambled() } } };
    for type_ in ["map", "keyword", "tuple", "struct"] {
        assert_eq!(stability(type_, stable()), Stable);
        assert_eq!(stability(type_, unstable()), Runtime);
    }
    let hidden = kw! { type: scrambled(), constraints: kw!{ "opaque?": true } };
    let types = kw! { types: kw!{ hidden: hidden, plain: kw!{ type: "string" } } };
    assert_eq!(stability("union", types), Opaque);
    let resource = ResourceDsl::new("types_composite.ScrambledProfile")
        .tap(|dsl| dsl.embedded = true)
        .add(Attribute { public: true, ..Attribute::new("secret", scrambled()) })
        .build()
        .unwrap();
    assert_eq!(stability(resource, kw! {}), Runtime);
}

struct Always(StorageStability);
impl NewTypeOverrides for Always {
    fn storage_stability(&self, _: &Keyword, _: &NewTypeBase<'_>) -> StorageStability {
        self.0
    }
}

#[test]
fn new_types_are_as_stable_as_their_subtype_unless_they_say_otherwise() {
    let def = || NewTypeDef::new("types_composite.NewScrambled", scrambled, || kw! {});
    assert_eq!(stability("string", kw! {}), Stable);
    for (given, expected) in [(kw! {}, Runtime), (kw! { "opaque?": true }, Opaque)] {
        assert_eq!(stability(scrambled(), given.clone()), expected);
        assert_eq!(stability(TypeRef::array(scrambled()), kw! { items: given }), expected);
    }
    let subtype = TypeRef::from_dynamic(def().into_type());
    assert_eq!(stability(&subtype, kw! {}), Runtime);
    assert_eq!(stability(TypeRef::array(subtype), kw! { items: kw!{ "opaque?": true } }), Opaque);
    let stable = TypeRef::from_dynamic(def().into_type_with(Always(Stable)));
    assert_eq!(stability(stable, kw! {}), Stable);
    let sealed = NewTypeDef::new("types_composite.Sealed", || "string".into(), || kw! {});
    let sealed = TypeRef::from_dynamic(sealed.into_type_with(Always(Runtime)));
    assert_eq!(stability(sealed, kw! {}), Runtime);
}
