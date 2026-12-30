//! Tests for keysets: what they contain, and the filters they become.

use ash::domain::DomainDsl;
use ash::expr::calc;
use ash::page::keyset::{Direction, data_with_keyset, ensure_keysets, filter};
use ash::page::{Page, PageOpts, PageType};
use ash::prelude::*;
use ash::query::QueryCalculation;
use ash::sort::SortOrder;
use ash::types::builtin::{HmacKey, hmac_key};
use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides};
use ash::types::{AsType, TypeResult};
use ash::{Keyword, TypeRef};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::LazyLock;

ash::enum_type! { pub KeysetStatus { :open, :closed } }
ash::new_type! { pub KeysetSealed, subtype_of: :binary }

/// Only lower case text is accepted from outside.
struct LowerCase;
impl NewTypeOverrides for LowerCase {
    fn cast_from_untrusted_embedded(
        &self,
        value: Value,
        _: &Keyword,
        _: &NewTypeBase<'_>,
    ) -> TypeResult {
        match value.as_str() {
            Some(text) if text.to_lowercase() == text => Ok(value),
            _ => Err("is not a slug".into()),
        }
    }
}
struct KeysetSlug;
impl AsType for KeysetSlug {
    fn type_ref() -> TypeRef {
        static SLUG: LazyLock<TypeRef> = LazyLock::new(|| {
            let def = NewTypeDef::new("KeysetSlug", || "string".into(), || kw! {});
            TypeRef::from_dynamic(def.into_type_with(LowerCase))
        });
        SLUG.clone()
    }
}

resource! {
    pub KeysetPost, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :email, :ci_string, public?: true
        attribute :kind, :atom, public?: true
        attribute :data, :term, public?: true
        attribute :blob, :binary, public?: true
        attribute :blobs, {:array, :binary}, public?: true
        attribute :sealed, KeysetSealed, public?: true
        attribute :settings, :map, public?: true
        attribute :slug, KeysetSlug, public?: true
        attribute :lookup, :hmac {
            constraints [key: (hmac_key("keyset.lookup", || HmacKey::sha256([7; 32])))]
            sensitive? true
            public? true
        }
        attribute :status, KeysetStatus, public?: true
        attribute :private, :string
        attribute :score, :integer, allow_nil?: false, public?: true
        attribute :loose, :integer, public?: true
    }
    relationships { has_many :children, KeysetPost { destination_attribute :parent_id } belongs_to :parent, KeysetPost }
    calculations {
        calculate :strict_score, :integer, expr(score) { allow_nil? false  public? true }
        calculate :loose_score, :integer, expr(score), public?: true
        calculate :private_score, :integer, expr(score)
    }
    aggregates {
        count :child_count, :children, public?: true
        sum :child_total, :children, :score { default 0  public? true }
        sum :child_total_nullable, :children, :score, public?: true
    }
    actions {
        defaults [:read]
        read :paged { pagination { keyset? true  required? false } }
    }
}

const ID: &str = "0b6d1f0e-3c5e-4a37-9a3f-111111111111";

static DOMAIN: LazyLock<Domain> = LazyLock::new(|| {
    DomainDsl::new("KeysetDomain").tap(|dsl| dsl.allow_unregistered = true).build().unwrap()
});
fn record(fields: Map) -> Record {
    Record::build(KeysetPost::resource(), map! { id: ID }.merge(fields))
}
fn sorted(field: &str) -> Query {
    Query::new(KeysetPost::resource()).sort([field, "id"])
}
fn json_keyset(json: &str) -> String {
    STANDARD.encode(json)
}
/// The keyset of a record as JSON, `None` when it has none.
fn keyset(record: Record, query: &Query) -> Option<String> {
    assert_eq!(query.errors, []);
    let mut records = [record];
    data_with_keyset(&mut records, query.resource, &query.sort);
    let keyset = Page::keyset_of(&records[0])?;
    Some(String::from_utf8(STANDARD.decode(keyset).unwrap()).unwrap())
}
fn after(query: &Query, json: &str) -> Result<Expr> {
    filter(query, &json_keyset(json), &query.sort, Direction::After)
}
/// The value that the first sort field is compared with.
fn first_value(expr: &Expr) -> Value {
    let mut found = None;
    expr.walk(&mut |expr| {
        if let Expr::Call(call) = expr
            && call.name == ">"
            && found.is_none()
        {
            found = call.args[1].as_value().cloned();
        }
        true
    });
    found.unwrap()
}

#[test]
fn values_have_the_json_form_of_their_type() {
    let hash = "/wA=";
    for (field, value, json) in [
        ("email", "Some@Example.com".into(), "\"Some@Example.com\"".to_string()),
        ("kind", Value::atom("some_kind"), "\"some_kind\"".into()),
        ("status", Value::atom("open"), "\"open\"".into()),
        ("blob", Value::binary([255, 0]), format!("\"{hash}\"")),
        ("blobs", list![Value::binary([255, 0])], format!("[\"{hash}\"]")),
        ("sealed", Value::binary([255, 0]), format!("\"{hash}\"")),
        ("slug", "a-slug".into(), "\"a-slug\"".into()),
    ] {
        let query = sorted(field);
        let json = format!("[{json},\"{ID}\"]");
        let record = record(Map::new().with(field, value.clone()));
        assert_eq!(keyset(record, &query), Some(json.clone()), "{field}");
        let expr = after(&query, &json).unwrap();
        // Atoms stay strings, which atoms can be compared with.
        let same_text = |value: &Value| value.as_text().map(str::to_owned);
        let actual = first_value(&expr);
        assert!(
            actual == value || same_text(&actual) == same_text(&value),
            "{field}: {actual:?} is not {value:?}"
        );
    }
}

#[test]
fn input_must_be_valid_for_the_type() {
    for (field, json) in [
        ("status", "\"unknown\""),
        ("email", "{\"__struct__\": \"x\"}"),
        ("blobs", "{\"a\": \"/wA=\"}"),
        ("settings", "{\"a\": 1}"),
        ("slug", "\"A-SLUG\""),
        ("score", "\"x\""),
    ] {
        let error = after(&sorted(field), &format!("[{json},\"{ID}\"]")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidKeyset, "{field}");
    }
    let error = after(&sorted("name"), "[\"a\",\"not a uuid\"]").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidKeyset);
    // Unknown atoms are not created.
    let name = "never_seen_before_keyset_atom";
    let expr = after(&sorted("kind"), &format!("[\"{name}\",\"{ID}\"]")).unwrap();
    assert_eq!(first_value(&expr), name.into());
    assert!(Atom::existing(name).is_none());
}

#[test]
fn types_without_a_public_form_have_no_keyset() {
    for (field, value) in [("data", list![1]), ("settings", map! { ("a"): 1 }.into())] {
        let query = sorted(field);
        let record = record(Map::new().with(field, value));
        assert_eq!(keyset(record.clone(), &query), None);
        let records = [record.with_metadata(map! { keyset: () })];
        let error = ensure_keysets(&records, query.resource, &query.sort).unwrap_err();
        let text = error.to_string();
        assert!(text.contains(&format!("sorted by :{field}")), "{text}");
        assert!(text.contains("keyset_signing_secret"), "{text}");
    }
    let query = sorted("name");
    assert!(ensure_keysets(&[record(map! {})], query.resource, &query.sort).is_ok());
}

#[test]
fn expressions_are_encoded_like_their_type() {
    let sort = |expr: Expr| (calc(expr, None).unwrap(), SortOrder::Asc);
    let query = Query::new(KeysetPost::resource()).sort(sort(expr!(blob)));
    let mut blob = record(map! {});
    blob.calculations.put("__calc__0", Value::binary([255, 0]));
    assert_eq!(keyset(blob, &query), Some("[\"/wA=\"]".into()));
    assert_eq!(first_value(&after(&query, "[\"/wA=\"]").unwrap()), Value::binary([255, 0]));

    // The type of a fragment is not known.
    let fragment = expr!(fragment("?", name));
    let query = Query::new(KeysetPost::resource()).sort(sort(fragment));
    let mut unknown = record(map! {});
    unknown.calculations.put("__calc__0", "a");
    assert_eq!(keyset(unknown.clone(), &query), None);
    let records = [unknown.with_metadata(map! { keyset: () })];
    let error = ensure_keysets(&records, query.resource, &query.sort).unwrap_err().to_string();
    assert!(error.contains("sorted by the expression"), "{error}");
    assert!(error.contains("give the sort a type"), "{error}");
    let error = after(&query, "[\"a\"]").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidKeyset);
}

#[test]
fn what_is_private_is_replaced_by_a_reference() {
    let reference = Some(format!("{{\"ref\":[\"{ID}\"]}}"));
    let private = record(map! { private: "x", private_score: 1 });
    assert_eq!(keyset(private.clone(), &sorted("private")), reference);
    assert_eq!(keyset(private.clone(), &sorted("private_score")), reference);
    let through_expression = Query::new(KeysetPost::resource())
        .sort((calc(expr!(private <> "x"), Some("string".into())).unwrap(), SortOrder::Asc));
    assert_eq!(keyset(private.clone(), &through_expression), reference);
    // A public calculation may be shown, whatever it is made of.
    let mut public = private;
    public.calculations.put("__calc__0", 1);
    assert_eq!(keyset(public, &sorted("strict_score")), Some(format!("[1,\"{ID}\"]")));
}

#[test]
fn nils_are_only_checked_for_where_they_can_be() {
    let checks_nil = |query: Query| {
        assert_eq!(query.errors, []);
        format!("{:?}", after(&query, "[5]").unwrap()).contains("is_nil")
    };
    let by = |field: &str| Query::new(KeysetPost::resource()).sort(field);
    for field in ["score", "strict_score", "child_count", "child_total"] {
        assert!(!checks_nil(by(field)), "{field}");
    }
    for field in ["loose", "loose_score", "child_total_nullable"] {
        assert!(checks_nil(by(field)), "{field}");
    }
    let anonymous = |allow_nil: bool| {
        let calculation =
            QueryCalculation::from_expr("x", expr!(score), Some("integer".into()), kw! {});
        let calculation = QueryCalculation { allow_nil, ..calculation.unwrap() };
        Query::new(KeysetPost::resource()).sort((calculation, SortOrder::Asc))
    };
    assert!(!checks_nil(anonymous(false)) && checks_nil(anonymous(true)));
}

/// Walks through all records in pages of two, using keysets only, in both directions.
#[test]
fn every_record_is_on_exactly_one_page() {
    use ash::data_layer::run_query;
    let read = |query: &Query| -> Vec<Record> {
        run_query(query.data_layer_query().unwrap(), query.resource)
            .map_err(AshError::from)
            .unwrap()
    };
    for index in 0..11 {
        let score = index % 3;
        let loose = if index % 4 == 0 { Value::Nil } else { (index % 2).into() };
        ash::seed::seed(KeysetPost, map! { score: score, loose: loose }, ()).unwrap();
    }
    use SortOrder::*;
    let ids = |records: &[Record]| -> Vec<Value> {
        records.iter().map(|record| record.value("id")).collect()
    };
    for (score, loose) in [
        (Asc, Asc),
        (Desc, Asc),
        (Asc, Desc),
        (Desc, DescNilsLast),
        (Asc, AscNilsFirst),
        (Desc, DescNilsFirst),
        (Asc, AscNilsLast),
    ] {
        let sort = [("loose", loose), ("score", score), ("id", Asc)];
        let query = Query::new(KeysetPost::resource()).sort(sort);
        let all = ids(&read(&query));
        assert_eq!(all.len(), 11);

        for direction in [Direction::After, Direction::Before] {
            let sorted = match direction {
                Direction::After => query.clone(),
                Direction::Before => {
                    Query { sort: ash::sort::reverse(&query.sort), ..query.clone() }
                }
            };
            let mut seen = vec![];
            let mut page = read(&sorted.clone().limit(2));
            while !page.is_empty() {
                seen.extend(ids(&page));
                data_with_keyset(&mut page, query.resource, &query.sort);
                let last = Page::keyset_of(page.last().unwrap()).unwrap();
                let filter = filter(&query, last, &query.sort, direction).unwrap();
                page = read(&sorted.clone().filter(filter).limit(2));
            }
            if direction == Direction::Before {
                seen.reverse();
            }
            assert_eq!(seen, all, "{score:?} {loose:?} {direction:?}");
        }
    }
}

/// Keysets that refer to their record, and ones with values that have to be loaded.
#[test]
fn pages_sorted_by_values_that_are_not_shown() {
    let parents: Vec<Record> = (0..5)
        .map(|index| {
            let children = vec![map! { score: 0, private: "child" }; index % 3];
            let private = format!("{}", index / 2);
            let input = map! { score: index, private: private, children: children };
            ash::seed::seed(KeysetPost, input, ()).unwrap()
        })
        .collect();
    let query = || {
        Query::new(KeysetPost::resource()).filter(expr!(private != "child")).for_read(
            "paged",
            (),
            Opts::new().actor("me").authorize(false).domain(*DOMAIN),
        )
    };
    for sort in ["private", "-private_score", "child_count", "-loose_score", "child_total_nullable"]
    {
        let query = query().sort([sort, "id"]);
        assert_eq!(query.errors, [], "{sort}");
        let all = ash::read(query.clone(), ()).unwrap().into_records();
        assert_eq!(all.len(), parents.len());

        let mut page = ash::read(query, Opts::new().page(PageOpts::new().limit(2)))
            .unwrap()
            .into_page()
            .unwrap();
        let mut seen = page.results.clone();
        while page.more {
            page = ash::page(&page, ash::page::PageRequest::Next).unwrap();
            seen.extend(page.results.clone());
        }
        let ids = |records: &[Record]| -> Vec<Value> {
            records.iter().map(|record| record.value("id")).collect()
        };
        assert_eq!(ids(&seen), ids(&all), "{sort}");
    }
}

#[test]
fn pages_sorted_by_hashes() {
    let by_lookup = || Query::new(KeysetPost::resource()).sort("lookup");
    for name in ["a", "b", "c", "d", "e"] {
        ash::seed::seed(KeysetPost, map! { score: 0, name: name, lookup: name }, ()).unwrap();
    }
    let names = |records: &[Record]| -> Vec<Value> {
        records.iter().map(|record| record.value("name")).collect()
    };
    let opts = || opts! { action: "paged", domain: *DOMAIN };
    let all = names(&ash::read(by_lookup(), opts()).unwrap());
    let page = PageOpts::new().limit(2);
    let mut page = ash::read(by_lookup(), opts().page(page)).unwrap().into_page().unwrap();
    let mut seen = names(&page);
    while page.more {
        page = ash::page(&page, ash::page::PageRequest::Next).unwrap();
        seen.extend(names(&page));
    }
    assert_eq!((seen.len(), seen), (5, all));
}

#[test]
fn references_to_records_that_are_gone() {
    let query = sorted("private");
    let keyset = json_keyset(&format!("{{\"ref\":[\"{ID}\"]}}"));
    let error = filter(&query, &keyset, &query.sort, Direction::After).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidKeyset);
    let keyset = json_keyset("{\"ref\":[\"x\", 1]}");
    assert!(filter(&query, &keyset, &query.sort, Direction::After).is_err());
}

#[test]
fn pages() {
    let query = Query::new(KeysetPost::resource());
    let records = vec![record(map! {})];
    let options = PageOpts::new().limit(1).offset(3).count(true);
    let page =
        Page::offset(records.clone(), Some(4), query.clone().page(options), false, Opts::new());
    assert_eq!((page.type_, page.limit, page.offset), (PageType::Offset, Some(1), 3));
    assert_eq!((page.count, page.more, page.len()), (Some(4), false, 1));

    let options = PageOpts::new().limit(1).after("x");
    let page = Page::keyset(records, None, query.page(options), true, Opts::new());
    assert_eq!(
        (page.type_, page.after.as_deref(), page.before),
        (PageType::Keyset, Some("x"), None)
    );
    assert!(page.more && page.rerun.is_some());
}

#[test]
fn page_options_from_values() {
    let options = PageOpts::from_value(&kw! { limit: 2, count: true }.into()).unwrap();
    assert_eq!(options, PageOpts::new().limit(2).count(true));
    assert_eq!(options.to_value(), kw! { limit: 2, count: true }.into());
    let from_map = PageOpts::from_value(&map! { ("after"): "x" }.into()).unwrap();
    assert_eq!(from_map, PageOpts::new().after("x"));
    assert_eq!(PageOpts::from_value(&false.into()).unwrap(), PageOpts::disabled());
    let invalid: [Value; 8] = [
        kw! { limit: "x" }.into(),
        kw! { limit: 0 }.into(),
        kw! { limit: -1 }.into(),
        kw! { limit: 1, offset: -1 }.into(),
        kw! { after: "x", offset: 1 }.into(),
        kw! { nope: 1 }.into(),
        "x".into(),
        1.into(),
    ];
    for invalid in invalid {
        let error = PageOpts::from_value(&invalid).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidPage);
        assert_eq!(error.get("page"), Some(&invalid));
    }
}
