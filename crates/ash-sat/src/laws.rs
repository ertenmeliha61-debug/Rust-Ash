//! Simplification by rewriting single nodes until nothing changes. It follows `crux`, rule by rule,
//! because the results are shown to users.

use crate::Expression;

type E = Expression<usize>;
type Pair<'a> = (&'a E, &'a E);

pub(crate) fn simplify(expression: &E) -> E {
    let mut current = expression.clone();
    loop {
        let next = current.clone().postwalk(&mut |node| {
            let laws: [fn(&E) -> Option<E>; 11] = [
                negation,
                identity,
                annihilator,
                idempotence,
                absorption,
                associativity,
                distributivity,
                complement,
                tautology,
                consensus,
                unit_resolution,
            ];
            laws.iter().fold(node, |node, law| law(&node).unwrap_or(node))
        });
        if next == current {
            return next;
        }
        current = next;
    }
}

/// The operands of a node, when it is a conjunction (`and`) or a disjunction.
fn binary(expression: &E) -> Option<(bool, Pair<'_>)> {
    match expression {
        Expression::And(left, right) => Some((true, (left, right))),
        Expression::Or(left, right) => Some((false, (left, right))),
        _ => None,
    }
}
fn operands(and: bool, expression: &E) -> Option<Pair<'_>> {
    binary(expression).filter(|(op, _)| *op == and).map(|(_, operands)| operands)
}
fn join(and: bool, left: &E, right: &E) -> E {
    if and { left.clone().and(right.clone()) } else { left.clone().or(right.clone()) }
}
fn negated(expression: &E) -> Option<&E> {
    match expression {
        Expression::Not(inner) => Some(inner),
        _ => None,
    }
}
fn is_not(expression: &E, inner: &E) -> bool {
    negated(expression) == Some(inner)
}
fn are_complements(left: &E, right: &E) -> bool {
    is_not(left, right) || is_not(right, left)
}

fn negation(node: &E) -> Option<E> {
    match negated(node)? {
        Expression::Const(value) => Some(Expression::Const(!value)),
        Expression::Not(inner) => Some((**inner).clone()),
        _ => None,
    }
}

/// `a and true`, `a or false`
fn identity(node: &E) -> Option<E> {
    let (and, (left, right)) = binary(node)?;
    let neutral = Expression::Const(and);
    if *right == neutral { Some(left.clone()) } else { (*left == neutral).then(|| right.clone()) }
}

/// `a and false`, `a or true`
fn annihilator(node: &E) -> Option<E> {
    let (and, (left, right)) = binary(node)?;
    let result = Expression::Const(!and);
    (*left == result || *right == result).then_some(result)
}

/// The same operand several times in a chain of an operator.
fn idempotence(node: &E) -> Option<E> {
    fn gather<'a>(and: bool, node: &'a E, into: &mut Vec<&'a E>) {
        match operands(and, node) {
            Some((left, right)) => {
                gather(and, left, into);
                gather(and, right, into);
            }
            None => into.push(node),
        }
    }
    let (and, _) = binary(node)?;
    let mut all = vec![];
    gather(and, node, &mut all);
    let mut distinct: Vec<&E> = Vec::with_capacity(all.len());
    for operand in &all {
        if !distinct.contains(operand) {
            distinct.push(operand);
        }
    }
    if distinct.len() == all.len() {
        return None;
    }
    distinct.into_iter().cloned().reduce(|left, right| join(and, &left, &right))
}

/// `a and (a or b)`, `a or (a and b)`
fn absorption(node: &E) -> Option<E> {
    let (and, (left, right)) = binary(node)?;
    let contains = |chain: &E, operand: &E| {
        operands(!and, chain).is_some_and(|(l, r)| l == operand || r == operand)
    };
    if contains(right, left) {
        Some(left.clone())
    } else {
        contains(left, right).then(|| right.clone())
    }
}

/// `a and (a and b)`
fn associativity(node: &E) -> Option<E> {
    let (and, (left, right)) = binary(node)?;
    let without = |chain: &E, operand: &E| {
        let (l, r) = operands(and, chain)?;
        let other = if l == operand { r } else { (r == operand).then_some(l)? };
        Some(join(and, operand, other))
    };
    without(right, left).or_else(|| without(left, right))
}

/// `a and (not a or b)` is `a and b`
fn distributivity(node: &E) -> Option<E> {
    let (and, (left, right)) = binary(node)?;
    let (complement, rest) = operands(!and, right)?;
    are_complements(left, complement).then(|| join(and, left, rest))
}

fn complement(node: &E) -> Option<E> {
    let (and, (left, right)) = binary(node)?;
    if are_complements(left, right) {
        return Some(Expression::Const(!and));
    }
    let ((l1, l2), (r1, r2)) = (operands(!and, left)?, operands(!and, right)?);
    if l1 == r1 && is_not(r2, l2) {
        Some(l1.clone())
    } else {
        (l2 == r2 && is_not(r1, l1)).then(|| l2.clone())
    }
}

/// `a or (not a or b)`
fn tautology(node: &E) -> Option<E> {
    let (left, right) = operands(false, node)?;
    let on_the_right = operands(false, right)
        .is_some_and(|(l, r)| are_complements(left, l) || are_complements(left, r));
    let on_the_left = operands(false, left)
        .is_some_and(|(l, r)| is_not(l, right) || is_not(r, right) || is_not(right, l));
    (on_the_right || on_the_left).then_some(Expression::TRUE)
}

/// `(a or b) and (not a or c) and (b or c)`: the last part follows from the others.
fn consensus(node: &E) -> Option<E> {
    let (and, (left, third)) = binary(node)?;
    let (first, second) = operands(and, left)?;
    let part = |node| operands(!and, node);
    // Whether `redundant` is `b or c` for `positive`, `a or b`, and `negative`, `not a or c`.
    let follows = |positive: Pair<'_>, negative: Pair<'_>, redundant: Pair<'_>| {
        is_not(negative.0, positive.0) && redundant == (positive.1, negative.1)
    };
    let (one, two, three) = (part(first)?, part(second)?, part(third)?);
    if follows(one, two, three) || follows(two, one, three) {
        Some(join(and, first, second))
    } else {
        follows(two, three, one).then(|| join(and, second, third))
    }
}

/// `(not a or b) and a` is `b and a`
fn unit_resolution(node: &E) -> Option<E> {
    let (left, right) = operands(true, node)?;
    let resolve = |unit: &E, clause: &E| {
        let (literal, rest) = operands(false, clause)?;
        are_complements(unit, literal).then(|| rest.clone())
    };
    if let Some(rest) = resolve(left, right) {
        return Some(left.clone().and(rest));
    }
    resolve(right, left).map(|rest| rest.and(right.clone()))
}
