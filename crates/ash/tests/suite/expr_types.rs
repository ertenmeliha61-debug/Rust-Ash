//! Tests for the types that functions and operators take their arguments as.

use ash::data_layer::ets::Ets;
use ash::expr::function::{ArgType, Evaluated, build, builtin, try_cast_arguments};
use ash::expr::{CustomExpression, Function, FunctionExpr, Operator};
use ash::filter::{HydrateContext, hydrate_refs};
use ash::prelude::*;
use ash::types::AsType;
use ash::types::resolver::{
    Callable, TypeInfo, TypeTree, determine_type, determine_type_tree, determine_types,
    determine_types_with_operand_types,
};
use ash::value::{CiString, Duration, Range};
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};

new_type! { Level, subtype_of: :integer }

resource! {
    Booking, data_layer: Ets, name: "ExprTypes.Booking", validate_domain_inclusion?: false;
    attributes {
        uuid_primary_key :id
        attribute :text, :string
        attribute :ci_text, :ci_string
        attribute :integers, :range, constraints: [inner_type: :integer]
        attribute :dates, :range, constraints: [inner_type: :date]
        attribute :naives, :range, constraints: [inner_type: :naive_datetime]
        attribute :datetimes, :range, constraints: [inner_type: :datetime]
        attribute :precise, :range, constraints: [
            inner_type: :datetime, inner_constraints: [precision: :microsecond]
        ]
        attribute :usecs, :range, constraints: [inner_type: :utc_datetime_usec]
        attribute :levels, :range, constraints: [inner_type: Level]
        attribute :date, :date
        attribute :comment_ids, {:array, :uuid}
        attribute :price, :decimal
        attribute :on_hand, :integer, constraints: [min: 0]
        attribute :due_at, :utc_datetime
        attribute :grace, :duration
        attribute :tags, {:array, :string}
    }
}

fn hydrate(expr: Expr) -> Expr {
    hydrate_refs(&expr, &HydrateContext::new(Booking::resource())).unwrap()
}
/// The types of the operands of the outermost call, and of its result.
fn types(expr: Expr) -> (Vec<Option<TypeInfo>>, Option<TypeInfo>) {
    let (callable, args) = match hydrate(expr) {
        Expr::Op(op) => (Callable::Operator(op.op), vec![op.left.clone(), op.right.clone()]),
        Expr::Function(call) => (Callable::Function(call.func), call.args.clone()),
        other => panic!("not an operator or function: {other:?}"),
    };
    determine_types(callable, &args, None)
}
fn types_of_call(name: &str, args: Vec<Expr>) -> (Vec<Option<TypeInfo>>, Option<TypeInfo>) {
    determine_types(Callable::Function(builtin(name).unwrap()), &args, None)
}
fn info(name: &str) -> Option<TypeInfo> {
    Some((TypeRef::from(name), Keyword::new()))
}
/// What the bounds of a range attribute are.
fn inner(attribute: &str) -> TypeInfo {
    let attribute = Booking::resource().attribute(Atom::new(attribute)).unwrap();
    ash::types::type_parameter(&attribute.type_, &attribute.constraints).unwrap()
}
fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}
fn naive(text: &str) -> NaiveDateTime {
    text.parse().unwrap()
}
fn utc(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}

/// Range attributes, and a value within them.
fn points() -> Vec<(&'static str, Expr)> {
    vec![
        ("integers", 5.into()),
        ("dates", date("2026-03-01").into()),
        ("naives", naive("2026-03-01T00:00:00").into()),
        ("datetimes", utc("2026-03-01T00:00:00Z").into()),
        ("precise", utc("2026-03-01T00:00:00.123456Z").into()),
        ("usecs", utc("2026-03-01T00:00:00.123456Z").into()),
        ("levels", 42.into()),
    ]
}

mod ranges {
    use super::*;

    #[test]
    fn a_point_in_a_range_has_the_type_of_its_bounds() {
        for (attribute, point) in points() {
            let range = hydrate(Expr::field(attribute));
            let (args, returns) = types_of_call("range_contains", vec![range, point]);
            assert!(args[0].as_ref().unwrap().0.is("range"), "{attribute}");
            assert_eq!(args[1], Some(inner(attribute)), "{attribute}");
            assert_eq!(returns, info("boolean"), "{attribute}");
        }
        let (args, returns) = types(expr!(range_contains(usecs, now())));
        assert_eq!((&args[1], returns), (&Some(inner("usecs")), info("boolean")));
        let (args, _) = types(expr!(range_contains(integers, ^Range::new(2, 3))));
        assert!(args.iter().all(|arg| arg.as_ref().unwrap().0.is("range")), "{args:?}");
    }

    // ash-project/ash#2884
    #[test]
    fn values_compared_with_a_bound_have_its_type() {
        assert_eq!(inner("integers"), (TypeRef::from("integer"), Keyword::new()));
        assert_eq!(inner("precise").1.get("precision"), Some(&atom!("microsecond").into()));
        assert_eq!(inner("levels").0, Level::type_ref());
        for (attribute, point) in points() {
            let range = hydrate(Expr::field(attribute));
            let expected = Some(inner(attribute));
            for bound in ["range_lower", "range_upper"] {
                let bound = Expr::function(builtin(bound).unwrap(), vec![range.clone()]);
                assert_eq!(determine_type(&bound), expected);
                for op in [
                    Operator::Eq,
                    Operator::LessThan,
                    Operator::LessThanOrEqual,
                    Operator::GreaterThan,
                    Operator::GreaterThanOrEqual,
                ] {
                    for operands in [[bound.clone(), point.clone()], [point.clone(), bound.clone()]]
                    {
                        let both = vec![expected.clone(); 2];
                        let found = determine_types(Callable::Operator(op), &operands, None);
                        assert_eq!(found, (both, info("boolean")), "{attribute} {op:?}");
                        let [left, right] = operands;
                        let comparison = Expr::operator(op, left, right);
                        assert_eq!(determine_type(&comparison), info("boolean"));
                        assert_eq!(determine_type_tree(&comparison).type_, info("boolean"));
                    }
                }
            }
        }
        let lower = hydrate(expr!(range_lower(dates)));
        let (args, returns) =
            determine_types(Callable::Operator(Operator::Eq), &[lower.clone(), ().into()], None);
        assert_eq!((args, returns), (vec![info("date"); 2], info("boolean")));
        // Even if that can never be true, it is a comparison
        let invalid = Expr::operator(Operator::Eq, lower, "not a date");
        assert_eq!(determine_type(&invalid), info("boolean"));
        let mixed = expr!(range_lower(integers) == range_upper(dates));
        assert_eq!(determine_type(&hydrate(mixed.clone())), info("boolean"));
        assert_eq!(determine_type_tree(&hydrate(mixed)).type_, info("boolean"));
    }

    #[test]
    fn bounds_of_something_unknown_have_no_type() {
        for name in ["range_lower", "range_upper"] {
            let of = |arg: Expr| Expr::function(builtin(name).unwrap(), vec![arg]);
            assert_eq!(determine_type(&of(atom!("not_a_range").into())), None);
            assert_eq!(determine_type(&of(hydrate(expr!(text)))), None);
        }
    }
}

mod functions {
    use super::*;

    #[test]
    fn dates() {
        let day = Duration::of(1, "day").unwrap();
        let (integer, unit) = (info("integer"), info("duration_name"));
        for (name, args, expected, returns) in [
            ("ago", expr!([1, :day]), vec![&integer, &unit], "utc_datetime_usec"),
            ("ago", expr!([^day]), vec![&info("duration")], "utc_datetime_usec"),
            ("from_now", expr!([1, :day]), vec![&integer, &unit], "utc_datetime"),
            ("from_now", expr!([^day]), vec![&info("duration")], "utc_datetime"),
            (
                "date_add",
                expr!([~D[2026-01-01], 1, :day]),
                vec![&info("date"), &integer, &unit],
                "date",
            ),
            (
                "date_add",
                expr!([~D[2026-01-01], ^day]),
                vec![&info("date"), &info("duration")],
                "date",
            ),
        ] {
            let Some(Value::List(args)) = args.to_value() else { panic!() };
            let args = args.iter().map(Expr::from).collect();
            let expected = expected.into_iter().cloned().collect();
            assert_eq!(types_of_call(name, args), (expected, info(returns)), "{name}");
        }
    }

    #[test]
    fn strings() {
        for left in ["text", "ci_text"] {
            for right in ["text", "ci_text"] {
                let args: Vec<Expr> = vec![hydrate(expr!(^ref(left))), hydrate(expr!(^ref(right)))];
                let types: Vec<Option<TypeInfo>> = args.iter().map(determine_type).collect();
                assert_eq!(types_of_call("contains", args), (types, info("boolean")));
            }
        }
        for args in
            [["foo-bar".into(), "foo".into()], ["FOO", "oo"].map(|s| CiString::new(s).into())]
        {
            assert_eq!(types_of_call("string_position", args.to_vec()).1, info("integer"));
        }
        let position =
            Expr::function(builtin("string_position").unwrap(), vec!["a-b".into(), "a".into()]);
        let greater = Callable::Operator(Operator::GreaterThan);
        let (args, _) = determine_types(greater, &[position, 9.into()], None);
        assert_eq!(args, vec![info("integer"); 2]);
    }

    #[test]
    fn lists() {
        let args = vec![hydrate(expr!(comment_ids)), Expr::from(["some-uuid-string"])];
        let (types, _) = types_of_call("intersects", args);
        assert_eq!(types[0].as_ref().unwrap().0, TypeRef::array("uuid"));
        assert_eq!(types[0].as_ref().unwrap().0, types[1].as_ref().unwrap().0);
    }

    #[test]
    fn branches_that_fail_have_no_type() {
        let error = expr!(error(InvalidAttribute, %{
            message: "must not equal %{value}",
            value: type("george", :string, trim?: true, allow_empty?: false),
            vars: %{value: "not allowed", field: :title},
            field: :title
        }));
        for (other, known) in [
            (expr!(string_downcase(type("foo", :string))), "string"),
            (expr!(id), "uuid"),
            (expr!(fragment("foo")), "uuid"),
        ] {
            let condition = expr!(
                type(fragment("\"george\""), :string, trim?: true, allow_empty?: false)
                    == "not allowed"
            );
            for (yes, no) in [(&other, &error), (&error, &other)] {
                let Expr::Function(call) =
                    hydrate(expr!(if(^(condition.clone()), do: ^yes, else: ^no)))
                else {
                    panic!()
                };
                let found = determine_types(
                    Callable::Function(call.func),
                    &call.args,
                    info(known).as_ref(),
                );
                let expected = vec![info("boolean"), info(known), info(known)];
                assert_eq!(found, (expected, info(known)), "{call:?}");
            }
        }
    }
}

/// Expressions whose type is not known, such as fragments, and literals.
mod unknown {
    use super::*;

    fn both(name: &str) -> Vec<Option<TypeInfo>> {
        vec![info(name); 2]
    }

    #[test]
    fn signatures_that_nothing_supports_are_not_used() {
        assert_eq!(types(expr!(fragment("1") + fragment("2"))), (vec![None, None], None));
        let day = Duration::of(1, "day").unwrap();
        let sum = types(expr!(fragment("now()") + ^day));
        assert_eq!(sum, (both("duration"), info("duration")));
        // There is only one.
        let length = types(expr!(string_length(fragment("'foo'"))));
        assert_eq!(length, (vec![info("string")], info("integer")));
    }

    #[test]
    fn literals_have_a_type_when_nothing_else_does() {
        let choice = || expr!(if(fragment("true"), do: 1, else: 0));
        assert_eq!(types(expr!(^choice() + ^choice())), (both("integer"), info("integer")));
        let (args, returns) = types(choice());
        assert_eq!((&args[1..], returns), (&both("integer")[..], info("integer")));

        let comparison = types(expr!(type(fragment("1"), :decimal) == ^choice()));
        assert_eq!(comparison, (both("decimal"), info("boolean")));
        let Expr::Function(call) = hydrate(choice()) else { panic!() };
        let decimal = info("decimal");
        let callable = Callable::Function(call.func);
        let (args, returns) = determine_types(callable, &call.args, decimal.as_ref());
        assert_eq!((&args[1..], returns), (&both("decimal")[..], decimal));
    }

    #[test]
    fn upsert_conflicts_have_the_type_of_the_attribute() {
        let (type_, constraints) =
            determine_type(&hydrate(expr!(upsert_conflict(:on_hand)))).unwrap();
        assert_eq!(type_, TypeRef::from("integer"));
        assert_eq!(constraints.get("min"), Some(&0.into()));
    }
}

/// Casting to the first signature that fits (`Ash.Query.Signatures`).
mod signatures {
    use super::*;
    use ash::signatures;

    const INSTANT: &str = "2026-06-15T20:00:00.123456Z";

    struct Stamp;
    impl Function for Stamp {
        signatures! {
            ["utc_datetime"] => "utc_datetime",
            ["utc_datetime_usec"] => "utc_datetime_usec",
        }
        fn name(&self) -> Atom {
            atom!("expr_types_stamp")
        }
    }

    fn cast(type_: ArgType, value: impl Into<Expr>, exact: bool) -> Option<Expr> {
        let initialized = ash::expr::function::Overloads::new(vec![vec![type_]]);
        let args = [value.into()];
        try_cast_arguments(&initialized.initialized()[0], &args, exact)
            .map(|mut args| args.remove(0))
    }

    #[test]
    fn constraints_of_types_apply() {
        let instant = utc(INSTANT);
        let seconds = utc("2026-06-15T20:00:00Z");
        let time: NaiveTime = "20:00:00.123456".parse().unwrap();
        let declared = |constraints: Keyword| ArgType::from(("datetime", constraints));
        let cast = |type_: ArgType, value: Expr| super::signatures::cast(type_, value, false);
        assert_eq!(cast("utc_datetime_usec".into(), instant.into()), Some(instant.into()));
        assert_eq!(cast("time_usec".into(), time.into()), Some(time.into()));
        assert_eq!(cast("[utc_datetime_usec]".into(), [instant].into()), Some([instant].into()));
        assert_eq!(cast("utc_datetime_usec".into(), seconds.into()), Some(seconds.into()));
        assert_eq!(cast("datetime".into(), instant.into()), Some(seconds.into()));
        let precise = kw! { cast_dates_as: atom!("start_of_day"), precision: atom!("microsecond") };
        assert_eq!(cast(declared(precise), instant.into()), Some(instant.into()));
        let precise = kw! { precision: atom!("microsecond"), cast_dates_as: atom!("start_of_day") };
        assert_eq!(cast(declared(precise), instant.into()), Some(instant.into()));
        // Constraints that the type rejects do not get in the way
        let invalid = kw! { precision: atom!("bogus") };
        assert_eq!(cast(declared(invalid), instant.into()), Some(seconds.into()));
        for type_ in [ArgType::Any, ArgType::Same, ArgType::ArrayOfAny] {
            assert_eq!(cast(type_, instant.into()), Some(instant.into()));
        }
    }
    #[test]
    fn exact_matches_are_preferred() {
        let usec = || ArgType::from("utc_datetime_usec");
        assert_eq!(cast(usec(), utc(INSTANT), true), Some(utc(INSTANT).into()));
        assert_eq!(cast("utc_datetime".into(), utc(INSTANT), true), None);
        let built = |value: &str| build(&Stamp, vec![utc(value).into()]).unwrap();
        let expected =
            |value: &str| Expr::Function(FunctionExpr::new(&Stamp, vec![utc(value).into()]).into());
        assert_eq!(built(INSTANT), expected(INSTANT));
        assert_eq!(built("2026-06-15T20:00:00Z"), expected("2026-06-15T20:00:00Z"));
    }
}

/// The arguments of custom expressions have the constraints of their types, too.
#[test]
fn arguments_of_custom_expressions() {
    struct AtInstant;
    impl CustomExpression for AtInstant {
        fn name(&self) -> Atom {
            atom!("expr_types_at_instant")
        }
        fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
            vec![vec![("utc_datetime_usec".into(), kw! {})]]
        }
        fn expression(&self, _: Atom, arguments: &[Expr]) -> Option<Expr> {
            Some(arguments[0].clone())
        }
    }
    ash::config::update(|config| config.custom_expressions.push(&AtInstant));
    let instant = utc("2026-06-15T20:00:00.123456Z");
    let evaluated = ash::eval(&expr!(expr_types_at_instant(^instant)), &Default::default());
    assert_eq!(evaluated.unwrap(), instant.into());
}

/// Expressions are typed from the top down by data layers, as they hand on the types of operands.
#[test]
fn types_from_trees_are_the_same() {
    type Types = (Vec<Option<TypeInfo>>, Option<TypeInfo>);
    /// What is called with which operands, when their types depend on each other.
    fn typed(expr: &Expr) -> Option<(Callable, Vec<Expr>)> {
        match expr {
            Expr::Op(op) => {
                Some((Callable::Operator(op.op), vec![op.left.clone(), op.right.clone()]))
            }
            Expr::Function(call) if call.func.name() != "type" => {
                Some((Callable::Function(call.func), call.args.clone()))
            }
            _ => None,
        }
    }
    fn expected(types: &Types, index: usize) -> Option<&TypeInfo> {
        types.0.get(index).and_then(Option::as_ref).or(types.1.as_ref())
    }
    fn untyped(
        expr: &Expr,
        visit: fn(&Expr, Option<&TypeInfo>, &mut Vec<Types>),
        out: &mut Vec<Types>,
    ) {
        match expr {
            Expr::Function(call) => visit(&call.args[0], None, out),
            _ => expr.children().into_iter().for_each(|child| visit(child, None, out)),
        }
    }
    fn top_down(expr: &Expr, known: Option<&TypeInfo>, out: &mut Vec<Types>) {
        let Some((callable, operands)) = typed(expr) else { return untyped(expr, top_down, out) };
        let types = determine_types(callable, &operands, known);
        out.push(types.clone());
        for (index, operand) in operands.iter().enumerate() {
            top_down(operand, expected(&types, index), out);
        }
    }
    fn top_down_with_trees(expr: &Expr, known: Option<&TypeInfo>, out: &mut Vec<Types>) {
        from_tree(&determine_type_tree(expr), known, out)
    }
    fn from_tree(tree: &TypeTree, known: Option<&TypeInfo>, out: &mut Vec<Types>) {
        let Some((callable, operands)) = typed(&tree.expr) else {
            return untyped(&tree.expr, top_down_with_trees, out);
        };
        let trees = tree.operands.clone();
        let trees = trees.unwrap_or_else(|| operands.iter().map(determine_type_tree).collect());
        let own: Vec<_> = trees.iter().map(|tree| tree.type_.clone()).collect();
        let types = determine_types_with_operand_types(callable, &operands, &own, known);
        out.push(types.clone());
        for (index, tree) in trees.iter().enumerate() {
            from_tree(tree, expected(&types, index), out);
        }
    }
    fn visit(expr: &Expr) -> usize {
        let tree = determine_type_tree(expr);
        assert_eq!(tree.type_, determine_type(expr), "{expr:?}");
        1 + expr.children().into_iter().map(visit).sum::<usize>()
    }
    let day = Duration::of(1, "day").unwrap();
    for expr in [
        expr!(on_hand + 1 + on_hand * 2 - 3),
        expr!(if price > 100 { price - 1 } else { price + on_hand }),
        expr!(due_at + grace > now()),
        expr!(due_at - grace),
        expr!(text <> "-" <> string_downcase(text)),
        expr!(fragment("? + 1", on_hand) + on_hand),
        expr!("a" in tags),
        expr!((price || 0) + type(on_hand, :decimal)),
        expr!(if(fragment("true"), do: 1, else: 0) + if(fragment("true"), do: 10, else: 0)),
        expr!(fragment("1") + fragment("2")),
        expr!(fragment("now()") + ^day),
        expr!(cond {
            is_nil(price) => 0,
            price >= 10 and on_hand > 1 => price * on_hand,
            true => -price
        }),
        expr!(if on_hand > 0 { %{a: on_hand + 1, b: text} } else { %{a: 0, b: "none"} }),
        expr!(type(fragment("1"), :decimal) == if(fragment("true"), do: 1, else: 0)),
        expr!(price / 2 + on_hand),
    ] {
        let expr = hydrate(expr);
        assert!(visit(&expr) > 2);
        let (mut types, mut from_trees) = (vec![], vec![]);
        top_down(&expr, None, &mut types);
        top_down_with_trees(&expr, None, &mut from_trees);
        assert!(!types.is_empty());
        assert_eq!(types, from_trees, "{expr:?}");
    }
}
#[test]
fn deep_expressions_take_linear_time() {
    let mut chain = hydrate(expr!(on_hand));
    for n in 1..=3000 {
        chain = Expr::operator(Operator::Plus, chain, n);
    }
    let start = std::time::Instant::now();
    let mut tree = &determine_type_tree(&chain);
    let mut depth = 0;
    while let Some(operands) = &tree.operands {
        assert_eq!(tree.type_.as_ref().unwrap().0, TypeRef::from("integer"));
        tree = &operands[0];
        depth += 1;
    }
    assert_eq!(depth, 3000);
    assert_eq!(determine_type(&chain).unwrap().0, TypeRef::from("integer"));
    let sum = (1..=3000).fold(expr!(0), |sum, n| expr!(^sum + ^n));
    let sum = ash::expr::eval(&sum, &Default::default()).unwrap();
    assert_eq!(sum, Evaluated::from(3000 * 3001 / 2));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
