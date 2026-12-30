//! Chains like `a or b or c`, which can have as many operands as somebody asks for.
//!
//! Chains nest on the left side: `(a or b) or c`. Nothing depends on how they nest, since that makes no
//! difference to their result, to the order in which their operands are evaluated, or to how they are
//! shown. A chain of thousands of operands is built from small balanced trees, so that whatever
//! follows it, or just drops it, does not need more stack for a long one than for a short one.

use super::{BoolOp, Expr};
use std::sync::Arc;

/// This many operands are combined into a balanced tree.
const BLOCK: usize = 16;
/// The depth of a balanced tree with that many operands.
const BLOCK_DEPTH: usize = BLOCK.ilog2() as usize;

fn operands(expr: &Expr, op: BoolOp) -> Option<(&Arc<Expr>, &Arc<Expr>)> {
    match expr {
        Expr::Bool(own, left, right) if *own == op => Some((left, right)),
        _ => None,
    }
}
/// How often an expression nests on its left side with the same operator.
fn left_depth(mut expr: &Expr, op: BoolOp) -> usize {
    let mut depth = 0;
    while let Some((left, _)) = operands(expr, op) {
        expr = left;
        depth += 1;
    }
    depth
}

/// `left op right`, as it is, unless the chain gets long.
///
/// A long chain works like a binary counter. Its last operands are single ones. As soon as there are
/// enough of them they become a block, and two blocks of the same size are combined to a larger one.
/// So the chain consists of a few blocks, the largest first, and a few single operands.
pub(crate) fn append(op: BoolOp, left: Expr, right: Expr) -> Expr {
    let is_block = |expr: &Expr| left_depth(expr, op) >= BLOCK_DEPTH;
    // The operands after the last block, the last one first.
    let mut singles = 0;
    let mut rest = &left;
    while singles < BLOCK
        && let Some((before, last)) = operands(rest, op)
        && !is_block(last)
    {
        singles += 1;
        rest = before;
    }
    if singles < BLOCK {
        return Expr::Bool(op, Arc::new(left), Arc::new(right));
    }

    let mut rest = Arc::new(left);
    let mut taken = Vec::with_capacity(BLOCK);
    while taken.len() < BLOCK
        && let Some((before, last)) = operands(&rest, op)
    {
        taken.push(last.clone());
        rest = before.clone();
    }
    let is_first = operands(&rest, op).is_none();
    if is_first {
        // Whatever a block follows is a chain as well, like in everything that is made step by step.
        taken.push(rest.clone());
    }
    taken.reverse();
    let mut block = balanced(op, &taken).expect("there are operands");
    if is_first {
        return Expr::Bool(op, block, Arc::new(right));
    }
    let mut depth = BLOCK_DEPTH;
    while let Some((before, last)) = operands(&rest, op)
        && is_block(last)
        && left_depth(last, op) <= depth
    {
        block = Arc::new(Expr::Bool(op, last.clone(), block));
        rest = before.clone();
        depth += 1;
    }
    Expr::Bool(op, Arc::new(Expr::Bool(op, rest, block)), Arc::new(right))
}
fn balanced(op: BoolOp, operands: &[Arc<Expr>]) -> Option<Arc<Expr>> {
    match operands {
        [] => None,
        [operand] => Some(operand.clone()),
        operands => {
            let (left, right) = operands.split_at(operands.len().div_ceil(2));
            Some(Arc::new(Expr::Bool(op, balanced(op, left)?, balanced(op, right)?)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth(expr: &Expr) -> usize {
        match expr {
            Expr::Bool(_, left, right) => 1 + depth(left).max(depth(right)),
            _ => 0,
        }
    }
    fn chain_of(count: i64) -> Expr {
        (0..count).map(Expr::from).reduce(Expr::or).unwrap()
    }

    /// Filters move an operand behind a chain that it is combined with, so this decides whether they
    /// keep the order.
    fn only_chains_are_followed_by_chains(expr: &Expr) -> bool {
        let Expr::Bool(_, left, right) = expr else { return true };
        (!matches!(**right, Expr::Bool(..)) || matches!(**left, Expr::Bool(..)))
            && only_chains_are_followed_by_chains(left)
            && only_chains_are_followed_by_chains(right)
    }

    #[test]
    fn short_chains_nest_on_the_left_side() {
        for count in 1..=BLOCK as i64 + 1 {
            let expected = (1..count).fold(Expr::from(0), |left, right| {
                Expr::Bool(BoolOp::Or, Arc::new(left), Arc::new(right.into()))
            });
            assert!(chain_of(count) == expected);
            assert_eq!(depth(&chain_of(count)), count as usize - 1);
        }
    }

    #[test]
    fn long_chains_are_shallow_and_keep_their_order() {
        for count in [17, 18, 33, 100, 1_000, 1_023, 4_097, 100_000] {
            let chain = chain_of(count);
            let expected: Vec<Expr> = (0..count).map(Expr::from).collect();
            assert!(chain.operands(BoolOp::Or).into_iter().eq(&expected), "{count}");
            assert!(depth(&chain) <= BLOCK + 2 * count.ilog2() as usize, "{count}");
            assert!(only_chains_are_followed_by_chains(&chain), "{count}");
        }
    }

    #[test]
    fn other_operators_are_operands() {
        let ands = (0..3_000).map(Expr::from).reduce(Expr::and).unwrap();
        let mixed = (0..1_000).fold(ands.clone(), |left, right| left.or(right));
        assert!(*mixed.operands(BoolOp::Or)[0] == ands);
        assert_eq!(mixed.operands(BoolOp::Or).len(), 1_001);
        assert!(depth(&mixed) < 100);
    }
}
