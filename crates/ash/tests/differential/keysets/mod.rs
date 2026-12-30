//! Pages by keysets that were changed, or read with another configuration than they were made with,
//! see `tools/differential/keysets/keysets.exs`.

use ash::page::{Page, PageOpts, PageType, Results};
use ash::policy::PolicyAuthorizer;
use ash::prelude::*;
use ash::sort::{SortField, SortInput, SortInputItem, SortOrder};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value as Json, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

enum_type! { pub Size { :s, :m, :l } }
resource_fragment! {
    pub Fields;

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :nick, :ci_string, public?: true
        attribute :n, :integer, public?: true, allow_nil?: false
        attribute :price, :decimal, public?: true
        attribute :speed, :float, public?: true
        attribute :day, :date, public?: true
        attribute :at, :utc_datetime_usec, public?: true
        attribute :seen, :utc_datetime, public?: true
        attribute :local, :naive_datetime, public?: true
        attribute :clock, :time, public?: true
        attribute :kind, :atom, public?: true, constraints: [one_of: [:small, :big]]
        attribute :size, Size, public?: true
        attribute :active, :boolean, public?: true
        attribute :ref, :uuid, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :data, :map, public?: true
        attribute :raw, :url_encoded_binary, public?: true
        attribute :token, :string, public?: true, sensitive?: true
        attribute :hidden, :string
        attribute :parent_id, :integer, public?: true
    }
    calculations {
        calculate :label, :string, expr(name <> "!"), public?: true
        calculate :private_label, :string, expr(hidden <> "!")
        calculate :plus, :integer, expr(n + ^arg(:by)) {
            public? true
            argument :by, :integer, default: 1
        }
    }
    actions {
        create :create { primary? true  accept [:*, :hidden] }
        read :read {
            primary? true
            pagination { keyset? true  required? false  countable true }
        }
        read :pages {
            pagination { keyset? true  offset? true  default_limit 3  max_page_size 5 }
        }
    }
}
resource! {
    pub Item, domain: Keysets, data_layer: Ets, fragments: [Fields], name: "Keysets.Item";
    relationships { has_many :children, Item, destination_attribute: :parent_id, public?: true }
    aggregates {
        count :child_count, :children, public?: true
        max :child_max, :children, :n, public?: true
    }
}
resource! {
    pub Guarded, domain: Keysets, data_layer: Ets, fragments: [Fields], authorizers: [PolicyAuthorizer], name: "Keysets.Guarded";
    relationships { has_many :children, Guarded, destination_attribute: :parent_id, public?: true }
    aggregates {
        count :child_count, :children, public?: true
        max :child_max, :children, :n, public?: true
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        private_fields :include
        field_policy [:name, :hidden] { authorize_if expr(n > 2) }
        field_policy :* { authorize_if always() }
    }
}
domain! {
    pub Keysets, name: "Keysets.Domain";
    resources { resource Item  resource Guarded }
}

fn text(json: &Json) -> &str {
    json.as_str().unwrap()
}
fn items(json: &Json) -> &[Json] {
    json.as_array().unwrap()
}

fn sorted(query: Query, sort: &Json) -> Query {
    let computed = |expr: Expr, type_: Option<&str>| {
        SortField::Calculation(Arc::new(ash::expr::calc(expr, type_.map(TypeRef::from)).unwrap()))
    };
    let item = |item: &Json| SortInputItem {
        field: match text(&item[0]) {
            "expr" => computed(expr!(n * 2), None),
            "typed_expr" => computed(expr!(n * 2), Some("integer")),
            "hidden_expr" => computed(expr!(hidden <> "x"), Some("string")),
            name => SortInputItem::from(name).field,
        },
        order: SortOrder::parse(text(&item[1])).unwrap(),
    };
    query.sort(SortInput(items(sort).iter().map(item).collect()))
}

fn change(change: &Json, keyset: &str, other: impl Fn(usize) -> String) -> String {
    let (how, by) = (text(&change[0]), &change[1]);
    let count = || by.as_u64().unwrap() as usize;
    let bytes = |keyset: &str| STANDARD.decode(keyset).unwrap();
    match how {
        "none" => keyset.into(),
        "text" => text(by).into(),
        "json" => STANDARD.encode(text(by)),
        "append" => format!("{keyset}{}", text(by)),
        "prepend" => format!("{}{keyset}", text(by)),
        "cut" => keyset[..keyset.len().saturating_sub(count())].into(),
        "cut_front" => keyset[count().min(keyset.len())..].into(),
        "bare" => keyset.trim_end_matches('=').into(),
        "url" => keyset.replace('+', "-").replace('/', "_").replace('A', "-"),
        "twice" => keyset.repeat(2),
        "nested" => STANDARD.encode(keyset),
        "last" => {
            let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let end = keyset.trim_end_matches('=').len();
            let index = alphabet.find(&keyset[end - 1..end]).unwrap() + count();
            let index = index % alphabet.len();
            format!("{}{}{}", &keyset[..end - 1], &alphabet[index..=index], &keyset[end..])
        }
        "bit" => {
            let mut bytes = bytes(keyset);
            // The remainder has the sign of the position, which then counts from the end
            let at = by.as_i64().unwrap() % bytes.len() as i64;
            let at = if at < 0 { at + bytes.len() as i64 } else { at };
            bytes[at as usize] ^= 1 << change[2].as_u64().unwrap();
            STANDARD.encode(bytes)
        }
        "mix" => {
            let (first, second) = (bytes(keyset), bytes(&other(count())));
            let half = first.len().min(second.len()) / 2;
            STANDARD.encode([&first[..half], &second[half..]].concat())
        }
        how => panic!("unknown change: {how}"),
    }
}

fn configure(secret: &Json, size: Option<usize>, redact: bool) {
    ash::config::update(|config| {
        config.keyset_signing_secret = secret.as_str().map(|secret| secret.as_bytes().to_vec());
        config.max_keyset_byte_size = size.unwrap_or(10_240);
        config.redact_sensitive_values_in_errors = redact;
        config.default_page_type = PageType::Keyset;
        // Like the original, which does not care who wrote the values of private fields
        config.trust_unsigned_keysets = true;
    });
}

enum Outcome {
    Read(Results),
    Failed(AshError),
    Raised(String),
}
fn read(query: Query, page: PageOpts) -> Outcome {
    let read = || ash::read(query, Opts::new().page(page));
    match catch_unwind(AssertUnwindSafe(read)) {
        Ok(Ok(results)) => Outcome::Read(results),
        Ok(Err(error)) => Outcome::Failed(error),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
            Outcome::Raised(text.unwrap_or_default())
        }
    }
}
fn encode(outcome: Outcome, keyset: Option<&str>) -> Json {
    let ids = |records: &[Record]| -> Vec<Json> {
        records.iter().map(|record| json!(record.value("id").as_int().unwrap() as i64)).collect()
    };
    match outcome {
        Outcome::Read(Results::Page(page)) if page.type_ == PageType::Offset => {
            json!({ "ids": ids(&page), "offset": page.offset })
        }
        Outcome::Read(Results::Page(page)) => {
            let mut json = json!({ "ids": ids(&page), "more": page.more });
            if let Some(count) = page.count {
                json["count"] = count.into();
            }
            json
        }
        Outcome::Read(results) => json!({ "ids": ids(&results.into_records()) }),
        Outcome::Failed(error) => {
            let error = ash::error::to_error_class(error);
            let text = error.errors()[0].message_text();
            if text.starts_with("Cannot build a keyset") {
                return json!({ "raised": text.lines().next() });
            }
            json!({ "error": error.errors().iter().map(|e| describe(e, keyset)).collect::<Vec<_>>() })
        }
        Outcome::Raised(text) => {
            let misconfigured = text.contains("`keyset_signing_secret` must be a non-empty string");
            json!({ "raised": if misconfigured { "secret" } else { &text } })
        }
    }
}
fn describe(error: &AshError, keyset: Option<&str>) -> Json {
    let kind = error.name().rsplit('.').next().unwrap();
    if kind == "InvalidKeyset" {
        let value = error.get("value").cloned().unwrap_or(Value::Nil);
        let value = match value.as_str() {
            Some(text) if Some(text) == keyset => "keyset".to_owned(),
            Some(text) => text.to_owned(),
            None => format!("{value:?}"),
        };
        let key = error.get("key").filter(|key| !key.is_nil()).map(Value::to_string);
        return json!([kind, value, key]);
    }
    if kind == "InvalidPage" {
        return json!([kind]);
    }
    let text = error.message_text();
    let text = match keyset {
        Some(keyset) if !keyset.is_empty() => text.replace(keyset, "KEYSET"),
        _ => text,
    };
    json!([kind, text.lines().next().unwrap_or_default().chars().take(300).collect::<String>()])
}

fn run(request: &Json, all: usize) -> Json {
    let guarded = request["r"] == "Guarded";
    let resource = if guarded { Guarded::resource() } else { Item::resource() };
    let action = text(&request["a"]);
    let query = |sort: &Json| {
        let query = Query::new(resource);
        sorted(query.for_read(action, map! {}, Opts::new().authorize(guarded)), sort)
    };
    let redact = request["redact"] == true;
    configure(&request["made"], None, redact);
    match read(query(&request["sort"]), PageOpts::new().limit(5)) {
        Outcome::Read(_) => {}
        failed => return json!({ "page": encode(failed, None) }),
    }
    let limit = if action == "pages" { 5 } else { all };
    let made = ash::read(query(&request["sort"]), Opts::new().page(PageOpts::new().limit(limit)));
    let made = made.unwrap().into_page().unwrap();
    let keyset = |index: usize| {
        let keyset = Page::keyset_of(&made[index % made.len()]);
        keyset.unwrap_or_else(|| panic!("no keyset: {request}")).to_string()
    };
    let first = keyset(request["index"].as_u64().unwrap() as usize);
    let changed = change(&request["change"], &first, keyset);
    let size = request["size"].as_i64();
    let size = size.map(|size| (changed.len() as i64 + size).max(0) as usize);
    configure(&request["used"], size, redact);

    let mut page = PageOpts::new();
    for (key, value) in request["page"].as_object().unwrap() {
        let count = || value.as_u64().unwrap() as usize;
        page = match key.as_str() {
            "after" => page.after(changed.clone()),
            "before" => page.before(changed.clone()),
            "limit" => page.limit(count()),
            "offset" => page.offset(count()),
            _ => page.count(true),
        };
    }
    let mut result = json!({ "page": encode(read(query(&request["then"]), page), Some(&changed)) });
    if request["made"].is_null() {
        result["keyset"] = String::from_utf8(STANDARD.decode(&first).unwrap()).unwrap().into();
    }
    result
}

/// With a secret, a keyset of another sort is as invalid as a forged one. For the original, it depends on
/// its values.
fn is_of_another_sort(request: &Json, result: &Json) -> bool {
    !request["made"].is_null()
        && request["sort"] != request["then"]
        && result["page"]["error"][0][0] == "InvalidKeyset"
}

/// Runs all requests of a file, and lists the ones whose result differs.
fn compare(file: &str) -> Vec<String> {
    let mut lines = file.lines().map(|line| serde_json::from_str::<Json>(line).unwrap());
    let records = lines.next().unwrap();
    configure(&Json::Null, None, false);
    for resource in [Item::resource(), Guarded::resource()] {
        for id in ash::read(resource, Opts::new().authorize(false)).unwrap().into_records() {
            ash::data_layer::destroy(resource, &Changeset::new(id)).unwrap();
        }
        for record in items(&records) {
            let Value::Map(record) = Value::from(record.clone()) else { unreachable!() };
            ash::create_input(resource, (*record).clone(), Opts::new().authorize(false)).unwrap();
        }
    }
    let mut differences = vec![];
    for (index, line) in lines.enumerate() {
        let actual = run(&line["request"], items(&records).len());
        if actual != line["result"] && !is_of_another_sort(&line["request"], &actual) {
            differences.push(format!(
                "{}: {}\n  original: {}\n  here:     {actual}",
                index + 1,
                line["request"],
                line["result"]
            ));
        }
    }
    differences
}

#[test]
fn changed_keysets_are_the_same() {
    let _alone = crate::alone();
    let differences = compare(include_str!("keysets.jsonl"));
    assert!(differences.is_empty(), "{} differ:\n{}", differences.len(), differences.join("\n"));
}
/// `KEYSETS=<file> cargo test ... -- --ignored compare_keysets` compares other requests.
#[test]
#[ignore = "needs files made by `tools/differential/keysets`"]
fn compare_keysets() {
    let Ok(path) = std::env::var("KEYSETS") else { return };
    let _alone = crate::alone();
    let differences = compare(&std::fs::read_to_string(path).unwrap());
    differences.iter().for_each(|difference| println!("{difference}\n"));
    assert_eq!(differences.len(), 0);
}
