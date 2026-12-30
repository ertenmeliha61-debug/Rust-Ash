use super::*;
use ash::expr::Operator as Op;
use ash::manifest::generator::{
    build_capabilities, resolve_custom_expressions, resolve_operators, resolve_type,
};
use ash::types::{StorageType, TypeResult};

fn capabilities() -> FilterCapabilities {
    build_capabilities(&[]).0
}
fn resolve(type_: impl Into<TypeRef>) -> (Vec<Applicable>, Vec<Applicable>) {
    resolve_operators(&resolve_type(&type_.into(), &kw! {}), &capabilities(), None)
}
#[track_caller]
fn rhs(found: &[Applicable], name: &str) -> Rhs {
    found.iter().find(|entry| entry.name == name).unwrap().rhs.clone()
}
const ORDERED: [&str; 4] = ["<", ">", "<=", ">="];
const UNORDERED: [&str; 4] = ["is_nil", "==", "!=", "in"];
const TEXT: [&str; 3] = ["contains", "string_ends_with", "string_starts_with"];

#[test]
fn types_of_the_right_side() {
    let (operators, functions) = resolve("string");
    assert_eq!(rhs(&operators, "=="), Rhs::Same);
    assert_eq!(rhs(&operators, "in"), Rhs::Array(Box::new(Rhs::Same)));
    assert_eq!(rhs(&operators, "is_nil"), Rhs::Concrete("boolean".into()));
    assert_eq!(rhs(&functions, "contains"), Rhs::Concrete("string".into()));
    let (_, functions) = resolve(TypeRef::array("string"));
    assert_eq!(rhs(&functions, "has"), Rhs::Same);
    assert_eq!(rhs(&functions, "intersects"), Rhs::Array(Box::new(Rhs::Same)));
}

#[test]
fn operators_and_functions_of_types() {
    let array = TypeRef::array("string");
    let cases: [(TypeRef, bool, &[&str], &[&str]); 9] = [
        ("string".into(), true, &TEXT, &["has"]),
        ("ci_string".into(), true, &TEXT, &["has"]),
        ("integer".into(), true, &[], &["has", "contains"]),
        ("date".into(), true, &[], &["has", "contains"]),
        ("uuid".into(), true, &[], &["has", "contains"]),
        ("boolean".into(), false, &[], &["has", "contains"]),
        (array, false, &["has", "intersects"], &["contains"]),
        // The subtype counts for new types.
        (EmailString.into(), true, &TEXT, &["has"]),
        (CustomIdentifier::type_ref(), true, &[], &["has", "contains"]),
    ];
    for (type_, is_ordered, supported, unsupported) in cases {
        let (operators, functions) = resolve(type_.clone());
        let operators = names(&operators);
        assert_contains(&operators, &atoms(UNORDERED));
        assert_eq!(operators.len(), if is_ordered { 8 } else { 4 }, "{type_}: {operators:?}");
        if is_ordered {
            assert_contains(&operators, &atoms(ORDERED));
        }
        let functions = names(&functions);
        let to_atoms = |names: &[&str]| names.iter().map(|n| Atom::new(n)).collect::<Vec<_>>();
        assert_contains(&functions, &to_atoms(supported));
        assert_contains_none(&functions, &to_atoms(unsupported));

        // Only predicates are offered.
        let capabilities = capabilities();
        assert_contains(&capabilities.predicate_operators, &operators);
        assert_contains(&capabilities.predicate_functions, &functions);
    }
}

#[test]
fn unknown_types() {
    let unknown = Type::new(TypeKind::Unknown, "Unknown", None);
    let (operators, functions) = resolve_operators(&unknown, &capabilities(), None);
    assert_contains(&names(&operators), &atoms(["=="]));
    assert_contains_none(&names(&functions), &atoms(["contains"]));
    let nothing = FilterCapabilities::default();
    assert_eq!(resolve_operators(&unknown, &nothing, None), (vec![], vec![]));
}

#[test]
fn functions_of_data_layers() {
    let resource = NoRelationshipsResource::dsl()
        .tap(|dsl| {
            dsl.name = atom!("App.ManifestFakeDataLayer");
            dsl.data_layer = Some(&FakeDataLayer);
            dsl.sections.clear();
            dsl.validate_domain_inclusion = false;
        })
        .build()
        .unwrap();
    let (capabilities, _) = build_capabilities(&[resource]);
    let string = resolve_type(&"string".into(), &kw! {});
    let functions = |data_layer: Option<&str>| {
        names(&resolve_operators(&string, &capabilities, data_layer.map(Atom::new)).1)
    };
    let own = functions(Some("App.FakeDataLayer"));
    assert_contains(&own, &atoms(["fake_ilike", "contains"]));
    for other in [Some("App.OtherDataLayer"), None] {
        assert_contains_none(&functions(other), &atoms(["fake_ilike"]));
        assert_contains(&functions(other), &atoms(["contains"]));
    }
}

/// A type that can be compared with `+`, however that works.
struct Overloaded;
impl ash::Type for Overloaded {
    fn name(&self) -> Atom {
        atom!("App.Overloaded")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Integer
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn operator_overloads(&self) -> Vec<(Op, [TypeRef; 2], TypeRef)> {
        let itself = || TypeRef::new(&Overloaded);
        vec![(Op::Concat, [itself(), itself()], itself())]
    }
}

#[test]
fn overloaded_operators_and_custom_expressions() {
    let mut capabilities = capabilities();
    let overloaded = resolve_type(&TypeRef::new(&Overloaded), &kw! {});
    let string = resolve_type(&"string".into(), &kw! {});
    let concat = atom!("<>");
    // `<>` is no predicate, so pretend that it is one.
    capabilities.predicate_operators.push(concat);
    let (operators, _) = resolve_operators(&overloaded, &capabilities, None);
    assert_eq!(rhs(&operators, "<>"), Rhs::Same);
    let integer = resolve_type(&"integer".into(), &kw! {});
    let (operators, _) = resolve_operators(&integer, &capabilities, None);
    assert_contains_none(&names(&operators), &[concat]);

    register_jaro_distance();
    let mut capabilities = build_capabilities(&[]).0;
    let jaro = atom!("jaro_distance");
    assert_contains_none(&names(&resolve_custom_expressions(&string, &capabilities)), &[jaro]);
    capabilities.predicate_custom_expressions.push(jaro);
    let found = resolve_custom_expressions(&string, &capabilities);
    assert_eq!(rhs(&found, "jaro_distance"), Rhs::Concrete("string".into()));
    assert_contains_none(&names(&resolve_custom_expressions(&integer, &capabilities)), &[jaro]);
}
