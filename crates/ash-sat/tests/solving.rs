use ash_sat::{DecisionTree, Expression as E, Formula, Scenario, ScenarioOptions};

const VARIABLES: usize = 6;

/// A small deterministic generator (xorshift).
struct Random(u64);
impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
    fn expression(&mut self, depth: u32) -> E<usize> {
        let leaf = depth == 0 || self.below(5) == 0;
        match self.below(if leaf { 12 } else { 5 }) {
            0 if leaf => E::Const(self.below(2) == 0),
            _ if leaf => E::var(self.below(VARIABLES as u64) as usize),
            0 => self.expression(depth - 1).not(),
            1 | 2 => self.expression(depth - 1).and(self.expression(depth - 1)),
            _ => self.expression(depth - 1).or(self.expression(depth - 1)),
        }
    }
}
fn assignments() -> impl Iterator<Item = u32> {
    0..1 << VARIABLES
}
fn value(bits: u32) -> impl Fn(&usize) -> bool {
    move |variable| bits >> variable & 1 == 1
}
fn matches(scenario: &Scenario<usize>, bits: u32) -> bool {
    scenario.iter().all(|(variable, wanted)| value(bits)(variable) == *wanted)
}

#[test]
fn normal_forms_are_equivalent() {
    let mut random = Random(1);
    for _ in 0..3000 {
        let expression = random.expression(4);
        let simplified = expression.simplify();
        let cnf = expression.to_cnf();
        assert!(cnf.in_cnf(), "{cnf:?}");
        for bits in assignments() {
            let expected = expression.eval(&value(bits));
            assert_eq!(simplified.eval(&value(bits)), expected, "{expression:?}");
            assert_eq!(cnf.eval(&value(bits)), expected, "{expression:?}");
        }
        assert_eq!(simplified.simplify(), simplified, "{expression:?}");
    }
}

#[test]
fn satisfiability_matches_brute_force() {
    let mut random = Random(2);
    for round in 0..5000 {
        let expression = random.expression(3 + round % 4);
        let formula = Formula::from_expression(&expression);
        let expected = assignments().any(|bits| expression.eval(&value(bits)));
        assert_eq!(formula.is_satisfiable(), expected, "{expression:?}");
        let solution = formula.solve();
        assert_eq!(solution.is_some(), expected);
        if let Some(solution) = solution {
            let lookup = |v: &usize| solution.iter().any(|(s, value)| s == v && *value);
            assert!(expression.eval(&lookup), "{expression:?} {solution:?}");
        }
    }
}

#[test]
fn random_clauses_match_brute_force() {
    let mut random = Random(3);
    let count = 10;
    let mut unsatisfiable = 0;
    for _ in 0..1500 {
        let clauses: Vec<Vec<(usize, bool)>> = (0..42)
            .map(|_| (0..3).map(|_| (random.below(count) as usize, random.below(2) == 0)).collect())
            .collect();
        let literal = |(variable, sign): &(usize, bool)| {
            if *sign { E::var(*variable) } else { E::var(*variable).not() }
        };
        let expression = E::all(clauses.iter().map(|c| E::any(c.iter().map(literal))));
        let expected = (0..1u32 << count).any(|bits| expression.eval(&value(bits)));
        unsatisfiable += !expected as usize;
        assert_eq!(Formula::from_expression(&expression).is_satisfiable(), expected);
    }
    assert!((100..1400).contains(&unsatisfiable));
}

/// Pigeons that do not fit into their holes need a lot of conflict analysis.
#[test]
fn pigeon_holes() {
    let holes = 6;
    let fits = |pigeons: usize| {
        let each_somewhere =
            E::all((0..pigeons).map(|p| E::any((0..holes).map(|h| E::var((p, h))))));
        let no_sharing =
            E::all((0..holes).map(|h| {
                E::at_most_one(&(0..pigeons).map(|p| E::var((p, h))).collect::<Vec<_>>())
            }));
        Formula::from_expression(&each_somewhere.and(no_sharing)).is_satisfiable()
    };
    assert!(fits(holes));
    assert!(!fits(holes + 1));
}

#[test]
fn scenarios_cover_the_formula() {
    let mut random = Random(4);
    for _ in 0..3000 {
        let expression = random.expression(4);
        let formula = Formula::from_expression(&expression);
        let scenarios = formula.satisfying_scenarios(&ScenarioOptions::default());
        for bits in assignments() {
            let expected = expression.eval(&value(bits));
            let covered = scenarios.iter().any(|s| matches(s, bits));
            assert_eq!(covered, expected, "{expression:?} {scenarios:?}");
        }
        // Nothing in a scenario is superfluous.
        for scenario in &scenarios {
            for index in 0..scenario.len() {
                let mut smaller = scenario.clone();
                smaller.remove(index);
                assert!(
                    assignments()
                        .any(|bits| matches(&smaller, bits) && !expression.eval(&value(bits)))
                );
            }
        }
    }
}

#[test]
fn scenarios_respect_relations() {
    let mut random = Random(5);
    for _ in 0..1000 {
        let expression = random.expression(4);
        // 0 implies 1, and 2 conflicts with 3
        let possible = |bits: u32| {
            let value = value(bits);
            (!value(&0) || value(&1)) && !(value(&2) && value(&3))
        };
        let options = || ScenarioOptions {
            implies: Some(Box::new(|a, b| (*a, *b) == (0, 1))),
            conflicts: Some(Box::new(|a, b| (*a, *b) == (2, 3))),
            sorter: None,
        };
        let formula = Formula::from_expression(&expression);
        let scenarios = formula.satisfying_scenarios(&options());
        let tree = formula.decision_tree(&options());
        for bits in assignments().filter(|bits| possible(*bits)) {
            let expected = expression.eval(&value(bits));
            assert_eq!(scenarios.iter().any(|s| matches(s, bits)), expected, "{expression:?}");
            assert_eq!(decide(&tree, bits), expected, "{expression:?}");
        }
        for scenario in scenarios {
            assert!(!(scenario.contains(&(0, true)) && scenario.contains(&(1, true))));
            assert!(!(scenario.contains(&(2, true)) && scenario.contains(&(3, false))));
        }
    }
}
fn decide(tree: &DecisionTree<usize>, bits: u32) -> bool {
    match tree {
        DecisionTree::Leaf(result) => *result,
        DecisionTree::Decision { variable, if_false, if_true } => {
            decide(if value(bits)(variable) { if_true } else { if_false }, bits)
        }
    }
}

fn scenarios(
    expression: E<&'static str>,
    options: ScenarioOptions<'_, &'static str>,
) -> Vec<Vec<(&'static str, bool)>> {
    Formula::from_expression(&expression).satisfying_scenarios(&options)
}

#[test]
fn simple_scenarios() {
    let v = |name| E::var(name);
    let default = ScenarioOptions::default;
    assert_eq!(scenarios(v("a").or(v("b")), default()), [vec![("a", true)], vec![("b", true)]]);
    assert_eq!(scenarios(v("a").and(v("b")), default()), [vec![("a", true), ("b", true)]]);
    assert_eq!(scenarios(v("a").and(v("a").not()), default()), Vec::<Vec<_>>::new());
    assert_eq!(scenarios(v("a").or(v("a").not()), default()), [vec![]]);
    // The condition of a policy, and its check
    assert_eq!(
        scenarios(v("special").implies(v("allowed")).and(v("owner")), default()),
        [vec![("allowed", true), ("owner", true)], vec![("special", false), ("owner", true)]]
    );
}

#[test]
fn sorter_decides_the_order() {
    let options =
        ScenarioOptions::<&str> { sorter: Some(Box::new(|a, b| b.cmp(a))), ..Default::default() };
    assert_eq!(
        scenarios(E::var("a").or(E::var("b")), options),
        [vec![("b", true)], vec![("a", true)]]
    );
}

#[test]
fn decision_trees() {
    let formula = Formula::from_expression(&E::var("a").and(E::var("b")));
    let leaf = |value| Box::new(DecisionTree::Leaf(value));
    assert_eq!(
        formula.decision_tree(&ScenarioOptions::default()),
        DecisionTree::Decision {
            variable: "a",
            if_false: leaf(false),
            if_true: Box::new(DecisionTree::Decision {
                variable: "b",
                if_false: leaf(false),
                if_true: leaf(true),
            }),
        }
    );
}

#[test]
fn clauses() {
    let formula = Formula::from_expression(&E::var("a").or(E::var("b").not()).and(E::var("c")));
    assert_eq!(formula.variables(), ["a", "b", "c"]);
    assert_eq!(formula.clauses(), [vec![1, -2], vec![3]]);
    // Alternatives between conjunctions do not multiply.
    let pairs = (0..40).map(|i| E::var(i * 2).and(E::var(i * 2 + 1)));
    let formula = Formula::from_expression(&E::any(pairs));
    assert!(formula.clauses().len() < 100);
    assert!(formula.is_satisfiable());
}
