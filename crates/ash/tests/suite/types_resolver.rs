//! Tests for finding out the types of expressions.

use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::expr::function::{Evaluated, builtin};
use ash::expr::{Operator, OperatorExpr, Ref, RefField};
use ash::filter::{HydrateContext, hydrate_refs};
use ash::prelude::*;
use ash::query::Aggregate;
use ash::resource::{AggregateKind, Attribute, Relationship, ResourceDsl};
use ash::types::resolver::{
    Callable, TypeInfo, TypeTree, determine_type, determine_type_tree, determine_types,
    determine_types_with_operand_types, find_overload,
};
use ash::types::{StorageType, TypeResult};
use ash::value::Duration;
use std::sync::LazyLock;

struct Anything;
impl DataLayer for Anything {
    fn name(&self) -> Atom {
        atom!("TypesResolver.Anything")
    }
    fn can(&self, _resource: Resource, _feature: Feature<'_>) -> bool {
        true
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        unreachable!("nothing is read")
    }
}

/// An amount of money, which is stored as a map. Comparable with decimals.
struct Money;
impl Type for Money {
    fn name(&self) -> Atom {
        atom!("TypesResolver.Money")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Map(_) | Value::Nil => Ok(value),
            _ => Err("is invalid".into()),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Map(_))
    }
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        let (money, decimal, boolean) =
            (TypeRef::new(&Money), TypeRef::from("decimal"), TypeRef::from("boolean"));
        vec![
            (Operator::LessThan, [money.clone(), decimal.clone()], boolean.clone()),
            (Operator::LessThan, [decimal, money.clone()], boolean.clone()),
            (Operator::LessThan, [money.clone(), money.clone()], boolean),
            (Operator::Plus, [money.clone(), money.clone()], money),
        ]
    }
    fn evaluate_operator(
        &self,
        _op: Operator,
        _left: &Value,
        _right: &Value,
    ) -> Result<Evaluated, AshError> {
        Ok(Evaluated::Unknown)
    }
    fn operator_expression(&self, operator: &OperatorExpr) -> Option<Expr> {
        (operator.op == Operator::Plus).then(
            || expr!(fragment("add_money(?, ?)", ^operator.left.clone(), ^operator.right.clone())),
        )
    }
}

static AUTHOR: LazyLock<Resource> = LazyLock::new(|| {
    ResourceDsl::new("TypesResolver.Author")
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Attribute::uuid_primary_key("id"))
        .add(Attribute::new("name", "string"))
        .add(Attribute::new("age", "integer"))
        .add(Action::read("read").tap(|action| action.primary = true))
        .build()
        .unwrap()
});
static ADDRESS: LazyLock<Resource> = LazyLock::new(|| {
    ResourceDsl::new("TypesResolver.Address")
        .tap(|dsl| dsl.embedded = true)
        .add(Attribute::new("city", "string"))
        .build()
        .unwrap()
});
static POST: LazyLock<Resource> = LazyLock::new(|| {
    ash::config::update(|config| {
        if !config.known_types.contains(&TypeRef::new(&Money)) {
            config.known_types.push(TypeRef::new(&Money));
        }
    });
    ResourceDsl::new("TypesResolver.Post")
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Attribute::uuid_primary_key("id"))
        .add(Attribute { constraints: kw! { min: 0 }, ..Attribute::new("on_hand", "integer") })
        .add(Attribute::new("price", "decimal"))
        .add(Attribute::new("cost", TypeRef::new(&Money)))
        .add(Attribute::new("name", "string"))
        .add(Attribute::new("active", "boolean"))
        .add(Attribute::new("due_at", "utc_datetime"))
        .add(Attribute::new("grace", "duration"))
        .add(Attribute::new("tags", TypeRef::array("string")))
        .add(Attribute::new("address", TypeRef::from(*ADDRESS)))
        .add(Relationship::belongs_to("author", *AUTHOR))
        .add(Action::read("read").tap(|action| action.primary = true))
        .build()
        .unwrap()
});

fn hydrate(expr: Expr) -> Expr {
    hydrate_in(*POST, expr)
}
fn hydrate_in(resource: Resource, expr: Expr) -> Expr {
    hydrate_refs(&expr, &HydrateContext::new(resource)).unwrap()
}
fn type_of(expr: Expr) -> Option<TypeRef> {
    determine_type(&hydrate(expr)).map(|(type_, _)| type_)
}
fn known(name: &str) -> TypeInfo {
    (TypeRef::from(name), Keyword::new())
}
/// The names of the types of the operands, and of the result. `-` when there is none.
fn types(expr: Expr, result: Option<TypeInfo>) -> (Vec<String>, String) {
    types_in(*POST, expr, result)
}
fn types_in(resource: Resource, expr: Expr, result: Option<TypeInfo>) -> (Vec<String>, String) {
    let (callable, args) = match hydrate_in(resource, expr) {
        Expr::Op(op) => (Callable::Operator(op.op), vec![op.left.clone(), op.right.clone()]),
        Expr::Function(call) => (Callable::Function(call.func), call.args.clone()),
        other => panic!("not an operator or function: {other:?}"),
    };
    let (types, returns) = determine_types(callable, &args, result.as_ref());
    let name = |info: &Option<TypeInfo>| match info {
        Some((type_, _)) => type_.to_string().rsplit('.').next().unwrap_or_default().to_lowercase(),
        None => "-".to_owned(),
    };
    (types.iter().map(name).collect(), name(&returns))
}
fn expect(expr: Expr, result: Option<TypeInfo>, args: &[&str], returns: &str) {
    let text = format!("{expr:?}");
    let args = args.iter().map(ToString::to_string).collect();
    assert_eq!(types(expr, result), (args, returns.to_owned()), "{text}");
}

#[test]
fn fields() {
    assert_eq!(type_of(expr!(name)), Some("string".into()));
    assert_eq!(type_of(expr!(tags)), Some(TypeRef::array("string")));
    assert_eq!(type_of(expr!(author.name)), Some("string".into()));
    assert_eq!(type_of(expr!(address[:city])), Some("string".into()));
    assert_eq!(type_of(expr!(address[:street])), None);
    assert_eq!(type_of(expr!(tags[0])), Some("string".into()));
    let (type_, constraints) = determine_type(&hydrate(expr!(upsert_conflict(:on_hand)))).unwrap();
    assert_eq!(type_, TypeRef::from("integer"));
    assert_eq!(constraints.get_int("min"), Some(0));
}
#[test]
fn operators_and_functions() {
    for (expr, expected) in [
        (expr!(name <> " " <> name), "string"),
        (expr!(active == true), "boolean"),
        (expr!(on_hand + 1), "integer"),
        (expr!(on_hand + 1 + on_hand * 2 - 3), "integer"),
        (expr!(price / 2), "decimal"),
        (expr!(type(on_hand, :string)), "string"),
        (expr!(due_at - grace), "utc_datetime"),
        (expr!(string_length(name)), "integer"),
        (expr!(if is_nil(name) { "none" } else { name <> "!" }), "string"),
        (expr!(is_nil(name) or active), "boolean"),
        (expr!(count(author)), "integer"),
        (expr!(first(author, field: :name)), "string"),
        (expr!(exists(author, true)), "boolean"),
    ] {
        let text = format!("{expr:?}");
        assert_eq!(type_of(expr), Some(expected.into()), "{text}");
    }
    assert_eq!(type_of(expr!(list(author, field: :name))), Some(TypeRef::array("string")));
    assert_eq!(type_of(expr!(fragment("foo"))), None);
    assert_eq!(type_of(expr!(not active)), None);
    assert_eq!(type_of(expr!(1)), None);
}
#[test]
fn maps() {
    let (type_, constraints) =
        determine_type(&hydrate(expr!(%{z: name, a: on_hand, m: active}))).unwrap();
    assert_eq!(type_, TypeRef::from("map"));
    let fields = constraints.get_keyword("fields").unwrap();
    assert_eq!(fields.keys().collect::<Vec<_>>(), [atom!("a"), atom!("m"), atom!("z")]);
    let field = fields.get_keyword("a").unwrap();
    assert_eq!(field.get("type"), Some(&TypeRef::from("integer").into()));
}
#[test]
fn unresolved_aggregates() {
    let aggregate = |name: &str| determine_type(&Expr::call(name, vec![Expr::field("author")]));
    assert_eq!(aggregate("count"), Some(known("integer")));
    assert_eq!(aggregate("avg"), Some(known("float")));
    assert_eq!(aggregate("exists"), Some(known("boolean")));
    assert_eq!(aggregate("first"), None);
}
#[test]
fn resolved_aggregates() {
    let aggregate = |expr: Expr, change: fn(&mut Aggregate)| {
        let Expr::Ref(reference) = hydrate(expr) else { panic!("not an aggregate") };
        let RefField::Aggregate(aggregate) = &reference.field else { panic!("not an aggregate") };
        let mut aggregate = (**aggregate).clone();
        change(&mut aggregate);
        let field = RefField::Aggregate(aggregate.into());
        determine_type(&Expr::reference(Ref { field, ..(*reference).clone() })).map(|info| info.0)
    };
    for (expr, type_) in [
        (expr!(count(author)), "integer"),
        (expr!(avg(author, field: :age)), "float"),
        (expr!(max(author, field: :age)), "integer"),
        (expr!(first(author, field: :name)), "string"),
    ] {
        assert_eq!(aggregate(expr.clone(), |_| {}), Some(type_.into()));
        assert_eq!(aggregate(expr, |aggregate| aggregate.type_ = None), Some(type_.into()));
    }
    let exists = aggregate(expr!(count(author)), |aggregate| {
        aggregate.kind = AggregateKind::Exists;
        aggregate.type_ = None;
    });
    assert_eq!(exists, Some("boolean".into()));
}
#[test]
fn values_of_resources() {
    let address = ash::Record::build(*ADDRESS, map! { city: "NYC" });
    assert_eq!(type_of(expr!(^address)), Some(TypeRef::from(*ADDRESS)));
}
#[test]
fn operands() {
    expect(
        expr!(if fragment("1") { string_downcase(type("foo", :string)) } else { fragment("2") }),
        Some(known("string")),
        &["boolean", "string", "string"],
        "string",
    );
    expect(
        expr!(if fragment("1") { fragment("1") } else { fragment("2") }),
        Some(known("uuid")),
        &["boolean", "uuid", "uuid"],
        "uuid",
    );
    expect(expr!(fragment("1") + fragment("2")), None, &["-", "-"], "-");
    expect(
        expr!(if(fragment("a"), do: 1, else: 0) + if(fragment("b"), do: 10, else: 0)),
        None,
        &["integer", "integer"],
        "integer",
    );
    expect(
        expr!(type(fragment("1"), :decimal) == if(fragment("true"), do: 1, else: 0)),
        None,
        &["decimal", "decimal"],
        "boolean",
    );
    expect(
        expr!(if(fragment("true"), do: 1, else: 0)),
        Some(known("decimal")),
        &["boolean", "decimal", "decimal"],
        "decimal",
    );
    let day = Duration { day: 1, ..Default::default() };
    expect(expr!(fragment("now()") + ^day), None, &["duration", "duration"], "duration");
    expect(expr!(string_length(fragment("'foo'"))), None, &["string"], "integer");
    expect(expr!("a" in tags), None, &["string", "string}"], "boolean");
}
/// Without help, a duration would be taken for whatever it is added to.
#[test]
fn times_and_durations() {
    let types = [
        ("datetime", "datetime"),
        ("utc_datetime", "utcdatetime"),
        ("utc_datetime_usec", "utcdatetimeusec"),
        ("naive_datetime", "naivedatetime"),
        ("date", "date"),
        ("time", "time"),
        ("time_usec", "timeusec"),
    ];
    let dsl = ResourceDsl::new("TypesResolver.Times")
        .tap(|dsl| dsl.data_layer = Some(&Anything))
        .add(Attribute::uuid_primary_key("id"))
        .add(Attribute::new("half", "duration"))
        .add(Attribute::new("whole", "duration"))
        .add(Action::read("read").tap(|action| action.primary = true));
    let times = types.iter().fold(dsl, |dsl, (type_, _)| dsl.add(Attribute::new(*type_, *type_)));
    let times = times.build().unwrap();
    let expect = |expr: Expr, result: Option<TypeInfo>, args: [&str; 2], returns: &str| {
        let text = format!("{expr:?}");
        let args = args.map(str::to_owned).to_vec();
        assert_eq!(types_in(times, expr, result), (args, returns.to_owned()), "{text}");
    };
    let day = Duration { day: 1, ..Default::default() };
    for (field, type_) in types {
        let field = || Expr::field(field);
        expect(expr!(^field() + ^day), None, [type_, "duration"], type_);
        expect(expr!(^day + ^field()), None, ["duration", type_], type_);
        expect(expr!(^field() - ^day), None, [type_, "duration"], type_);
        expect(expr!(^field() - ^field()), None, [type_, type_], "integer");
    }
    expect(expr!(half + whole), None, ["duration", "duration"], "duration");
    // The result tells what a value is that is only known later
    let today = || expr!(date - lazy(|| chrono::Utc::now().date_naive()));
    expect(today(), Some(known("integer")), ["date", "date"], "integer");
    expect(today(), Some(known("date")), ["date", "duration"], "date");
}
#[test]
fn array_operands() {
    let intersects = builtin("intersects").unwrap();
    let args = [hydrate(expr!(tags)), Expr::from(["a"])];
    let (types, _) = determine_types(Callable::Function(intersects), &args, None);
    let strings = TypeRef::array("string");
    assert!(types.iter().all(|t| t.as_ref().is_some_and(|(type_, _)| *type_ == strings)));
}

#[test]
fn trees_agree_with_the_types_of_nodes() {
    let day = Duration { day: 1, ..Default::default() };
    for expr in [
        expr!(on_hand + 1 + on_hand * 2 - 3),
        expr!(price / 2 + on_hand),
        expr!(if price > 100 { price - 1 } else { price + on_hand }),
        expr!(due_at + grace > now()),
        expr!(name <> "-" <> string_downcase(name)),
        expr!(fragment("? + 1", on_hand) + on_hand),
        expr!("a" in tags),
        expr!((price || 0) + type(on_hand, :decimal)),
        expr!(if(fragment("true"), do: 1, else: 0) + if(fragment("true"), do: 10, else: 0)),
        expr!(fragment("1") + fragment("2")),
        expr!(fragment("now()") + ^day),
    ] {
        let expr = hydrate(expr);
        let tree = determine_type_tree(&expr);
        assert_eq!(tree.type_, determine_type(&expr), "{expr:?}");
        check_tree(&tree);
    }
}
fn check_tree(tree: &TypeTree) {
    assert_eq!(tree.type_, determine_type(&tree.expr));
    if let (Some(operands), Expr::Op(op)) = (&tree.operands, &tree.expr) {
        let args = [op.left.clone(), op.right.clone()];
        let types: Vec<_> = operands.iter().map(|operand| operand.type_.clone()).collect();
        let callable = Callable::Operator(op.op);
        assert_eq!(
            determine_types_with_operand_types(callable, &args, &types, None),
            determine_types(callable, &args, None)
        );
    }
    tree.operands.iter().flatten().for_each(check_tree);
}
#[test]
fn long_chains_do_not_take_long() {
    let chain = (0..300).fold(hydrate(expr!(on_hand)), |chain, n| {
        Expr::operator(Operator::Plus, chain, hydrate(expr!(on_hand + ^n)))
    });
    let start = std::time::Instant::now();
    assert_eq!(determine_type(&chain).map(|(type_, _)| type_), Some("integer".into()));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

mod overloads {
    use super::*;

    #[test]
    fn do_not_claim_operands_of_unknown_type() {
        expect(expr!(fragment("on_hand") < 0), None, &["integer", "integer"], "boolean");
        let (args, _) = types(expr!(fragment("on_hand") < price), None);
        assert!(!args.contains(&"money".to_owned()), "{args:?}");
    }
    #[test]
    fn apply_to_operands_of_the_type() {
        expect(expr!(cost < 0), None, &["money", "decimal"], "boolean");
        expect(expr!(cost < fragment("amount")), None, &["money", "money"], "boolean");
        let cost = hydrate(expr!(cost));
        let (_, returns) =
            determine_types(Callable::Operator(Operator::Plus), &[cost.clone(), cost], None);
        assert_eq!(returns.map(|(type_, _)| type_), Some(TypeRef::new(&Money)));
    }
    #[test]
    fn are_found() {
        let find = |expr: Expr| match hydrate(expr) {
            Expr::Op(op) => find_overload(&op).map(|type_| type_.name()),
            other => panic!("not an operator: {other:?}"),
        };
        assert_eq!(find(expr!(cost < price)), Some(atom!("TypesResolver.Money")));
        assert_eq!(find(expr!(price < on_hand)), None);
    }
    #[test]
    fn can_replace_the_operator() {
        assert_eq!(
            format!("{:?}", hydrate(expr!(cost + cost))),
            r#"fragment("add_money(?, ?)", cost, cost)"#
        );
    }
}
