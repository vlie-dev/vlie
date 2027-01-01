// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use la_arena::{Arena, ArenaMap};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use vlie_cfg_model::dominators::{Dominators, DominanceFrontiers};
use vlie_cfg_model::cfg::{BasicBlockId, Cfg};
use vlie_cfg_model::cfg::{BasicBlock, Terminator, compute_predecessors};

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
