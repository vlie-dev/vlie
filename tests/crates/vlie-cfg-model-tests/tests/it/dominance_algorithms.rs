// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_cfg_model::dominators` (`Dominators` and
//! `DominanceFrontiers`).

use std::sync::Arc;

use la_arena::{Arena, ArenaMap};
use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, Terminator};
use vlie_cfg_model::dominators::{DominanceFrontiers, Dominators};
use vlie_cfg_model::reachability::reachable_blocks;
use vlie_runtime::depth::MAX_DEPTH;

use crate::support::{alloc_block, expr, make_cfg, make_cfg_with_preds};

fn empty_cfg<'db>(
    blocks: Arena<BasicBlock<'db>>,
    entry: BasicBlockId<'db>,
    exit: BasicBlockId<'db>,
) -> Cfg<'db> {
    make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    )
}

fn frontier_set<'db>(
    frontiers: &DominanceFrontiers<'db>,
    block: BasicBlockId<'db>,
) -> FxHashSet<BasicBlockId<'db>> {
    frontiers.frontier(block).collect()
}

fn block_set<'db>(items: &[BasicBlockId<'db>]) -> FxHashSet<BasicBlockId<'db>> {
    items.iter().copied().collect()
}

#[test]
fn dominates_covers_non_entry_diamond_siblings_and_unreachable_blocks() {
    // entry -> head -> {left, right} -> join -> exit; plus unreachable `dead`.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let head = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Goto(head);
    blocks[head].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);

    assert_eq!(doms.immediate_dominator(entry), None);
    assert_eq!(doms.immediate_dominator(head), Some(entry));
    assert_eq!(doms.immediate_dominator(left), Some(head));
    assert_eq!(doms.immediate_dominator(right), Some(head));
    assert_eq!(doms.immediate_dominator(join), Some(head));
    assert_eq!(doms.immediate_dominator(exit), Some(join));
    assert_eq!(doms.immediate_dominator(dead), None);

    // Non-entry dominator `head` dominates the diamond and its exit.
    for target in [head, left, right, join, exit] {
        assert!(
            doms.dominates(head, target),
            "head must dominate {target:?}"
        );
    }
    assert!(!doms.dominates(head, entry));

    // Sibling branches dominate themselves but neither each other nor the join.
    assert!(doms.dominates(left, left));
    assert!(doms.dominates(right, right));
    assert!(!doms.dominates(left, right));
    assert!(!doms.dominates(right, left));
    assert!(!doms.dominates(left, join));
    assert!(!doms.dominates(right, join));
    assert!(!doms.dominates(left, exit));
    assert!(!doms.dominates(right, exit));

    // Unreachable block neither dominates anything (not even itself) nor is dominated.
    for b in [entry, head, left, right, join, exit, dead] {
        assert!(!doms.dominates(dead, b), "dead must not dominate {b:?}");
        assert!(!doms.dominates(b, dead), "{b:?} must not dominate dead");
    }
}

#[test]
fn dominance_frontiers_include_loop_header_self_frontier() {
    // entry -> header -> {body, exit}; body -> header.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let body = alloc_block(&mut blocks, Terminator::Goto(header), None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Goto(header);
    blocks[header].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: body,
        else_block: exit,
    };

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert_eq!(doms.immediate_dominator(header), Some(entry));
    assert_eq!(doms.immediate_dominator(body), Some(header));
    assert_eq!(doms.immediate_dominator(exit), Some(header));

    assert_eq!(frontier_set(&frontiers, entry), block_set(&[]));
    assert_eq!(frontier_set(&frontiers, header), block_set(&[header]));
    assert_eq!(frontier_set(&frontiers, body), block_set(&[header]));
    assert_eq!(frontier_set(&frontiers, exit), block_set(&[]));
}

#[test]
fn malformed_synthetic_cfg_does_not_panic_or_hang() {
    // Case 1: Empty predecessor table despite reachable edges.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let mid = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(mid);
    blocks[mid].terminator = Terminator::Goto(exit);

    let empty_preds_cfg = make_cfg_with_preds(blocks, entry, exit, ArenaMap::default());
    let doms = Dominators::compute(&empty_preds_cfg);
    let frontiers = DominanceFrontiers::compute(&empty_preds_cfg, &doms);
    assert!(doms.dominates(entry, entry));
    for (id, _) in empty_preds_cfg.blocks.iter() {
        let _ = doms.immediate_dominator(id);
        let _ = frontiers.frontier(id).count();
    }

    // Case 2: Reversed / cyclic / self-referential predecessor table inconsistent
    // with successor edges, plus unreachable predecessors.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let ghost = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: a,
        else_block: b,
    };
    blocks[a].terminator = Terminator::Goto(b);
    blocks[b].terminator = Terminator::Goto(exit);

    let mut bad_preds: ArenaMap<BasicBlockId<'static>, SmallVec<[BasicBlockId<'static>; 2]>> =
        ArenaMap::default();
    bad_preds.insert(entry, SmallVec::from_slice(&[exit, entry]));
    bad_preds.insert(a, SmallVec::from_slice(&[b, a, ghost]));
    bad_preds.insert(b, SmallVec::from_slice(&[exit, a, b]));
    bad_preds.insert(exit, SmallVec::from_slice(&[ghost, exit]));
    bad_preds.insert(ghost, SmallVec::from_slice(&[ghost]));

    let bad_cfg = make_cfg_with_preds(blocks, entry, exit, bad_preds);
    let doms = Dominators::compute(&bad_cfg);
    let frontiers = DominanceFrontiers::compute(&bad_cfg, &doms);
    assert!(doms.dominates(entry, entry));
    assert!(!doms.dominates(ghost, entry));
    for (x, _) in bad_cfg.blocks.iter() {
        let _ = doms.immediate_dominator(x);
        let _ = frontiers.frontier(x).count();
        for (y, _) in bad_cfg.blocks.iter() {
            let _ = doms.dominates(x, y);
        }
    }
}

#[test]
fn single_block_cfg_has_self_dominating_entry_and_empty_frontier() {
    let mut blocks = Arena::default();
    let only = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let cfg = empty_cfg(blocks, only, only);

    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert!(doms.dominates(only, only));
    assert_eq!(doms.immediate_dominator(only), None);
    assert_eq!(frontier_set(&frontiers, only), block_set(&[]));
}

#[test]
fn linear_chain_dominators_form_total_order_with_empty_frontiers() {
    let mut blocks = Arena::default();
    let chain: Vec<_> = (0..6)
        .map(|_| alloc_block(&mut blocks, Terminator::Unreachable, None))
        .collect();
    for pair in chain.windows(2) {
        blocks[pair[0]].terminator = Terminator::Goto(pair[1]);
    }

    let cfg = empty_cfg(blocks, chain[0], *chain.last().expect("non-empty chain"));
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert_eq!(doms.immediate_dominator(chain[0]), None);
    for (i, &b) in chain.iter().enumerate() {
        if i > 0 {
            assert_eq!(
                doms.immediate_dominator(b),
                Some(chain[i - 1]),
                "chain index {i}"
            );
        }
        assert_eq!(
            frontier_set(&frontiers, b),
            block_set(&[]),
            "linear chain block {i} must have empty frontier"
        );
        for (j, &other) in chain.iter().enumerate() {
            assert_eq!(
                doms.dominates(b, other),
                i <= j,
                "dominates(chain[{i}], chain[{j}])"
            );
        }
    }
}

#[test]
fn nested_diamonds_propagate_frontiers_up_to_outer_join() {
    // entry -> {left, right}; left -> {ll, lr} -> ljoin -> outer_join;
    // right -> outer_join; outer_join -> exit.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let ll = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let lr = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let ljoin = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let outer_join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: ll,
        else_block: lr,
    };
    blocks[ll].terminator = Terminator::Goto(ljoin);
    blocks[lr].terminator = Terminator::Goto(ljoin);
    blocks[ljoin].terminator = Terminator::Goto(outer_join);
    blocks[right].terminator = Terminator::Goto(outer_join);
    blocks[outer_join].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert_eq!(doms.immediate_dominator(ll), Some(left));
    assert_eq!(doms.immediate_dominator(lr), Some(left));
    assert_eq!(doms.immediate_dominator(ljoin), Some(left));
    assert_eq!(doms.immediate_dominator(outer_join), Some(entry));
    assert_eq!(doms.immediate_dominator(exit), Some(outer_join));

    assert_eq!(frontier_set(&frontiers, entry), block_set(&[]));
    assert_eq!(frontier_set(&frontiers, ll), block_set(&[ljoin]));
    assert_eq!(frontier_set(&frontiers, lr), block_set(&[ljoin]));
    assert_eq!(frontier_set(&frontiers, ljoin), block_set(&[outer_join]));
    assert_eq!(frontier_set(&frontiers, left), block_set(&[outer_join]));
    assert_eq!(frontier_set(&frontiers, right), block_set(&[outer_join]));
    assert_eq!(frontier_set(&frontiers, outer_join), block_set(&[]));
    assert_eq!(frontier_set(&frontiers, exit), block_set(&[]));
}

#[test]
fn multi_way_switch_with_fallthrough_computes_exact_idoms_and_frontiers() {
    // entry switches to arm0, arm1, arm2, default=arm3.
    // arm0 falls through to arm1; arm1, arm2, arm3 jump to join -> exit.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm0 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm1 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm2 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm3 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Switch {
        scrutinee: expr(0),
        arms: Box::new([(None, arm0), (None, arm1), (None, arm2)]),
        default: Some(arm3),
    };
    blocks[arm0].terminator = Terminator::Goto(arm1);
    blocks[arm1].terminator = Terminator::Goto(join);
    blocks[arm2].terminator = Terminator::Goto(join);
    blocks[arm3].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    for arm in [arm0, arm1, arm2, arm3, join] {
        assert_eq!(
            doms.immediate_dominator(arm),
            Some(entry),
            "switch target/join {arm:?} must have entry as idom"
        );
    }
    assert_eq!(doms.immediate_dominator(exit), Some(join));

    assert_eq!(frontier_set(&frontiers, arm0), block_set(&[arm1]));
    assert_eq!(frontier_set(&frontiers, arm1), block_set(&[join]));
    assert_eq!(frontier_set(&frontiers, arm2), block_set(&[join]));
    assert_eq!(frontier_set(&frontiers, arm3), block_set(&[join]));
    assert_eq!(frontier_set(&frontiers, join), block_set(&[]));
}

#[test]
fn exception_edges_produce_catch_and_post_try_dominance_frontiers() {
    // entry -> try1 -> try2 -> after_try -> exit;
    // try1.exception = Some(catch_bb); try2.exception = Some(catch_bb);
    // catch_bb -> after_try.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let try1 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let try2 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let catch_bb = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let after_try = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Goto(try1);
    blocks[try1].terminator = Terminator::Goto(try2);
    blocks[try1].exception = Some(catch_bb);
    blocks[try2].terminator = Terminator::Goto(after_try);
    blocks[try2].exception = Some(catch_bb);
    blocks[catch_bb].terminator = Terminator::Goto(after_try);
    blocks[after_try].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert_eq!(doms.immediate_dominator(try1), Some(entry));
    assert_eq!(doms.immediate_dominator(try2), Some(try1));
    assert_eq!(doms.immediate_dominator(catch_bb), Some(try1));
    assert_eq!(doms.immediate_dominator(after_try), Some(try1));
    assert_eq!(doms.immediate_dominator(exit), Some(after_try));

    assert_eq!(frontier_set(&frontiers, try1), block_set(&[]));
    assert_eq!(
        frontier_set(&frontiers, try2),
        block_set(&[catch_bb, after_try])
    );
    assert_eq!(frontier_set(&frontiers, catch_bb), block_set(&[after_try]));
    assert_eq!(frontier_set(&frontiers, after_try), block_set(&[]));
}

#[test]
fn irreducible_two_entry_loop_has_mutual_frontiers_and_entry_idom() {
    // entry -> {a, b}; a <-> b; {a, b} -> exit.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: a,
        else_block: b,
    };
    blocks[a].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: b,
        else_block: exit,
    };
    blocks[b].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: a,
        else_block: exit,
    };

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert_eq!(doms.immediate_dominator(entry), None);
    assert_eq!(doms.immediate_dominator(a), Some(entry));
    assert_eq!(doms.immediate_dominator(b), Some(entry));
    assert_eq!(doms.immediate_dominator(exit), Some(entry));

    assert!(!doms.dominates(a, b));
    assert!(!doms.dominates(b, a));
    assert!(!doms.dominates(a, exit));
    assert!(!doms.dominates(b, exit));

    assert_eq!(frontier_set(&frontiers, entry), block_set(&[]));
    assert_eq!(frontier_set(&frontiers, a), block_set(&[b, exit]));
    assert_eq!(frontier_set(&frontiers, b), block_set(&[a, exit]));
    assert_eq!(frontier_set(&frontiers, exit), block_set(&[]));
}

#[test]
fn unreachable_predecessors_and_disconnected_cycles_are_ignored() {
    // Reachable: entry -> {left, right} -> join -> single_join -> exit.
    // Unreachable:
    //   - `dead_single` feeds `single_join` (which otherwise has only one live pred);
    //   - `dead_join_pred` feeds `join`;
    //   - disconnected cycle `cyc_a <-> cyc_b` where `cyc_b` also jumps to `join`.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let single_join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_single = alloc_block(&mut blocks, Terminator::Goto(single_join), None);
    let dead_join_pred = alloc_block(&mut blocks, Terminator::Goto(join), None);
    let cyc_a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let cyc_b = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(single_join);
    blocks[single_join].terminator = Terminator::Goto(exit);
    blocks[cyc_a].terminator = Terminator::Goto(cyc_b);
    blocks[cyc_b].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: cyc_a,
        else_block: join,
    };

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);

    assert_eq!(doms.immediate_dominator(join), Some(entry));
    assert_eq!(doms.immediate_dominator(single_join), Some(join));
    assert_eq!(frontier_set(&frontiers, join), block_set(&[]));
    assert_eq!(frontier_set(&frontiers, left), block_set(&[join]));
    assert_eq!(frontier_set(&frontiers, right), block_set(&[join]));

    for dead in [dead_single, dead_join_pred, cyc_a, cyc_b] {
        assert_eq!(
            doms.immediate_dominator(dead),
            None,
            "unreachable {dead:?} must have no idom"
        );
        assert!(
            !doms.dominates(dead, dead),
            "unreachable {dead:?} must not dominate itself"
        );
        assert_eq!(
            frontier_set(&frontiers, dead),
            block_set(&[]),
            "unreachable {dead:?} must have empty frontier"
        );
    }
}

#[test]
fn dominates_satisfies_partial_order_and_frontier_axioms_on_multi_loop_graph() {
    // Complex graph combining nested loops, a diamond inside the inner loop,
    // an early break out of both loops, an exception edge, and an irreducible tail.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let outer_hdr = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let inner_hdr = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let branch_a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let branch_b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let inner_latch = alloc_block(&mut blocks, Terminator::Goto(inner_hdr), None);
    let outer_latch = alloc_block(&mut blocks, Terminator::Goto(outer_hdr), None);
    let catch_bb = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let irr_a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let irr_b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Goto(outer_hdr);
    blocks[outer_hdr].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: inner_hdr,
        else_block: irr_a,
    };
    blocks[inner_hdr].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: branch_a,
        else_block: outer_latch,
    };
    blocks[inner_hdr].exception = Some(catch_bb);
    blocks[branch_a].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: branch_b,
        else_block: inner_latch,
    };
    blocks[branch_b].terminator = Terminator::Branch {
        condition: expr(3),
        then_block: inner_latch,
        else_block: irr_b,
    };
    blocks[catch_bb].terminator = Terminator::Goto(irr_b);
    blocks[irr_a].terminator = Terminator::Branch {
        condition: expr(4),
        then_block: irr_b,
        else_block: exit,
    };
    blocks[irr_b].terminator = Terminator::Branch {
        condition: expr(5),
        then_block: irr_a,
        else_block: exit,
    };

    let cfg = empty_cfg(blocks, entry, exit);
    let doms = Dominators::compute(&cfg);
    let frontiers = DominanceFrontiers::compute(&cfg, &doms);
    let reachable: Vec<_> = reachable_blocks(&cfg).into_iter().collect();

    assert_eq!(reachable.len(), cfg.blocks.len());

    // Reflexivity, antisymmetry, transitivity, and entry dominance.
    for &a in &reachable {
        assert!(doms.dominates(entry, a), "entry must dominate {a:?}");
        assert!(doms.dominates(a, a), "reflexivity failed for {a:?}");
        for &b in &reachable {
            if doms.dominates(a, b) && doms.dominates(b, a) {
                assert_eq!(a, b, "antisymmetry failed for {a:?} and {b:?}");
            }
            for &c in &reachable {
                if doms.dominates(a, b) && doms.dominates(b, c) {
                    assert!(
                        doms.dominates(a, c),
                        "transitivity failed for {a:?} -> {b:?} -> {c:?}"
                    );
                }
            }
        }
    }

    // Immediate dominator is the unique closest strict dominator.
    for &b in &reachable {
        if b == entry {
            assert_eq!(doms.immediate_dominator(b), None);
            continue;
        }
        let idom = doms
            .immediate_dominator(b)
            .unwrap_or_else(|| panic!("reachable non-entry {b:?} must have an idom"));
        assert_ne!(idom, b, "idom({b:?}) must be strict");
        assert!(doms.dominates(idom, b), "idom({b:?}) must dominate {b:?}");
        for &other in &reachable {
            if other != b && doms.dominates(other, b) {
                assert!(
                    doms.dominates(other, idom),
                    "strict dominator {other:?} of {b:?} must dominate idom {idom:?}"
                );
            }
        }
    }

    // Independent mathematical definition of dominance frontier:
    // y in DF(x) iff x dominates some reachable pred of y and x does not strictly dominate y.
    for &x in &reachable {
        let computed = frontier_set(&frontiers, x);
        let mut expected = FxHashSet::default();
        for &y in &reachable {
            let dom_some_pred = cfg
                .predecessors(y)
                .iter()
                .any(|&p| reachable.contains(&p) && doms.dominates(x, p));
            let strictly_dominates_y = x != y && doms.dominates(x, y);
            if dom_some_pred && !strictly_dominates_y {
                expected.insert(y);
            }
        }
        assert_eq!(computed, expected, "dominance frontier mismatch for {x:?}");
    }
}

#[test]
fn deep_chain_beyond_max_depth_computes_dominators_without_stack_overflow() {
    std::thread::spawn(|| {
        let depth = MAX_DEPTH as usize + 64;
        let mut blocks = Arena::default();
        let chain: Vec<_> = (0..=depth)
            .map(|_| alloc_block(&mut blocks, Terminator::Unreachable, None))
            .collect();
        for pair in chain.windows(2) {
            blocks[pair[0]].terminator = Terminator::Goto(pair[1]);
        }

        let entry = chain[0];
        let exit = chain[depth];
        let cfg = empty_cfg(blocks, entry, exit);
        let doms = Dominators::compute(&cfg);
        let frontiers = DominanceFrontiers::compute(&cfg, &doms);

        assert!(doms.dominates(entry, exit));
        assert!(!doms.dominates(exit, entry));
        assert_eq!(doms.immediate_dominator(entry), None);
        assert_eq!(doms.immediate_dominator(exit), Some(chain[depth - 1]));
        assert_eq!(
            doms.immediate_dominator(chain[depth / 2]),
            Some(chain[depth / 2 - 1])
        );
        assert!(frontiers.frontier(entry).next().is_none());
        assert!(frontiers.frontier(exit).next().is_none());
    })
    .join()
    .expect("dominator computation on deep chain completed without overflow");
}
