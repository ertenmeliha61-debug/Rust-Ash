//! Arguments of calculations: literals and expressions, next to each other.

use super::sorted;
use crate::support::{assert_error, id};
use ash::prelude::*;
use ash::sort::{SortInput, SortOrder};
use ash::types::{StorageType, TypeResult};

const MATCHING: &str = "7f6f4c9c-49a8-4c5e-9d43-3a8e7d6bb9f0";
const SAME_TITLE: &str = "8f6f4c9c-49a8-4c5e-9d43-3a8e7d6bb9f0";
const OTHER: &str = "0b0d0a5e-22a8-4f3e-9a9c-7d1f0f6c4e11";

/// Casts text to a map, which can not be cast a second time.
struct Label;
impl Type for Label {
    fn name(&self) -> Atom {
        Atom::new("calculations.Label")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        match value.as_str() {
            Some(text) => Ok(map! { value: text }.into()),
            None => Err("is invalid".into()),
        }
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn apply_constraints(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(map! { value: value.field("value").as_str().map(str::trim) }.into())
    }
}
static LABEL: Label = Label;
/// Fails for some texts, and trims the others. Lists are handled at once.
struct Picky;
impl Type for Picky {
    fn name(&self) -> Atom {
        Atom::new("calculations.Picky")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::String
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        if value.as_str().is_some() { Ok(value) } else { Err("is invalid".into()) }
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn apply_constraints(&self, value: Value, _: &Keyword) -> TypeResult {
        match value.as_str() {
            Some("constraint-invalid") => Err("is invalid".into()),
            text => Ok(text.map(str::trim).into()),
        }
    }
    fn cast_input_array(&self, values: Vec<Value>, _: &Keyword) -> TypeResult<Vec<Value>> {
        if values.contains(&"cast-invalid".into()) { Err("is invalid".into()) } else { Ok(values) }
    }
    fn custom_apply_constraints_array(&self) -> bool {
        true
    }
    fn apply_constraints_array(&self, values: Vec<Value>, _: &Keyword) -> TypeResult<Vec<Value>> {
        if values.contains(&"constraint-invalid".into()) {
            Err("is invalid".into())
        } else if values.contains(&"message-invalid".into()) {
            Err("labels were rejected".into())
        } else {
            Ok(values.iter().map(|value| value.as_str().map(str::trim).into()).collect())
        }
    }
}
static PICKY: Picky = Picky;

domain! { pub CalcArgDomain; resources { allow_unregistered? true } }
resource! {
    pub CalcArgPost, domain: CalcArgDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id, writable?: true, public?: true
        attribute :title, :string, public?: true
        attribute :published_at, :utc_datetime_usec, public?: true
        attribute :cutoff, :utc_datetime_usec, public?: true
        attribute :tags, {:array, :string}, public?: true
    }
    calculations {
        calculate :cutoff_calc, :utc_datetime_usec, expr(cutoff), public?: true
        calculate :tags_are?, :boolean, expr(tags == ^arg(:tags)) {
            public? true
            argument :tags, {:array, :string}, allow_nil?: true, allow_expr?: true
        }
        calculate :in_ids_after?, :boolean, expr(id in ^arg(:ids) and published_at > ^arg(:after)) {
            public? true
            argument :ids, {:array, :uuid}, allow_nil?: false
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :in_expr_ids_after?, :boolean,
            expr(id in ^arg(:ids) and published_at > ^arg(:after)) {
            public? true
            argument :ids, {:array, :uuid}, allow_nil?: false, allow_expr?: true
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :titled_after?, :boolean,
            expr(title == ^arg(:title) and published_at > ^arg(:after)) {
            public? true
            argument :title, :string, allow_nil?: false
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :optional_title_after?, :boolean,
            expr(is_nil(^arg(:title)) and published_at > ^arg(:after)) {
            argument :title, :string
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :default_title_after?, :boolean,
            expr(title == ^arg(:title) and published_at > ^arg(:after)) {
            argument :title, :string, allow_nil?: false, default: || "match"
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :label_after?, :boolean,
            expr(get_path(^arg(:label), [:value]) == title and published_at > ^arg(:after)) {
            argument :label, TypeRef::new(&LABEL), allow_nil?: false
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :matches_in_ids_after?, :boolean,
            expr(in_ids_after?(ids: ^[MATCHING, OTHER], after: cutoff_calc)), public?: true
        calculate :matches_in_expr_ids_after?, :boolean,
            expr(in_expr_ids_after?(ids: ^[MATCHING, OTHER], after: cutoff_calc)), public?: true
        calculate :matches_titled_after?, :boolean,
            expr(titled_after?(title: "match", after: cutoff_calc)), public?: true
        calculate :scalar_matches?, :boolean, expr(title == ^arg(:values)) {
            public? true
            argument :values, TypeRef::new(&PICKY), allow_nil?: false
        }
        calculate :array_matches?, :boolean, expr(title in ^arg(:values)) {
            public? true
            argument :values, TypeRef::array(TypeRef::new(&PICKY)), allow_nil?: false
        }
        calculate :nested_matches?, :boolean,
            expr(^arg(:values) == ^list![list!["match"]] and title == "match") {
            public? true
            argument :values, TypeRef::array(TypeRef::array(TypeRef::new(&PICKY))), allow_nil?: false
        }
    }
}

const CUTOFF: &str = "2026-01-01T00:00:00.000000Z";

fn setup() {
    let posts = [
        (MATCHING, "match", "2026-02-01T00:00:00Z"),
        (SAME_TITLE, "match", "2026-02-01T00:00:00Z"),
        (OTHER, "other", "2025-12-01T00:00:00Z"),
    ];
    for (id, title, published_at) in posts {
        create(map! { id: id, title: title, published_at: published_at, cutoff: CUTOFF });
    }
}
fn create(input: Map) -> Record {
    ash::create_input(CalcArgPost::resource(), input, ()).unwrap()
}
fn posts(query: Query) -> Vec<Record> {
    ash::read(query, ()).unwrap().into_records()
}
fn ids(query: Query) -> Value {
    sorted(posts(query), "id")
}
fn load(name: &str, args: Map) -> Result<Value> {
    let query = CalcArgPost::query()
        .filter(expr!(id == ^MATCHING))
        .load(LoadStatement::from([(name, args)]));
    Ok(ash::read_one(query, ())?.unwrap().value(name))
}
fn input(args: Map) -> Map {
    map! { "in_ids_after?": map! { input: args, eq: true } }
}
fn tuple(args: impl Into<Value>) -> Keyword {
    kw! { "in_ids_after?": (args.into(), Value::from(kw! { eq: true })) }
}

#[test]
fn literal_lists_next_to_expressions() {
    setup();
    let query = CalcArgPost::query();
    for post in posts(query.clone().load("matches_in_ids_after?")) {
        let matches = id(&post) == MATCHING.into();
        assert_eq!(post["matches_in_ids_after?"], matches.into());
    }
    let list = [MATCHING, OTHER];
    for filter in [
        expr!(matches_in_ids_after?),
        expr!(matches_in_expr_ids_after?),
        expr!(in_ids_after?(ids: ^list, after: cutoff_calc)),
    ] {
        assert_eq!(ids(query.clone().filter(filter)), list![MATCHING]);
    }
    let args = map! { ids: list, after: expr!(cutoff_calc) };
    assert_eq!(ids(query.clone().filter(input(args.clone()))), list![MATCHING]);
    assert_eq!(ids(query.clone().filter(tuple(args))), list![MATCHING]);
    let args = map! { ("ids"): list, ("after"): CUTOFF };
    assert_eq!(ids(query.filter(tuple(args))), list![MATCHING]);
}

#[test]
fn filter_input_only_takes_literals() {
    setup();
    let query = CalcArgPost::query();
    let list = [MATCHING, OTHER];
    let args = map! { ids: list, after: CUTOFF };
    assert_eq!(ids(query.clone().filter_input(input(args))), list![MATCHING]);
    let args = map! { ("ids"): list, ("after"): "2026-01-01T00:00:00Z" };
    let filter = map! { ("in_ids_after?"): map! { ("input"): args.clone(), ("eq"): true } };
    assert_eq!(ids(query.clone().filter_input(filter)), list![MATCHING]);
    let loaded = load("in_ids_after?", args).unwrap();
    assert_eq!(loaded, true.into());

    let args = map! { ids: list, after: expr!(cutoff_calc) };
    for filter in [Value::from(input(args.clone())), tuple(args).into()] {
        let error = ash::read(query.clone().filter_input(filter), ());
        assert_error(error, "does not support expressions");
    }
    for invalid in [Value::Nil, "x".into(), list![1, 2]] {
        let nested = map! { ("in_ids_after?"): map! { ("input"): invalid.clone(), ("eq"): true } };
        for filter in [Value::from(nested), tuple(invalid).into()] {
            let error = ash::read(query.clone().filter_input(filter), ()).unwrap_err();
            assert_eq!(error.class(), ErrorClass::Invalid);
        }
    }
    let unknown = map! { (1): 2 };
    let error = ash::read(query.filter_input(input(unknown)), ()).unwrap_err();
    assert!(error.errors()[0].kind() == ErrorKind::NoSuchInput);
}

#[test]
fn input_for_sorts() {
    setup();
    let query = CalcArgPost::query();
    let args = map! { ("ids"): [MATCHING, OTHER], ("after"): "2026-01-01T00:00:00Z" };
    let sort = |args: Value| {
        let direction = Value::tuple([args, atom!("desc_nils_last").into()]);
        SortInput::from_value(&list![Value::tuple(["in_ids_after?".into(), direction])])
    };
    let posts = posts(query.clone().sort_input(sort(args.clone().into()).unwrap()));
    assert_eq!(id(&posts[0]), MATCHING.into());
    let typed = [("in_ids_after?", args, SortOrder::DescNilsLast)];
    assert_eq!(id(&ash::read(query.sort_input(typed), ()).unwrap()[0]), MATCHING.into());
    for invalid in ["x".into(), list![1, 2], 5.into()] {
        assert_eq!(sort(invalid).unwrap_err().kind(), ErrorKind::InvalidSort);
    }
}

#[test]
fn expressions_for_lists() {
    setup();
    let post = create(map! { tags: ["a", "b"] });
    let query = CalcArgPost::query().filter(expr!(tags_are?(tags: tags)));
    assert_eq!(ids(query), list![id(&post)]);
    let query = CalcArgPost::query()
        .filter(expr!(id == ^id(&post)))
        .load(LoadStatement::from([("tags_are?", map! { tags: expr!(tags) })]));
    assert_eq!(posts(query)[0]["tags_are?"], true.into());
}

#[test]
fn literals_are_normalized() {
    setup();
    let query = CalcArgPost::query();
    let cutoff = || CUTOFF.parse::<chrono::DateTime<chrono::Utc>>().unwrap();
    for filter in [
        expr!(titled_after?(title: " match ", after: cutoff_calc)),
        expr!(titled_after?(title: " match ", after: ^cutoff())),
        expr!(label_after?(label: " match ", after: cutoff_calc)),
        expr!(matches_titled_after?),
    ] {
        assert_eq!(ids(query.clone().filter(filter)), list![MATCHING, SAME_TITLE]);
    }
    for after in [Value::from(cutoff()), expr!(cutoff_calc).into()] {
        let value = load("titled_after?", map! { title: " match ", after: after.clone() });
        assert_eq!(value.unwrap(), true.into());
        for name in ["titled_after?", "default_title_after?"] {
            let blank = load(name, map! { title: "  ", after: after.clone() });
            assert_error(blank, "is required");
        }
        let value = load("optional_title_after?", map! { title: "  ", after: after.clone() });
        assert_eq!(value.unwrap(), true.into());
        let value = load("default_title_after?", map! { after: after.clone() });
        assert_eq!(value.unwrap(), true.into());
        let value = load("label_after?", map! { label: " match ", after: after });
        assert_eq!(value.unwrap(), true.into());
    }
    let coerced = ash::eval(&expr!(type(" match ", :string)), &Default::default());
    assert_eq!(coerced.unwrap(), " match ".into());
}

#[test]
fn types_of_lists_are_used_for_every_operation() {
    let matching = create(map! { title: "match" });
    create(map! { title: "other" });
    let query = CalcArgPost::query();
    for (name, values) in [
        ("scalar_matches?", Value::from(" match ")),
        ("array_matches?", list![" match "]),
        ("nested_matches?", list![list![" match "]]),
    ] {
        let args = map! { ("values"): values };
        for post in posts(query.clone().load(LoadStatement::from([(name, args.clone())]))) {
            assert_eq!(post[name], (id(&post) == id(&matching)).into(), "{name}");
        }
        let filter = map! { (name): map! { ("input"): args.clone(), ("eq"): true } };
        assert_eq!(ids(query.clone().filter_input(filter)), list![id(&matching)]);
        let sorted = query.clone().sort_input([(name, args, SortOrder::Desc)]);
        assert_eq!(id(&posts(sorted)[0]), id(&matching));
    }
    for (name, values) in [
        ("scalar_matches?", Value::from("constraint-invalid")),
        ("array_matches?", list!["cast-invalid"]),
        ("array_matches?", list!["constraint-invalid"]),
        ("nested_matches?", list![list!["cast-invalid"]]),
    ] {
        let args = map! { values: values };
        let filter = map! { (name): map! { ("input"): args.clone(), ("eq"): true } };
        for query in [
            query.clone().load(LoadStatement::from([(name, args.clone())])),
            query.clone().filter_input(filter),
            query.clone().sort_input([(name, args, SortOrder::Desc)]),
        ] {
            assert_eq!(ash::read(query, ()).unwrap_err().class(), ErrorClass::Invalid);
        }
    }
    let args = map! { values: list!["message-invalid"] };
    let query = query.load(LoadStatement::from([("array_matches?", args)]));
    assert_error(ash::read(query, ()), "labels were rejected");
}
