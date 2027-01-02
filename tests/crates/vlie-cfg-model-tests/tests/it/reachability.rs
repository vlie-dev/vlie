// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_cfg_model::reachability` (`reachable_blocks`,
//! `unreachable_blocks`, `unreachable_code`, and `never_run_exprs`).

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, NestedGraph, Terminator};
use vlie_cfg_model::reachability::{
    never_run_exprs, reachable_blocks, unreachable_blocks, unreachable_code,
};
use vlie_hir_queries::ExprId;
use vlie_runtime::depth::MAX_DEPTH;

use crate::support::{alloc_block, expr, make_cfg};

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

fn block_set<'db>(items: &[BasicBlockId<'db>]) -> FxHashSet<BasicBlockId<'db>> {
    items.iter().copied().collect()
}

fn expr_set<'db>(items: &[ExprId<'db>]) -> FxHashSet<ExprId<'db>> {
    items.iter().copied().collect()
}

fn nested_graph<'db>(lambda: ExprId<'db>, graph: Cfg<'db>) -> NestedGraph<'db> {
    NestedGraph {
        lambda,
        graph,
        invoked_in_place: false,
        called_in_place: false,
    }
}

#[test]
fn reachable_and_unreachable_blocks_partition_complex_graph() {
    // Reachable region: diamond, loop, switch (arms + default), and exception handler.
    // Unreachable region: disconnected isolated block, dead chain, and disconnected cycle.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let loop_hdr = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let loop_body = alloc_block(&mut blocks, Terminator::Goto(loop_hdr), None);
    let sw_arm = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let sw_def = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let catch_bb = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    let orphan = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_b = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    let cyc_1 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let cyc_2 = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].terminator = Terminator::Goto(loop_hdr);
    blocks[right].terminator = Terminator::Switch {
        scrutinee: expr(1),
        arms: Box::new([(None, sw_arm)]),
        default: Some(sw_def),
    };
    blocks[loop_hdr].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: loop_body,
        else_block: exit,
    };
    blocks[loop_hdr].exception = Some(catch_bb);
    blocks[sw_arm].terminator = Terminator::Goto(exit);
    blocks[sw_def].terminator = Terminator::Return { exit };
    blocks[catch_bb].terminator = Terminator::Throw { target: exit };

    blocks[dead_a].terminator = Terminator::Goto(dead_b);
    blocks[cyc_1].terminator = Terminator::Goto(cyc_2);
    blocks[cyc_2].terminator = Terminator::Goto(cyc_1);

    let cfg = empty_cfg(blocks, entry, exit);
    let reach = reachable_blocks(&cfg);
    let unreach = unreachable_blocks(&cfg);

    let expected_reach = block_set(&[
        entry, left, right, loop_hdr, loop_body, sw_arm, sw_def, catch_bb, exit,
    ]);
    let expected_unreach = block_set(&[orphan, dead_a, dead_b, cyc_1, cyc_2]);

    assert_eq!(reach, expected_reach);
    assert_eq!(unreach, expected_unreach);
    assert!(
        reach.is_disjoint(&unreach),
        "reachable and unreachable sets must be disjoint"
    );
    assert_eq!(
        reach.len() + unreach.len(),
        cfg.blocks.len(),
        "reachable and unreachable sets must partition cfg.blocks"
    );
}

#[test]
fn single_block_and_entry_only_graphs_keep_entry_reachable() {
    let mut blocks = Arena::default();
    let only = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let single_cfg = empty_cfg(blocks, only, only);

    assert_eq!(reachable_blocks(&single_cfg), block_set(&[only]));
    assert!(unreachable_blocks(&single_cfg).is_empty());

    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let disconnected = empty_cfg(blocks, entry, exit);

    assert_eq!(reachable_blocks(&disconnected), block_set(&[entry]));
    assert_eq!(unreachable_blocks(&disconnected), block_set(&[exit]));
}

#[test]
fn kotlin_dead_successor_edges_are_excluded_from_reachability() {
    // entry -> jump (Return { exit }, dead_successor = dead_first);
    // dead_first -> dead_second (also dead_successor from dead_first -> dead_third).
    // Plus a live branch `live_branch -> live_join` where `jump` ALSO points a dead
    // edge at `live_join` — `live_join` stays reachable via its live edge.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let jump = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live_branch = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live_join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_first = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_second = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_third = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: jump,
        else_block: live_branch,
    };
    blocks[jump].terminator = Terminator::Return { exit };
    blocks[jump].dead_successor = Some(dead_first);
    blocks[live_branch].terminator = Terminator::Goto(live_join);
    blocks[live_join].terminator = Terminator::Goto(exit);
    blocks[dead_first].terminator = Terminator::Goto(dead_second);
    blocks[dead_first].dead_successor = Some(dead_third);
    blocks[dead_second].dead_successor = Some(live_join);

    let cfg = empty_cfg(blocks, entry, exit);

    assert_eq!(
        reachable_blocks(&cfg),
        block_set(&[entry, jump, live_branch, live_join, exit])
    );
    assert_eq!(
        unreachable_blocks(&cfg),
        block_set(&[dead_first, dead_second, dead_third])
    );
}

#[test]
fn unreachable_code_returns_empty_result_when_all_blocks_are_reachable() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let mid = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(mid);
    blocks[mid].terminator = Terminator::Goto(exit);

    let mut cfg = empty_cfg(blocks, entry, exit);
    cfg.expr_block_map.insert(expr(0), entry);
    cfg.expr_block_map.insert(expr(1), mid);
    cfg.expr_block_map.insert(expr(2), exit);

    let result = unreachable_code(&cfg);
    assert!(result.blocks.is_empty());
    assert!(result.exprs.is_empty());
}

#[test]
fn unreachable_code_sorts_dead_expressions_in_ascending_arena_order() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_with_exprs = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_empty = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(exit);

    let mut cfg = empty_cfg(blocks, entry, exit);
    // Insert out of order across live and dead blocks.
    cfg.expr_block_map.insert(expr(50), dead_with_exprs);
    cfg.expr_block_map.insert(expr(3), entry);
    cfg.expr_block_map.insert(expr(12), dead_with_exprs);
    cfg.expr_block_map.insert(expr(2), dead_with_exprs);
    cfg.expr_block_map.insert(expr(99), exit);
    cfg.expr_block_map.insert(expr(25), dead_with_exprs);

    let result = unreachable_code(&cfg);
    assert_eq!(result.blocks, block_set(&[dead_with_exprs, dead_empty]));
    assert_eq!(result.exprs, vec![expr(2), expr(12), expr(25), expr(50)]);
}

#[test]
fn unreachable_code_respects_expr_copy_blocks_across_live_and_dead_copies() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live_copy = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_primary = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_copy = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Goto(live_copy);
    blocks[live_copy].terminator = Terminator::Goto(exit);

    let mut cfg = empty_cfg(blocks, entry, exit);

    // e1: primary dead, no copies -> reported.
    cfg.expr_block_map.insert(expr(1), dead_primary);

    // e2: primary dead, all copies dead -> reported.
    cfg.expr_block_map.insert(expr(2), dead_primary);
    cfg.expr_copy_blocks
        .insert(expr(2), SmallVec::from_slice(&[dead_copy]));

    // e3: primary dead, one copy dead + one copy live -> NOT reported.
    cfg.expr_block_map.insert(expr(3), dead_primary);
    cfg.expr_copy_blocks
        .insert(expr(3), SmallVec::from_slice(&[dead_copy, live_copy]));

    // e4: primary live, all copies dead -> NOT reported.
    cfg.expr_block_map.insert(expr(4), entry);
    cfg.expr_copy_blocks
        .insert(expr(4), SmallVec::from_slice(&[dead_primary, dead_copy]));

    // e5: primary live, no copies -> NOT reported.
    cfg.expr_block_map.insert(expr(5), live_copy);

    let result = unreachable_code(&cfg);
    assert_eq!(result.blocks, block_set(&[dead_primary, dead_copy]));
    assert_eq!(result.exprs, vec![expr(1), expr(2)]);
}

#[test]
fn never_run_exprs_excludes_blocks_behind_vacuous_edges() {
    // entry -> {live_arm, vacuous_edge};
    // live_arm -> shared_join -> exit;
    // vacuous_edge (CfgOp::Vacuous) -> vacuous_only -> shared_join;
    // plus completely unreachable `dead`.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live_arm = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let vacuous_edge = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let vacuous_only = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let shared_join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: live_arm,
        else_block: vacuous_edge,
    };
    blocks[live_arm].terminator = Terminator::Goto(shared_join);
    blocks[vacuous_edge].ops = SmallVec::from_slice(&[CfgOp::Vacuous]);
    blocks[vacuous_edge].terminator = Terminator::Goto(vacuous_only);
    blocks[vacuous_only].terminator = Terminator::Goto(shared_join);
    blocks[shared_join].terminator = Terminator::Goto(exit);

    let mut cfg = empty_cfg(blocks, entry, exit);
    cfg.expr_block_map.insert(expr(1), entry);
    cfg.expr_block_map.insert(expr(2), live_arm);
    cfg.expr_block_map.insert(expr(3), vacuous_edge);
    cfg.expr_block_map.insert(expr(4), vacuous_only);
    cfg.expr_block_map.insert(expr(5), shared_join);
    cfg.expr_block_map.insert(expr(6), dead);

    // Structurally, `vacuous_edge` and `vacuous_only` ARE reachable (JLS 14.22)...
    assert!(reachable_blocks(&cfg).contains(&vacuous_edge));
    assert!(reachable_blocks(&cfg).contains(&vacuous_only));

    // ...yet `never_run_exprs` marks expressions on/behind `Vacuous` and in `dead`,
    // while keeping `shared_join` (reachable via `live_arm`) running.
    let never = never_run_exprs(&cfg);
    assert_eq!(never, expr_set(&[expr(3), expr(4), expr(6)]));
}

#[test]
fn never_run_exprs_keeps_expression_running_when_any_copy_is_entered() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let live = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let vacuous = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: live,
        else_block: vacuous,
    };
    blocks[live].terminator = Terminator::Goto(exit);
    blocks[vacuous].ops = SmallVec::from_slice(&[CfgOp::Vacuous]);
    blocks[vacuous].terminator = Terminator::Goto(exit);

    let mut cfg = empty_cfg(blocks, entry, exit);

    // e1: primary behind Vacuous, copy in running block -> runs.
    cfg.expr_block_map.insert(expr(1), vacuous);
    cfg.expr_copy_blocks
        .insert(expr(1), SmallVec::from_slice(&[live]));

    // e2: primary in running block, copy behind Vacuous -> runs.
    cfg.expr_block_map.insert(expr(2), live);
    cfg.expr_copy_blocks
        .insert(expr(2), SmallVec::from_slice(&[vacuous]));

    // e3: primary in dead block, copy behind Vacuous -> never runs.
    cfg.expr_block_map.insert(expr(3), dead);
    cfg.expr_copy_blocks
        .insert(expr(3), SmallVec::from_slice(&[vacuous]));

    assert_eq!(never_run_exprs(&cfg), expr_set(&[expr(3)]));
}

#[test]
fn never_run_exprs_analyzes_running_lambda_body_including_its_vacuous_and_dead_branches() {
    // Inner lambda body has: running entry expr(20), vacuous branch expr(21), dead expr(22).
    let mut lambda_blocks = Arena::default();
    let l_entry = alloc_block(&mut lambda_blocks, Terminator::Unreachable, None);
    let l_live = alloc_block(&mut lambda_blocks, Terminator::Unreachable, None);
    let l_vac = alloc_block(&mut lambda_blocks, Terminator::Unreachable, None);
    let l_dead = alloc_block(&mut lambda_blocks, Terminator::Unreachable, None);
    let l_exit = alloc_block(&mut lambda_blocks, Terminator::Unreachable, None);
    lambda_blocks[l_entry].terminator = Terminator::Branch {
        condition: expr(19),
        then_block: l_live,
        else_block: l_vac,
    };
    lambda_blocks[l_live].terminator = Terminator::Goto(l_exit);
    lambda_blocks[l_vac].ops = SmallVec::from_slice(&[CfgOp::Vacuous]);
    lambda_blocks[l_vac].terminator = Terminator::Goto(l_exit);

    let mut lambda_cfg = empty_cfg(lambda_blocks, l_entry, l_exit);
    lambda_cfg.lambda_body = true;
    lambda_cfg.expr_block_map.insert(expr(20), l_live);
    lambda_cfg.expr_block_map.insert(expr(21), l_vac);
    lambda_cfg.expr_block_map.insert(expr(22), l_dead);

    // Outer body puts the lambda expression's primary block behind Vacuous,
    // but places a copy (as in a duplicated `finally`) in a live block, so the
    // lambda itself runs and its body is analyzed normally.
    let mut outer_blocks = Arena::default();
    let o_entry = alloc_block(&mut outer_blocks, Terminator::Unreachable, None);
    let o_live = alloc_block(&mut outer_blocks, Terminator::Unreachable, None);
    let o_vac = alloc_block(&mut outer_blocks, Terminator::Unreachable, None);
    let o_exit = alloc_block(&mut outer_blocks, Terminator::Unreachable, None);
    outer_blocks[o_entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: o_live,
        else_block: o_vac,
    };
    outer_blocks[o_live].terminator = Terminator::Goto(o_exit);
    outer_blocks[o_vac].ops = SmallVec::from_slice(&[CfgOp::Vacuous]);
    outer_blocks[o_vac].terminator = Terminator::Goto(o_exit);

    let lambda_expr = expr(10);
    let mut outer_cfg = make_cfg(
        outer_blocks,
        o_entry,
        o_exit,
        Arc::from([]),
        Box::new([]),
        Box::new([nested_graph(lambda_expr, lambda_cfg)]),
        Box::new([]),
    );
    outer_cfg.expr_block_map.insert(expr(1), o_entry);
    outer_cfg.expr_block_map.insert(lambda_expr, o_vac);
    outer_cfg
        .expr_copy_blocks
        .insert(lambda_expr, SmallVec::from_slice(&[o_live]));

    assert_eq!(never_run_exprs(&outer_cfg), expr_set(&[expr(21), expr(22)]));
}

#[test]
fn never_run_exprs_marks_entire_body_of_non_running_lambda_recursively() {
    // Three-level lambda nesting:
    //   outer (vacuous block) -> mid_lambda -> inner_lambda
    // Plus a second non-running lambda in an unreachable block of outer,
    // and a running lambda whose own vacuous branch hosts a non-running nested lambda.
    let make_leaf_lambda = |body_expr: ExprId<'static>| {
        let mut blocks = Arena::default();
        let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
        blocks[entry].terminator = Terminator::Goto(exit);
        let mut cfg = empty_cfg(blocks, entry, exit);
        cfg.lambda_body = true;
        cfg.expr_block_map.insert(body_expr, entry);
        cfg
    };

    // Level 3 inside vacuous outer lambda.
    let deep_inner_expr = expr(30);
    let deep_inner_cfg = make_leaf_lambda(expr(31));

    // Level 2 inside vacuous outer lambda.
    let mut mid_blocks = Arena::default();
    let m_entry = alloc_block(&mut mid_blocks, Terminator::Unreachable, None);
    let m_exit = alloc_block(&mut mid_blocks, Terminator::Unreachable, None);
    mid_blocks[m_entry].terminator = Terminator::Goto(m_exit);
    let mut mid_cfg = make_cfg(
        mid_blocks,
        m_entry,
        m_exit,
        Arc::from([]),
        Box::new([]),
        Box::new([nested_graph(deep_inner_expr, deep_inner_cfg)]),
        Box::new([]),
    );
    mid_cfg.lambda_body = true;
    mid_cfg.expr_block_map.insert(expr(21), m_entry);
    mid_cfg.expr_block_map.insert(deep_inner_expr, m_entry);

    // Sibling lambda sitting in an unreachable outer block.
    let dead_lambda_expr = expr(40);
    let dead_lambda_cfg = make_leaf_lambda(expr(41));

    // Running lambda that itself contains a non-running nested lambda behind Vacuous.
    let live_lambda_expr = expr(50);
    let vac_child_expr = expr(52);
    let vac_child_cfg = make_leaf_lambda(expr(53));
    let mut live_l_blocks = Arena::default();
    let ll_entry = alloc_block(&mut live_l_blocks, Terminator::Unreachable, None);
    let ll_vac = alloc_block(&mut live_l_blocks, Terminator::Unreachable, None);
    let ll_exit = alloc_block(&mut live_l_blocks, Terminator::Unreachable, None);
    live_l_blocks[ll_entry].terminator = Terminator::Branch {
        condition: expr(54),
        then_block: ll_exit,
        else_block: ll_vac,
    };
    live_l_blocks[ll_vac].ops = SmallVec::from_slice(&[CfgOp::Vacuous]);
    live_l_blocks[ll_vac].terminator = Terminator::Goto(ll_exit);
    let mut live_l_cfg = make_cfg(
        live_l_blocks,
        ll_entry,
        ll_exit,
        Arc::from([]),
        Box::new([]),
        Box::new([nested_graph(vac_child_expr, vac_child_cfg)]),
        Box::new([]),
    );
    live_l_cfg.lambda_body = true;
    live_l_cfg.expr_block_map.insert(expr(51), ll_entry);
    live_l_cfg.expr_block_map.insert(vac_child_expr, ll_vac);

    // Outer graph.
    let mid_lambda_expr = expr(20);
    let mut o_blocks = Arena::default();
    let o_entry = alloc_block(&mut o_blocks, Terminator::Unreachable, None);
    let o_vac = alloc_block(&mut o_blocks, Terminator::Unreachable, None);
    let o_dead = alloc_block(&mut o_blocks, Terminator::Unreachable, None);
    let o_exit = alloc_block(&mut o_blocks, Terminator::Unreachable, None);
    o_blocks[o_entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: o_exit,
        else_block: o_vac,
    };
    o_blocks[o_vac].ops = SmallVec::from_slice(&[CfgOp::Vacuous]);
    o_blocks[o_vac].terminator = Terminator::Goto(o_exit);

    let mut outer_cfg = make_cfg(
        o_blocks,
        o_entry,
        o_exit,
        Arc::from([]),
        Box::new([]),
        Box::new([
            nested_graph(mid_lambda_expr, mid_cfg),
            nested_graph(dead_lambda_expr, dead_lambda_cfg),
            nested_graph(live_lambda_expr, live_l_cfg),
        ]),
        Box::new([]),
    );
    outer_cfg.expr_block_map.insert(expr(1), o_entry);
    outer_cfg.expr_block_map.insert(live_lambda_expr, o_entry);
    outer_cfg.expr_block_map.insert(mid_lambda_expr, o_vac);
    outer_cfg.expr_block_map.insert(dead_lambda_expr, o_dead);

    let never = never_run_exprs(&outer_cfg);
    assert_eq!(
        never,
        expr_set(&[
            mid_lambda_expr,
            expr(21),
            deep_inner_expr,
            expr(31),
            dead_lambda_expr,
            expr(41),
            vac_child_expr,
            expr(53),
        ])
    );
    // Outer live expr and running lambda's own live expr must NOT be in never_run_exprs.
    assert!(!never.contains(&expr(1)));
    assert!(!never.contains(&live_lambda_expr));
    assert!(!never.contains(&expr(51)));
}

#[test]
fn never_run_exprs_treats_blocks_behind_dead_successor_edges_as_never_run() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_after_return = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Return { exit };
    blocks[entry].dead_successor = Some(dead_after_return);

    let mut cfg = empty_cfg(blocks, entry, exit);
    cfg.expr_block_map.insert(expr(1), entry);
    cfg.expr_block_map.insert(expr(2), dead_after_return);

    assert_eq!(never_run_exprs(&cfg), expr_set(&[expr(2)]));
}

#[test]
fn deep_chain_beyond_max_depth_computes_reachability_without_stack_overflow() {
    std::thread::spawn(|| {
        let depth = MAX_DEPTH as usize + 64;
        let mut blocks = Arena::default();
        let chain: Vec<_> = (0..=depth)
            .map(|_| alloc_block(&mut blocks, Terminator::Unreachable, None))
            .collect();
        for pair in chain.windows(2) {
            blocks[pair[0]].terminator = Terminator::Goto(pair[1]);
        }
        let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);

        let mut cfg = empty_cfg(blocks, chain[0], chain[depth]);
        cfg.expr_block_map.insert(expr(1), chain[depth]);
        cfg.expr_block_map.insert(expr(2), dead);

        assert_eq!(reachable_blocks(&cfg).len(), depth + 1);
        assert_eq!(unreachable_blocks(&cfg), block_set(&[dead]));
        assert_eq!(unreachable_code(&cfg).exprs, vec![expr(2)]);
        assert_eq!(never_run_exprs(&cfg), expr_set(&[expr(2)]));
    })
    .join()
    .expect("deep reachability walk completed without stack overflow");
}
