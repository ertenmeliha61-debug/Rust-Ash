use crate::Expression;
use crate::formula::{Encoding, Formula};
use crate::solver::Literal;
use std::cmp::Ordering;

/// One way to satisfy a formula: the variables that matter with the value they need.
pub type Scenario<V> = Vec<(V, bool)>;

type Relation<'a, V> = Box<dyn Fn(&V, &V) -> bool + 'a>;
type Sorter<'a, V> = Box<dyn Fn(&V, &V) -> Ordering + 'a>;

/// What is known about the variables of a formula.
pub struct ScenarioOptions<'a, V> {
    /// The order of the variables: scenarios list the variables in this order, and prefer to use
    /// the ones that come first. Defaults to the order of appearance.
    pub sorter: Option<Sorter<'a, V>>,
    /// Whether two variables can never be true at the same time.
    pub conflicts: Option<Relation<'a, V>>,
    /// Whether the first variable being true means that the second one is true too.
    pub implies: Option<Relation<'a, V>>,
}
impl<V> Default for ScenarioOptions<'_, V> {
    fn default() -> Self {
        ScenarioOptions { sorter: None, conflicts: None, implies: None }
    }
}

/// A formula as nested decisions. `Leaf` is the value of the formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionTree<V> {
    Leaf(bool),
    Decision { variable: V, if_false: Box<DecisionTree<V>>, if_true: Box<DecisionTree<V>> },
}

/// A formula with sorted variables, and clauses for how the variables relate to each other.
struct Problem<V> {
    formula: Formula<V>,
    relations: Vec<Vec<Literal>>,
}

impl<V: Clone + PartialEq> Formula<V> {
    /// The ways to make the formula true.
    ///
    /// The formula is true exactly when at least one of the scenarios holds. No scenario contains
    /// anything that is not needed, or that follows from the rest of it. The result is empty when
    /// the formula is never true, and a single empty scenario when it is always true.
    pub fn satisfying_scenarios(&self, options: &ScenarioOptions<'_, V>) -> Vec<Scenario<V>> {
        let Problem { formula, relations } = self.prepare(options);
        let count = formula.variables.len();
        let mut models = formula.encoding.solver();
        let mut counter_examples = Encoding::new(count, &formula.expression, false).solver();
        for clause in &relations {
            models.add_clause(clause);
            counter_examples.add_clause(clause);
        }

        let mut scenarios = vec![];
        while models.solve(&[]) {
            let mut scenario: Vec<Literal> = (0..count)
                .map(|i| Literal::new(i, models.value(Literal::new(i, true)) == Some(true)))
                .collect();
            // Leave out what is not needed, first the variables that have to be false, then the
            // ones that come last.
            for positive in [false, true] {
                for variable in (0..count).rev() {
                    let literal = Literal::new(variable, positive);
                    if let Some(position) = scenario.iter().position(|l| *l == literal) {
                        scenario.remove(position);
                        let sufficient = holds(&formula.expression, &scenario)
                            || !counter_examples.solve(&scenario);
                        if !sufficient {
                            scenario.insert(position, literal);
                        }
                    }
                }
            }
            let excluded: Vec<Literal> = scenario.iter().map(|l| !*l).collect();
            models.add_clause(&excluded);
            scenarios.push(
                scenario
                    .into_iter()
                    .map(|l| (formula.variables[l.variable()].clone(), l.is_positive()))
                    .collect(),
            );
        }
        scenarios
    }

    /// Decides the variables one after the other, in the order of the sorter. Variables that do
    /// not matter are left out.
    pub fn decision_tree(&self, options: &ScenarioOptions<'_, V>) -> DecisionTree<V> {
        let Problem { formula, relations } = self.prepare(options);
        let encoding = |sign| {
            let mut solver =
                Encoding::new(formula.variables.len(), &formula.expression, sign).solver();
            relations.iter().for_each(|clause| solver.add_clause(clause));
            solver
        };
        let (mut satisfied, mut violated) = (encoding(true), encoding(false));
        fn build<V: Clone + PartialEq>(
            variables: &[V],
            decided: &mut Vec<Literal>,
            can_be: &mut dyn FnMut(bool, &[Literal]) -> bool,
        ) -> DecisionTree<V> {
            if !can_be(true, decided) {
                return DecisionTree::Leaf(false);
            }
            if !can_be(false, decided) {
                return DecisionTree::Leaf(true);
            }
            let index = decided.len();
            let mut branch = |value| {
                decided.push(Literal::new(index, value));
                let possible = can_be(true, decided) || can_be(false, decided);
                let tree = possible.then(|| build(variables, decided, can_be));
                decided.pop();
                tree
            };
            match (branch(false), branch(true)) {
                (Some(if_false), Some(if_true)) if if_false != if_true => DecisionTree::Decision {
                    variable: variables[index].clone(),
                    if_false: Box::new(if_false),
                    if_true: Box::new(if_true),
                },
                (Some(tree), _) | (None, Some(tree)) => tree,
                (None, None) => DecisionTree::Leaf(false),
            }
        }
        build(&formula.variables, &mut vec![], &mut |sign, decided| {
            if sign { satisfied.solve(decided) } else { violated.solve(decided) }
        })
    }

    fn prepare(&self, options: &ScenarioOptions<'_, V>) -> Problem<V> {
        // Only the variables that are left after simplification can matter.
        let expression = crate::simplify::simplify(&self.expression);
        let used = expression.used_variables();
        let mut order: Vec<usize> =
            (0..self.variables.len()).filter(|i| used.contains(i)).collect();
        if let Some(sorter) = &options.sorter {
            order.sort_by(|a, b| sorter(&self.variables[*a], &self.variables[*b]));
        }
        let expression = expression.map(&mut |variable| {
            order.iter().position(|o| o == variable).expect("every used variable is in the order")
        });
        let variables: Vec<V> = order.iter().map(|i| self.variables[*i].clone()).collect();

        let mut relations = vec![];
        for (left, left_variable) in variables.iter().enumerate() {
            for (right, right_variable) in variables.iter().enumerate() {
                if left == right {
                    continue;
                }
                let holds = |relation: &Option<Relation<'_, V>>| {
                    relation.as_ref().is_some_and(|r| r(left_variable, right_variable))
                };
                if holds(&options.conflicts) {
                    relations.push(vec![Literal::new(left, false), Literal::new(right, false)]);
                }
                if holds(&options.implies) {
                    relations.push(vec![Literal::new(left, false), Literal::new(right, true)]);
                }
            }
        }
        Problem { formula: Formula::from_interned(variables, expression), relations }
    }
}

fn holds(expression: &Expression<usize>, scenario: &[Literal]) -> bool {
    let value = |variable: &usize| {
        scenario.iter().find(|l| l.variable() == *variable).map(|l| l.is_positive())
    };
    expression.partial_eval(&value) == Some(true)
}
