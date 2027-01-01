// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reachability — an iterative DFS from the entry block (not a dataflow fixpoint).

use rustc_hash::FxHashSet;

use vlie_hir_queries::ExprId;

use crate::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp};

/// The set of blocks reachable from [`Cfg::entry`].
pub fn reachable_blocks<'db>(cfg: &Cfg<'db>) -> FxHashSet<BasicBlockId<'db>> {
    blocks_reached_through(cfg, |_| true)
}

/// The blocks that lead on from [`Cfg::entry`] through blocks `enters`
/// accepts, the entry included.
fn blocks_reached_through<'db>(
    cfg: &Cfg<'db>,
    enters: impl Fn(&BasicBlock<'db>) -> bool,
) -> FxHashSet<BasicBlockId<'db>> {
    let mut seen = FxHashSet::default();
    let mut stack = vec![cfg.entry];
    seen.insert(cfg.entry);
    while let Some(b) = stack.pop() {
        for s in cfg.successors(b) {
            if enters(&cfg.blocks[s]) && seen.insert(s) {
                stack.push(s);
            }
        }
    }
    seen
}

/// The set of blocks *not* reachable from the entry — dead code.
pub fn unreachable_blocks<'db>(cfg: &Cfg<'db>) -> FxHashSet<BasicBlockId<'db>> {
    let reachable = reachable_blocks(cfg);
    cfg.blocks
        .iter()
        .map(|(id, _)| id)
        .filter(|id| !reachable.contains(id))
        .collect()
}

/// Unreachable-code result: the dead blocks and the expressions lowered into
/// them (for attaching diagnostics to source ranges via the body source map).
#[derive(Debug, Clone, Default)]
pub struct UnreachableResult<'db> {
    pub blocks: FxHashSet<BasicBlockId<'db>>,
    pub exprs: Vec<ExprId<'db>>,
}

/// Compute unreachable blocks and the expressions they contain.
pub fn unreachable_code<'db>(cfg: &Cfg<'db>) -> UnreachableResult<'db> {
    let blocks = unreachable_blocks(cfg);
    if blocks.is_empty() {
        return UnreachableResult::default();
    }
    let mut exprs: Vec<ExprId<'db>> = cfg
        .expr_block_map
        .iter()
        .filter(|(expr, block)| {
            blocks.contains(block)
                && cfg
                    .expr_copy_blocks
                    .get(expr)
                    .is_none_or(|copies| copies.iter().all(|b| blocks.contains(b)))
        })
        .map(|(expr, _)| *expr)
        .collect();
    // Deterministic order for stable diagnostics / snapshots.
    exprs.sort_by_key(|e| e.into_raw().into_u32());
    UnreachableResult { blocks, exprs }
}

/// The expressions of a Java body that no run evaluates: the
/// [unreachable](unreachable_code) ones, and those only an edge that a
/// constant rules out leads to ([`CfgOp::Vacuous`]), which JLS 14.22 takes
/// as reachable. The body of a lambda goes with the lambda.
pub fn never_run_exprs<'db>(cfg: &Cfg<'db>) -> FxHashSet<ExprId<'db>> {
    let mut run = FxHashSet::default();
    let mut left = FxHashSet::default();
    let mut graphs = vec![(cfg, true)];
    while let Some((cfg, runs)) = graphs.pop() {
        let entered = if runs {
            blocks_reached_through(cfg, |block| !block.ops.contains(&CfgOp::Vacuous))
        } else {
            FxHashSet::default()
        };
        let copies = cfg
            .expr_copy_blocks
            .iter()
            .flat_map(|(expr, blocks)| blocks.iter().map(move |block| (expr, block)));
        for (expr, block) in cfg.expr_block_map.iter().chain(copies) {
            if entered.contains(block) {
                run.insert(*expr);
            } else {
                left.insert(*expr);
            }
        }
        for nested in &cfg.nested {
            graphs.push((&nested.graph, run.contains(&nested.lambda)));
        }
    }
    // One copy of a `finally` body can run where another can't.
    left.retain(|expr| !run.contains(expr));
    left
}
