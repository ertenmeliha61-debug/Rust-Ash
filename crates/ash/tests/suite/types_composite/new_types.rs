use super::*;
use ash::expr::Operator;
use ash::expr::function::Evaluated;
use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides, unwrap};
use ash::types::{Atomic, ConstraintKind, ConstraintSpec};
use ash::value::Duration;
use ash::{AshError, Expr, atom, expr, kw, list, map};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

fn new_type(name: &str, subtype: fn() -> TypeRef, constraints: fn() -> Keyword) -> TypeRef {
    TypeRef::from_dynamic(NewTypeDef::new(name, subtype, constraints).into_type())
}
fn cast(type_: &TypeRef, value: impl Into<Value>) -> TypeResult {
    let constraints = types::init(type_, kw! {}).unwrap();
    types::cast_input(type_, value.into(), &constraints)
}
fn ssn() -> TypeRef {
    let pattern = || kw! { match: r"^[0-8]\d{2}-\d{2}-\d{4}$" };
    new_type("types_composite.Ssn", || "string".into(), pattern)
}
fn custom_map() -> TypeRef {
    new_type(
        "types_composite.CustomMap",
        || "map".into(),
        || {
            kw! { fields: kw!{ foo: kw!{ type: "string" }, bar: kw!{ type: "integer" } } }
        },
    )
}

#[test]
fn casting_applies_the_constraints() {
    assert_eq!(cast(&ssn(), "123-45-6789"), Ok("123-45-6789".into()));
    assert_eq!(cast(&ssn(), ()), Ok(Value::Nil));
    let errors = details(cast(&ssn(), "hello world").unwrap_err());
    assert_eq!(errors[0].message, "must match the pattern %{regex}");
}

#[test]
fn casts_maps_and_arrays_of_them() {
    let input = map! { ("foo"): "baz", ("bar"): "42", ("other"): "ignored" };
    let expected = Value::from(map! { foo: "baz", bar: 42 });
    assert_eq!(cast(&custom_map(), input.clone()), Ok(expected.clone()));
    let array = TypeRef::array(custom_map());
    assert_eq!(cast(&array, list![input.clone()]), Ok(list![expected.clone()]));
    let nested = new_type(
        "types_composite.MapWithArray",
        || "map".into(),
        || {
            kw! { fields: kw!{ maps: kw!{ type: TypeRef::array(custom_map()) } } }
        },
    );
    let input = map! { ("maps"): list![input] };
    assert_eq!(cast(&nested, input), Ok(map! { maps: list![expected] }.into()));
}

#[test]
fn empty_strings_become_nil() {
    let count = new_type("types_composite.Count", || "integer".into(), || kw! {});
    let short = new_type(
        "types_composite.ShortCode",
        || "string".into(),
        || {
            kw! { "allow_empty?": true, min_length: 2 }
        },
    );
    for integer in [count, "integer".into()] {
        assert_eq!(cast(&TypeRef::array(integer), list!["", "1"]), Ok(list![(), 1]));
    }
    assert_eq!(cast(&short, ""), Ok(Value::Nil));
    let array = TypeRef::array(short);
    assert_eq!(cast(&array, list![""]), Ok(list![()]));
    let apply = |nil_items: bool| {
        let constraints = types::init(&array, kw! { "nil_items?": nil_items }).unwrap();
        types::apply_constraints(&array, list![()], &constraints)
    };
    assert!(apply(false).is_err());
    assert_eq!(apply(true), Ok(list![()]));
}

#[test]
fn constraints_of_the_user_are_combined_with_the_ones_of_the_type() {
    let error = types::init(&ssn(), kw! { nope: 1 }).unwrap_err();
    let expected = "Unknown options given to `types_composite.Ssn`: [:nope]";
    assert_eq!(error.message_text(), expected);
    let constraints = types::init(&ssn(), kw! { max_length: 5, match: "x" }).unwrap();
    assert_eq!(constraints.fetch("max_length"), 5.into());
    // The constraints of the type win.
    assert!(types::cast_input(&ssn(), "x".into(), &constraints).is_err());
    let (subtype, unwrapped) = unwrap(&ssn(), &constraints);
    assert_eq!(subtype, "string".into());
    assert_eq!(unwrapped, constraints);
    let array = TypeRef::array(ssn());
    assert_eq!(unwrap(&array, &kw! {}).0, TypeRef::array("string"));
}

#[test]
fn the_constraints_of_lazy_types_are_initialized_when_they_are_needed() {
    let bird = || {
        let text = || kw! { type: "string", "allow_nil?": false };
        let fields = kw! { name: text(), description: text() };
        kw! { instance_of: atom!("types_composite.NativeBird"), fields: fields }
    };
    let def = |name: &str| NewTypeDef::new(name, || "struct".into(), bird);
    let eager = TypeRef::from_dynamic(def("types_composite.NativeBird").into_type());
    let lazy = def("types_composite.LazyNativeBird").lazy_init(true).into_type();
    let lazy = TypeRef::from_dynamic(lazy);
    let constraints = types::init(&eager, kw! {}).unwrap();
    let fields = constraints.get_keyword("fields").unwrap();
    let name = fields.get_keyword("name").unwrap().get_keyword("constraints").unwrap();
    assert_eq!(name.fetch("trim?"), true.into());
    assert_eq!(unwrap(&eager, &constraints), ("struct".into(), constraints.clone()));
    assert!(types::init(&lazy, kw! {}).unwrap().is_empty());
    let sorted = |mut constraints: Keyword| {
        constraints.0.sort_by_key(|(name, _)| name.to_string());
        constraints
    };
    assert_eq!(sorted(unwrap(&lazy, &kw! {}).1), sorted(constraints));
}

#[test]
fn invalid_constraints_of_the_type_are_reported() {
    let unknown = new_type(
        "types_composite.UnknownConstraint",
        || "map".into(),
        || kw! { fields: kw!{ foo: kw!{ type: "string" } }, something: atom!("invalid") },
    );
    let error = types::init(&unknown, kw! {}).unwrap_err().message_text();
    assert!(error.contains("nknown options") && error.contains(":something"), "{error}");
    let valid = new_type(
        "types_composite.ValidFields",
        || "map".into(),
        || {
            let nested = kw! { instance_of: atom!("types_composite.ValidFields") };
            kw! { fields: kw!{
                bars: kw!{ type: "struct", constraints: nested },
                code: kw!{ type: "string", constraints: kw!{ match: "^[a-z]+$" } },
            } }
        },
    );
    types::init(&valid, kw! {}).unwrap();
    let invalid = new_type(
        "types_composite.InvalidFields",
        || "map".into(),
        || {
            kw! { fields: kw!{ bars: kw!{ type: "struct", instance_of: "x" } } }
        },
    );
    let error = types::init(&invalid, kw! {}).unwrap_err().message_text();
    assert!(error.contains("unknown options [:instance_of]"), "{error}");
}

/// Has constraints that the subtype does not have.
struct Bounds;
impl NewTypeOverrides for Bounds {
    fn constraints(&self, _: &NewTypeBase<'_>) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new("min", ConstraintKind::PosInteger, "Minimum duration in seconds"),
            ConstraintSpec::new("max", ConstraintKind::PosInteger, "Maximum duration in seconds"),
        ]
    }
    fn apply_constraints(
        &self,
        value: Value,
        constraints: &Keyword,
        _: &NewTypeBase<'_>,
    ) -> TypeResult {
        let Value::Duration(duration) = &value else { return Ok(value) };
        let seconds = i128::from(duration.hour * 3600 + duration.minute * 60 + duration.second);
        if constraints.get_int("min").is_some_and(|min| seconds < min) {
            return Err(TypeError::detail(
                "must be at least %{min} seconds",
                constraints.take(&["min"]),
            ));
        }
        if constraints.get_int("max").is_some_and(|max| seconds > max) {
            return Err(TypeError::detail(
                "must be at most %{max} seconds",
                constraints.take(&["max"]),
            ));
        }
        Ok(value)
    }
}
static BOUNDED: LazyLock<TypeRef> = LazyLock::new(|| {
    let def = NewTypeDef::new("types_composite.Bounded", || "duration".into(), || kw! {});
    TypeRef::from_dynamic(def.into_type_with(Bounds))
});

#[test]
fn custom_constraints() {
    let constraints = types::init(&BOUNDED, kw! { min: 60, max: 3600 }).unwrap();
    let cast = |duration: Duration| types::cast_input(&BOUNDED, duration.into(), &constraints);
    let minutes = |minute| Duration { minute, ..Default::default() };
    assert_eq!(cast(minutes(10)), Ok(minutes(10).into()));
    let short = [detail("must be at least %{min} seconds", kw! { min: 60 })];
    assert_eq!(details(cast(minutes(0)).unwrap_err()), short);
    let long = [detail("must be at most %{max} seconds", kw! { max: 3600 })];
    assert_eq!(details(cast(minutes(120)).unwrap_err()), long);

    let array = TypeRef::array(BOUNDED.clone());
    let items = types::init(&array, kw! { items: kw!{ min: 60, max: 3600 } }).unwrap();
    let cast_all = |values: Value| types::cast(&array, values, &items);
    let valid = list![minutes(10), minutes(30)];
    assert_eq!(cast_all(valid.clone()), Ok(valid));
    for (invalid, message) in [(0, "must be at least"), (120, "must be at most")] {
        let errors = details(cast_all(list![minutes(10), minutes(invalid)]).unwrap_err());
        assert!(errors[0].message.contains(message), "{errors:?}");
    }
    let items = kw! { items: constraints.clone() };
    let values = list![minutes(10), minutes(0)];
    let errors = details(types::apply_constraints(&array, values, &items).unwrap_err());
    let expected = detail("must be at least %{min} seconds", kw! { min: 60, index: 1 });
    assert_eq!(errors, [expected]);

    let names = |type_: &TypeRef| -> Vec<Atom> {
        type_.module().unwrap().constraints().into_iter().map(|spec| spec.name).collect()
    };
    assert_eq!(names(&BOUNDED), [atom!("min"), atom!("max")]);
    assert!(!names(&"duration".into()).iter().any(|name| *name == "min" || *name == "max"));
    let error = types::init(&BOUNDED, kw! { unit: atom!("millisecond") }).unwrap_err();
    assert!(error.message_text().contains("Unknown options"));
    assert!(error.message_text().contains("unit"));

    // The subtype does not know about the constraints.
    assert!(unwrap(&BOUNDED, &constraints).1.is_empty());
    let atomic = types::cast_atomic(&BOUNDED, Expr::field("other"), &constraints).unwrap();
    let reason =
        "Type `types_composite.Bounded` does not support atomic updates with custom constraints";
    assert_eq!(atomic, Atomic::NotAtomic(reason.into()));
}

/// Keeps the constraints of the subtype, and adds one.
struct AllowedDomains;
impl NewTypeOverrides for AllowedDomains {
    fn constraints(&self, base: &NewTypeBase<'_>) -> Vec<ConstraintSpec> {
        let mut constraints = base.constraints();
        let strings = ConstraintKind::ListOf(Box::new(ConstraintKind::String));
        constraints.push(ConstraintSpec::new("allowed_domains", strings, "Accepted domains"));
        constraints
    }
    fn apply_constraints(
        &self,
        value: Value,
        constraints: &Keyword,
        _: &NewTypeBase<'_>,
    ) -> TypeResult {
        let allowed = constraints.get_list("allowed_domains").unwrap_or_default();
        let domain = value.as_str().and_then(|text| text.rsplit('@').next()).unwrap_or_default();
        if allowed.is_empty() || allowed.contains(&domain.into()) {
            Ok(value)
        } else {
            Err("must be an address at an allowed domain".into())
        }
    }
}

#[test]
fn constraints_of_the_subtype_are_still_checked() {
    let def = NewTypeDef::new(
        "types_composite.Email",
        || "string".into(),
        || kw! { match: r"^\S+@\S+$" },
    );
    let email = TypeRef::from_dynamic(def.into_type_with(AllowedDomains));
    let names: Vec<Atom> =
        email.module().unwrap().constraints().into_iter().map(|spec| spec.name).collect();
    for name in ["allowed_domains", "max_length", "match"] {
        assert!(names.contains(&name.into()), "{names:?}");
    }
    let given = kw! { allowed_domains: list!["company.com", "corp.co"] };
    let constraints = types::init(&email, given).unwrap();
    let cast = |value: &str| types::cast_input(&email, value.into(), &constraints);
    assert_eq!(cast("user@company.com"), Ok("user@company.com".into()));
    let not_allowed = "must be an address at an allowed domain";
    let no_match = "must match the pattern %{regex}";
    let message = |result: TypeResult| details(result.unwrap_err())[0].message.clone();
    assert_eq!(message(cast("user@gmail.com")), not_allowed);
    assert_eq!(message(cast("not-an-email")), no_match);
    let array = TypeRef::array(&email);
    let items = kw! { items: constraints.clone() };
    for check in [types::apply_constraints, types::cast] {
        let check = |values: Value| check(&array, values, &items);
        let valid = list!["user@company.com", "admin@corp.co"];
        assert_eq!(check(valid.clone()), Ok(valid));
        assert_eq!(message(check(list!["user@company.com", "user@gmail.com"])), not_allowed);
        assert_eq!(message(check(list!["not-an-email"])), no_match);
        assert_eq!(message(check(list!["has space@company.com"])), no_match);
    }
}

/// Marks values, to see which callbacks run.
struct Tagged;
impl NewTypeOverrides for Tagged {
    fn cast_input(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        Ok(format!("cast:{}", base.cast_input(value, c)?).into())
    }
    fn cast_stored(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        Ok(format!("stored:{}", base.cast_stored(value, c)?).into())
    }
    fn cast_from_embedded(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        Ok(format!("from_embedded:{}", base.cast_from_embedded(value, c)?).into())
    }
    fn dump_to_native(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        Ok(format!("dumped:{}", base.dump_to_native(value, c)?).into())
    }
    fn dump_to_embedded(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        Ok(format!("embedded:{}", base.dump_to_embedded(value, c)?).into())
    }
    fn handles_change(&self, _: &NewTypeBase<'_>) -> bool {
        true
    }
    fn handle_change(&self, _: &Value, new: Value, _: &Keyword, _: &NewTypeBase<'_>) -> TypeResult {
        Ok(new.to_string().to_uppercase().into())
    }
}

#[test]
fn arrays_use_the_overrides() {
    let def = NewTypeDef::new("types_composite.Tagged", || "string".into(), || kw! {});
    let tagged = TypeRef::from_dynamic(def.into_type_with(Tagged));
    let array = TypeRef::array(&tagged);
    let constraints = types::init(&array, kw! {}).unwrap();
    type Convert = fn(&TypeRef, Value, &Keyword) -> TypeResult;
    let cases: [(Convert, &str); 5] = [
        (types::cast_input, "cast"),
        (types::cast_stored, "stored"),
        (types::cast_from_embedded, "from_embedded"),
        (types::dump_to_native, "dumped"),
        (types::dump_to_embedded, "embedded"),
    ];
    for (convert, prefix) in cases {
        let expected = list![format!("{prefix}:hello"), format!("{prefix}:world")];
        assert_eq!(convert(&array, list!["hello", "world"], &constraints), Ok(expected));
        assert_eq!(convert(&array, Value::Nil, &constraints), Ok(Value::Nil));
    }
    assert!(tagged.module().unwrap().handles_change());
    let changed = types::handle_change(&tagged, &Value::Nil, "loud".into(), &kw! {});
    assert_eq!(changed, Ok("LOUD".into()));
}

#[test]
fn change_hooks_come_from_the_subtype() {
    let stamp = new_type("types_composite.Stamp", || "utc_datetime_usec".into(), || kw! {});
    let choice = new_type(
        "types_composite.Choice",
        || "union".into(),
        || {
            kw! { types: kw!{ int: kw!{ type: "integer" } } }
        },
    );
    assert!(!stamp.module().unwrap().handles_change());
    assert!(choice.module().unwrap().handles_change());
    let constraints = types::init(&stamp, kw! {}).unwrap();
    let value = Expr::value("2026-01-01T00:00:00.000001Z");
    let atomic = types::cast_atomic(&stamp, value, &constraints).unwrap();
    assert!(matches!(atomic, Atomic::Atomic(Expr::Value(Value::DateTime(_)))));
}

static NODE: LazyLock<TypeRef> = LazyLock::new(|| {
    let def = NewTypeDef::new("types_composite.Node", || "map".into(), node_fields);
    TypeRef::from_dynamic(def.into_type())
});
fn node_fields() -> Keyword {
    kw! { fields: kw!{
        name: kw!{ type: "string", "allow_nil?": false },
        children: kw!{ type: TypeRef::array(NODE.clone()), "init?": false },
    } }
}

#[test]
fn recursive_types_have_to_skip_initialization() {
    let tree = map! { name: "root", children: list![map! { name: "leaf", children: list![] }] };
    assert_eq!(cast(&NODE, tree.clone()), Ok(tree.clone().into()));
    let nodes = TypeRef::array(NODE.clone());
    let cast = types::cast_input(&nodes, list![tree.clone()], &kw! {});
    assert_eq!(cast, Ok(list![tree]));
    let constraints = types::init(&NODE, kw! {}).unwrap();
    let children = constraints.get_keyword("fields").unwrap().get_keyword("children").unwrap();
    assert_eq!(children.fetch("type"), nodes.into());

    static UNMARKED: LazyLock<TypeRef> = LazyLock::new(|| {
        let constraints =
            || kw! { fields: kw!{ child: kw!{ type: TypeRef::array(UNMARKED.clone()) } } };
        let def = NewTypeDef::new("types_composite.Unmarked", || "map".into(), constraints);
        TypeRef::from_dynamic(def.into_type())
    });
    let error = types::init(&UNMARKED, kw! {}).unwrap_err().message_text();
    assert!(error.contains("Recursive type cycle detected"), "{error}");
    assert!(error.contains("init?: false"), "{error}");
}

static LAZY: LazyLock<TypeRef> = LazyLock::new(|| {
    let constraints = || {
        kw! { fields: kw!{
            name: kw!{ type: "string", "allow_nil?": false },
            children: kw!{ type: TypeRef::array(LAZY.clone()) },
        } }
    };
    let def = NewTypeDef::new("types_composite.Lazy", || "map".into(), constraints).lazy_init(true);
    TypeRef::from_dynamic(def.into_type())
});

/// Definitions that mention them must not go around in circles, either.
#[test]
fn recursive_types_can_be_arguments() {
    use ash::resource::{Action, Argument, Attribute, ResourceDsl};
    let nodes = |name: &str, type_: &TypeRef| Argument {
        default: Some(list![].into()),
        ..Argument::new(name, TypeRef::array(type_))
    };
    let save = Action::update("save").tap(|action| {
        action.require_atomic = false;
        action.arguments = vec![nodes("nodes", &NODE), nodes("lazy", &LAZY)];
    });
    let resource = ResourceDsl::new("types_composite.Forest")
        .tap(|dsl| {
            dsl.domain = Some((*attributes::DOMAIN).into());
            dsl.data_layer = Some(&ash::data_layer::ets::Ets);
        })
        .add(Attribute::uuid_primary_key("id"))
        .add(save)
        .build()
        .unwrap();
    resource.verify().unwrap();
    let record = ash::Record::build(resource, map! { id: ash::uuid::generate() });
    let tree = || list![map! { name: "root", children: list![map! { name: "leaf" }] }];
    let input = map! { nodes: tree() };
    let changeset = ash::Changeset::for_update(&record, "save", input, ());
    assert!(changeset.valid, "{:?}", changeset.errors);
    assert_eq!(changeset.get_argument("nodes"), tree());
    assert_eq!(changeset.get_argument("lazy"), list![]);
    let input = map! { lazy: tree() };
    let changeset = ash::Changeset::for_update(&record, "save", input, ());
    assert_eq!(changeset.get_argument("lazy"), tree());
}

#[test]
fn unknown_types_of_fields_are_reported() {
    let typo = new_type(
        "types_composite.Typo",
        || "map".into(),
        || {
            kw! { fields: kw!{ whoops: kw!{ type: atom!("NoSuchModule") } } }
        },
    );
    let error = types::init(&typo, kw! {}).unwrap_err().message_text();
    assert!(error.contains("NoSuchModule"), "{error}");
}

#[test]
fn lazily_initialized_types_can_be_recursive() {
    let constraints = types::init(&LAZY, kw! {}).unwrap();
    assert!(constraints.is_empty());
    let input = map! { ("name"): "root", ("children"): list![map! { ("name"): "leaf", ("x"): 1 }] };
    let expected = map! { name: "root", children: list![map! { name: "leaf" }] };
    assert_eq!(types::cast_input(&LAZY, input.into(), &constraints), Ok(expected.into()));
    let input = map! { name: "root", children: list![map! {}] };
    let errors = details(types::cast_input(&LAZY, input.into(), &constraints).unwrap_err());
    assert_eq!(errors[0].message, "field must be present");
    assert_eq!(errors[0].vars.fetch("path"), list![atom!("children"), 0]);
    assert!(unwrap(&LAZY, &constraints).1.has_key("fields"));
    for value in types::generator(&LAZY, &constraints).unwrap().sample_seeded(1, 10) {
        types::cast_input(&LAZY, value, &constraints).unwrap();
    }
}

/// Counts how often values are checked.
struct Counting(&'static AtomicUsize);
impl NewTypeOverrides for Counting {
    fn apply_constraints(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        self.0.fetch_add(1, Ordering::Relaxed);
        base.apply_constraints(value, constraints)
    }
}

/// Checking the values inside again for every level would take exponential time.
#[test]
fn nested_values_are_checked_once() {
    static CHECKS: AtomicUsize = AtomicUsize::new(0);
    static COUNTED: LazyLock<TypeRef> = LazyLock::new(|| {
        let constraints = || {
            kw! { fields: kw!{
                name: kw!{ type: "string", "allow_nil?": false },
                child: kw!{ type: COUNTED.clone() },
                children: kw!{ type: TypeRef::array(COUNTED.clone()) },
            } }
        };
        let def = NewTypeDef::new("types_composite.Counted", || "map".into(), constraints);
        TypeRef::from_dynamic(def.lazy_init(true).into_type_with(Counting(&CHECKS)))
    });
    let mut value = Value::from(map! { name: "leaf" });
    for _ in 0..40 {
        value = map! { name: "node", child: value }.into();
        value = map! { name: "node", children: list![value] }.into();
    }
    let cast = types::cast(&COUNTED, value.clone(), &kw! {});
    assert_eq!(cast, Ok(value.clone()));
    assert_eq!(CHECKS.swap(0, Ordering::Relaxed), 81);
    assert_eq!(types::cast_input(&COUNTED, value.clone(), &kw! {}), Ok(value.clone()));
    assert_eq!(CHECKS.swap(0, Ordering::Relaxed), 81);
    assert_eq!(types::apply_constraints(&COUNTED, value.clone(), &kw! {}), Ok(value));
    assert_eq!(CHECKS.swap(0, Ordering::Relaxed), 81);
}

/// Casts without the constraints, so they have to be applied afterwards.
struct Unchecked;
impl NewTypeOverrides for Unchecked {
    fn cast_input(&self, value: Value, _: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        types::cast_input(base.subtype(), value, &kw! {})
    }
}
/// Changes what was checked.
struct Extending;
impl NewTypeOverrides for Extending {
    fn cast_input(&self, value: Value, c: &Keyword, base: &NewTypeBase<'_>) -> TypeResult {
        let mut items = base.cast_input(value, c)?.wrap_list();
        items.push("  added  ".into());
        Ok(items.into())
    }
}

#[test]
fn values_that_were_not_checked_are_checked() {
    let short = NewTypeDef::new(
        "types_composite.Unchecked",
        || "string".into(),
        || {
            kw! { max_length: 3 }
        },
    );
    let short = TypeRef::from_dynamic(short.into_type_with(Unchecked));
    let constraints = types::init(&short, kw! {}).unwrap();
    assert!(types::cast_input(&short, "too long".into(), &constraints).is_ok());
    assert!(types::cast(&short, "too long".into(), &constraints).is_err());
    let field = kw! { fields: kw!{ code: kw!{ type: short } } };
    let constraints = types::init(&"map".into(), field).unwrap();
    assert!(types::cast(&"map".into(), map! { code: "too long" }.into(), &constraints).is_err());

    let list = || TypeRef::array("string");
    let extending = NewTypeDef::new("types_composite.Extending", list, || kw! {});
    let extending = TypeRef::from_dynamic(extending.into_type_with(Extending));
    let constraints = types::init(&extending, kw! {}).unwrap();
    let cast = types::cast(&extending, list!["a"], &constraints);
    assert_eq!(cast, Ok(list!["a", "added"]));
}

/// Tuples with a text, which are ordered by its length.
struct ByLength;
static LENGTHY: LazyLock<TypeRef> = LazyLock::new(|| {
    let def = NewTypeDef::new(
        "types_composite.Lengthy",
        || "tuple".into(),
        || kw! { fields: kw! { text: kw! { type: "string" } } },
    );
    TypeRef::from_dynamic(def.into_type_with(ByLength))
});
impl NewTypeOverrides for ByLength {
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        vec![(Operator::LessThan, [LENGTHY.clone(), LENGTHY.clone()], "boolean".into())]
    }
    fn evaluate_operator(
        &self,
        _: Operator,
        left: &Value,
        right: &Value,
    ) -> Result<Evaluated, AshError> {
        let length = |value: &Value| value.as_tuple()?.first()?.as_str().map(str::len);
        Ok((length(left) < length(right)).into())
    }
}
#[test]
fn overloaded_operators() {
    ash::config::update(|config| config.known_types.push(LENGTHY.clone()));
    let less = |left: &str, right: &str| {
        let (left, right) = (Value::tuple([left]), Value::tuple([right]));
        ash::expr::eval(&expr!(^left < ^right), &Default::default()).unwrap()
    };
    assert_eq!(less("b", "aa"), Evaluated::Known(true.into()));
    assert_eq!(less("aa", "b"), Evaluated::Known(false.into()));
}
