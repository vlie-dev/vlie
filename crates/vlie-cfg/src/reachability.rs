// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reachability — an iterative DFS from the entry block (not a dataflow fixpoint).

use rustc_hash::FxHashSet;

use vlie_hir::ExprId;

use crate::cfg::{BasicBlockId, Cfg};

/// The set of blocks reachable from [`Cfg::entry`].
pub fn reachable_blocks<'db>(cfg: &Cfg<'db>) -> FxHashSet<BasicBlockId<'db>> {
    let mut seen = FxHashSet::default();
    let mut stack = vec![cfg.entry];
    seen.insert(cfg.entry);
    while let Some(b) = stack.pop() {
        for s in cfg.successors(b) {
            if seen.insert(s) {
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
