// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dominator tree and dominance frontiers.
//!
//! Implements the Cooper–Harvey–Kennedy "simple, fast dominance" algorithm
//! (immediate dominators via iterated intersection over reverse postorder),
//! plus Cytron-style dominance frontiers. These power SSA construction
//! ([`crate::ssa`]) and are reusable for loop detection and smart-cast scoping.

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cfg::{BasicBlockId, Cfg};

/// Immediate-dominator tree over the *reachable* blocks of a CFG.
#[derive(Debug, Clone)]
pub struct Dominators<'db> {
    /// Immediate dominator of each reachable block. The entry block maps to
    /// itself; unreachable blocks are absent.
    idom: ArenaMap<BasicBlockId<'db>, BasicBlockId<'db>>,
    /// Reverse-postorder index of each reachable block (used by `intersect`).
    rpo_index: ArenaMap<BasicBlockId<'db>, u32>,
}

/// Round backstop for the iterated-intersection fixpoint — far beyond what
/// any real CFG needs (the algorithm is monotone and known to converge in a
/// small number of rounds). Guards against a malformed CFG or an algorithm
/// regression looping forever instead of the IDE hanging.
const MAX_ITERATIONS: usize = 10_000;

impl<'db> Dominators<'db> {
    /// Compute the dominator tree of `cfg`.
    pub fn compute(cfg: &Cfg<'db>) -> Self {
        let rpo = cfg.rpo();
        let mut rpo_index: ArenaMap<BasicBlockId<'db>, u32> = ArenaMap::default();
        for (i, &b) in rpo.iter().enumerate() {
            rpo_index.insert(b, i as u32);
        }

        let mut idom: ArenaMap<BasicBlockId<'db>, BasicBlockId<'db>> = ArenaMap::default();
        idom.insert(cfg.entry, cfg.entry);

        let intersect = |idom: &ArenaMap<BasicBlockId<'db>, BasicBlockId<'db>>,
                         rpo_index: &ArenaMap<BasicBlockId<'db>, u32>,
                         mut a: BasicBlockId<'db>,
                         mut b: BasicBlockId<'db>|
         -> BasicBlockId<'db> {
            // Walk both fingers up the partially-built tree until they meet.
            // Higher rpo index == deeper in RPO == lower in the tree.
            let max_steps = rpo.len();
            let mut steps = 0usize;
            while a != b && steps < max_steps {
                let mut progressed = false;
                while let (Some(&ra), Some(&rb)) = (rpo_index.get(a), rpo_index.get(b))
                    && ra > rb
                    && steps < max_steps
                {
                    let Some(&next) = idom.get(a) else {
                        return a;
                    };
                    if next == a {
                        break;
                    }
                    a = next;
                    steps += 1;
                    progressed = true;
                }
                while let (Some(&ra), Some(&rb)) = (rpo_index.get(a), rpo_index.get(b))
                    && rb > ra
                    && steps < max_steps
                {
                    let Some(&next) = idom.get(b) else {
                        return b;
                    };
                    if next == b {
                        break;
                    }
                    b = next;
                    steps += 1;
                    progressed = true;
                }
                if !progressed {
                    break;
                }
            }
            a
        };

        let mut changed = true;
        let mut round = 0;
        while changed && round < MAX_ITERATIONS {
            round += 1;
            changed = false;
            // Skip the entry block (first in RPO); it dominates itself.
            for &b in rpo.iter().skip(1) {
                let mut new_idom: Option<BasicBlockId<'db>> = None;
                for &p in cfg.predecessors(b) {
                    // Only consider predecessors already processed this/last round.
                    if idom.get(p).is_some() {
                        new_idom = Some(match new_idom {
                            None => p,
                            Some(cur) => intersect(&idom, &rpo_index, p, cur),
                        });
                    }
                }
                if let Some(ni) = new_idom
                    && idom.get(b).copied() != Some(ni)
                {
                    idom.insert(b, ni);
                    changed = true;
                }
            }
        }

        Self { idom, rpo_index }
    }

    /// The immediate dominator of `block`, or `None` for the entry block and
    /// unreachable blocks.
    pub fn immediate_dominator(&self, block: BasicBlockId<'db>) -> Option<BasicBlockId<'db>> {
        match self.idom.get(block).copied() {
            Some(d) if d != block => Some(d),
            _ => None,
        }
    }

    /// Whether `a` dominates `b` (every path from entry to `b` passes through
    /// `a`). A block dominates itself.
    pub fn dominates(&self, a: BasicBlockId<'db>, b: BasicBlockId<'db>) -> bool {
        let Some(&a_rpo) = self.rpo_index.get(a) else {
            return false;
        };
        if self.idom.get(b).is_none() {
            return false;
        }
        let mut cur = b;
        loop {
            if cur == a {
                return true;
            }
            let Some(&cur_rpo) = self.rpo_index.get(cur) else {
                return false;
            };
            if cur_rpo < a_rpo {
                return false;
            }
            match self.idom.get(cur).copied() {
                Some(d) if d != cur && self.rpo_index.get(d).is_some_and(|&r| r < cur_rpo) => {
                    cur = d;
                }
                _ => return false,
            }
        }
    }

    pub(crate) fn is_reachable(&self, block: BasicBlockId<'db>) -> bool {
        self.idom.get(block).is_some()
    }
}

/// The dominance frontier of every reachable block.
///
/// `DF(b)` is the set of blocks where `b`'s dominance "ends" — the join points
/// at which a definition in `b` may need a φ-node.
#[derive(Debug, Clone, Default)]
pub struct DominanceFrontiers<'db> {
    frontiers: FxHashMap<BasicBlockId<'db>, FxHashSet<BasicBlockId<'db>>>,
}

impl<'db> DominanceFrontiers<'db> {
    /// Compute dominance frontiers from a dominator tree (Cytron et al.).
    pub fn compute(cfg: &Cfg<'db>, doms: &Dominators<'db>) -> Self {
        let mut frontiers: FxHashMap<BasicBlockId<'db>, FxHashSet<BasicBlockId<'db>>> =
            FxHashMap::default();

        for b in doms.rpo_index.iter().map(|(b, _)| b) {
            let preds = cfg.predecessors(b);
            if preds.len() < 2 {
                continue;
            }
            let idom_b = doms.idom.get(b).copied();
            for &p in preds {
                if !doms.is_reachable(p) {
                    continue;
                }
                // Walk up from each predecessor to (but not including) idom(b),
                // adding b to the frontier of every block on the way.
                let mut runner = p;
                while Some(runner) != idom_b {
                    frontiers.entry(runner).or_default().insert(b);
                    let cur_rpo = doms.rpo_index.get(runner).copied();
                    match doms.idom.get(runner).copied() {
                        Some(d)
                            if d != runner
                                && cur_rpo.is_some_and(|cr| {
                                    doms.rpo_index.get(d).is_some_and(|&dr| dr < cr)
                                }) =>
                        {
                            runner = d;
                        }
                        _ => break,
                    }
                }
            }
        }

        Self { frontiers }
    }

    /// The dominance frontier of `block`.
    pub fn frontier(
        &self,
        block: BasicBlockId<'db>,
    ) -> impl Iterator<Item = BasicBlockId<'db>> + '_ {
        self.frontiers.get(&block).into_iter().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use la_arena::{Arena, ArenaMap};
    use rustc_hash::{FxHashMap, FxHashSet};
    use smallvec::SmallVec;

    use super::*;
    use crate::cfg::{BasicBlock, Terminator, compute_predecessors};

    fn synthetic_cfg<'db>(
        blocks: Arena<BasicBlock<'db>>,
        entry: BasicBlockId<'db>,
        exit: BasicBlockId<'db>,
        predecessors: ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>>,
    ) -> Cfg<'db> {
        Cfg {
            blocks,
            entry,
            exit,
            predecessors,
            dead_predecessors: FxHashMap::default(),
            expr_block_map: FxHashMap::default(),
            expr_copy_blocks: FxHashMap::default(),
            locals: Arc::from([]),
            params: Box::new([]),
            declared_with_value: Arc::default(),
            switch_arm_blocks: Box::new([]),
            switch_no_result: Box::new([]),
            nested: Box::new([]),
            lambda_body: false,
            nonlocal_exits: Box::new([]),
        }
    }

    fn alloc_block<'db>(
        blocks: &mut Arena<BasicBlock<'db>>,
        terminator: Terminator<'db>,
        exception: Option<BasicBlockId<'db>>,
    ) -> BasicBlockId<'db> {
        blocks.alloc(BasicBlock {
            ops: SmallVec::new(),
            terminator,
            exception,
            dead_successor: None,
        })
    }

    #[test]
    fn dominates_covers_non_entry_diamond_siblings_and_unreachable_blocks() {
        let mut blocks = Arena::default();
        let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let join = alloc_block(&mut blocks, Terminator::Goto(exit), None);
        let left = alloc_block(&mut blocks, Terminator::Goto(join), None);
        let right = alloc_block(&mut blocks, Terminator::Goto(join), None);
        let mid = alloc_block(&mut blocks, Terminator::Goto(left), Some(right));
        let entry = alloc_block(&mut blocks, Terminator::Goto(mid), None);
        let dead = alloc_block(&mut blocks, Terminator::Goto(join), None);
        let preds = compute_predecessors(&blocks);
        let cfg = synthetic_cfg(blocks, entry, exit, preds);

        let doms = Dominators::compute(&cfg);

        // Non-entry dominance chain: entry -> mid -> {left, right} -> join -> exit.
        assert!(doms.dominates(mid, left));
        assert!(doms.dominates(mid, right));
        assert!(doms.dominates(mid, join));
        assert!(doms.dominates(mid, exit));
        assert!(doms.dominates(join, exit));
        assert!(!doms.dominates(exit, join));
        assert!(!doms.dominates(mid, entry));

        // Diamond siblings do not dominate each other or the join.
        assert!(doms.dominates(left, left));
        assert!(!doms.dominates(left, right));
        assert!(!doms.dominates(right, left));
        assert!(!doms.dominates(left, join));
        assert!(!doms.dominates(right, join));

        // Unreachable block neither dominates nor is dominated.
        assert!(!doms.dominates(entry, dead));
        assert!(!doms.dominates(dead, dead));
        assert!(!doms.dominates(dead, join));
        assert_eq!(doms.immediate_dominator(dead), None);

        // Dominance frontiers of the diamond.
        let df = DominanceFrontiers::compute(&cfg, &doms);
        let frontier_of = |b| df.frontier(b).collect::<FxHashSet<_>>();
        assert_eq!(frontier_of(left), FxHashSet::from_iter([join]));
        assert_eq!(frontier_of(right), FxHashSet::from_iter([join]));
        assert!(frontier_of(entry).is_empty());
        assert!(frontier_of(mid).is_empty());
        assert!(frontier_of(join).is_empty());
        assert!(frontier_of(exit).is_empty());
        assert!(frontier_of(dead).is_empty());
    }

    #[test]
    fn dominance_frontiers_include_loop_header_self_frontier() {
        let mut blocks = Arena::default();
        let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let body = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let header = alloc_block(&mut blocks, Terminator::Goto(body), Some(exit));
        blocks[body].terminator = Terminator::Goto(header);
        let entry = alloc_block(&mut blocks, Terminator::Goto(header), None);
        let preds = compute_predecessors(&blocks);
        let cfg = synthetic_cfg(blocks, entry, exit, preds);

        let doms = Dominators::compute(&cfg);
        assert!(doms.dominates(header, body));
        assert!(doms.dominates(header, exit));
        assert!(!doms.dominates(body, header));

        let df = DominanceFrontiers::compute(&cfg, &doms);
        let frontier_of = |b| df.frontier(b).collect::<FxHashSet<_>>();
        assert_eq!(frontier_of(body), FxHashSet::from_iter([header]));
        assert_eq!(frontier_of(header), FxHashSet::from_iter([header]));
        assert!(frontier_of(entry).is_empty());
        assert!(frontier_of(exit).is_empty());
    }

    #[test]
    fn malformed_synthetic_cfg_does_not_panic_or_hang() {
        // Construct a synthetic CFG whose precomputed predecessor table is
        // deliberately corrupted: self-looping, cyclic across higher RPO
        // blocks, and referencing an unreachable block.
        let mut blocks = Arena::default();
        let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let b2 = alloc_block(&mut blocks, Terminator::Goto(exit), None);
        let b1 = alloc_block(&mut blocks, Terminator::Goto(b2), None);
        let entry = alloc_block(&mut blocks, Terminator::Goto(b1), None);
        let orphan = alloc_block(&mut blocks, Terminator::Unreachable, None);

        let mut bad_preds = ArenaMap::default();
        bad_preds.insert(entry, SmallVec::from_slice(&[orphan]));
        bad_preds.insert(b1, SmallVec::from_slice(&[b1, b2, orphan]));
        bad_preds.insert(b2, SmallVec::from_slice(&[b1, exit]));
        bad_preds.insert(exit, SmallVec::from_slice(&[b2, entry]));
        bad_preds.insert(orphan, SmallVec::from_slice(&[orphan]));

        let cfg = synthetic_cfg(blocks, entry, exit, bad_preds);
        let doms = Dominators::compute(&cfg);
        let df = DominanceFrontiers::compute(&cfg, &doms);

        assert!(doms.dominates(entry, entry));
        assert!(!doms.dominates(orphan, entry));
        let _ = doms.dominates(b1, b2);
        let _ = doms.dominates(b2, b1);
        let _ = df.frontier(b1).count();
        let _ = df.frontier(b2).count();
    }
}
