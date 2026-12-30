//! A small conflict driven (CDCL) solver with watched literals.
//!
//! Decisions are made in the order of the variables, and try `true` first, so that the models it
//! finds are predictable.

/// A variable with a sign: `variable * 2`, plus one when negated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Literal(u32);
impl Literal {
    pub fn new(variable: usize, positive: bool) -> Self {
        Literal((variable as u32) << 1 | !positive as u32)
    }
    pub fn variable(self) -> usize {
        (self.0 >> 1) as usize
    }
    pub fn is_positive(self) -> bool {
        self.0 & 1 == 0
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}
impl std::ops::Not for Literal {
    type Output = Literal;
    fn not(self) -> Literal {
        Literal(self.0 ^ 1)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Solver {
    clauses: Vec<Vec<Literal>>,
    /// For every literal, the clauses that watch it. The first two literals of a clause are
    /// watched, and at least one of them is not false, unless the clause is satisfied.
    watches: Vec<Vec<usize>>,
    values: Vec<Option<bool>>,
    levels: Vec<usize>,
    /// The clause that forced the value of a variable.
    reasons: Vec<Option<usize>>,
    trail: Vec<Literal>,
    level_starts: Vec<usize>,
    /// The part of the trail that was propagated.
    propagated: usize,
    /// Set when the clauses contradict each other without any assumption.
    contradiction: bool,
}

impl Solver {
    pub fn new(variables: usize, clauses: &[Vec<Literal>]) -> Self {
        let mut solver = Solver::default();
        solver.reserve(variables);
        clauses.iter().for_each(|clause| solver.add_clause(clause));
        solver
    }
    fn reserve(&mut self, variables: usize) {
        if variables > self.values.len() {
            self.values.resize(variables, None);
            self.levels.resize(variables, 0);
            self.reasons.resize(variables, None);
            self.watches.resize(variables * 2, vec![]);
        }
    }
    pub fn value(&self, literal: Literal) -> Option<bool> {
        self.values[literal.variable()].map(|v| v == literal.is_positive())
    }
    fn level(&self) -> usize {
        self.level_starts.len()
    }

    pub fn add_clause(&mut self, clause: &[Literal]) {
        self.backtrack(0);
        self.reserve(clause.iter().map(|l| l.variable() + 1).max().unwrap_or(0));
        let mut clause = clause.to_vec();
        clause.sort();
        clause.dedup();
        let tautology = clause.windows(2).any(|w| w[0].variable() == w[1].variable());
        if tautology || clause.iter().any(|l| self.value(*l) == Some(true)) {
            return;
        }
        clause.retain(|l| self.value(*l).is_none());
        match clause[..] {
            [] => self.contradiction = true,
            [literal] => self.assign(literal, None),
            _ => {
                self.attach(clause);
            }
        }
    }
    fn attach(&mut self, clause: Vec<Literal>) -> usize {
        let id = self.clauses.len();
        self.watches[clause[0].index()].push(id);
        self.watches[clause[1].index()].push(id);
        self.clauses.push(clause);
        id
    }

    fn assign(&mut self, literal: Literal, reason: Option<usize>) {
        let variable = literal.variable();
        self.values[variable] = Some(literal.is_positive());
        self.levels[variable] = self.level();
        self.reasons[variable] = reason;
        self.trail.push(literal);
    }
    fn backtrack(&mut self, level: usize) {
        if self.level() > level {
            let start = self.level_starts[level];
            for literal in self.trail.drain(start..) {
                self.values[literal.variable()] = None;
            }
            self.level_starts.truncate(level);
            self.propagated = start;
        }
    }
    fn decide(&mut self, literal: Literal) {
        self.level_starts.push(self.trail.len());
        self.assign(literal, None);
    }

    /// Assigns everything that follows from the current assignment. Returns a clause that became
    /// false, if there is one.
    fn propagate(&mut self) -> Option<usize> {
        while let Some(&literal) = self.trail.get(self.propagated) {
            self.propagated += 1;
            let falsified = !literal;
            let watching = std::mem::take(&mut self.watches[falsified.index()]);
            let mut kept = Vec::with_capacity(watching.len());
            let mut conflict = None;
            for (position, &id) in watching.iter().enumerate() {
                let clause = &mut self.clauses[id];
                if clause[0] == falsified {
                    clause.swap(0, 1);
                }
                let value = |l: Literal| self.values[l.variable()].map(|v| v == l.is_positive());
                let first = clause[0];
                if value(first) == Some(true) {
                    kept.push(id);
                    continue;
                }
                if let Some(other) = (2..clause.len()).find(|&i| value(clause[i]) != Some(false)) {
                    clause.swap(1, other);
                    self.watches[clause[1].index()].push(id);
                    continue;
                }
                kept.push(id);
                if value(first) == Some(false) {
                    kept.extend(&watching[position + 1..]);
                    conflict = Some(id);
                    break;
                }
                self.assign(first, Some(id));
            }
            self.watches[falsified.index()] = kept;
            if conflict.is_some() {
                return conflict;
            }
        }
        None
    }

    /// Derives a clause that rules out the cause of a conflict, with the literal to assign next
    /// at the front, and the level to return to.
    fn analyze(&self, conflict: usize) -> (Vec<Literal>, usize) {
        let mut seen = vec![false; self.values.len()];
        let mut learned = vec![];
        let mut open = 0;
        let mut position = self.trail.len();
        let mut reason = conflict;
        let mut implied: Option<Literal> = None;
        loop {
            for &literal in &self.clauses[reason] {
                let variable = literal.variable();
                if Some(literal) == implied || seen[variable] || self.levels[variable] == 0 {
                    continue;
                }
                seen[variable] = true;
                if self.levels[variable] == self.level() {
                    open += 1;
                } else {
                    learned.push(literal);
                }
            }
            let literal = loop {
                position -= 1;
                if seen[self.trail[position].variable()] {
                    break self.trail[position];
                }
            };
            open -= 1;
            if open == 0 {
                learned.insert(0, !literal);
                break;
            }
            implied = Some(literal);
            reason = self.reasons[literal.variable()].expect("only the decision has no reason");
        }
        // The second watched literal has to be one of the level that is returned to.
        let level = match (1..learned.len()).max_by_key(|&i| self.levels[learned[i].variable()]) {
            Some(highest) => {
                learned.swap(1, highest);
                self.levels[learned[1].variable()]
            }
            None => 0,
        };
        (learned, level)
    }

    /// Whether the clauses can be satisfied together with the assumptions. The assignment is then
    /// available through [`Solver::value`] until the next change.
    pub fn solve(&mut self, assumptions: &[Literal]) -> bool {
        self.reserve(assumptions.iter().map(|l| l.variable() + 1).max().unwrap_or(0));
        self.backtrack(0);
        let mut next = 0;
        while !self.contradiction {
            if let Some(conflict) = self.propagate() {
                if self.level() == 0 {
                    self.contradiction = true;
                    break;
                }
                let (learned, level) = self.analyze(conflict);
                self.backtrack(level);
                next = 0;
                let literal = learned[0];
                let reason = (learned.len() > 1).then(|| self.attach(learned));
                self.assign(literal, reason);
            } else if let Some(&assumption) = assumptions.get(self.level()) {
                match self.value(assumption) {
                    Some(false) => return false,
                    Some(true) => self.level_starts.push(self.trail.len()),
                    None => self.decide(assumption),
                }
            } else {
                while next < self.values.len() && self.values[next].is_some() {
                    next += 1;
                }
                if next == self.values.len() {
                    return true;
                }
                self.decide(Literal::new(next, true));
            }
        }
        false
    }
}
