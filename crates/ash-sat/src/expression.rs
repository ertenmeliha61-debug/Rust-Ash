use std::collections::HashSet;

/// A boolean expression over variables of any type.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Expression<V> {
    Const(bool),
    Variable(V),
    Not(Box<Expression<V>>),
    And(Box<Expression<V>>, Box<Expression<V>>),
    Or(Box<Expression<V>>, Box<Expression<V>>),
}

impl<V> From<bool> for Expression<V> {
    fn from(value: bool) -> Self {
        Expression::Const(value)
    }
}

/// Constructors. None of them simplify; see [`Expression::simplify`].
impl<V> Expression<V> {
    pub const TRUE: Self = Expression::Const(true);
    pub const FALSE: Self = Expression::Const(false);

    pub fn var(variable: V) -> Self {
        Expression::Variable(variable)
    }
    pub fn and(self, right: impl Into<Self>) -> Self {
        Expression::And(Box::new(self), Box::new(right.into()))
    }
    pub fn or(self, right: impl Into<Self>) -> Self {
        Expression::Or(Box::new(self), Box::new(right.into()))
    }
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Expression::Not(Box::new(self))
    }
    /// Not both.
    pub fn nand(self, right: impl Into<Self>) -> Self {
        self.and(right).not()
    }
    /// Neither.
    pub fn nor(self, right: impl Into<Self>) -> Self {
        self.or(right).not()
    }
    /// If this is true, `right` is true as well.
    pub fn implies(self, right: impl Into<Self>) -> Self {
        self.and(right.into().not()).not()
    }
    /// If `right` is true, this is true as well.
    pub fn implied_by(self, right: impl Into<Self>) -> Self {
        right.into().implies(self)
    }
    /// `true` when `expressions` is empty.
    pub fn all(expressions: impl IntoIterator<Item = Self>) -> Self {
        expressions.into_iter().reduce(Expression::and).unwrap_or(Expression::TRUE)
    }
    /// `false` when `expressions` is empty.
    pub fn any(expressions: impl IntoIterator<Item = Self>) -> Self {
        expressions.into_iter().reduce(Expression::or).unwrap_or(Expression::FALSE)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Expression::Const(value) => Some(*value),
            _ => None,
        }
    }
    pub fn as_variable(&self) -> Option<&V> {
        match self {
            Expression::Variable(variable) => Some(variable),
            _ => None,
        }
    }
    pub fn is_true(&self) -> bool {
        self.as_bool() == Some(true)
    }
    pub fn is_false(&self) -> bool {
        self.as_bool() == Some(false)
    }

    /// Calls `f` for every occurrence of a variable, from left to right.
    pub fn for_each_variable<'a>(&'a self, f: &mut dyn FnMut(&'a V)) {
        match self {
            Expression::Const(_) => {}
            Expression::Variable(variable) => f(variable),
            Expression::Not(inner) => inner.for_each_variable(f),
            Expression::And(left, right) | Expression::Or(left, right) => {
                left.for_each_variable(f);
                right.for_each_variable(f);
            }
        }
    }
    /// The distinct variables, in order of appearance.
    pub fn variables(&self) -> Vec<&V>
    where
        V: PartialEq,
    {
        let mut variables = vec![];
        self.for_each_variable(&mut |v| {
            if !variables.contains(&v) {
                variables.push(v);
            }
        });
        variables
    }
    /// The value of the expression, given the value of every variable.
    pub fn eval(&self, value: &dyn Fn(&V) -> bool) -> bool {
        match self {
            Expression::Const(constant) => *constant,
            Expression::Variable(variable) => value(variable),
            Expression::Not(inner) => !inner.eval(value),
            Expression::And(left, right) => left.eval(value) && right.eval(value),
            Expression::Or(left, right) => left.eval(value) || right.eval(value),
        }
    }
    /// The value of the expression when some variables may be unknown. `None` does not mean that
    /// the result really depends on the unknown variables.
    pub fn partial_eval(&self, value: &dyn Fn(&V) -> Option<bool>) -> Option<bool> {
        match self {
            Expression::Const(constant) => Some(*constant),
            Expression::Variable(variable) => value(variable),
            Expression::Not(inner) => inner.partial_eval(value).map(|v| !v),
            Expression::And(left, right) => match left.partial_eval(value) {
                Some(false) => Some(false),
                Some(true) => right.partial_eval(value),
                None => right.partial_eval(value).filter(|v| !v),
            },
            Expression::Or(left, right) => match left.partial_eval(value) {
                Some(true) => Some(true),
                Some(false) => right.partial_eval(value),
                None => right.partial_eval(value).filter(|v| *v),
            },
        }
    }

    /// Replaces every variable with an expression over other variables.
    pub fn expand<W>(&self, f: &mut dyn FnMut(&V) -> Expression<W>) -> Expression<W> {
        match self {
            Expression::Const(value) => Expression::Const(*value),
            Expression::Variable(variable) => f(variable),
            Expression::Not(inner) => inner.expand(f).not(),
            Expression::And(left, right) => {
                let left = left.expand(f);
                left.and(right.expand(f))
            }
            Expression::Or(left, right) => {
                let left = left.expand(f);
                left.or(right.expand(f))
            }
        }
    }
    /// Replaces every variable.
    pub fn map<W>(&self, f: &mut dyn FnMut(&V) -> W) -> Expression<W> {
        self.expand(&mut |v| Expression::Variable(f(v)))
    }

    /// Rewrites every node, children first.
    pub fn postwalk(self, f: &mut dyn FnMut(Self) -> Self) -> Self {
        let node = self.map_children(&mut |child| child.postwalk(f));
        f(node)
    }
    /// Rewrites every node, parents first. The children of a replacement are visited as well.
    pub fn prewalk(self, f: &mut dyn FnMut(Self) -> Self) -> Self {
        f(self).map_children(&mut |child| child.prewalk(f))
    }
    fn map_children(self, f: &mut dyn FnMut(Self) -> Self) -> Self {
        match self {
            Expression::Not(inner) => f(*inner).not(),
            Expression::And(left, right) => {
                let left = f(*left);
                left.and(f(*right))
            }
            Expression::Or(left, right) => {
                let left = f(*left);
                left.or(f(*right))
            }
            leaf => leaf,
        }
    }

    /// Replaces nodes whose value follows from constant children, without any other rewriting.
    pub fn fold_constants(self) -> Self {
        self.postwalk(&mut |node| match node {
            Expression::Not(inner) => match *inner {
                Expression::Const(value) => Expression::Const(!value),
                inner => inner.not(),
            },
            Expression::And(left, right) => match (left.as_bool(), right.as_bool()) {
                (Some(false), _) | (_, Some(false)) => Expression::FALSE,
                (Some(true), _) => *right,
                (_, Some(true)) => *left,
                _ => Expression::And(left, right),
            },
            Expression::Or(left, right) => match (left.as_bool(), right.as_bool()) {
                (Some(true), _) | (_, Some(true)) => Expression::TRUE,
                (Some(false), _) => *right,
                (_, Some(false)) => *left,
                _ => Expression::Or(left, right),
            },
            leaf => leaf,
        })
    }

    /// Writes the expression with `and`, `or` and `not`, like Elixir prints it: with line breaks
    /// when it does not fit into 98 columns.
    pub fn render(&self, variable: &dyn Fn(&V) -> String) -> String {
        crate::render::render(self, variable)
    }
}

/// Combinations of several expressions.
impl<V: Clone> Expression<V> {
    /// Exactly one of the two.
    pub fn xor(self, right: impl Into<Self>) -> Self {
        let right = right.into();
        self.clone().or(right.clone()).and(self.and(right).not())
    }
    /// Both have the same value.
    pub fn iff(self, right: impl Into<Self>) -> Self {
        let right = right.into();
        self.clone().and(right.clone()).or(self.not().and(right.not()))
    }
    pub fn at_most_one(expressions: &[Self]) -> Self {
        let pairs = expressions.iter().enumerate().flat_map(|(i, left)| {
            expressions[i + 1..].iter().map(move |right| left.clone().nand(right.clone()))
        });
        Expression::all(pairs)
    }
    pub fn exactly_one(expressions: &[Self]) -> Self {
        let at_least_one = Expression::any(expressions.iter().cloned());
        match Expression::at_most_one(expressions) {
            Expression::Const(true) => at_least_one,
            at_most_one => at_least_one.and(at_most_one),
        }
    }
    /// All of them have the same value.
    pub fn all_or_none(expressions: &[Self]) -> Self {
        if expressions.len() < 2 {
            return Expression::TRUE;
        }
        let all = Expression::all(expressions.iter().cloned());
        let none = Expression::all(expressions.iter().cloned().map(Expression::not));
        all.or(none)
    }
}

/// Normal forms.
impl<V: Clone + PartialEq> Expression<V> {
    /// An equivalent, usually smaller expression. Constants are eliminated, so an expression that
    /// is always true or always false is likely, but not guaranteed, to become a constant.
    pub fn simplify(&self) -> Self {
        let mut variables = vec![];
        let interned = self.intern(&mut variables);
        crate::laws::simplify(&interned).map(&mut |i| variables[*i].clone())
    }
    /// Whether this is a conjunction of disjunctions of literals.
    pub fn in_cnf(&self) -> bool {
        fn literal<V>(e: &Expression<V>) -> bool {
            match e {
                Expression::Variable(_) => true,
                Expression::Not(inner) => matches!(**inner, Expression::Variable(_)),
                _ => false,
            }
        }
        fn clause<V>(e: &Expression<V>) -> bool {
            match e {
                Expression::Or(left, right) => clause(left) && clause(right),
                e => literal(e),
            }
        }
        match self {
            Expression::Const(_) => true,
            Expression::And(left, right) => {
                let part = |e: &Self| !matches!(e, Expression::Const(_)) && e.in_cnf();
                part(left) && part(right)
            }
            e => clause(e),
        }
    }
    /// An equivalent expression in conjunctive normal form. Its size can be exponential in the
    /// size of this expression; [`crate::Formula`] does not have that problem.
    pub fn to_cnf(&self) -> Self {
        let mut variables = vec![];
        let interned = self.intern(&mut variables);
        crate::simplify::to_cnf(&interned).map(&mut |i| variables[*i].clone())
    }

    /// Replaces variables with their index in `variables`, adding the ones that are missing.
    pub(crate) fn intern(&self, variables: &mut Vec<V>) -> Expression<usize> {
        self.map(&mut |variable| {
            variables.iter().position(|v| v == variable).unwrap_or_else(|| {
                variables.push(variable.clone());
                variables.len() - 1
            })
        })
    }
}

impl Expression<usize> {
    pub(crate) fn used_variables(&self) -> HashSet<usize> {
        let mut used = HashSet::new();
        self.for_each_variable(&mut |v| {
            used.insert(*v);
        });
        used
    }
}
