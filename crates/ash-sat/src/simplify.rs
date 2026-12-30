//! Rewriting of expressions whose variables are numbers.

use crate::Expression;

/// Negation normal form with flattened operators.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    Const(bool),
    Literal(usize, bool),
    /// A conjunction when the flag is set, otherwise a disjunction.
    Many(bool, Vec<Node>),
}

pub(crate) fn simplify(expression: &Expression<usize>) -> Expression<usize> {
    to_expression(reduce(to_node(expression, true)))
}

pub(crate) fn to_cnf(expression: &Expression<usize>) -> Expression<usize> {
    let mut clauses: Vec<Vec<(usize, bool)>> = vec![];
    for mut clause in clauses_of(&reduce(to_node(expression, true))) {
        clause.sort();
        clause.dedup();
        let tautology = clause.windows(2).any(|w| w[0].0 == w[1].0);
        let subset = |a: &[(usize, bool)], b: &[(usize, bool)]| a.iter().all(|l| b.contains(l));
        if !tautology && !clauses.iter().any(|c| subset(c, &clause)) {
            clauses.retain(|c| !subset(&clause, c));
            clauses.push(clause);
        }
    }
    Expression::all(clauses.into_iter().map(|clause| {
        Expression::any(clause.into_iter().map(|(v, sign)| to_expression(Node::Literal(v, sign))))
    }))
}

fn clauses_of(node: &Node) -> Vec<Vec<(usize, bool)>> {
    match node {
        Node::Const(true) => vec![],
        Node::Const(false) => vec![vec![]],
        Node::Literal(variable, sign) => vec![vec![(*variable, *sign)]],
        Node::Many(true, children) => children.iter().flat_map(clauses_of).collect(),
        Node::Many(false, children) => children.iter().fold(vec![vec![]], |product, child| {
            let clauses = clauses_of(child);
            product
                .iter()
                .flat_map(|left| clauses.iter().map(|right| [&left[..], right].concat()))
                .collect()
        }),
    }
}

fn to_node(expression: &Expression<usize>, sign: bool) -> Node {
    match expression {
        Expression::Const(value) => Node::Const(*value == sign),
        Expression::Variable(variable) => Node::Literal(*variable, sign),
        Expression::Not(inner) => to_node(inner, !sign),
        Expression::And(left, right) => {
            Node::Many(sign, vec![to_node(left, sign), to_node(right, sign)])
        }
        Expression::Or(left, right) => {
            Node::Many(!sign, vec![to_node(left, sign), to_node(right, sign)])
        }
    }
}

fn to_expression(node: Node) -> Expression<usize> {
    match node {
        Node::Const(value) => Expression::Const(value),
        Node::Literal(variable, true) => Expression::Variable(variable),
        Node::Literal(variable, false) => Expression::Variable(variable).not(),
        Node::Many(true, children) => Expression::all(children.into_iter().map(to_expression)),
        Node::Many(false, children) => Expression::any(children.into_iter().map(to_expression)),
    }
}

fn reduce(node: Node) -> Node {
    let Node::Many(and, children) = node else { return node };
    let mut children = flatten(and, children.into_iter().map(reduce).collect());
    loop {
        // `!and` as a constant decides the result, `and` as a constant has no influence.
        if children.contains(&Node::Const(!and)) {
            return Node::Const(!and);
        }
        children.retain(|c| *c != Node::Const(and));
        dedup(&mut children);
        if assume_literals(and, &mut children) || absorb(&mut children) || merge(and, &mut children)
        {
            children = flatten(and, children);
            continue;
        }
        return match children.len() {
            0 => Node::Const(and),
            1 => children.remove(0),
            _ => Node::Many(and, children),
        };
    }
}

fn flatten(and: bool, children: Vec<Node>) -> Vec<Node> {
    let mut flat = Vec::with_capacity(children.len());
    for child in children {
        match child {
            Node::Many(inner, nested) if inner == and => flat.extend(nested),
            child => flat.push(child),
        }
    }
    flat
}

fn dedup(nodes: &mut Vec<Node>) {
    let mut kept: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes.drain(..) {
        if !kept.contains(&node) {
            kept.push(node);
        }
    }
    *nodes = kept;
}

/// In `a and X`, `X` only matters when `a` is true, and in `a or X` when it is false. So the
/// literals among the children have a known value in all of the others.
fn assume_literals(and: bool, children: &mut [Node]) -> bool {
    let mut changed = false;
    for index in 0..children.len() {
        let Node::Literal(variable, sign) = children[index] else { continue };
        for (other, child) in children.iter_mut().enumerate() {
            if other != index && mentions(child, variable) {
                let node = std::mem::replace(child, Node::Const(and));
                *child = reduce(substitute(node, variable, sign == and));
                changed = true;
            }
        }
    }
    changed
}

fn mentions(node: &Node, variable: usize) -> bool {
    match node {
        Node::Const(_) => false,
        Node::Literal(v, _) => *v == variable,
        Node::Many(_, children) => children.iter().any(|c| mentions(c, variable)),
    }
}

fn substitute(node: Node, variable: usize, value: bool) -> Node {
    match node {
        Node::Literal(v, sign) if v == variable => Node::Const(sign == value),
        Node::Many(and, children) => {
            Node::Many(and, children.into_iter().map(|c| substitute(c, variable, value)).collect())
        }
        node => node,
    }
}

/// The operands of a child with the opposite operator, or the child itself.
fn operands(node: &Node) -> &[Node] {
    match node {
        Node::Many(_, children) => children,
        node => std::slice::from_ref(node),
    }
}

/// `(a or b) and (a or b or c)` is `a or b`.
fn absorb(children: &mut Vec<Node>) -> bool {
    let redundant = (0..children.len()).find(|&index| {
        let own = operands(&children[index]);
        children
            .iter()
            .enumerate()
            .any(|(other, node)| other != index && operands(node).iter().all(|o| own.contains(o)))
    });
    redundant.map(|index| children.remove(index)).is_some()
}

/// `(a or b) and (a or not b)` is `a`.
fn merge(and: bool, children: &mut Vec<Node>) -> bool {
    for left in 0..children.len() {
        for right in left + 1..children.len() {
            let (l, r) = (operands(&children[left]), operands(&children[right]));
            if l.len() != r.len() {
                continue;
            }
            let mut different = l.iter().filter(|n| !r.contains(n));
            let (Some(Node::Literal(variable, sign)), None) = (different.next(), different.next())
            else {
                continue;
            };
            if r.contains(&Node::Literal(*variable, !*sign)) {
                let common = l.iter().filter(|n| r.contains(n)).cloned().collect();
                children[left] = reduce(Node::Many(!and, common));
                children.remove(right);
                return true;
            }
        }
    }
    false
}
