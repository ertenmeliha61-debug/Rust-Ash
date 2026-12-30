use super::*;
use serde_json::{Value as Json, json};

fn find<'a>(list: &'a Json, key: &str, value: &str) -> &'a Json {
    let found = list.as_array().unwrap().iter().find(|entry| entry[key] == value);
    found.unwrap_or_else(|| panic!("there is no {value}"))
}

domain! {
    pub Shop, name: "App.Shop";
    resources { resource Product }
}
enum_type! { pub Size, name: "App.Shop.Size" { small: "Fits everywhere", :large } }
resource! {
    pub Dimensions, name: "App.Shop.Dimensions", embedded: true;
    attributes { attribute :width, :float, public?: true, allow_nil?: false }
    actions { defaults [] }
}
resource! {
    /// Something to buy
    pub Product, name: "App.Shop.Product", domain: Shop, data_layer: Ets;
    ets { private? true }
    multitenancy {
        strategy :attribute
        attribute :shop
        global? true
    }
    attributes {
        integer_primary_key :id
        attribute :shop, :string
        attribute :size, Size, public?: true, description: "How big it is", default: :small
        attribute :dimensions, Dimensions, public?: true, filterable?: false
        attribute :price, :union, public?: true, filterable?: false, constraints: [
            types: [
                fixed: [type: :decimal, description: "In euro"],
                range: [type: :tuple, constraints: [fields: [from: [type: :decimal, allow_nil?: false]]]]
            ]
        ]
    }
    relationships { has_many :parts, Product, public?: true, destination_attribute: :shop,
        source_attribute: :shop, description: "What it is made of" }
    calculations {
        calculate :label, :string, expr(^arg(:prefix) <> shop) {
            public? true
            sortable? false
            argument :prefix, :string, allow_nil?: false, default: "#", description: "Goes first"
        }
    }
    aggregates { count :part_count, :parts { public? true  filterable? :simple_equality } }
    actions {
        read :list { pagination keyset?: true, required?: false, default_limit: 10 }
        action :weigh, :float {
            description "On a scale"
            argument :unit, :atom, constraints: [one_of: [:kg, :g]], sensitive?: true
            run |_input, _context| Ok(1.5)
        }
    }
}

/// The whole representation of a small application. The expected values follow from the serializer
/// of Ash for Elixir.
#[test]
fn a_small_application() {
    let json = Manifest::generate(&ManifestOpts::new().domains([Shop::domain()])).to_json();
    let type_ = |kind: &str, name: &str, module: &str| json!({ "kind": kind, "name": name, "allow_nil": null, "module": module });
    let with = |mut json: Json, more: Json| {
        json.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json
    };
    let field = |kind: &str, type_: Json| {
        json!({
            "kind": kind, "type": type_, "allow_nil": true, "writable": true, "has_default": false,
            "filterable": true, "sortable": true, "primary_key": false, "sensitive": false,
            "select_by_default": true
        })
    };
    let operators = |names: &[&str]| {
        let entry = |name: &&str| match *name {
            "is_nil" => json!({ "name": name, "rhs": { "concrete": "Ash.Type.Boolean" } }),
            "in" => json!({ "name": name, "rhs": { "array": "same" } }),
            _ => json!({ "name": name, "rhs": "same" }),
        };
        names.iter().map(entry).collect::<Json>()
    };
    let all_operators = operators(&["is_nil", "==", "!=", "in", "<", ">", "<=", ">="]);
    let distinct = [
        json!({ "name": "is_distinct_from", "rhs": "same" }),
        json!({ "name": "is_not_distinct_from", "rhs": "same" }),
    ];
    let string = json!({ "concrete": "Ash.Type.String" });
    let text_functions = json!([
        { "name": "contains", "rhs": string },
        distinct[0],
        distinct[1],
        { "name": "string_ends_with", "rhs": string },
        { "name": "string_starts_with", "rhs": string },
    ]);
    let filters = |operators: &Json, functions: Json| {
        json!({
            "filter_operators": operators, "filter_functions": functions,
            "filter_custom_expressions": []
        })
    };
    let decimal = type_("decimal", "Decimal", "Ash.Type.Decimal");
    let integer = type_("integer", "Integer", "Ash.Type.Integer");
    let float = type_("float", "Float", "Ash.Type.Float");
    let price = with(
        type_("union", "Union", "Ash.Type.Union"),
        json!({ "members": [
            { "name": "fixed", "type": decimal, "description": "In euro" },
            { "name": "range", "type": with(
                type_("tuple", "Tuple", "Ash.Type.Tuple"),
                json!({ "element_types": [
                    { "name": "from", "type": decimal, "allow_nil": false }
                ] }),
            ) },
        ] }),
    );
    let embedded = json!({ "resource_module": "App.Shop.Dimensions" });
    let dimensions =
        with(type_("embedded_resource", "Dimensions", "App.Shop.Dimensions"), embedded);
    let product = json!({
        "name": "Product",
        "module": "App.Shop.Product",
        "embedded": false,
        "primary_key": ["id"],
        "description": "Something to buy",
        "multitenancy": { "strategy": "attribute", "global": true, "attribute": "shop" },
        "fields": {
            "id": with(with(field("attribute", integer.clone()), json!({
                "allow_nil": false, "writable": false, "primary_key": true
            })), filters(&all_operators, json!(distinct))),
            "size": with(with(
                field("attribute", type_("type_ref", "Size", "App.Shop.Size")),
                json!({ "description": "How big it is", "has_default": true }),
            ), filters(&all_operators, json!(distinct))),
            "dimensions":
                with(field("attribute", dimensions.clone()), json!({ "filterable": false })),
            "price": with(field("attribute", price), json!({ "filterable": false })),
            "label": with(with(
                field("calculation", type_("string", "String", "Ash.Type.String")),
                json!({
                    "writable": false,
                    "sortable": false,
                    "arguments": [{
                        "name": "prefix",
                        "type": type_("string", "String", "Ash.Type.String"),
                        "allow_nil": false,
                        "has_default": true,
                        "required": null,
                        "sensitive": false,
                        "description": "Goes first"
                    }]
                }),
            ), filters(&all_operators, text_functions)),
            "part_count": with(with(field("aggregate", integer), json!({
                "allow_nil": false, "writable": false, "aggregate_kind": "count"
            })), filters(&operators(&["=="]), json!([]))),
        },
        "relationships": {
            "parts": {
                "type": "has_many",
                "cardinality": "many",
                "destination": "App.Shop.Product",
                "allow_nil": true,
                "filterable": true,
                "sortable": true,
                "description": "What it is made of"
            }
        }
    });
    assert_eq!(json["resources"], json!([product]));

    let width = with(
        with(field("attribute", float.clone()), json!({ "allow_nil": false })),
        filters(&all_operators, json!(distinct)),
    );
    let types = json!([
        with(type_("enum", "Size", "App.Shop.Size"), json!({ "values": ["small", "large"] })),
        with(
            dimensions,
            json!({
                "resource": {
                    "name": "Dimensions",
                    "module": "App.Shop.Dimensions",
                    "embedded": true,
                    "primary_key": [],
                    "fields": { "width": width },
                    "relationships": {}
                }
            })
        ),
    ]);
    assert_eq!(json["types"], types);

    let entrypoints = json!([
        {
            "resource": "App.Shop.Product",
            "action": {
                "name": "list",
                "type": "read",
                "primary": false,
                "get": false,
                "inputs": [],
                "metadata": [],
                "pagination": {
                    "offset": false,
                    "keyset": true,
                    "required": false,
                    "countable": true,
                    "default_limit": 10,
                    "max_page_size": 250
                }
            }
        },
        {
            "resource": "App.Shop.Product",
            "action": {
                "name": "weigh",
                "type": "action",
                "primary": false,
                "get": false,
                "description": "On a scale",
                "inputs": [{
                    "name": "unit",
                    "type": with(type_("enum", "Enum", "Ash.Type.Atom"), json!({ "values": ["kg", "g"] })),
                    "allow_nil": true,
                    "has_default": false,
                    "required": false,
                    "sensitive": true
                }],
                "metadata": [],
                "returns": float
            }
        },
    ]);
    assert_eq!(json["entrypoints"], entrypoints);
    assert_eq!(json["schema_version"], "1.0.0");
    let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
    let expected = [
        "entrypoints",
        "filter_capabilities",
        "resources",
        "schema_version",
        "sort_capabilities",
        "types",
    ];
    assert_eq!(keys, expected);
}

#[test]
fn text() {
    let manifest = manifest();
    let text = manifest.to_json_string(false);
    assert!(
        text.starts_with(r#"{"entrypoints":[{"action":{"get":false,"inputs":["#),
        "{}",
        &text[..80]
    );
    assert!(!text.contains('\n'));
    let pretty = manifest.to_json_string(true);
    assert!(pretty.starts_with("{\n  \"entrypoints\": [\n    {\n      \"action\": {\n"));
    for text in [text, pretty] {
        assert_eq!(serde_json::from_str::<Json>(&text).unwrap(), manifest.to_json());
    }
}

#[test]
fn a_whole_application() {
    let json = manifest().to_json();
    let todo = find(&json["resources"], "name", "Todo");
    assert_eq!(todo["module"], Todo::resource().name().as_str());
    assert!(todo.get("actions").is_none());
    assert!(todo["fields"]["title"].get("arguments").is_none());
    assert_eq!(todo["relationships"]["user"]["type"], "belongs_to");
    assert_eq!(todo["fields"]["content"]["type"]["members"][3]["name"], "note");
    let stats = &find(&json["resources"], "name", "Task")["fields"]["stats"]["type"];
    let definition = find(&json["types"], "module", stats["module"].as_str().unwrap());
    assert_eq!((&definition["kind"], &definition["name"]), (&json!("struct"), &json!("TaskStats")));
    assert_eq!(definition["instance_of"], definition["module"]);

    for resource in json["resources"].as_array().unwrap() {
        for field in resource["fields"].as_object().unwrap().values() {
            for key in ["filter_operators", "filter_functions", "filter_custom_expressions"] {
                assert_eq!(field.get(key).is_some(), field["filterable"] == true);
            }
        }
        for relationship in resource["relationships"].as_object().unwrap().values() {
            assert!(
                relationship["filterable"].is_boolean() && relationship["sortable"].is_boolean()
            );
        }
    }
    let read = json["entrypoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["resource"] == todo["module"] && entry["action"]["name"] == "read");
    assert_eq!(read.unwrap()["action"]["pagination"]["default_limit"], 20);
}

#[test]
fn capabilities() {
    let mut manifest = manifest();
    let filter = manifest.filter_capabilities.as_mut().unwrap();
    filter.functions.push(ash::manifest::Function {
        name: atom!("fake_ilike"),
        module: atom!("App.FakeIlike"),
        predicate: true,
        signatures: FunctionSignatures::Known(vec![]),
        returns: None,
        description: None,
        data_layer: Some(atom!("App.FakeDataLayer")),
        custom: map! { ignored: true },
    });
    let json = manifest.to_json();
    let filter = &json["filter_capabilities"];
    let expected = json!({
        "name": "fake_ilike", "module": "App.FakeIlike", "predicate": true, "signatures": [],
        "returns": "unknown", "data_layer_module": "App.FakeDataLayer"
    });
    assert_eq!(find(&filter["functions"], "name", "fake_ilike"), &expected);
    let contains = find(&filter["functions"], "module", "Ash.Query.Function.Contains");
    assert!(contains.get("data_layer_module").is_none());

    let jaro = find(&filter["custom_expressions"], "name", "jaro_distance");
    let string = json!({ "kind": "concrete", "type_ref": "Ash.Type.String" });
    assert_eq!(jaro["signatures"], json!([{ "args": [string, string] }]));
    assert_eq!(jaro["predicate"], false);
    let directions =
        ["asc", "desc", "asc_nils_first", "asc_nils_last", "desc_nils_first", "desc_nils_last"];
    assert_eq!(json["sort_capabilities"], json!({ "directions": directions }));

    // What stands on the right side of an operator
    let todo = manifest.resources.iter_mut().find(|r| r.module == Todo::resource()).unwrap();
    let title = todo.fields.get_mut(&atom!("title")).unwrap();
    let uuid = || Rhs::Concrete("uuid".into());
    let right_sides = [Rhs::Same, Rhs::Any, uuid(), Rhs::Array(Box::new(uuid()))];
    let operators = right_sides.map(|rhs| Applicable { name: atom!("=="), rhs, custom: map! {} });
    title.filter_operators = Some(operators.into());
    let json = manifest.to_json();
    let title = &find(&json["resources"], "name", "Todo")["fields"]["title"];
    let expected = json!(["same", "any", { "concrete": "Ash.Type.UUID" },
        { "array": { "concrete": "Ash.Type.UUID" } }]);
    let found: Json = title["filter_operators"]
        .as_array()
        .unwrap()
        .iter()
        .map(|operator| operator["rhs"].clone())
        .collect();
    assert_eq!(found, expected);

    let empty = Manifest::default().to_json();
    let expected =
        json!({ "schema_version": "1.0.0", "resources": [], "types": [], "entrypoints": [] });
    assert_eq!(empty, expected);
}
