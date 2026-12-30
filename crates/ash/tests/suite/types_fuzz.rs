//! Untrusted input: random and hostile JSON for every built in type. Nothing may panic, take long
//! or create atoms, and what is accepted must survive being stored.

use ash::data_layer::ets::Ets;
use ash::prelude::*;
use ash::types::builtin::{EncryptionKey, HmacKey, encryption_keys, hmac_key};
use ash::types::{self, AsType, registry};
use ash::{Keyword, TypeRef, Value, comparable, kw, list};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};
use serde_json::{Value as Json, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

const ROUNDS: usize = 100;
/// Everything here takes milliseconds, unless the time grows exponentially or with the square of the
/// size of the input. The limit is far above that, so that a busy machine does not matter.
const TOO_SLOW: Duration = Duration::from_secs(30);

/// Text that parsers of some type look at closely.
const TEXTS: &[&str] = &[
    "",
    " ",
    "a",
    "nil",
    "true",
    "0",
    "-0",
    "+7",
    "1_000",
    "0x10",
    "170141183460469231731687303715884105727",
    "-170141183460469231731687303715884105728",
    "170141183460469231731687303715884105728",
    "NaN",
    "-Infinity",
    "inf",
    "1e2147483647",
    "-1e2147483647",
    "1e-2147483648",
    "1e99999999999999999999",
    "1.5e308",
    "1e309",
    ".5",
    "5.",
    "1.0000000000000000000000000000000000001",
    "2024-02-29",
    "2023-02-29",
    "9999-12-31",
    "10000-01-01",
    "+10000-01-01",
    "-9999-01-01",
    "0000-00-00",
    "2024-02-30T10:00:00Z",
    "2024-02-29T23:59:60Z",
    "2024-02-29T23:59:59.999999999Z",
    "9999-12-31T23:59:59-23:59",
    "-9999-01-01T00:00:00+23:59",
    "2024-02-29T10:00",
    "2024-02-29é10:00",
    "23:59:59.9999999",
    "24:00:00",
    "é:00:",
    "P1Y2M3W4DT5H6M7.8S",
    "P9223372036854775807Y",
    "-P9223372036854775808D",
    "PT-9223372036854775807.999999S",
    "PT9223372036854775807H9223372036854775807M",
    "P1é",
    "01903fa1-2523-7580-a9d6-84620dcbf2ba",
    "A7CEC9BA-15DE-4C56-99E4-C2ABC91A2209",
    "abcdefghabcdefgh",
    "AP8B",
    "AP8B_g==",
    "a@b",
    "\u{0}",
    "\u{301}\u{301}",
    "ßßß",
    "İ",
    "👨‍👩‍👧‍👦",
    "\\",
    "%{max}",
    "{\"amount\":1}",
    "[[[[",
    "Ash.Type.String",
    "&f/1",
    "[1,2)",
    "start",
    "day",
    "small",
    "text",
];
/// Keys that some type looks for.
const KEYS: &[&str] = &[
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "second",
    "microsecond",
    "lower",
    "upper",
    "bounds",
    "empty",
    "empty?",
    "type",
    "value",
    "_union_type",
    "_union_value",
    "amount",
    "currency",
    "tags",
    "child",
    "id",
    "name",
    "0",
    "1",
    "__struct__",
];

fn text(rng: &mut StdRng) -> String {
    match rng.random_range(0..20) {
        0 => TEXTS.choose(rng).unwrap().repeat(rng.random_range(2..200)),
        1 => (0..rng.random_range(0..12)).map(|_| rng.random::<char>()).collect(),
        2 => format!("{}{}", TEXTS.choose(rng).unwrap(), TEXTS.choose(rng).unwrap()),
        3 => (0..rng.random_range(1..60))
            .map(|_| *b"0123456789.eE+-:TZP".choose(rng).unwrap())
            .map(char::from)
            .collect(),
        _ => (*TEXTS.choose(rng).unwrap()).to_owned(),
    }
}
fn number(rng: &mut StdRng) -> Json {
    match rng.random_range(0..6) {
        0 => json!(rng.random::<i64>()),
        1 => json!(rng.random::<u64>()),
        2 => json!([i64::MIN, -9999, -1, 0, 59, 60, 1_999_999, 4_294_967_295].choose(rng)),
        3 => json!([-0.0, 1e300, -1e-300, 0.1, 1.5].choose(rng)),
        4 => json!(rng.random_range(2000..2030)),
        _ => json!(rng.random_range(-1..32)),
    }
}
fn random_json(rng: &mut StdRng, depth: usize) -> Json {
    let kinds = if depth == 0 { 0..6 } else { 0..10 };
    match rng.random_range(kinds) {
        0 => Json::Null,
        1 => json!(rng.random::<bool>()),
        2 | 3 => number(rng),
        4 | 5 => json!(text(rng)),
        6 | 7 => (0..rng.random_range(0..5)).map(|_| random_json(rng, depth - 1)).collect(),
        _ => {
            let key = |rng: &mut StdRng| match rng.random_range(0..10) {
                0 => text(rng),
                _ => (*KEYS.choose(rng).unwrap()).to_owned(),
            };
            let entries = rng.random_range(0..7);
            Json::Object((0..entries).map(|_| (key(rng), random_json(rng, depth - 1))).collect())
        }
    }
}
/// A date or time in parts, which is rare among random maps.
fn parts(rng: &mut StdRng) -> Json {
    let mut part = |name: &str, valid: std::ops::Range<i64>| {
        let value = match rng.random_range(0..12) {
            0 => number(rng),
            1 => json!(text(rng)),
            2 => json!(rng.random_range(valid.clone()).to_string()),
            _ => json!(rng.random_range(valid)),
        };
        (name.to_owned(), value)
    };
    Json::Object(
        [
            part("year", 1..20_000),
            part("month", 1..13),
            part("day", 1..29),
            part("hour", 0..24),
            part("minute", 0..60),
            part("second", 0..60),
            part("microsecond", 0..2_000_000),
        ]
        .into_iter()
        .collect(),
    )
}
fn range(rng: &mut StdRng) -> Json {
    let bounds = ["[)", "[]", "()", "(]"].choose(rng);
    let mut bound = || match rng.random_range(0..4) {
        0 => number(rng),
        1 => parts(rng),
        _ => json!(text(rng)),
    };
    json!({ "lower": bound(), "upper": bound(), "bounds": bounds })
}
fn input(rng: &mut StdRng) -> Json {
    match rng.random_range(0..8) {
        0 => parts(rng),
        1 => range(rng),
        2 => json!(text(rng)),
        3 => json!([text(rng), text(rng), number(rng)]),
        _ => random_json(rng, 4),
    }
}

domain! {
    pub FuzzDomain;
    resources { allow_unregistered? true }
}
resource! {
    pub FuzzTag, domain: FuzzDomain, embedded: true, name: "TypesFuzz.Tag";

    attributes {
        uuid_primary_key :id, public?: true, writable?: true
        attribute :name, :string { public? true  allow_nil? false  constraints [max_length: 20] }
        attribute :value, :decimal, public?: true
        attribute :day, :date, public?: true
        attribute :child, FuzzTag, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub FuzzPlain, domain: FuzzDomain, embedded: true, name: "TypesFuzz.Plain";

    attributes {
        attribute :name, :ci_string, public?: true
        attribute :amount, :integer, public?: true
        attribute :tags, {:array, FuzzPlain}, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}
resource! {
    pub FuzzHolder, domain: FuzzDomain, data_layer: Ets, name: "TypesFuzz.Holder";

    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :tag, FuzzTag, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}
enum_type! { pub FuzzSize { :small, :large, day: "A day" } }
new_type! { pub FuzzHandle, subtype_of: :string, constraints: [match: r"^[^@]+$", max_length: 50] }
new_type! {
    pub FuzzTree, subtype_of: :map, lazy_init?: true,
    constraints: [fields: [
        name: [type: :string],
        amount: [type: :decimal],
        child: [type: FuzzTree],
        tags: [type: {:array, FuzzTree}],
    ]]
}
typed_struct! {
    pub FuzzMoney {
        field :amount, :decimal, allow_nil?: false
        field :currency, :string, default: "EUR"
        field :day, :date
    }
}

fn fields() -> Value {
    kw! {
        amount: Value::from(kw! { type: atom!("decimal"), constraints: Value::from(kw! { min: "-1e10", max: "1e10" }) }),
        currency: Value::from(kw! { type: atom!("string"), "allow_nil?": false }),
        day: Value::from(kw! { type: atom!("date") }),
        id: Value::from(kw! { type: atom!("uuid") }),
        tags: Value::from(kw! { type: Value::from((atom!("array"), atom!("atom"))) }),
    }
    .into()
}
fn union_types() -> Value {
    let tagged = |type_: TypeRef, value: &str| {
        Value::from(kw! { type: type_, tag: atom!("type"), tag_value: value })
    };
    kw! {
        money: tagged(FuzzMoney::type_ref(), "text"),
        plain: tagged(FuzzPlain::type_ref(), "small"),
        number: Value::from(kw! { type: atom!("integer"), constraints: Value::from(kw! { max: 100 }) }),
        day: Value::from(kw! { type: atom!("date") }),
        fields: Value::from(kw! { type: atom!("map"), constraints: Value::from(kw! { fields: fields() }) }),
        text: Value::from(kw! { type: atom!("ci_string") }),
    }
    .into()
}

/// Every built in type with typical constraints, and types made of them.
fn types_under_test() -> Vec<(TypeRef, Keyword)> {
    let keys = || encryption_keys("types_fuzz", || vec![EncryptionKey::aes_256("v1", [7; 32])]);
    let key = || hmac_key("types_fuzz", || HmacKey::sha256([7; 32]));
    let range = |inner: &str| kw! { inner_type: Atom::new(inner) };
    let of = |type_: &str, constraints: Keyword| (TypeRef::from(type_), constraints);
    let mut all = vec![
        of("string", kw! { min_length: 1, max_length: 50, match: r"^(\S+\s?)+$" }),
        of(
            "string",
            kw! { "trim?": false, "allow_empty?": true, length_count: atom!("graphemes"), max_length: 9 },
        ),
        of("ci_string", kw! { casing: atom!("upper"), max_length: 10 }),
        of("atom", kw! { one_of: list![atom!("small"), atom!("day")] }),
        of("integer", kw! { min: -100, max: 100 }),
        of("float", kw! { greater_than: -1.5, less_than: 1e10 }),
        of("decimal", kw! { precision: 5, scale: 2, min: "-10", less_than: 1000 }),
        of("decimal", kw! { greater_than: "1e-20", max: "1e20" }),
        of("datetime", kw! { precision: atom!("microsecond"), cast_dates_as: atom!("error") }),
        of("time", kw! { precision: atom!("microsecond") }),
        of("duration", kw! { signs: atom!("positive"), units: atom!("day_time") }),
        of("duration", kw! { units: list![atom!("month"), atom!("minute")] }),
        of("vector", kw! { dimensions: 3 }),
        of("uuid_v7", kw! { "strict?": true }),
        of("map", kw! { fields: fields() }),
        of("map", kw! { fields: fields(), "preserve_nil_values?": true }),
        of("keyword", kw! { fields: fields() }),
        of("tuple", kw! { fields: fields() }),
        of("struct", kw! { fields: fields(), instance_of: atom!("TypesFuzz.Struct") }),
        of("struct", kw! { instance_of: FuzzTag::resource() }),
        of("union", kw! { types: union_types() }),
        of("encrypted", kw! { keys: keys() }),
        of("encrypted", kw! { keys: keys(), inner_type: atom!("date") }),
        of(
            "encrypted",
            kw! { keys: keys(), inner_type: atom!("map"), inner_constraints: Value::from(kw! { fields: fields() }) },
        ),
        of("hmac", kw! { key: key(), inner_type: atom!("decimal") }),
        of("range", range("integer")),
        of("range", range("integer").with("resolution", 7).with("anchor", 3)),
        of("range", range("integer").with("resolution", i128::MAX)),
        of("range", range("date").with("allow_empty?", true)),
        of("range", range("date").with("resolution", "P1M").with("anchor", "2024-01-15")),
        of(
            "range",
            range("naive_datetime")
                .with("lower", Value::from(kw! { limit: "2000-01-01T00:00:00" })),
        ),
        of("range", range("utc_datetime_usec")),
        of("range", range("datetime").with("resolution", "PT15M")),
        (FuzzSize::type_ref(), kw! {}),
        (FuzzHandle::type_ref(), kw! {}),
        (FuzzTree::type_ref(), kw! {}),
        (FuzzMoney::type_ref(), kw! {}),
        (FuzzTag::type_ref(), kw! {}),
        (FuzzTag::type_ref(), kw! { skip_unknown_inputs: atom!("*") }),
        (FuzzPlain::type_ref(), kw! { skip_unknown_inputs: atom!("*") }),
    ];
    let without_defaults = ["keyword", "tuple", "range", "encrypted", "hmac", "union", "struct"];
    for (name, type_) in registry::short_names() {
        if !without_defaults.contains(&name.as_str()) {
            all.push((type_, kw! {}));
        }
    }
    let arrays: Vec<_> = all
        .iter()
        .map(|(type_, constraints)| {
            let constraints = kw! { max_length: 10, "remove_nil_items?": true, items: Value::from(constraints.clone()) };
            (TypeRef::array(type_), constraints)
        })
        .collect();
    all.into_iter()
        .chain(arrays)
        .map(|(type_, constraints)| {
            let constraints = types::init(&type_, constraints).unwrap();
            (type_, constraints)
        })
        .collect()
}
fn innermost(type_: &TypeRef) -> String {
    match type_ {
        TypeRef::Array(inner) => innermost(inner),
        type_ => type_.name().to_string(),
    }
}
/// Whether a value is the same after it was stored. Maps and structs do not store that a field is
/// `nil`.
fn survived(value: &Value, loaded: &Value) -> bool {
    let all = |values: &[Value], loaded: &[Value]| {
        values.len() == loaded.len() && values.iter().zip(loaded).all(|(v, l)| survived(v, l))
    };
    match (value, loaded) {
        (Value::List(value), Value::List(loaded)) => all(value, loaded),
        (Value::Tuple(value), Value::Tuple(loaded)) => all(value, loaded),
        (Value::Union(value), Value::Union(loaded)) => {
            value.type_name == loaded.type_name && survived(&value.value, &loaded.value)
        }
        (Value::Map(value), Value::Map(loaded)) => {
            let survives = |key: &Value, value: &Value| match loaded.get(key) {
                Some(loaded) => survived(value, loaded),
                None => value.is_nil(),
            };
            loaded.keys().all(|key| value.contains_key(key))
                && value.iter().all(|(key, value)| survives(key, value))
        }
        (Value::Struct(value), Value::Struct(loaded)) if value.name == loaded.name => {
            let mut fields = value.fields.iter().filter(|(_, value)| !value.is_nil());
            fields.all(|(name, value)| survived(value, &loaded.fields[name]))
        }
        (Value::Record(value), Value::Record(loaded)) if value.resource == loaded.resource => {
            value.fields.iter().all(|(name, value)| survived(value, &loaded.fields[name]))
        }
        _ => value == loaded,
    }
}
fn through_json(value: &Value) -> Value {
    Value::from(serde_json::from_str::<Json>(&value.to_json().to_string()).unwrap())
}

/// Stores and loads a valid value in all formats.
fn check_stored(type_: &TypeRef, constraints: &Keyword, value: &Value) {
    let context = || format!("{type_} with {constraints:?}: {value:?}");
    let name = innermost(type_);
    let _ = (format!("{value}"), value.to_json());
    assert!(comparable::compare(value, value).is_eq(), "{}", context());
    if ["Ash.Type.File", "Ash.Type.Function"].contains(&name.as_str()) {
        return;
    }
    let same = |loaded: &Value| match &*name {
        // The hash equals the value that was hashed.
        "Ash.Type.HMAC" => types::equal(type_, loaded, value, constraints),
        _ => survived(value, loaded),
    };
    // Valid values are not changed by checking them again.
    let checked = types::apply_constraints(type_, value.clone(), constraints);
    assert_eq!(checked.as_ref(), Ok(value), "{}", context());

    let native = types::dump_to_native(type_, value.clone(), constraints)
        .unwrap_or_else(|error| panic!("can not dump {}: {error:?}", context()));
    let loaded = types::cast_stored(type_, native.clone(), constraints);
    assert!(loaded.as_ref().is_ok_and(same), "{} was read as {loaded:?}", context());

    let embedded = types::dump_to_embedded(type_, value.clone(), constraints)
        .unwrap_or_else(|error| panic!("can not embed {}: {error:?}", context()));
    // `:term` has no format of its own.
    if name != "Ash.Type.Term" {
        let json = through_json(&embedded);
        let loaded = types::cast_from_embedded(type_, json.clone(), constraints);
        assert!(loaded.as_ref().is_ok_and(same), "{} was read as {loaded:?}", context());
        if types::casts_from_untrusted_embedded(type_) {
            let loaded = types::cast_from_untrusted_embedded(type_, json, constraints);
            assert!(loaded.is_ok(), "{}: {loaded:?}", context());
        }
    }
}

/// Valid input for a type, with some parts replaced. `None` for types without a JSON form.
fn almost_valid(type_: &TypeRef, constraints: &Keyword, rng: &mut StdRng) -> Option<Json> {
    if innermost(type_) == "Ash.Type.Struct" && !format!("{constraints:?}").contains("fields") {
        // The generator only makes instances of the resource, which JSON can not have.
        let mut json = almost_valid(&FuzzTag::type_ref(), &kw! {}, rng)?;
        json.as_object_mut()?.entry("id").or_insert_with(|| json!(ash::uuid::generate()));
        return Some(if type_.is_array() { json!([json]) } else { json });
    }
    let value = types::generator(type_, constraints)?.generate(rng);
    let embedded = types::dump_to_embedded(type_, value.clone(), constraints);
    // Encrypted values can only be read from the data layer.
    let mut json = match innermost(type_).as_str() {
        "Ash.Type.Encrypted" | "Ash.Type.HMAC" | "Ash.Type.Union" => value.to_json(),
        _ => embedded.unwrap_or(value).to_json(),
    };
    if rng.random_bool(0.7) {
        mutate(&mut json, rng);
    }
    Some(json)
}
fn mutate(json: &mut Json, rng: &mut StdRng) {
    match json {
        Json::Array(items) => {
            items.iter_mut().for_each(|item| mutate(item, rng));
            if rng.random_bool(0.1) {
                items.push(random_json(rng, 2));
            }
        }
        Json::Object(entries) => {
            entries.values_mut().for_each(|value| mutate(value, rng));
            if rng.random_bool(0.1) {
                entries.insert((*KEYS.choose(rng).unwrap()).to_owned(), random_json(rng, 2));
            }
        }
        leaf if rng.random_bool(0.2) => *leaf = random_json(rng, 1),
        _ => {}
    }
}

#[test]
fn random_input() {
    let mut rng = StdRng::seed_from_u64(20_240_229);
    let random: Vec<Json> = (0..ROUNDS).map(|_| input(&mut rng)).collect();
    let mut failures = vec![];
    for (type_, constraints) in types_under_test() {
        let valid = std::iter::repeat_with(|| almost_valid(&type_, &constraints, &mut rng));
        let texts = TEXTS.iter().map(|text| json!(text));
        let inputs: Vec<Json> =
            valid.take(ROUNDS).flatten().chain(random.clone()).chain(texts).collect();
        let mut accepted = 0;
        for json in &inputs {
            let value = Value::from(json.clone());
            let start = Instant::now();
            let outcome = catch_unwind(AssertUnwindSafe(|| check(&type_, &constraints, value)));
            if outcome.is_err() || start.elapsed() > TOO_SLOW {
                failures.push(format!("{type_} with {constraints:?}: {json}"));
                break;
            }
            accepted += usize::from(outcome.unwrap());
        }
        // The test would not say much if nothing was valid.
        let without_input = ["Ash.Type.File", "Ash.Type.Function", "Ash.Type.Module"];
        // Such large numbers are text in JSON, but too long for input.
        let is_huge = format!("{constraints:?}").contains(&i128::MAX.to_string());
        if !without_input.contains(&innermost(&type_).as_str())
            && !is_huge
            && accepted < ROUNDS / 20
        {
            failures.push(format!("{type_} with {constraints:?} only accepted {accepted} values"));
        }
    }
    assert!(failures.is_empty(), "input that panics or is slow:\n{}", failures.join("\n"));
}
/// Returns whether the value is valid.
fn check(type_: &TypeRef, constraints: &Keyword, value: Value) -> bool {
    let _ = types::coerce(type_, value.clone(), constraints);
    let _ = types::cast_stored(type_, value.clone(), constraints);
    let _ = types::cast_from_embedded(type_, value.clone(), constraints);
    let _ = types::cast_from_untrusted_embedded(type_, value.clone(), constraints);
    let _ = types::matches_type(type_, &value, constraints);
    match types::cast(type_, value, constraints) {
        Ok(value) => {
            check_stored(type_, constraints, &value);
            !value.is_nil() && value != list![]
        }
        Err(_) => false,
    }
}

/// The deepest nesting that JSON parsers accept, on the stack of a normal thread.
#[test]
fn deeply_nested_input() {
    let nested = |key: &str, array: bool| {
        let mut json = json!({ "name": "leaf" });
        // An object, and in lists an array, per level.
        for _ in 0..(if array { 62 } else { 125 }) {
            json = json!({ "name": "node", key: if array { json!([json]) } else { json } });
        }
        assert!(serde_json::from_str::<Json>(&json.to_string()).is_ok());
        json
    };
    let depth = |value: &Value, key: &str| {
        let mut depth = 0;
        let mut current = value.clone();
        while !current.is_nil() {
            depth += 1;
            current = current.field(key);
            if let Some(items) = current.as_list() {
                current = items.first().cloned().unwrap_or_default();
            }
        }
        depth
    };
    for (type_, key, array) in [
        (FuzzTree::type_ref(), "child", false),
        (FuzzTree::type_ref(), "tags", true),
        (FuzzTag::type_ref(), "child", false),
        (FuzzPlain::type_ref(), "tags", true),
        ("map".into(), "child", false),
        ("term".into(), "tags", true),
    ] {
        let json = nested(key, array);
        let expected = if array { 63 } else { 126 };
        let start = Instant::now();
        let constraints = types::init(&type_, kw! {}).unwrap();
        let value = types::cast(&type_, json.clone().into(), &constraints).unwrap();
        assert_eq!(depth(&value, key), expected, "{type_}");
        check_stored(&type_, &constraints, &value);
        assert!(start.elapsed() < TOO_SLOW, "{type_}: {:?}", start.elapsed());
    }
}

/// Errors are reported once, in the same time, no matter how deep they are.
#[test]
fn deeply_nested_errors() {
    for (type_, leaf) in [
        (FuzzTree::type_ref(), json!({ "amount": "NaN" })),
        (FuzzTag::type_ref(), json!({ "name": "leaf", "value": "NaN" })),
    ] {
        let mut json = leaf;
        for _ in 0..120 {
            json = json!({ "name": "node", "child": json });
        }
        let constraints = types::init(&type_, kw! {}).unwrap();
        let start = Instant::now();
        let error = types::cast(&type_, json.into(), &constraints).unwrap_err();
        assert_eq!(error.into_details().len(), 1, "{type_}");
        assert!(start.elapsed() < TOO_SLOW, "{type_}: {:?}", start.elapsed());
    }
}

#[test]
fn deeply_nested_updates() {
    let nested = |leaf: &str| {
        let mut json = json!({ "id": ash::uuid::generate(), "name": leaf });
        for _ in 0..100 {
            json = json!({ "id": ash::uuid::generate(), "name": "node", "child": json });
        }
        json
    };
    let mut json = nested("leaf");
    let changeset = Changeset::for_create(
        FuzzHolder::resource(),
        "create",
        Map::new().with("tag", Value::from(json.clone())),
        (),
    );
    let record = ash::create(changeset, ()).unwrap();
    let mut leaf = &mut json;
    while leaf.get("child").is_some() {
        leaf = &mut leaf["child"];
    }
    leaf["name"] = json!("changed");
    let params = Map::new().with("tag", Value::from(json.clone()));
    let start = Instant::now();
    let updated = ash::update(Changeset::for_update(&record, "update", params, ()), ()).unwrap();
    assert!(start.elapsed() < TOO_SLOW, "{:?}", start.elapsed());
    let mut tag = updated["tag"].clone();
    while !tag.field("child").is_nil() {
        tag = tag.field("child");
    }
    assert_eq!(tag.field("name"), "changed".into());
}

/// Every type handles large input of any kind in a time that does not grow with its square.
#[test]
fn long_text() {
    let texts: Vec<Value> = ["9", "a", " ", "é", "a ", "[", "P1Y", "0.", "2024-02-29", "\u{301}"]
        .iter()
        .map(|part| Value::from(part.repeat(300_000 / part.len())))
        .collect();
    for (type_, constraints) in types_under_test() {
        for text in &texts {
            let start = Instant::now();
            for value in [text.clone(), list![text.clone()], map! { ("name"): text.clone() }.into()]
            {
                let _ = types::cast(&type_, value.clone(), &constraints);
                let _ = types::cast_from_embedded(&type_, value, &constraints);
            }
            let preview: String = text.to_string().chars().take(10).collect();
            assert!(start.elapsed() < TOO_SLOW, "{type_} is slow for {preview}..");
        }
    }
}

/// Atoms are never released, so input must not create them.
#[test]
fn input_does_not_create_atoms() {
    let mut names = vec![];
    let mut name = || {
        names.push(format!("types_fuzz_unknown_{}", names.len()));
        json!(names.last().unwrap())
    };
    let mut inputs = vec![name(), json!([name()]), json!({ "type": name(), "value": 1 })];
    for key in KEYS {
        inputs.push(json!({ *key: name() }));
        inputs.push(json!([{ *key: { *key: [name()] } }]));
    }
    for tag in ["text", "small"] {
        inputs.push(json!({ "type": tag, "amount": 1, name().as_str().unwrap(): name() }));
    }
    inputs.push(json!({ name().as_str().unwrap(): { name().as_str().unwrap(): 1 } }));
    for (type_, constraints) in types_under_test() {
        for json in &inputs {
            let value = Value::from(json.clone());
            let _ = types::handle_indexed_maps(&type_, value.clone());
            for result in [
                types::cast(&type_, value.clone(), &constraints),
                types::coerce(&type_, value.clone(), &constraints),
                types::cast_stored(&type_, value.clone(), &constraints),
                types::cast_from_embedded(&type_, value.clone(), &constraints),
                types::cast_from_untrusted_embedded(&type_, value.clone(), &constraints),
            ] {
                if let Err(error) = result {
                    let kind = ash::ErrorKind::InvalidAttribute;
                    let errors = types::errors_for_field(error, atom!("tag"), kind, Some(&value));
                    errors.iter().for_each(|error| drop(error.to_string()));
                }
            }
        }
    }
    for json in inputs {
        let Json::Object(params) = json else { continue };
        let params: Map =
            params.into_iter().map(|(key, value)| (key, Value::from(value))).collect();
        for params in [Map::new().with("tag", params.clone()), params] {
            let changeset = Changeset::for_create(FuzzHolder::resource(), "create", params, ());
            if let Err(error) = ash::create(changeset, ()) {
                let _ = error.to_string();
            }
        }
    }
    for name in names {
        assert_eq!(Atom::existing(&name), None);
    }
}
