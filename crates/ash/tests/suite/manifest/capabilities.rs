use super::*;
use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::expr::FunctionRef;
use ash::expr::function::{ArgType, builtins};
use ash::expr::signature::OperandTypes;
use ash::manifest::generator::build_capabilities;

/// A resource with another data layer.
fn resource_on(name: &str, data_layer: &'static dyn DataLayer) -> AshResource {
    let dsl = NoRelationshipsResource::dsl().tap(|dsl| {
        dsl.name = Atom::new(name);
        dsl.data_layer = Some(data_layer);
        dsl.sections.clear();
        dsl.validate_domain_inclusion = false;
    });
    dsl.build().unwrap()
}

/// `filter_capabilities.json` is what Ash for Elixir has in its manifests, not output of this library.
#[test]
fn built_in_operators_and_functions_are_the_ones_of_elixir() {
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("filter_capabilities.json")).unwrap();
    let json = manifest().to_json();
    let found = &json["filter_capabilities"];
    for kind in ["operators", "functions"] {
        let entries = |json: &serde_json::Value| json[kind].as_array().unwrap().clone();
        let (found, expected) = (entries(found), entries(&expected));
        for (found, expected) in found.iter().zip(&expected) {
            assert_eq!(found, expected, "{}", expected["name"]);
        }
        assert_eq!(found.len(), expected.len());
    }
    for key in ["boolean_connectives", "predicate_operators", "predicate_functions"] {
        assert_eq!(found[key], expected[key]);
    }
}

#[test]
fn operators_and_functions() {
    let (filter, sort) = build_capabilities(&[]);
    assert_eq!(filter.functions.len(), builtins().len());
    let eq = filter.operators.iter().find(|o| o.module == "Ash.Query.Operator.Eq").unwrap();
    assert_eq!((eq.name, &eq.aliases[..]), (atom!("=="), &atoms(["eq"])[..]));
    assert!(eq.predicate);
    let is_in = filter.operators.iter().find(|o| o.name == "in").unwrap();
    assert!(is_in.aliases.is_empty());
    let find = |name: &str| filter.functions.iter().find(|f| f.name == name).unwrap();
    assert_eq!(find("fragment").signatures, FunctionSignatures::VarArgs);
    assert_eq!(find("type").returns, None);
    assert_eq!(find("error").returns, Some(ArgSpec::NoReturn));
    assert!(find("contains").predicate && find("contains").data_layer.is_none());
    assert_eq!(filter.boolean_connectives, atoms(["and", "or", "not"]));

    let directions: Vec<&str> = sort.directions.iter().map(|order| order.as_str()).collect();
    let expected =
        ["asc", "desc", "asc_nils_first", "asc_nils_last", "desc_nils_first", "desc_nils_last"];
    assert_eq!(directions, expected);
}

#[test]
fn custom_expressions() {
    register_jaro_distance();
    let (filter, _) = build_capabilities(&[]);
    let jaro = filter.custom_expressions.iter().find(|e| e.name == "jaro_distance").unwrap();
    assert!(!jaro.predicate);
    assert!(!filter.predicate_custom_expressions.contains(&jaro.name));
    let string = || ArgSpec::of("string");
    assert_eq!(jaro.signatures, [ArgumentSignature::new(vec![string(), string()])]);
}

#[test]
fn functions_of_data_layers() {
    let first = resource_on("App.ManifestCapabilities1", &FakeDataLayer);
    let second = resource_on("App.ManifestCapabilities2", &FakeDataLayer);
    let (filter, _) = build_capabilities(&[first, second, Todo::resource()]);
    assert_eq!(filter.functions.len(), builtins().len() + 1);
    let function = filter.functions.last().unwrap();
    assert_eq!((function.name, function.predicate), (atom!("fake_ilike"), true));
    assert!(function.module.ends_with("support::FakeIlike"), "{}", function.module);
    assert_eq!(function.data_layer, Some(atom!("App.FakeDataLayer")));
    assert_eq!(function.description.as_deref(), Some("Like `contains`, but ignores case"));
    assert_contains(&filter.predicate_functions, &atoms(["fake_ilike", "contains"]));
}

struct CrashingDataLayer;
impl DataLayer for CrashingDataLayer {
    fn name(&self) -> Atom {
        atom!("App.CrashingDataLayer")
    }
    fn can(&self, _resource: AshResource, _feature: Feature<'_>) -> bool {
        false
    }
    fn functions(&self, _resource: AshResource) -> Vec<FunctionRef> {
        panic!("boom")
    }
    fn resource_to_query(&self, _resource: AshResource, _domain: Option<Domain>) -> DlQuery {
        DlQuery::new(())
    }
}

#[test]
fn data_layers_that_crash_are_skipped() {
    let resource = resource_on("App.ManifestCrashing", &CrashingDataLayer);
    let (filter, _) = build_capabilities(&[resource]);
    assert_eq!(filter.functions.len(), builtins().len());
}

#[test]
fn signatures() {
    let array = |inner| ArgSpec::Array(Box::new(inner));
    let nested = TypeRef::array(TypeRef::array("integer"));
    let cases = [
        (ArgType::of("string"), ArgSpec::of("string")),
        (ArgType::Same, ArgSpec::Same),
        (ArgType::Any, ArgSpec::Any),
        (ArgType::ArrayOfSame, array(ArgSpec::Same)),
        (ArgType::ArrayOfAny, array(ArgSpec::Any)),
        (ArgType::RangeOfSame, ArgSpec::Ref),
        (ArgType::of(TypeRef::array("integer")), array(ArgSpec::of("integer"))),
        (ArgType::of(nested), array(array(ArgSpec::of("integer")))),
        (
            ArgType::Type("string".into(), kw! { min_length: 1 }),
            ArgSpec::Concrete { type_: "string".into(), constraints: kw! { min_length: 1 } },
        ),
    ];
    for (type_, expected) in cases {
        assert_eq!(ArgSpec::from(&type_), expected);
        let pair = ArgumentSignature::from(&OperandTypes::Pair(ArgType::Any, type_.clone()));
        assert_eq!(pair.args, [ArgSpec::Any, expected.clone()]);
        assert_eq!(ArgumentSignature::from(&[type_][..]).args, [expected]);
    }
    assert_eq!(ArgumentSignature::from(&OperandTypes::Same).args, [ArgSpec::Same]);
    assert_eq!(ArgumentSignature::from(&OperandTypes::Any).args, [ArgSpec::Any]);
}
