//! Expressions.
//!
//! An [`Expr`] is a tree describing a computation over the fields of a resource. The same
//! expression can be evaluated in memory ([`eval()`]), or handed to a data layer to be translated
//! into its own query language. Build them with [`expr!`](crate::expr!).
//!
//! Expressions come in two forms. As written, they contain [`Call`]s and refs by name, and
//! *templates* like `^actor(:id)`. [`crate::filter::hydrate_refs`] resolves them against a
//! resource: refs point at the field definition, and calls become [`OperatorExpr`]s and
//! [`FunctionExpr`]s. [`fill_template`] replaces the templates.

pub(crate) mod arithmetic;
pub(crate) mod chain;
mod debug;
pub mod eval;
pub mod function;
pub mod operator;
pub mod sat;
pub mod signature;
pub mod template;

pub use eval::{EvalOpts, eval, eval_hydrated, eval_records};
pub use function::{Function, FunctionExpr, FunctionRef};
pub use operator::{Operator, OperatorExpr};
pub(crate) use template::fill_placeholders;
pub use template::{TemplateOpts, fill_template};

use crate::process::with_stack;
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::{Attribute, Resource, ResourceRef};
use crate::{Atom, Value};
use std::sync::Arc;

/// An expression. Cheap to clone.
#[derive(Clone)]
pub enum Expr {
    /// A literal. Lists and maps that contain expressions use [`Expr::List`] and [`Expr::Map`].
    Value(Value),
    /// A reference to a field.
    Ref(Arc<Ref>),
    /// An unresolved function or operator call.
    Call(Arc<Call>),
    Bool(BoolOp, Arc<Expr>, Arc<Expr>),
    Not(Arc<Expr>),
    Op(Arc<OperatorExpr>),
    Function(Arc<FunctionExpr>),
    Exists(Arc<Exists>),
    /// Evaluates against the parent of the current resource, inside of `exists` and in
    /// relationship filters.
    Parent(Arc<Expr>),
    /// `upsert_conflict(field)`: the incoming value of a field in an upsert.
    UpsertConflict(RefField),
    Custom(Arc<CustomExpr>),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Template(Template),
}

impl PartialEq for Expr {
    fn eq(&self, other: &Self) -> bool {
        use Expr::*;
        // Expressions are often parts of the same one.
        fn same<T: PartialEq>(left: &Arc<T>, right: &Arc<T>) -> bool {
            Arc::ptr_eq(left, right) || with_stack(|| left == right)
        }
        match (self, other) {
            (Value(left), Value(right)) => left == right,
            (Ref(left), Ref(right)) => same(left, right),
            (Call(left), Call(right)) => same(left, right),
            (Bool(op, left, right), Bool(other_op, other_left, other_right)) => {
                op == other_op && same(left, other_left) && same(right, other_right)
            }
            (Not(left), Not(right)) | (Parent(left), Parent(right)) => same(left, right),
            (Op(left), Op(right)) => same(left, right),
            (Function(left), Function(right)) => same(left, right),
            (Exists(left), Exists(right)) => same(left, right),
            (UpsertConflict(left), UpsertConflict(right)) => left == right,
            (Custom(left), Custom(right)) => same(left, right),
            (List(left), List(right)) | (Tuple(left), Tuple(right)) => with_stack(|| left == right),
            (Map(left), Map(right)) => with_stack(|| left == right),
            (Template(left), Template(right)) => left == right,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoolOp {
    And,
    Or,
}

/// Placeholders that are replaced before an expression is evaluated.
#[derive(Clone, PartialEq)]
pub enum Template {
    /// `^actor(:field)` or `^actor([:path, :to, :field])`. `:_primary_key` is the actor's primary
    /// key as a map.
    Actor(Vec<Value>),
    /// `^arg(:name)`
    Arg(Atom),
    /// `^context(:key)` or `^context([:path, :to, :key])`
    Context(Vec<Value>),
    /// `^tenant()`
    Tenant,
    /// `^atomic_ref(:field)`: the latest atomic expression applied to a field.
    AtomicRef(Atom),
    /// `^ref(:field)` or `^ref([:path], :field)`, where the parts may be templates themselves.
    Ref { path: Vec<Expr>, name: Arc<Expr> },
    /// `^combinations(:name)`: a calculation added by the combinations of a query.
    Combinations(Atom),
    /// `previous(:field)`: the value of a field before the action. Only for signals.
    Previous(Atom),
}

/// A function or operator call by name.
#[derive(Clone, PartialEq)]
pub struct Call {
    pub name: Atom,
    pub args: Vec<Expr>,
    /// For calls on related data, such as `comments.exists(..)` or `author.full_name(arg: 1)`.
    pub relationship_path: Vec<Atom>,
    pub operator: bool,
    /// Named arguments, as in `full_name(separator: "-")`, for calculations with arguments.
    pub named: Option<Vec<(Atom, Expr)>>,
}

/// What a [`Ref`] points at.
#[derive(Clone, Debug)]
pub enum RefField {
    /// Not resolved yet.
    Name(Atom),
    Attribute(Arc<Attribute>),
    Calculation(Arc<QueryCalculation>),
    Aggregate(Arc<Aggregate>),
}
impl From<Atom> for RefField {
    fn from(name: Atom) -> Self {
        RefField::Name(name)
    }
}
impl From<&str> for RefField {
    fn from(name: &str) -> Self {
        RefField::Name(name.into())
    }
}
impl PartialEq for RefField {
    fn eq(&self, other: &Self) -> bool {
        // Refs to the same field usually share its definition.
        fn same<T: PartialEq>(left: &Arc<T>, right: &Arc<T>) -> bool {
            Arc::ptr_eq(left, right) || left == right
        }
        match (self, other) {
            (RefField::Name(left), RefField::Name(right)) => left == right,
            (RefField::Attribute(left), RefField::Attribute(right)) => same(left, right),
            (RefField::Calculation(left), RefField::Calculation(right)) => same(left, right),
            (RefField::Aggregate(left), RefField::Aggregate(right)) => same(left, right),
            _ => false,
        }
    }
}
impl RefField {
    pub fn name(&self) -> Atom {
        match self {
            RefField::Name(name) => *name,
            RefField::Attribute(a) => a.name,
            RefField::Calculation(c) => {
                c.name.as_atom().unwrap_or_else(|| Atom::new("calculation"))
            }
            RefField::Aggregate(a) => a.name.as_atom().unwrap_or_else(|| Atom::new("aggregate")),
        }
    }
}

/// A reference to a field of the current resource, or of a related one.
#[derive(Clone, PartialEq)]
pub struct Ref {
    pub field: RefField,
    pub relationship_path: Vec<Atom>,
    /// The resource that owns the field. Set by hydration.
    pub resource: Option<Resource>,
    pub simple_equality: Option<bool>,
    /// Written as a plain name, without a relationship path.
    pub bare: Option<bool>,
    /// Comes from user input, so it may only refer to public fields.
    pub input: bool,
    /// Refers to a calculation of the combinations of a query.
    pub combinations: bool,
}
impl Ref {
    pub fn new(field: RefField, relationship_path: Vec<Atom>) -> Self {
        Ref {
            field,
            relationship_path,
            resource: None,
            simple_equality: None,
            bare: None,
            input: false,
            combinations: false,
        }
    }
    pub fn name(&self) -> Atom {
        self.field.name()
    }
}

/// `exists(path, expr)`: whether any related record matches.
#[derive(Clone, PartialEq)]
pub struct Exists {
    pub path: Vec<Atom>,
    pub expr: Expr,
    pub at_path: Vec<Atom>,
    /// For `exists(Resource, expr)`, the resource that is searched without a relationship.
    pub resource: Option<ResourceRef>,
    pub input: bool,
}
impl Exists {
    pub fn related(&self) -> bool {
        self.resource.is_none()
    }
}

/// A call of a custom expression ([`CustomExpression`]).
#[derive(Clone)]
pub struct CustomExpr {
    pub module: &'static dyn CustomExpression,
    pub arguments: Vec<Expr>,
    /// The expression for the data layer of the resource.
    pub expression: Expr,
    /// The expression for in memory evaluation, when there is one.
    pub simple_expression: Option<Expr>,
}
impl PartialEq for CustomExpr {
    fn eq(&self, other: &Self) -> bool {
        self.module.name() == other.module.name() && self.arguments == other.arguments
    }
}

/// A user defined function that expands to an expression (`Ash.CustomExpression`). Register it in
/// [`crate::config::Config::custom_expressions`].
pub trait CustomExpression: Send + Sync + 'static {
    fn name(&self) -> Atom;
    /// Identifies the expression in a [manifest](crate::manifest), by default the path of its type.
    fn module(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// What the expression does, for documentation.
    fn description(&self) -> Option<&'static str> {
        None
    }
    /// The accepted argument types; one list for each supported arity or overload.
    fn arguments(&self) -> Vec<Vec<(crate::TypeRef, crate::Keyword)>>;
    /// The expression to use for a data layer, or `None` when it is not supported.
    fn expression(&self, data_layer: Atom, arguments: &[Expr]) -> Option<Expr>;
    fn predicate(&self) -> bool {
        false
    }
}

impl Expr {
    pub fn value(value: impl Into<Value>) -> Self {
        match value.into() {
            Value::Expr(expr) => Arc::unwrap_or_clone(expr),
            value => Expr::Value(value),
        }
    }
    /// A reference to a field by name.
    pub fn field(name: impl Into<Atom>) -> Self {
        Expr::Ref(Arc::new(Ref::new(RefField::Name(name.into()), vec![])))
    }
    /// A reference to a field of a related resource.
    pub fn related_field(path: &[&str], name: impl Into<Atom>) -> Self {
        Expr::Ref(Arc::new(Ref::new(
            RefField::Name(name.into()),
            path.iter().map(|p| Atom::new(p)).collect(),
        )))
    }
    pub fn reference(reference: Ref) -> Self {
        Expr::Ref(Arc::new(reference))
    }
    /// A call of a function by name.
    pub fn call(name: impl Into<Atom>, args: Vec<Expr>) -> Self {
        Expr::Call(Arc::new(Call {
            name: name.into(),
            args,
            relationship_path: vec![],
            operator: false,
            named: None,
        }))
    }
    /// A call of a binary operator by name, such as `==` or `in`.
    pub fn op(operator: &str, left: impl Into<Expr>, right: impl Into<Expr>) -> Self {
        Expr::Call(Arc::new(Call {
            name: Atom::new(operator),
            args: vec![left.into(), right.into()],
            relationship_path: vec![],
            operator: true,
            named: None,
        }))
    }
    pub fn eq(self, right: impl Into<Expr>) -> Self {
        Expr::op("==", self, right)
    }
    pub fn is_in(self, right: impl Into<Expr>) -> Self {
        Expr::op("in", self, right)
    }
    /// `left and right`, without simplification.
    pub fn and(self, right: impl Into<Expr>) -> Self {
        chain::append(BoolOp::And, self, right.into())
    }
    /// `left or right`, without simplification.
    pub fn or(self, right: impl Into<Expr>) -> Self {
        chain::append(BoolOp::Or, self, right.into())
    }
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Expr::Not(Arc::new(self))
    }
    pub fn parent(expr: impl Into<Expr>) -> Self {
        Expr::Parent(Arc::new(expr.into()))
    }
    pub fn arg(name: impl Into<Atom>) -> Self {
        Expr::Template(Template::Arg(name.into()))
    }
    pub fn actor(field: impl Into<Atom>) -> Self {
        Expr::Template(Template::Actor(vec![Value::Atom(field.into())]))
    }
    pub fn context(key: impl Into<Atom>) -> Self {
        Expr::Template(Template::Context(vec![Value::Atom(key.into())]))
    }
    pub fn atomic_ref(field: impl Into<Atom>) -> Self {
        Expr::Template(Template::AtomicRef(field.into()))
    }
    /// `upsert_conflict(field)`: the incoming value of a field in an upsert.
    pub fn upsert_conflict(field: impl Into<Atom>) -> Self {
        Expr::UpsertConflict(RefField::Name(field.into()))
    }
    pub fn function(func: FunctionRef, args: Vec<Expr>) -> Self {
        Expr::Function(Arc::new(FunctionExpr::new(func, args)))
    }
    pub fn operator(op: Operator, left: impl Into<Expr>, right: impl Into<Expr>) -> Self {
        Expr::Op(Arc::new(OperatorExpr { op, left: left.into(), right: right.into() }))
    }
    pub fn exists(path: &[&str], expr: impl Into<Expr>) -> Self {
        Expr::Exists(Arc::new(Exists {
            path: path.iter().map(|p| Atom::new(p)).collect(),
            expr: expr.into(),
            at_path: vec![],
            resource: None,
            input: false,
        }))
    }

    /// A resource as the argument of an inline aggregate, as in `count(Profile)`. It is resolved
    /// when it is used, see [`Expr::as_resource`].
    pub fn resource(resource: impl Into<ResourceRef>) -> Self {
        Expr::Value(Value::opaque(resource.into()))
    }
    /// The resource made by [`Expr::resource`], or a resource given as a value.
    pub fn as_resource(&self) -> Option<Resource> {
        self.as_value().and_then(Value::as_resource)
    }

    pub fn is_true(&self) -> bool {
        matches!(self, Expr::Value(Value::Bool(true)))
    }
    pub fn is_false(&self) -> bool {
        matches!(self, Expr::Value(Value::Bool(false)))
    }
    pub fn is_nil(&self) -> bool {
        matches!(self, Expr::Value(Value::Nil))
    }
    pub fn as_value(&self) -> Option<&Value> {
        match self {
            Expr::Value(value) => Some(value),
            _ => None,
        }
    }
    pub fn as_ref_expr(&self) -> Option<&Ref> {
        match self {
            Expr::Ref(r) => Some(r),
            _ => None,
        }
    }

    /// The plain value, when the expression contains no refs, calls or templates
    /// (the opposite of `Ash.Expr.expr?/1`). Containers are collapsed into values.
    pub fn to_value(&self) -> Option<Value> {
        let all = |items: &[Expr]| -> Option<Vec<Value>> {
            with_stack(|| items.iter().map(Expr::to_value).collect())
        };
        match self {
            Expr::Value(value) => Some(value.clone()),
            Expr::List(items) => all(items).map(|items| Value::List(items.into())),
            Expr::Tuple(items) => all(items).map(|items| Value::Tuple(items.into())),
            Expr::Map(items) => with_stack(|| {
                let items = items.iter().map(|(k, v)| Some((k.to_value()?, v.to_value()?)));
                items.collect::<Option<crate::Map>>()
            })
            .map(Value::map),
            _ => None,
        }
    }
    /// Whether this contains anything that has to be evaluated (`Ash.Expr.expr?/1`).
    pub fn is_expr(&self) -> bool {
        match self {
            Expr::Value(Value::Expr(_)) => true,
            Expr::Value(_) => false,
            Expr::List(items) | Expr::Tuple(items) => {
                with_stack(|| items.iter().any(Expr::is_expr))
            }
            Expr::Map(items) => {
                with_stack(|| items.iter().any(|(k, v)| k.is_expr() || v.is_expr()))
            }
            _ => true,
        }
    }

    /// The direct sub expressions.
    pub fn children(&self) -> Vec<&Expr> {
        match self {
            Expr::Value(_) | Expr::Ref(_) | Expr::UpsertConflict(_) => vec![],
            Expr::Template(Template::Ref { path, name }) => {
                path.iter().chain(std::iter::once(&**name)).collect()
            }
            Expr::Template(_) => vec![],
            Expr::Call(call) => {
                call.args.iter().chain(call.named.iter().flatten().map(|(_, e)| e)).collect()
            }
            Expr::Bool(_, left, right) => vec![left, right],
            Expr::Not(expr) | Expr::Parent(expr) => vec![expr],
            Expr::Op(op) => vec![&op.left, &op.right],
            Expr::Function(function) => function.args.iter().collect(),
            Expr::Exists(exists) => vec![&exists.expr],
            Expr::Custom(custom) => {
                std::iter::once(&custom.expression).chain(&custom.simple_expression).collect()
            }
            Expr::List(items) | Expr::Tuple(items) => items.iter().collect(),
            Expr::Map(items) => items.iter().flat_map(|(k, v)| [k, v]).collect(),
        }
    }
    /// Rebuilds the expression with `f` applied to every direct sub expression.
    pub fn try_map_children<E>(
        &self,
        f: &mut dyn FnMut(&Expr) -> Result<Expr, E>,
    ) -> Result<Expr, E> {
        match self {
            Expr::Value(_) | Expr::Ref(_) | Expr::UpsertConflict(_) => Ok(self.clone()),
            // Most callers do the same with the children of the children.
            _ => with_stack(|| self.map_each_child(f)),
        }
    }
    fn map_each_child<E>(&self, f: &mut dyn FnMut(&Expr) -> Result<Expr, E>) -> Result<Expr, E> {
        Ok(match self {
            Expr::Value(_) | Expr::Ref(_) | Expr::UpsertConflict(_) => self.clone(),
            Expr::Template(Template::Ref { path, name }) => Expr::Template(Template::Ref {
                path: path.iter().map(&mut *f).collect::<Result<_, _>>()?,
                name: Arc::new(f(name)?),
            }),
            Expr::Template(_) => self.clone(),
            Expr::Call(call) => Expr::Call(Arc::new(Call {
                args: call.args.iter().map(&mut *f).collect::<Result<_, _>>()?,
                named: match &call.named {
                    None => None,
                    Some(named) => {
                        Some(named.iter().map(|(n, e)| Ok((*n, f(e)?))).collect::<Result<_, _>>()?)
                    }
                },
                ..(**call).clone()
            })),
            Expr::Bool(op, left, right) => Expr::Bool(*op, Arc::new(f(left)?), Arc::new(f(right)?)),
            Expr::Not(expr) => Expr::Not(Arc::new(f(expr)?)),
            Expr::Parent(expr) => Expr::Parent(Arc::new(f(expr)?)),
            Expr::Op(op) => Expr::Op(Arc::new(OperatorExpr {
                op: op.op,
                left: f(&op.left)?,
                right: f(&op.right)?,
            })),
            Expr::Function(function) => Expr::Function(Arc::new(FunctionExpr {
                args: function.args.iter().map(&mut *f).collect::<Result<_, _>>()?,
                ..(**function).clone()
            })),
            Expr::Exists(exists) => {
                Expr::Exists(Arc::new(Exists { expr: f(&exists.expr)?, ..(**exists).clone() }))
            }
            Expr::Custom(custom) => Expr::Custom(Arc::new(CustomExpr {
                expression: f(&custom.expression)?,
                simple_expression: custom.simple_expression.as_ref().map(&mut *f).transpose()?,
                ..(**custom).clone()
            })),
            Expr::List(items) => Expr::List(items.iter().map(&mut *f).collect::<Result<_, _>>()?),
            Expr::Tuple(items) => Expr::Tuple(items.iter().map(&mut *f).collect::<Result<_, _>>()?),
            Expr::Map(items) => {
                Expr::Map(items.iter().map(|(k, v)| Ok((f(k)?, f(v)?))).collect::<Result<_, _>>()?)
            }
        })
    }
    pub fn map_children(&self, f: &mut dyn FnMut(&Expr) -> Expr) -> Expr {
        match self.try_map_children::<std::convert::Infallible>(&mut |e| Ok(f(e))) {
            Ok(expr) => expr,
        }
    }
    /// Replaces nodes top down (`Ash.Filter.map/2`). When `f` returns a replacement, it is used as
    /// it is and not visited again.
    pub fn map(&self, f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Expr {
        match self.try_map::<std::convert::Infallible>(&mut |e| Ok(f(e))) {
            Ok(expr) => expr,
        }
    }
    /// Fallible [`Expr::map`].
    pub fn try_map<E>(
        &self,
        f: &mut dyn FnMut(&Expr) -> Result<Option<Expr>, E>,
    ) -> Result<Expr, E> {
        // Chains nest on the left side, which is followed in a loop.
        let mut chain = vec![];
        let mut node = self;
        let mut mapped = loop {
            match (f(node)?, node) {
                (Some(expr), _) => break expr,
                (None, Expr::Bool(op, left, right)) => {
                    chain.push((*op, right));
                    node = left;
                }
                (None, node) => break node.try_map_children(&mut |child| child.try_map(f))?,
            }
        };
        while let Some((op, right)) = chain.pop() {
            let right = with_stack(|| right.try_map(f))?;
            mapped = Expr::Bool(op, Arc::new(mapped), Arc::new(right));
        }
        Ok(mapped)
    }
    /// Visits every node, parents first. Return `false` to skip the children of a node.
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Expr) -> bool) {
        let mut pending = vec![self];
        while let Some(expr) = pending.pop() {
            if f(expr) {
                pending.extend(expr.children().into_iter().rev());
            }
        }
    }
    /// Whether any node matches.
    pub fn any(&self, pred: &mut dyn FnMut(&Expr) -> bool) -> bool {
        let mut found = false;
        self.walk(&mut |expr| {
            found = found || pred(expr);
            !found
        });
        found
    }
    /// The operands of a chain like `a or b or c`, or the expression itself.
    pub fn operands(&self, op: BoolOp) -> Vec<&Expr> {
        let mut operands = vec![];
        let mut pending = vec![self];
        while let Some(expr) = pending.pop() {
            match expr {
                Expr::Bool(inner, left, right) if *inner == op => pending.extend([&**right, left]),
                expr => operands.push(expr),
            }
        }
        operands
    }
}

macro_rules! expr_from {
    ($($t:ty),* $(,)?) => {$(
        impl From<$t> for Expr {
            fn from(value: $t) -> Self { Expr::value(value) }
        }
    )*};
}
expr_from!(
    Value,
    &Value,
    bool,
    &bool,
    i8,
    &i8,
    i16,
    &i16,
    i32,
    &i32,
    i64,
    &i64,
    i128,
    &i128,
    isize,
    &isize,
    u8,
    &u8,
    u16,
    &u16,
    u32,
    &u32,
    u64,
    &u64,
    usize,
    &usize,
    f32,
    f64,
    &f64,
    &str,
    &String,
    String,
    Atom,
    &Atom,
    crate::Map,
    &crate::Map,
    crate::Keyword,
    crate::Record,
    &crate::Record,
    bigdecimal::BigDecimal,
    ::uuid::Uuid,
    chrono::NaiveDate,
    chrono::NaiveTime,
    chrono::NaiveDateTime,
    chrono::DateTime<chrono::Utc>,
    crate::value::CiString,
    crate::value::Duration,
    crate::value::Range,
    crate::value::Union,
    crate::value::StructValue,
    crate::value::Vector,
    crate::TypeRef,
    crate::Resource,
    ()
);
impl<T: Clone> From<&[T]> for Expr
where
    Expr: From<T>,
{
    fn from(items: &[T]) -> Self {
        <Expr as From<Vec<T>>>::from(items.to_vec())
    }
}
impl<T: Clone> From<&Vec<T>> for Expr
where
    Expr: From<T>,
{
    fn from(items: &Vec<T>) -> Self {
        <Expr as From<Vec<T>>>::from(items.clone())
    }
}
impl<T> From<Vec<T>> for Expr
where
    Expr: From<T>,
{
    fn from(items: Vec<T>) -> Self {
        let list = Expr::List(items.into_iter().map(Expr::from).collect());
        list.to_value().map(Expr::Value).unwrap_or(list)
    }
}
impl<T, const N: usize> From<[T; N]> for Expr
where
    Expr: From<T>,
{
    fn from(items: [T; N]) -> Self {
        <Expr as From<Vec<T>>>::from(Vec::from(items))
    }
}
impl<T> From<Option<T>> for Expr
where
    Expr: From<T>,
{
    fn from(value: Option<T>) -> Self {
        value.map_or(Expr::Value(Value::Nil), Expr::from)
    }
}
impl From<&Expr> for Expr {
    fn from(value: &Expr) -> Self {
        value.clone()
    }
}

/// A calculation to use in place of a field name in sorts and loads: `calc(expr, type)`.
pub fn calc(expr: Expr, type_: Option<crate::TypeRef>) -> crate::Result<QueryCalculation> {
    QueryCalculation::from_expr(crate::atom!("__calc__"), expr, type_, crate::Keyword::new())
}
