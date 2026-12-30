//! What `tools/differential/exprs/special.exs` defines: composite types, types that overload operators,
//! custom expressions, and functions that expressions call.

use super::resources::Meta;
use ash::expr::function::Evaluated;
use ash::expr::{CustomExpression, Operator, OperatorExpr};
use ash::prelude::*;
use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides};
use ash::types::{AsType, CompositeField, StorageType, Type, TypeResult};
use ash::value::{FunctionValue, StructValue};
use ash::{TypeRef, kw, map};
use std::sync::LazyLock;

// Functions

fn text(value: &Value) -> Option<String> {
    value.as_text().map(str::to_owned).or_else(|| (!value.is_nil()).then(|| value.to_string()))
}
fn length(value: &Value) -> Option<i64> {
    Some(value.as_str()?.chars().count() as i64)
}
pub fn upcase(value: &Value) -> Option<String> {
    Some(text(value)?.to_uppercase())
}
/// A function of `Diff.Functions`, as expressions refer to it.
pub fn function(name: &str, arity: usize) -> Value {
    let owned = name.to_owned();
    let call = move |args: &[Value]| {
        Ok(match (&*owned, args) {
            ("upcase", [value]) => upcase(value).into(),
            ("add", [left, right]) => left.as_int().zip(right.as_int()).map(|(l, r)| l + r).into(),
            ("distance", [left, right]) => {
                length(left).zip(length(right)).map(|(l, r)| (l - r).abs()).into()
            }
            ("five", []) => 5.into(),
            ("nothing", []) => Value::Nil,
            ("pair", [left, right]) => map! { left: left.clone(), right: right.clone() }.into(),
            ("big", [number]) => number.as_int().is_some_and(|number| number > 2).into(),
            ("boom", [_]) => return Err("boom".into()),
            ("one_of", [money, list]) => {
                let currency = |money: &Value| money.field("currency");
                let list = list.as_list().filter(|_| !money.is_nil());
                list.map(|l| l.iter().any(|other| currency(other) == currency(money))).into()
            }
            (name, args) => panic!("{name}/{} is not defined", args.len()),
        })
    };
    FunctionValue::new(format!("Diff.Functions.{name}"), arity, call).into()
}
/// A function with its arguments, like the `{module, function, args}` of Elixir.
pub fn applied(name: &str, args: Vec<Value>) -> Value {
    let Value::Function(function) = function(name, args.len()) else { unreachable!() };
    let all = move |rest: &[Value]| function.call(&[&args[..], rest].concat());
    FunctionValue::new(format!("mfa.{name}"), 0, all).into()
}

// Types

pub fn money(currency: impl Into<Value>, amount: impl Into<Value>) -> Value {
    let mut money = StructValue::new("Diff.Money");
    money.fields.insert(atom!("currency"), currency.into());
    money.fields.insert(atom!("amount"), amount.into());
    money.into()
}
fn is_money(value: &Value) -> bool {
    value.as_struct().is_some_and(|money| money.name == "Diff.Money")
}
fn amount(money: &Value) -> i128 {
    money.field("amount").as_int().unwrap()
}
macro_rules! static_type {
    ($($type_:ident)*) => {$(
        impl AsType for $type_ {
            fn type_ref() -> TypeRef {
                TypeRef::new(&$type_)
            }
        }
    )*};
}
static_type!(MoneyType MoneyList Coord);

pub struct MoneyType;
impl Type for MoneyType {
    fn name(&self) -> Atom {
        atom!("Diff.MoneyType")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Custom(atom!("money"))
    }
    fn composite(&self, _: &Keyword) -> bool {
        true
    }
    fn composite_types(&self, _: &Keyword) -> Vec<CompositeField> {
        let field = |name: &str, storage_key, type_: &str| CompositeField {
            name: name.into(),
            storage_key,
            type_: type_.into(),
            constraints: kw! {},
        };
        vec![field("currency", None, "string"), field("amount", Some(atom!("total")), "integer")]
    }
    fn matches_type(&self, value: &Value, _: &Keyword) -> bool {
        is_money(value)
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        let parts = match &value {
            Value::Nil => return Ok(value),
            value if is_money(value) => return Ok(value.clone()),
            Value::Tuple(parts) if parts.len() == 2 => [parts[0].clone(), parts[1].clone()],
            Value::Map(map) => ["currency", "amount"]
                .map(|name| map.get(&Value::atom(name)).cloned().unwrap_or_default()),
            _ => return Err("is not money".into()),
        };
        match parts {
            [currency @ Value::Str(_), amount @ Value::Int(_)] => Ok(money(currency, amount)),
            _ => Err("is not money".into()),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        let money = || TypeRef::new(&MoneyType);
        vec![
            (Operator::Plus, [money(), money()], money()),
            (Operator::Minus, [money(), money()], money()),
            (Operator::Times, [money(), "integer".into()], money()),
            (Operator::Times, ["integer".into(), money()], money()),
            (Operator::LessThan, [money(), money()], money()),
            (Operator::LessThan, [money(), "integer".into()], money()),
            (Operator::GreaterThan, [money(), money()], "boolean".into()),
            (Operator::In, [money(), TypeRef::new(&MoneyList)], money()),
        ]
    }
    fn evaluate_operator(&self, op: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
        let currency = |money: &Value| money.field("currency");
        Ok(match op {
            Operator::Plus if currency(left) == currency(right) => {
                money(currency(left), amount(left) + amount(right)).into()
            }
            Operator::Minus if currency(left) == currency(right) => {
                money(currency(left), amount(left) - amount(right)).into()
            }
            Operator::Times if is_money(left) => {
                money(currency(left), amount(left) * right.as_int().unwrap()).into()
            }
            Operator::Times => {
                money(currency(right), left.as_int().unwrap() * amount(right)).into()
            }
            Operator::LessThan if is_money(right) => (amount(left) < amount(right)).into(),
            Operator::LessThan => (amount(left) < right.as_int().unwrap()).into(),
            _ => Evaluated::Unknown,
        })
    }
    fn operator_expression(&self, operator: &OperatorExpr) -> Option<Expr> {
        let args = vec![operator.left.clone(), operator.right.clone()];
        (operator.op == Operator::In).then(|| Expr::call("one_of", args))
    }
}

pub struct MoneyList;
impl Type for MoneyList {
    fn name(&self) -> Atom {
        atom!("Diff.MoneyList")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Custom(atom!("money_list"))
    }
    fn matches_type(&self, value: &Value, _: &Keyword) -> bool {
        value.as_list().is_some_and(|list| !list.is_empty() && list.iter().all(is_money))
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value.is_nil() || self.matches_type(&value, constraints) {
            true => Ok(value),
            false => Err(ash::error::TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}

pub struct Coord;
impl Type for Coord {
    fn name(&self) -> Atom {
        atom!("Diff.Coord")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Custom(atom!("point"))
    }
    fn composite(&self, _: &Keyword) -> bool {
        true
    }
    fn composite_types(&self, _: &Keyword) -> Vec<CompositeField> {
        [("x", "integer"), ("y", "float")]
            .map(|(name, type_)| CompositeField {
                name: name.into(),
                storage_key: None,
                type_: type_.into(),
                constraints: kw! {},
            })
            .into()
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        let parts = match &value {
            Value::Nil => return Ok(value),
            Value::Tuple(parts) if parts.len() == 2 => [parts[0].clone(), parts[1].clone()],
            Value::Map(map) => {
                ["x", "y"].map(|name| map.get(&Value::atom(name)).cloned().unwrap_or_default())
            }
            _ => return Err(ash::error::TypeError::Invalid),
        };
        match parts {
            [x @ Value::Int(_), y @ Value::Float(_)] => Ok(map! { x: x, y: y }.into()),
            _ => Err(ash::error::TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
}

/// A map with `kg`.
pub struct Weight;
impl AsType for Weight {
    fn type_ref() -> TypeRef {
        static WEIGHT: LazyLock<TypeRef> = LazyLock::new(|| {
            let def = NewTypeDef::new("Diff.Weight", || "map".into(), || kw! {});
            TypeRef::from_dynamic(def.into_type_with(Weight))
        });
        WEIGHT.clone()
    }
}
impl NewTypeOverrides for Weight {
    fn cast_input(&self, value: Value, _: &Keyword, _: &NewTypeBase<'_>) -> TypeResult {
        match value {
            Value::Int(_) => Ok(map! { kg: value }.into()),
            Value::Map(_) | Value::Nil => Ok(value),
            _ => Err(ash::error::TypeError::Invalid),
        }
    }
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        let weight = Weight::type_ref;
        vec![
            (Operator::GreaterThanOrEqual, [weight(), weight()], weight()),
            (Operator::LessThanOrEqual, [weight(), weight()], "boolean".into()),
            (Operator::LessThanOrEqual, ["integer".into(), weight()], "boolean".into()),
        ]
    }
    fn converting_operator_overloads(
        &self,
    ) -> Vec<(Operator, [TypeRef; 2], [TypeRef; 2], TypeRef)> {
        let weight = Weight::type_ref;
        let types = [weight(), "integer".into()];
        vec![(Operator::GreaterThanOrEqual, types, [weight(), weight()], weight())]
    }
    fn evaluate_operator(&self, op: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
        let kg = |value: &Value| value.as_map()?.get(&Value::atom("kg")).cloned();
        Ok(match (op, kg(left), kg(right)) {
            (Operator::GreaterThanOrEqual, Some(left), Some(right)) => {
                left.loose_cmp(&right).is_ge().into()
            }
            _ => Evaluated::Unknown,
        })
    }
}

// Custom expressions

struct Custom {
    name: &'static str,
    module: &'static str,
    predicate: bool,
    arguments: fn() -> Vec<Vec<(TypeRef, Keyword)>>,
    /// Gets the name of the data layer.
    expression: fn(&str, &[Expr]) -> Option<Expr>,
}
impl CustomExpression for Custom {
    fn name(&self) -> Atom {
        self.name.into()
    }
    fn module(&self) -> &'static str {
        self.module
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        (self.arguments)()
    }
    fn expression(&self, data_layer: Atom, arguments: &[Expr]) -> Option<Expr> {
        (self.expression)(data_layer.as_str().trim_start_matches("Ash.DataLayer."), arguments)
    }
    fn predicate(&self) -> bool {
        self.predicate
    }
}
fn plain<const N: usize>(types: [&str; N]) -> Vec<(TypeRef, Keyword)> {
    types.map(|type_| (type_.into(), kw! {})).into()
}
fn call(name: &str, args: &[Expr]) -> Expr {
    let function = [function(name, args.len()).into()];
    Expr::call("fragment", function.into_iter().chain(args.iter().cloned()).collect())
}
static EXPRESSIONS: [Custom; 8] = [
    Custom {
        name: "distance",
        module: "Diff.Expressions.Distance",
        predicate: true,
        arguments: || vec![plain(["string", "string"])],
        expression: |layer, args| {
            ["Ets", "Simple"].contains(&layer).then(|| call("distance", args))
        },
    },
    Custom {
        name: "doubled",
        module: "Diff.Expressions.Doubled",
        predicate: false,
        arguments: || vec![plain(["integer"]), plain(["float"])],
        expression: |_, args| Some(expr!(^args[0].clone() * 2)),
    },
    Custom {
        name: "inside",
        module: "Diff.Expressions.Inside",
        predicate: true,
        arguments: || {
            let [value, low] = [("integer".into(), kw! {}), ("integer".into(), kw! {})];
            vec![vec![value, low, ("integer".into(), kw! { min: 0 })], plain(["date"; 3])]
        },
        expression: |_, args| {
            let [value, low, high] = args else { return None };
            Some(expr!(^value.clone() >= ^low.clone() and ^value.clone() <= ^high.clone()))
        },
    },
    Custom {
        name: "nowhere",
        module: "Diff.Expressions.Nowhere",
        predicate: false,
        arguments: || vec![plain(["term"])],
        expression: |_, _| None,
    },
    Custom {
        name: "ets_only",
        module: "Diff.Expressions.EtsOnly",
        predicate: false,
        arguments: || vec![plain(["integer"])],
        expression: |layer, args| (layer == "Ets").then(|| expr!(^args[0].clone() + 100)),
    },
    Custom {
        name: "memory_only",
        module: "Diff.Expressions.MemoryOnly",
        predicate: false,
        arguments: || vec![plain(["integer"])],
        expression: |layer, args| (layer == "Simple").then(|| expr!(^args[0].clone() + 200)),
    },
    Custom {
        name: "cheap",
        module: "Diff.Expressions.Cheap",
        predicate: false,
        arguments: || {
            vec![vec![(MoneyType::type_ref(), kw! {}), ("integer".into(), kw! { min: 0 })]]
        },
        expression: |_, args| Some(expr!(^args[0].clone() < ^args[1].clone())),
    },
    Custom {
        name: "one_of",
        module: "Diff.Expressions.OneOf",
        predicate: false,
        arguments: || vec![vec![(MoneyType::type_ref(), kw! {}), (MoneyList::type_ref(), kw! {})]],
        expression: |_, args| Some(call("one_of", args)),
    },
];

pub fn configure(config: &mut ash::config::Config) {
    let compare = |left: &Value, right: &Value| {
        let parts = |money: &Value| Value::list([money.field("amount"), money.field("currency")]);
        ash::comparable::compare(&parts(left), &parts(right))
    };
    ash::comparable::register("Diff.Money", "Diff.Money", compare);
    config.known_types = vec![MoneyType::type_ref(), Weight::type_ref()];
    for custom in &EXPRESSIONS {
        config.custom_expressions.push(custom);
    }
}

// The resource

fn upcased(args: &[Value]) -> Option<String> {
    upcase(&args[0])
}
fn five() -> i64 {
    5
}
resource! {
    pub Special, name: "Diff.Special", domain: SpecialDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :price, MoneyType, public?: true
        attribute :cost, MoneyType, public?: true
        attribute :prices, {:array, MoneyType}, public?: true
        attribute :pos, Coord, public?: true
        attribute :weight, Weight, public?: true
        attribute :n, :integer, public?: true
        attribute :m, :integer, public?: true
        attribute :label, :string, public?: true
        attribute :other, :string, public?: true
        attribute :day, :date, public?: true
        attribute :at, :utc_datetime_usec, public?: true
        attribute :time, :time, public?: true
        attribute :naive, :naive_datetime, public?: true
        attribute :dur, :duration, public?: true
        attribute :dec, :decimal, public?: true
        attribute :ci, :ci_string, public?: true
        attribute :meta, Meta, public?: true
        attribute :map, :map, public?: true
        attribute :uni, :union, public?: true, constraints: [types: [
            n: [type: :integer], day: [type: :date], price: [type: MoneyType]
        ]]
    }
    relationships {
        belongs_to :parent, Special, public?: true, attribute_type: :integer
        has_many :children, Special, destination_attribute: :parent_id, public?: true
    }
    calculations {
        calculate :total, MoneyType, expr(price + cost), public?: true
        calculate :amount, :integer, expr(price[:amount]), public?: true
        calculate :year, :integer, expr(day[:year]), public?: true
        calculate :far, :integer, expr(distance(label, other)), public?: true
        calculate :loud, :string, expr(fragment(upcased, label)), public?: true
        calculate :sure, :boolean, expr(true), public?: true
        calculate :blank, :boolean, expr(is_nil(label)), public?: true
        calculate :five, :integer, expr(lazy(five)), public?: true
        calculate :strict, :integer, expr(
            if n > 3 { error(InvalidAttribute, %{field: :n, message: "too big"}) } else { n }
        ), public?: true
        calculate :pointed, Coord, expr(composite_type(%{x: n, y: 1.5}, Coord)), public?: true
    }
    aggregates {
        first :first_price, :children, :price, public?: true
        list :child_prices, :children, :price, public?: true
        sum :far_sum, :children, :far, public?: true
        max :last_year, :children, :year, public?: true
    }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}
domain! {
    pub SpecialDomain, name: "Diff.SpecialDomain";
    resources { resource Special }
}
