use crate::Expression;
use crate::solver::{Literal, Solver};

/// An expression prepared for solving: clauses over numbered variables.
///
/// Sub expressions that would make the clauses grow exponentially are represented by auxiliary
/// variables, which have higher numbers than the ones of the expression.
#[derive(Clone, Debug)]
pub struct Formula<V> {
    pub(crate) variables: Vec<V>,
    pub(crate) expression: Expression<usize>,
    pub(crate) encoding: Encoding,
}

/// Clauses that can be satisfied if and only if an expression can.
#[derive(Clone, Debug, Default)]
pub(crate) struct Encoding {
    pub variables: usize,
    pub clauses: Vec<Vec<Literal>>,
}

impl Encoding {
    pub fn new(variables: usize, expression: &Expression<usize>, sign: bool) -> Self {
        let mut encoding = Encoding { variables, clauses: vec![] };
        encoding.require(expression, sign);
        encoding
    }
    pub fn solver(&self) -> Solver {
        Solver::new(self.variables, &self.clauses)
    }
    /// Adds clauses that make `expression` have the value `sign`.
    fn require(&mut self, expression: &Expression<usize>, sign: bool) {
        match expression {
            Expression::Not(inner) => self.require(inner, !sign),
            Expression::And(left, right) if sign => {
                self.require(left, sign);
                self.require(right, sign);
            }
            Expression::Or(left, right) if !sign => {
                self.require(left, sign);
                self.require(right, sign);
            }
            expression => {
                let mut clause = vec![];
                if self.alternatives(expression, sign, &mut clause) {
                    self.clauses.push(clause);
                }
            }
        }
    }
    /// Collects literals of which at least one is true when `expression` has the value `sign`.
    /// Returns false when it always has that value.
    fn alternatives(
        &mut self,
        expression: &Expression<usize>,
        sign: bool,
        clause: &mut Vec<Literal>,
    ) -> bool {
        match expression {
            Expression::Const(value) => *value != sign,
            Expression::Variable(variable) => {
                clause.push(Literal::new(*variable, sign));
                true
            }
            Expression::Not(inner) => self.alternatives(inner, !sign, clause),
            Expression::Or(left, right) if sign => {
                self.alternatives(left, sign, clause) && self.alternatives(right, sign, clause)
            }
            Expression::And(left, right) if !sign => {
                self.alternatives(left, sign, clause) && self.alternatives(right, sign, clause)
            }
            conjunction => {
                let auxiliary = self.variables;
                self.variables += 1;
                clause.push(Literal::new(auxiliary, true));
                let start = self.clauses.len();
                self.require(conjunction, sign);
                for clause in &mut self.clauses[start..] {
                    // Clauses of nested auxiliary variables already are conditional, but adding
                    // the condition of the outer one does no harm.
                    clause.push(Literal::new(auxiliary, false));
                }
                true
            }
        }
    }
}

impl<V: Clone + PartialEq> Formula<V> {
    pub fn from_expression(expression: &Expression<V>) -> Self {
        let mut variables = vec![];
        let interned = expression.intern(&mut variables);
        Formula::from_interned(variables, interned)
    }
    pub(crate) fn from_interned(variables: Vec<V>, expression: Expression<usize>) -> Self {
        let encoding = Encoding::new(variables.len(), &expression, true);
        Formula { variables, expression, encoding }
    }
    pub fn to_expression(&self) -> Expression<V> {
        self.expression.map(&mut |i| self.variables[*i].clone())
    }
    /// The variables. The one at index `i` has the number `i + 1` in the clauses.
    pub fn variables(&self) -> &[V] {
        &self.variables
    }
    /// The clauses in DIMACS style: every clause needs one of its literals to be true, and a
    /// negative number is a negated variable.
    pub fn clauses(&self) -> Vec<Vec<i64>> {
        let number = |l: &Literal| {
            let variable = l.variable() as i64 + 1;
            if l.is_positive() { variable } else { -variable }
        };
        self.encoding.clauses.iter().map(|c| c.iter().map(number).collect()).collect()
    }
    /// Whether any assignment makes the formula true.
    pub fn is_satisfiable(&self) -> bool {
        self.encoding.solver().solve(&[])
    }
    /// An assignment that makes the formula true. Prefers true over false, for the variables that
    /// appear first.
    pub fn solve(&self) -> Option<Vec<(V, bool)>> {
        let mut solver = self.encoding.solver();
        solver.solve(&[]).then(|| {
            let value = |i| solver.value(Literal::new(i, true)) == Some(true);
            self.variables.iter().enumerate().map(|(i, v)| (v.clone(), value(i))).collect()
        })
    }
}
