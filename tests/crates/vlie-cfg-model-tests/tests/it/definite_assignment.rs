// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for definite assignment, normal-completion queries, final and
//! Kotlin `val` reassignment checks, effective finality, and nested-graph
//! declaration traversal in `vlie_cfg_model::definite_assignment`.

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::FxHashSet;
use smallvec::SmallVec;

use vlie_cfg_model::definite_assignment::{
    FinalViolation, FinalWrite, UseBeforeAssignment, declared_in_all, definite_assignment,
    definite_assignment_with_lambdas, definite_assignment_with_lambdas_by_graph,
    final_write_violations, graphs_with_lambdas, kotlin_reassignments, not_effectively_final,
    partly_assigned_at_normal_completion, solve_definite_assignment_with_lambdas,
    unassigned_at_normal_completion,
};
use vlie_cfg_model::{BasicBlock, BasicBlockId, BitSet, Cfg, CfgOp, NestedGraph, Terminator};
use vlie_hir_queries::BindingId;

use crate::support::{alloc_block, binding, expr, make_cfg};

fn locals(count: u32) -> Arc<[BindingId<'static>]> {
    (0..count).map(binding).collect()
}

fn rd(b: u32, e: u32) -> CfgOp<'static> {
    CfgOp::Read(binding(b), expr(e))
}

fn wr(b: u32, e: u32) -> CfgOp<'static> {
    CfgOp::Write(binding(b), expr(e))
}

fn decl(b: u32) -> CfgOp<'static> {
    CfgOp::Declare(binding(b))
}

fn uba(b: u32, e: u32) -> UseBeforeAssignment<'static> {
    UseBeforeAssignment {
        binding: binding(b),
        use_expr: expr(e),
    }
}

fn fw(b: u32, e: u32, violation: FinalViolation) -> FinalWrite<'static> {
    FinalWrite {
        binding: binding(b),
        write_expr: expr(e),
        violation,
    }
}

fn bitset_of(len: usize, indices: &[usize]) -> BitSet {
    let mut set = BitSet::new_empty(len);
    for &i in indices {
        set.insert(i);
    }
    set
}

fn block_with(
    blocks: &mut Arena<BasicBlock<'static>>,
    ops: &[CfgOp<'static>],
    term: Terminator<'static>,
) -> BasicBlockId<'static> {
    let id = alloc_block(blocks, term, None);
    blocks[id].ops.extend(ops.iter().copied());
    id
}

fn branch(
    cond: u32,
    then_block: BasicBlockId<'static>,
    else_block: BasicBlockId<'static>,
) -> Terminator<'static> {
    Terminator::Branch {
        condition: expr(cond),
        then_block,
        else_block,
    }
}

fn inplace_nested(lambda_id: u32, graph: Cfg<'static>) -> NestedGraph<'static> {
    NestedGraph {
        lambda: expr(lambda_id),
        graph,
        invoked_in_place: true,
        called_in_place: true,
    }
}

fn stored_nested(lambda_id: u32, graph: Cfg<'static>) -> NestedGraph<'static> {
    NestedGraph {
        lambda: expr(lambda_id),
        graph,
        invoked_in_place: false,
        called_in_place: false,
    }
}

fn build_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
    num_locals: u32,
    params: &[usize],
    nested: Vec<NestedGraph<'static>>,
) -> Cfg<'static> {
    make_cfg(
        blocks,
        entry,
        exit,
        locals(num_locals),
        params.to_vec().into_boxed_slice(),
        nested.into_boxed_slice(),
        Box::new([]),
    )
}

fn single_block_lambda(ops: &[CfgOp<'static>], num_locals: u32, params: &[usize]) -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(&mut blocks, ops, Terminator::Goto(exit));
    let mut cfg = build_cfg(blocks, entry, exit, num_locals, params, vec![]);
    cfg.lambda_body = true;
    cfg
}

#[test]
fn params_assigned_on_entry_and_unassigned_read_reported() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[rd(0, 1), decl(1), rd(1, 2), wr(1, 3), rd(1, 4)],
        Terminator::Goto(exit),
    );
    let cfg = build_cfg(blocks, entry, exit, 2, &[0], vec![]);

    assert_eq!(definite_assignment(&cfg).errors, vec![uba(1, 2)]);
}

#[test]
fn branch_assignment_requires_write_on_all_paths() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = block_with(
        &mut blocks,
        &[rd(0, 10), rd(1, 11), rd(2, 12)],
        Terminator::Goto(exit),
    );
    let then_blk = block_with(&mut blocks, &[wr(0, 1), wr(1, 2)], Terminator::Goto(join));
    let else_blk = block_with(&mut blocks, &[wr(0, 3), wr(2, 4)], Terminator::Goto(join));
    let entry = block_with(
        &mut blocks,
        &[decl(0), decl(1), decl(2)],
        branch(5, then_blk, else_blk),
    );
    let cfg = build_cfg(blocks, entry, exit, 3, &[], vec![]);

    assert_eq!(
        definite_assignment(&cfg).errors,
        vec![uba(1, 11), uba(2, 12)]
    );
}

#[test]
fn vacuous_edge_marks_all_locals_definitely_assigned() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = block_with(&mut blocks, &[rd(0, 10), rd(1, 11)], Terminator::Goto(exit));
    let then_blk = block_with(&mut blocks, &[wr(0, 1)], Terminator::Goto(join));
    let vacuous_else = block_with(&mut blocks, &[CfgOp::Vacuous], Terminator::Goto(join));
    let entry = block_with(
        &mut blocks,
        &[decl(0), decl(1)],
        branch(2, then_blk, vacuous_else),
    );
    let cfg = build_cfg(blocks, entry, exit, 2, &[], vec![]);

    // `b0` is assigned on `then_blk` and vacuously on `vacuous_else`; `b1` is missing.
    assert_eq!(definite_assignment(&cfg).errors, vec![uba(1, 11)]);
}

#[test]
fn declare_and_unassign_reset_assignment_across_loop_and_switch() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let after = block_with(
        &mut blocks,
        &[wr(1, 1), CfgOp::Unassign(binding(1)), rd(1, 2)],
        Terminator::Goto(exit),
    );
    let header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let body = block_with(
        &mut blocks,
        &[decl(0), rd(0, 3), wr(0, 4)],
        Terminator::Goto(header),
    );
    blocks[header].terminator = branch(5, body, after);
    let entry = alloc_block(&mut blocks, Terminator::Goto(header), None);
    let cfg = build_cfg(blocks, entry, exit, 2, &[], vec![]);

    let errs: FxHashSet<_> = definite_assignment(&cfg)
        .errors
        .into_iter()
        .map(|e| (e.binding, e.use_expr))
        .collect();
    assert_eq!(
        errs,
        FxHashSet::from_iter([(binding(0), expr(3)), (binding(1), expr(2))]),
    );
}

#[test]
fn dead_edges_carry_pre_jump_assignment_state_into_dead_code() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    // Dead code reached via Kotlin dead edge inherits pre-return state `{b0}`.
    let dead_after_return = block_with(
        &mut blocks,
        &[rd(0, 10), rd(1, 11)],
        Terminator::Unreachable,
    );
    // Isolated Java-style unreachable block starts vacuously assigned.
    let _isolated_dead = block_with(&mut blocks, &[rd(1, 12)], Terminator::Unreachable);

    let entry = block_with(
        &mut blocks,
        &[decl(0), decl(1), wr(0, 1)],
        Terminator::Return { exit },
    );
    blocks[entry].dead_successor = Some(dead_after_return);
    let cfg = build_cfg(blocks, entry, exit, 2, &[], vec![]);

    assert_eq!(definite_assignment(&cfg).errors, vec![uba(1, 11)]);
}

#[test]
fn lambda_seeded_from_enclosing_state_and_errors_ordered_in_source_order() {
    let lambda = single_block_lambda(
        &[rd(1, 20), rd(3, 21), rd(0, 22), decl(4), rd(4, 23)],
        5,
        &[3],
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[
            decl(0),
            decl(1),
            decl(2),
            rd(0, 10),
            wr(1, 11),
            CfgOp::Nested(0),
            rd(2, 30),
        ],
        Terminator::Goto(exit),
    );
    let root = build_cfg(
        blocks,
        entry,
        exit,
        5,
        &[],
        vec![stored_nested(100, lambda)],
    );

    assert_eq!(
        definite_assignment(&root).errors,
        vec![uba(0, 10), uba(2, 30)]
    );
    assert_eq!(
        definite_assignment_with_lambdas(&root).errors,
        vec![uba(0, 10), uba(0, 22), uba(4, 23), uba(2, 30)],
    );

    let root_ptr = std::ptr::from_ref(&root);
    let lambda_ptr = std::ptr::from_ref(&root.nested[0].graph);
    assert_eq!(
        definite_assignment_with_lambdas_by_graph(&root),
        vec![
            (uba(0, 10), root_ptr),
            (uba(0, 22), lambda_ptr),
            (uba(4, 23), lambda_ptr),
            (uba(2, 30), root_ptr),
        ],
    );
}

#[test]
fn solved_definite_assignment_before_intersects_copies_checks_lambdas_and_skips_unreachable() {
    let (e_before, e_copy, e_copy_dead_primary, e_dead, e_unlowered, e_in_lambda) =
        (expr(1), expr(2), expr(3), expr(4), expr(5), expr(6));

    let mut lambda = single_block_lambda(&[wr(2, 50), CfgOp::Expr(e_in_lambda)], 3, &[]);
    let l_entry = lambda.entry;
    lambda.expr_block_map.insert(e_in_lambda, l_entry);

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let copy_a = block_with(
        &mut blocks,
        &[
            wr(2, 51),
            CfgOp::Expr(e_copy),
            CfgOp::Expr(e_copy_dead_primary),
        ],
        Terminator::Goto(exit),
    );
    let copy_b = block_with(&mut blocks, &[CfgOp::Expr(e_copy)], Terminator::Goto(exit));
    let dead_blk = block_with(
        &mut blocks,
        &[CfgOp::Expr(e_dead), CfgOp::Expr(e_copy_dead_primary)],
        Terminator::Unreachable,
    );
    let entry = block_with(
        &mut blocks,
        &[
            decl(0),
            decl(2),
            CfgOp::Expr(e_before),
            wr(0, 53),
            CfgOp::Nested(0),
        ],
        branch(52, copy_a, copy_b),
    );
    let mut root = build_cfg(
        blocks,
        entry,
        exit,
        3,
        &[1],
        vec![stored_nested(100, lambda)],
    );
    root.expr_block_map.insert(e_before, entry);
    root.expr_block_map.insert(e_copy, copy_a);
    root.expr_copy_blocks
        .insert(e_copy, SmallVec::from_slice(&[copy_b]));
    root.expr_block_map.insert(e_copy_dead_primary, dead_blk);
    root.expr_copy_blocks
        .insert(e_copy_dead_primary, SmallVec::from_slice(&[copy_a]));
    root.expr_block_map.insert(e_dead, dead_blk);

    let solved = solve_definite_assignment_with_lambdas(&root);
    assert!(solved.errors_with_graph.is_empty());
    assert_eq!(
        solved.definitely_assigned_before(e_before),
        Some(bitset_of(3, &[1]))
    );
    // `copy_a` has `{0, 1, 2}`, `copy_b` has `{0, 1}` -> intersection `{0, 1}`.
    assert_eq!(
        solved.definitely_assigned_before(e_copy),
        Some(bitset_of(3, &[0, 1]))
    );
    // Primary block is unreachable, so only reachable copy `copy_a` contributes `{0, 1, 2}`.
    assert_eq!(
        solved.definitely_assigned_before(e_copy_dead_primary),
        Some(bitset_of(3, &[0, 1, 2])),
    );
    assert_eq!(
        solved.definitely_assigned_before(e_in_lambda),
        Some(bitset_of(3, &[0, 1, 2])),
    );
    assert_eq!(solved.definitely_assigned_before(e_dead), None);
    assert_eq!(solved.definitely_assigned_before(e_unlowered), None);
}

#[test]
fn normal_completion_queries_cover_empty_all_none_partly_and_untracked() {
    let (b0, b1, b2, untracked) = (binding(0), binding(1), binding(2), binding(9));
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let then_blk = block_with(&mut blocks, &[wr(0, 1), wr(1, 2)], Terminator::Goto(exit));
    let else_blk = block_with(&mut blocks, &[wr(0, 3)], Terminator::Return { exit });
    let entry = alloc_block(&mut blocks, branch(4, then_blk, else_blk), None);
    let cfg = build_cfg(blocks, entry, exit, 3, &[], vec![]);

    assert!(unassigned_at_normal_completion(&cfg, &[]).is_empty());
    assert!(partly_assigned_at_normal_completion(&cfg, &[]).is_empty());

    let candidates = [b0, b1, b2, untracked];
    assert_eq!(
        unassigned_at_normal_completion(&cfg, &candidates),
        vec![b1, b2]
    );
    assert_eq!(
        partly_assigned_at_normal_completion(&cfg, &candidates),
        vec![b1]
    );
}

#[test]
fn abrupt_only_and_nonlocal_exit_bodies_have_no_normal_completion_gaps() {
    let b0 = binding(0);

    // Body that only throws completes abruptly: nothing unassigned or partly assigned.
    let mut throw_blocks = Arena::new();
    let throw_exit = alloc_block(&mut throw_blocks, Terminator::Unreachable, None);
    let throw_entry = block_with(
        &mut throw_blocks,
        &[decl(0)],
        Terminator::Throw { target: throw_exit },
    );
    let throw_cfg = build_cfg(throw_blocks, throw_entry, throw_exit, 1, &[], vec![]);
    assert!(unassigned_at_normal_completion(&throw_cfg, &[b0]).is_empty());
    assert!(partly_assigned_at_normal_completion(&throw_cfg, &[b0]).is_empty());

    // Lambda whose only unassigned exit is a non-local exit: excluded from normal exits.
    let mut nl_blocks = Arena::new();
    let nl_exit = alloc_block(&mut nl_blocks, Terminator::Unreachable, None);
    let normal_blk = block_with(&mut nl_blocks, &[wr(0, 1)], Terminator::Goto(nl_exit));
    let nonlocal_blk = alloc_block(&mut nl_blocks, Terminator::Return { exit: nl_exit }, None);
    let nl_entry = alloc_block(&mut nl_blocks, branch(2, normal_blk, nonlocal_blk), None);
    let nl_cfg = make_cfg(
        nl_blocks,
        nl_entry,
        nl_exit,
        locals(1),
        Box::new([]),
        Box::new([]),
        Box::new([(expr(90), nonlocal_blk)]),
    );
    assert!(unassigned_at_normal_completion(&nl_cfg, &[b0]).is_empty());
    assert!(partly_assigned_at_normal_completion(&nl_cfg, &[b0]).is_empty());
}

#[test]
fn final_write_violations_classifies_all_four_variants_and_clean_blank_final() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    // Loop: `b3` is `AssignedInLoop`; `b5` is re-declared per pass so its write is clean.
    let loop_header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let loop_body = block_with(
        &mut blocks,
        &[wr(3, 40), decl(5), wr(5, 41)],
        Terminator::Goto(loop_header),
    );
    blocks[loop_header].terminator = branch(42, loop_body, exit);

    // Join: `b2` was assigned on `then_blk`, so rewriting it is `MightAlreadyBeAssigned`.
    let join = block_with(&mut blocks, &[wr(2, 30)], Terminator::Goto(loop_header));
    let then_blk = block_with(&mut blocks, &[wr(2, 20), wr(4, 21)], Terminator::Goto(join));
    let else_blk = block_with(&mut blocks, &[wr(4, 22)], Terminator::Goto(join));
    let entry = block_with(
        &mut blocks,
        &[
            wr(0, 10),
            decl(1),
            wr(1, 11),
            wr(1, 12),
            decl(2),
            decl(3),
            decl(4),
        ],
        branch(15, then_blk, else_blk),
    );
    let mut cfg = build_cfg(blocks, entry, exit, 6, &[0], vec![]);
    cfg.declared_with_value = Arc::new(FxHashSet::from_iter([binding(1)]));

    let mut all: Vec<_> = final_write_violations(&cfg, |_| true)
        .into_iter()
        .map(|w| (w.binding, w.write_expr, w.violation))
        .collect();
    all.sort_by_key(|(b, e, _)| (b.into_raw().into_u32(), e.into_raw().into_u32()));
    assert_eq!(
        all,
        vec![
            (binding(0), expr(10), FinalViolation::Param),
            (binding(1), expr(12), FinalViolation::Initialized),
            (binding(2), expr(30), FinalViolation::MightAlreadyBeAssigned),
            (binding(3), expr(40), FinalViolation::AssignedInLoop),
        ],
    );

    // `is_immutable` filter suppresses mutable bindings cleanly.
    assert_eq!(
        final_write_violations(&cfg, |b| b == binding(0) || b == binding(3)),
        vec![
            fw(0, 10, FinalViolation::Param),
            fw(3, 40, FinalViolation::AssignedInLoop),
        ],
    );
}

#[test]
fn final_write_assigned_before_loop_reports_might_already_be_assigned() {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let body = block_with(
        &mut blocks,
        &[wr(0, 10), wr(1, 11)],
        Terminator::Goto(header),
    );
    blocks[header].terminator = branch(12, body, exit);
    let entry = block_with(
        &mut blocks,
        &[decl(0), wr(0, 1), decl(1)],
        Terminator::Goto(header),
    );
    let cfg = build_cfg(blocks, entry, exit, 2, &[], vec![]);

    assert_eq!(
        final_write_violations(&cfg, |_| true),
        vec![
            fw(0, 10, FinalViolation::MightAlreadyBeAssigned),
            fw(1, 11, FinalViolation::AssignedInLoop),
        ],
    );
}

#[test]
fn kotlin_reassignments_inherits_caller_state_for_inplace_callbacks() {
    let cb = single_block_lambda(&[wr(0, 20), wr(1, 21), wr(2, 22), wr(3, 23)], 4, &[]);

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[
            decl(0),
            wr(0, 1),
            decl(1),
            decl(3),
            wr(3, 2),
            CfgOp::Nested(0),
            wr(1, 30),
        ],
        Terminator::Goto(exit),
    );
    let root = build_cfg(blocks, entry, exit, 4, &[2], vec![inplace_nested(100, cb)]);

    // `b3` is mutable (`is_immutable` false), so only `b0`, `b1` (after cb), and `b2` fire.
    let violations: FxHashSet<_> = kotlin_reassignments(&root, |b| b != binding(3))
        .into_iter()
        .collect();
    assert_eq!(
        violations,
        FxHashSet::from_iter([
            (binding(0), expr(20)),
            (binding(1), expr(30)),
            (binding(2), expr(22)),
        ]),
    );
}

#[test]
fn kotlin_reassignments_isolates_stored_lambda_regions_and_tracks_dead_edges() {
    // Stored lambda writes outer `b0` (skipped), reassigns own `b1`, writes own param `b2`.
    let stored = single_block_lambda(
        &[wr(0, 50), decl(1), wr(1, 51), wr(1, 52), wr(2, 53)],
        4,
        &[2],
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_after_return = block_with(&mut blocks, &[wr(3, 60)], Terminator::Unreachable);
    let entry = block_with(
        &mut blocks,
        &[decl(0), wr(0, 1), CfgOp::Nested(0), decl(3), wr(3, 2)],
        Terminator::Return { exit },
    );
    blocks[entry].dead_successor = Some(dead_after_return);
    let root = build_cfg(
        blocks,
        entry,
        exit,
        4,
        &[],
        vec![stored_nested(200, stored)],
    );

    let violations: FxHashSet<_> = kotlin_reassignments(&root, |_| true).into_iter().collect();
    assert_eq!(
        violations,
        FxHashSet::from_iter([
            (binding(1), expr(52)),
            (binding(2), expr(53)),
            (binding(3), expr(60)),
        ]),
    );
}

#[test]
fn not_effectively_final_covers_params_branches_loops_switch_unassign_and_lambdas() {
    // Lambda writes outer `b6` (not eff. final), own `b7` once (eff. final), `b8` twice.
    let lambda = single_block_lambda(
        &[wr(6, 70), decl(7), wr(7, 71), decl(8), wr(8, 72), wr(8, 73)],
        9,
        &[],
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    // Switch for `b5`: declared with value in case 1, `Unassign` + write in case 2.
    let case1 = block_with(&mut blocks, &[decl(5), wr(5, 50)], Terminator::Goto(exit));
    let case2 = block_with(
        &mut blocks,
        &[CfgOp::Unassign(binding(5)), wr(5, 51)],
        Terminator::Goto(exit),
    );
    let switch_blk = alloc_block(
        &mut blocks,
        Terminator::Switch {
            scrutinee: expr(52),
            arms: Box::new([(None, case1), (None, case2)]),
            default: None,
        },
        None,
    );

    // Loop for `b3` (back-edge write -> not eff. final).
    let loop_header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let loop_body = block_with(&mut blocks, &[wr(3, 40)], Terminator::Goto(loop_header));
    blocks[loop_header].terminator = branch(41, loop_body, switch_blk);

    // Diamond: `b2` written on `then` + `join` (not eff. final); `b4` once per arm (eff. final).
    let join = block_with(&mut blocks, &[wr(2, 30)], Terminator::Goto(loop_header));
    let then_blk = block_with(&mut blocks, &[wr(2, 20), wr(4, 21)], Terminator::Goto(join));
    let else_blk = block_with(&mut blocks, &[wr(4, 22)], Terminator::Goto(join));
    let entry = block_with(
        &mut blocks,
        &[
            wr(0, 10),
            decl(1),
            wr(1, 11),
            wr(1, 12),
            decl(2),
            decl(3),
            decl(4),
            decl(6),
            CfgOp::Nested(0),
        ],
        branch(15, then_blk, else_blk),
    );

    let mut root = build_cfg(
        blocks,
        entry,
        exit,
        9,
        &[0],
        vec![stored_nested(300, lambda)],
    );
    root.declared_with_value = Arc::new(FxHashSet::from_iter([binding(5)]));

    assert_eq!(
        not_effectively_final(&root),
        FxHashSet::from_iter([
            binding(0),
            binding(1),
            binding(2),
            binding(3),
            binding(6),
            binding(8),
        ]),
    );
}

#[test]
fn graphs_with_lambdas_and_declared_in_all_preserve_bfs_order_and_transitive_declarations() {
    let grandchild = single_block_lambda(&[decl(6)], 7, &[5]);
    let child_one = single_block_lambda(&[decl(4)], 7, &[]);

    let mut c0_blocks = Arena::new();
    let c0_exit = alloc_block(&mut c0_blocks, Terminator::Unreachable, None);
    let c0_entry = block_with(
        &mut c0_blocks,
        &[decl(3), CfgOp::Nested(0)],
        Terminator::Goto(c0_exit),
    );
    let child_zero = build_cfg(
        c0_blocks,
        c0_entry,
        c0_exit,
        7,
        &[2],
        vec![stored_nested(102, grandchild)],
    );

    let mut r_blocks = Arena::new();
    let r_exit = alloc_block(&mut r_blocks, Terminator::Unreachable, None);
    let r_entry = block_with(
        &mut r_blocks,
        &[decl(1), CfgOp::Nested(0), CfgOp::Nested(1)],
        Terminator::Goto(r_exit),
    );
    let root = build_cfg(
        r_blocks,
        r_entry,
        r_exit,
        7,
        &[0],
        vec![
            stored_nested(100, child_zero),
            stored_nested(101, child_one),
        ],
    );

    let root_ptr = std::ptr::from_ref(&root);
    let c0_ptr = std::ptr::from_ref(&root.nested[0].graph);
    let c1_ptr = std::ptr::from_ref(&root.nested[1].graph);
    let gc_ptr = std::ptr::from_ref(&root.nested[0].graph.nested[0].graph);

    let bfs: Vec<*const Cfg<'_>> = graphs_with_lambdas(&root)
        .into_iter()
        .map(std::ptr::from_ref)
        .collect();
    assert_eq!(bfs, vec![root_ptr, c0_ptr, c1_ptr, gc_ptr]);

    let declared = declared_in_all(&root);
    assert_eq!(
        declared.get(&gc_ptr),
        Some(&FxHashSet::from_iter([binding(5), binding(6)])),
    );
    assert_eq!(
        declared.get(&c1_ptr),
        Some(&FxHashSet::from_iter([binding(4)])),
    );
    assert_eq!(
        declared.get(&c0_ptr),
        Some(&FxHashSet::from_iter([
            binding(2),
            binding(3),
            binding(5),
            binding(6),
        ])),
    );
    assert_eq!(
        declared.get(&root_ptr),
        Some(&FxHashSet::from_iter((0..7).map(binding))),
    );
}
