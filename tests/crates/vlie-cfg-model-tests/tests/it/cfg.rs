// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for the core [`Cfg`] graph model: terminator and block
//! successors, local index lookups, predecessor and dead-predecessor maps,
//! normal-exit predicates, and postorder / reverse-postorder / full traversals.

use std::sync::Arc;

use la_arena::{Arena, ArenaMap};
use rustc_hash::FxHashSet;
use smallvec::SmallVec;

use vlie_cfg_model::{BasicBlock, BasicBlockId, Cfg, Terminator, reachable_blocks};

use crate::support::{alloc_block, binding, expr, make_cfg, make_cfg_with_preds};

/// Depth of the linear chain used to verify iterative stack-safe traversals.
const DEEP_CHAIN_LEN: usize = 25_000;

/// Position of `target` in `order`, panicking with `context` if absent.
fn pos_of<'db>(order: &[BasicBlockId<'db>], target: BasicBlockId<'db>, context: &str) -> usize {
    order
        .iter()
        .position(|&id| id == target)
        .unwrap_or_else(|| panic!("block {target:?} missing from {context}: {order:?}"))
}

#[test]
fn terminator_successors_preserve_order_for_every_variant() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let b0 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b1 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b2 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b3 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b4 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b5 = alloc_block(&mut blocks, Terminator::Unreachable, None);

    assert_eq!(Terminator::Goto(b1).successors().as_slice(), &[b1]);
    assert_eq!(
        Terminator::Branch {
            condition: expr(0),
            then_block: b2,
            else_block: b1,
        }
        .successors()
        .as_slice(),
        &[b2, b1]
    );
    assert_eq!(
        Terminator::Branch {
            condition: expr(1),
            then_block: b1,
            else_block: b1,
        }
        .successors()
        .as_slice(),
        &[b1, b1]
    );

    // Switch: 0 arms without/with default, 1 arm without/with default, and
    // 5 arms + default (exceeding SmallVec's inline capacity of 4).
    let switch_cases: [(&str, Terminator<'static>, Vec<BasicBlockId<'static>>); 5] = [
        (
            "0 arms, no default",
            Terminator::Switch {
                scrutinee: expr(2),
                arms: Box::new([]),
                default: None,
            },
            vec![],
        ),
        (
            "0 arms, default",
            Terminator::Switch {
                scrutinee: expr(2),
                arms: Box::new([]),
                default: Some(b0),
            },
            vec![b0],
        ),
        (
            "1 arm, no default",
            Terminator::Switch {
                scrutinee: expr(2),
                arms: Box::new([(None, b3)]),
                default: None,
            },
            vec![b3],
        ),
        (
            "1 arm, default",
            Terminator::Switch {
                scrutinee: expr(2),
                arms: Box::new([(None, b3)]),
                default: Some(b4),
            },
            vec![b3, b4],
        ),
        (
            "5 arms, default",
            Terminator::Switch {
                scrutinee: expr(2),
                arms: Box::new([(None, b0), (None, b1), (None, b2), (None, b3), (None, b4)]),
                default: Some(b5),
            },
            vec![b0, b1, b2, b3, b4, b5],
        ),
    ];
    for (label, term, expected) in switch_cases {
        assert_eq!(
            term.successors().as_slice(),
            expected.as_slice(),
            "switch case: {label}"
        );
    }

    assert_eq!(
        Terminator::Return { exit: b5 }.successors().as_slice(),
        &[b5]
    );
    assert_eq!(
        Terminator::Throw { target: b4 }.successors().as_slice(),
        &[b4]
    );
    assert!(Terminator::Unreachable.successors().is_empty());
}

#[test]
fn block_successors_append_unique_exception_and_exclude_dead_successor() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let target = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let other = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let handler = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);

    // Distinct exception handler is appended after terminator successors.
    let goto_exc = BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Goto(target),
        exception: Some(handler),
        dead_successor: Some(dead),
    };
    assert_eq!(goto_exc.successors().as_slice(), &[target, handler]);

    // Exception handler equal to an existing terminator successor is not duplicated.
    let duplicate_cases: [(&str, BasicBlock<'static>, Vec<BasicBlockId<'static>>); 5] = [
        (
            "goto to handler",
            BasicBlock {
                ops: SmallVec::new(),
                terminator: Terminator::Goto(handler),
                exception: Some(handler),
                dead_successor: Some(dead),
            },
            vec![handler],
        ),
        (
            "branch else to handler",
            BasicBlock {
                ops: SmallVec::new(),
                terminator: Terminator::Branch {
                    condition: expr(0),
                    then_block: target,
                    else_block: handler,
                },
                exception: Some(handler),
                dead_successor: Some(dead),
            },
            vec![target, handler],
        ),
        (
            "switch arm to handler",
            BasicBlock {
                ops: SmallVec::new(),
                terminator: Terminator::Switch {
                    scrutinee: expr(1),
                    arms: Box::new([(None, handler)]),
                    default: Some(other),
                },
                exception: Some(handler),
                dead_successor: None,
            },
            vec![handler, other],
        ),
        (
            "throw to handler",
            BasicBlock {
                ops: SmallVec::new(),
                terminator: Terminator::Throw { target: handler },
                exception: Some(handler),
                dead_successor: Some(dead),
            },
            vec![handler],
        ),
        (
            "return to handler",
            BasicBlock {
                ops: SmallVec::new(),
                terminator: Terminator::Return { exit: handler },
                exception: Some(handler),
                dead_successor: Some(dead),
            },
            vec![handler],
        ),
    ];
    for (label, block, expected) in duplicate_cases {
        assert_eq!(
            block.successors().as_slice(),
            expected.as_slice(),
            "dedup case: {label}"
        );
    }

    // Unreachable with only a dead_successor has no control successors.
    let dead_only = BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Unreachable,
        exception: None,
        dead_successor: Some(dead),
    };
    assert!(dead_only.successors().is_empty());

    // Unreachable with an exception handler still exposes the handler.
    let unreachable_exc = BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Unreachable,
        exception: Some(handler),
        dead_successor: Some(dead),
    };
    assert_eq!(unreachable_exc.successors().as_slice(), &[handler]);
}

#[test]
fn local_idx_and_num_locals_handle_dense_out_of_range_and_mismatched_bindings() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(exit);

    let locals: Arc<[_]> = Arc::from([binding(0), binding(1), binding(2)]);
    let cfg = make_cfg(
        blocks.clone(),
        entry,
        exit,
        locals,
        Box::new([0]),
        Box::new([]),
        Box::new([]),
    );
    assert_eq!(cfg.num_locals(), 3);
    assert_eq!(cfg.local_idx(binding(0)), Some(0));
    assert_eq!(cfg.local_idx(binding(1)), Some(1));
    assert_eq!(cfg.local_idx(binding(2)), Some(2));
    assert_eq!(cfg.local_idx(binding(3)), None);
    assert_eq!(cfg.local_idx(binding(u32::MAX - 1)), None);

    // Non-dense locals array rejects bindings whose raw index doesn't match slot.
    let sparse_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([binding(5)]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    assert_eq!(sparse_cfg.num_locals(), 1);
    assert_eq!(sparse_cfg.local_idx(binding(0)), None);
    assert_eq!(sparse_cfg.local_idx(binding(5)), None);
}

#[test]
fn predecessors_dead_predecessors_and_successors_handle_missing_and_multiple_edges() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].terminator = Terminator::Return { exit };
    blocks[left].dead_successor = Some(dead);
    blocks[right].terminator = Terminator::Return { exit };
    blocks[right].dead_successor = Some(dead);

    let cfg = make_cfg(
        blocks.clone(),
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    assert_eq!(cfg.predecessors(entry), &[]);
    assert_eq!(cfg.predecessors(left), &[entry]);
    assert_eq!(cfg.predecessors(right), &[entry]);
    assert_eq!(cfg.predecessors(exit), &[left, right]);
    assert_eq!(cfg.predecessors(dead), &[]);

    assert_eq!(cfg.dead_predecessors(entry), &[]);
    assert_eq!(cfg.dead_predecessors(exit), &[]);
    assert_eq!(cfg.dead_predecessors(dead), &[left, right]);

    assert_eq!(cfg.successors(entry).as_slice(), &[left, right]);
    assert_eq!(cfg.successors(left).as_slice(), &[exit]);
    assert!(cfg.successors(dead).is_empty());

    // Blocks absent from the predecessor ArenaMap return an empty slice safely.
    let sparse_preds_cfg = make_cfg_with_preds(blocks, entry, exit, ArenaMap::default());
    assert_eq!(sparse_preds_cfg.predecessors(exit), &[]);
    assert_eq!(sparse_preds_cfg.predecessors(left), &[]);
}

#[test]
fn normal_exits_and_completion_predicates_classify_fallthrough_return_throw_and_nonlocal() {
    // 1. Fall-through Goto(exit).
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(exit);
    let fallthrough_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let reach = reachable_blocks(&fallthrough_cfg);
    assert_eq!(fallthrough_cfg.normal_exits(&reach), vec![entry]);
    assert!(fallthrough_cfg.completes_normally());
    assert!(fallthrough_cfg.reaches_body_end());

    // 2. Explicit Return only: completes normally, does NOT reach body end.
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Return { exit };
    let return_only_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let reach = reachable_blocks(&return_only_cfg);
    assert_eq!(return_only_cfg.normal_exits(&reach), vec![entry]);
    assert!(return_only_cfg.completes_normally());
    assert!(!return_only_cfg.reaches_body_end());

    // 3. Mixed Return and fall-through Goto(exit).
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let ret_blk = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let fall_blk = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: ret_blk,
        else_block: fall_blk,
    };
    blocks[ret_blk].terminator = Terminator::Return { exit };
    blocks[fall_blk].terminator = Terminator::Goto(exit);
    let mixed_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let reach = reachable_blocks(&mixed_cfg);
    assert_eq!(mixed_cfg.normal_exits(&reach), vec![ret_blk, fall_blk]);
    assert!(mixed_cfg.completes_normally());
    assert!(mixed_cfg.reaches_body_end());

    // Passing a restricted reachable subset filters normal_exits accordingly.
    let only_ret: FxHashSet<_> = [ret_blk].into_iter().collect();
    assert_eq!(mixed_cfg.normal_exits(&only_ret), vec![ret_blk]);

    // 4. Throw to exit only: neither completes normally nor reaches body end.
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Throw { target: exit };
    let throw_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let reach = reachable_blocks(&throw_cfg);
    assert!(throw_cfg.normal_exits(&reach).is_empty());
    assert!(!throw_cfg.completes_normally());
    assert!(!throw_cfg.reaches_body_end());

    // 5. Diverging loop with an unreachable Goto(exit) and an exception-only edge to exit.
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_goto = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(entry);
    blocks[entry].exception = Some(exit);
    blocks[dead_goto].terminator = Terminator::Goto(exit);
    let loop_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let reach = reachable_blocks(&loop_cfg);
    assert!(reach.contains(&entry));
    assert!(!reach.contains(&dead_goto));
    assert!(loop_cfg.normal_exits(&reach).is_empty());
    assert!(!loop_cfg.completes_normally());
    assert!(!loop_cfg.reaches_body_end());

    // 6. Non-local exits are excluded even when reachable and Return/Goto(exit).
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let nonlocal_ret = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let nonlocal_goto = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: nonlocal_ret,
        else_block: nonlocal_goto,
    };
    blocks[nonlocal_ret].terminator = Terminator::Return { exit };
    blocks[nonlocal_goto].terminator = Terminator::Goto(exit);
    let nonlocal_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([(expr(2), nonlocal_ret), (expr(3), nonlocal_goto)]),
    );
    let reach = reachable_blocks(&nonlocal_cfg);
    assert!(nonlocal_cfg.normal_exits(&reach).is_empty());
    assert!(!nonlocal_cfg.completes_normally());
    assert!(!nonlocal_cfg.reaches_body_end());
}

#[test]
fn po_rpo_and_traversal_order_diamond_and_loop_graphs() {
    // Diamond: entry -> {then_b, else_b} -> join -> exit.
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let then_b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let else_b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: then_b,
        else_block: else_b,
    };
    blocks[then_b].terminator = Terminator::Goto(join);
    blocks[else_b].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let diamond = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let po = diamond.po();
    let rpo = diamond.rpo();
    assert_eq!(po.len(), 5);
    assert_eq!(rpo, po.iter().rev().copied().collect::<Vec<_>>());
    assert_eq!(rpo[0], entry);
    assert_eq!(rpo[4], exit);
    assert!(pos_of(&rpo, then_b, "diamond rpo") < pos_of(&rpo, join, "diamond rpo"));
    assert!(pos_of(&rpo, else_b, "diamond rpo") < pos_of(&rpo, join, "diamond rpo"));
    assert!(pos_of(&rpo, join, "diamond rpo") < pos_of(&rpo, exit, "diamond rpo"));

    let trav = diamond.traversal();
    assert_eq!(trav.postorder, po);
    assert_eq!(trav.reverse_postorder().collect::<Vec<_>>(), rpo);
    for b in [entry, then_b, else_b, join, exit] {
        assert!(trav.is_reachable(b));
    }

    // Loop: entry -> header -> {body, exit}, body -> header.
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let body = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(header);
    blocks[header].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: body,
        else_block: exit,
    };
    blocks[body].terminator = Terminator::Goto(header);

    let loop_cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );
    let rpo = loop_cfg.rpo();
    assert_eq!(rpo.len(), 4);
    assert_eq!(rpo[0], entry);
    assert_eq!(rpo[1], header);
    assert!(pos_of(&rpo, header, "loop rpo") < pos_of(&rpo, body, "loop rpo"));
    assert!(pos_of(&rpo, header, "loop rpo") < pos_of(&rpo, exit, "loop rpo"));
}

#[test]
fn traversal_visits_unreachable_detached_roots_and_unreachable_cycles() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_root = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_tail = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let cyc_a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let cyc_b = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Goto(exit);
    blocks[dead_root].terminator = Terminator::Goto(dead_tail);
    blocks[cyc_a].terminator = Terminator::Goto(cyc_b);
    blocks[cyc_b].terminator = Terminator::Goto(cyc_a);

    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    // `po` and `rpo` cover only blocks reachable from entry.
    assert_eq!(cfg.rpo(), vec![entry, exit]);
    assert_eq!(cfg.po(), vec![exit, entry]);

    // `traversal` covers every block exactly once and marks only entry/exit reachable.
    let trav = cfg.traversal();
    let rpo: Vec<_> = trav.reverse_postorder().collect();
    assert_eq!(trav.postorder.len(), 6);
    assert_eq!(rpo.len(), 6);
    let unique: FxHashSet<_> = rpo.iter().copied().collect();
    assert_eq!(unique.len(), 6, "traversal must visit every block once");

    assert!(trav.is_reachable(entry));
    assert!(trav.is_reachable(exit));
    for dead in [dead_root, dead_tail, cyc_a, cyc_b] {
        assert!(
            !trav.is_reachable(dead),
            "block {dead:?} must be unreachable"
        );
    }

    // Detached DAG root precedes its tail in reverse postorder.
    assert!(pos_of(&rpo, dead_root, "detached rpo") < pos_of(&rpo, dead_tail, "detached rpo"));
}

#[test]
fn traversal_orders_kotlin_dead_edges_after_jump_without_marking_them_reachable() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let jump_blk = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live_blk = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_after_jump = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_only_tail = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live_join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: jump_blk,
        else_block: live_blk,
    };
    blocks[jump_blk].terminator = Terminator::Return { exit };
    blocks[jump_blk].dead_successor = Some(dead_after_jump);
    blocks[dead_after_jump].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: dead_only_tail,
        else_block: live_join,
    };
    blocks[live_blk].terminator = Terminator::Goto(live_join);
    blocks[live_join].terminator = Terminator::Goto(exit);

    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    // `po` and `rpo` ignore dead edges.
    let rpo_only = cfg.rpo();
    assert!(!rpo_only.contains(&dead_after_jump));
    assert!(!rpo_only.contains(&dead_only_tail));
    assert_eq!(rpo_only.len(), 5);

    // `traversal` follows dead edges for ordering, not for reachability.
    let trav = cfg.traversal();
    let full_rpo: Vec<_> = trav.reverse_postorder().collect();
    assert_eq!(full_rpo.len(), 7);

    for live in [entry, jump_blk, live_blk, live_join, exit] {
        assert!(
            trav.is_reachable(live),
            "live block {live:?} must be reachable"
        );
    }
    assert!(
        !trav.is_reachable(dead_after_jump),
        "dead_successor block must not be marked reachable"
    );
    assert!(
        !trav.is_reachable(dead_only_tail),
        "block reached only through dead_successor must not be marked reachable"
    );

    assert!(
        pos_of(&full_rpo, jump_blk, "kotlin rpo")
            < pos_of(&full_rpo, dead_after_jump, "kotlin rpo"),
        "jump must precede its dead_successor in RPO"
    );
    assert!(
        pos_of(&full_rpo, dead_after_jump, "kotlin rpo")
            < pos_of(&full_rpo, dead_only_tail, "kotlin rpo"),
        "dead_successor must precede blocks reachable from it in RPO"
    );
}

#[test]
fn deep_linear_chain_traversals_are_stack_safe() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let mut ids = Vec::with_capacity(DEEP_CHAIN_LEN);
    for _ in 0..DEEP_CHAIN_LEN {
        ids.push(alloc_block(&mut blocks, Terminator::Unreachable, None));
    }
    for pair in ids.windows(2) {
        blocks[pair[0]].terminator = Terminator::Goto(pair[1]);
    }
    let entry = ids[0];
    let exit = ids[DEEP_CHAIN_LEN - 1];

    let cfg: Cfg<'static> = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    let rpo = cfg.rpo();
    assert_eq!(rpo, ids);

    let po = cfg.po();
    let mut expected_po = ids;
    expected_po.reverse();
    assert_eq!(po, expected_po);

    let trav = cfg.traversal();
    assert_eq!(trav.postorder, expected_po);
    assert!(trav.is_reachable(entry));
    assert!(trav.is_reachable(exit));
}
