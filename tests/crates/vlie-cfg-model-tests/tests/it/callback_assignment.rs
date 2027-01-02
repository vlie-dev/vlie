// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for in-place callback definite- and possible-assignment summaries
//! and edge-sensitive exception propagation in `vlie_cfg_model`.

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::FxHashSet;

use vlie_cfg_model::definite_assignment::{
    DefiniteAssignment, FinalViolation, FinalWrite, UseBeforeAssignment, declared_in_all,
    definite_assignment, definite_assignment_with_lambdas,
    definite_assignment_with_lambdas_by_graph, final_write_violations, graphs_with_lambdas,
    kotlin_reassignments, not_effectively_final, partly_assigned_at_normal_completion,
    solve_definite_assignment_with_lambdas, unassigned_at_normal_completion,
};
use vlie_cfg_model::liveness::liveness;
use vlie_cfg_model::{
    BasicBlock, BasicBlockId, BitSet, Cfg, CfgOp, NestedGraph, Terminator, solve,
};
use vlie_hir_queries::{BindingId, ExprId};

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

fn bitset_from_mask(len: usize, mask: u8) -> BitSet {
    let mut bits = BitSet::new_empty(len);
    for i in 0..len {
        if (mask >> i) & 1 != 0 {
            bits.insert(i);
        }
    }
    bits
}

fn params_from_mask(len: usize, mask: u8) -> Box<[usize]> {
    (0..len).filter(|&i| (mask >> i) & 1 != 0).collect()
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

fn root_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
    num_locals: u32,
    nested: Vec<NestedGraph<'static>>,
) -> Cfg<'static> {
    make_cfg(
        blocks,
        entry,
        exit,
        locals(num_locals),
        Box::new([]),
        nested.into_boxed_slice(),
        Box::new([]),
    )
}

fn lambda_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
    num_locals: u32,
    nested: Vec<NestedGraph<'static>>,
    nonlocal_exits: Vec<(ExprId<'static>, BasicBlockId<'static>)>,
) -> Cfg<'static> {
    let mut cfg = make_cfg(
        blocks,
        entry,
        exit,
        locals(num_locals),
        Box::new([]),
        nested.into_boxed_slice(),
        nonlocal_exits.into_boxed_slice(),
    );
    cfg.lambda_body = true;
    cfg
}

fn single_throw_callback(num_locals: u32, written: u32, e: u32) -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[wr(written, e)],
        Terminator::Throw { target: exit },
    );
    lambda_cfg(blocks, entry, exit, num_locals, vec![], vec![])
}

fn partial_throw_callback(num_locals: u32, written: u32, e: u32) -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let throws = block_with(
        &mut blocks,
        &[wr(written, e)],
        Terminator::Throw { target: exit },
    );
    let normal = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    let entry = alloc_block(&mut blocks, branch(e + 1, throws, normal), None);
    lambda_cfg(blocks, entry, exit, num_locals, vec![], vec![])
}

fn try_catch_caller(
    cb: NestedGraph<'static>,
    after_write: Option<u32>,
    catch_ops: &[CfgOp<'static>],
    num_locals: u32,
) -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let catch = block_with(&mut blocks, catch_ops, Terminator::Goto(exit));
    let try_term = match after_write {
        Some(e) => {
            let after = block_with(&mut blocks, &[wr(0, e)], Terminator::Goto(exit));
            Terminator::Goto(after)
        }
        None => Terminator::Unreachable,
    };
    let try_blk = alloc_block(&mut blocks, try_term, Some(catch));
    blocks[try_blk].ops.push(CfgOp::Nested(0));
    let entry = alloc_block(&mut blocks, Terminator::Goto(try_blk), None);
    for i in 0..num_locals {
        blocks[entry].ops.push(decl(i));
    }
    root_cfg(blocks, entry, exit, num_locals, vec![cb])
}

#[test]
fn out_of_range_nested_op_does_not_panic() {
    let b0 = binding(0);
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[
            decl(0),
            CfgOp::Nested(99),
            CfgOp::NestedExit(99, expr(1)),
            rd(0, 2),
        ],
        Terminator::Goto(exit),
    );
    let cfg = root_cfg(blocks, entry, exit, 1, vec![]);

    let err = uba(0, 2);
    let ptr = std::ptr::from_ref(&cfg);
    assert_eq!(definite_assignment(&cfg).errors, vec![err]);
    assert_eq!(definite_assignment_with_lambdas(&cfg).errors, vec![err]);
    assert_eq!(
        definite_assignment_with_lambdas_by_graph(&cfg),
        vec![(err, ptr)]
    );
    assert_eq!(
        solve_definite_assignment_with_lambdas(&cfg).errors_with_graph,
        vec![(err, ptr)],
    );
    assert_eq!(unassigned_at_normal_completion(&cfg, &[b0]), vec![b0]);
    assert!(partly_assigned_at_normal_completion(&cfg, &[b0]).is_empty());
    assert!(final_write_violations(&cfg, |_| true).is_empty());
    assert!(kotlin_reassignments(&cfg, |_| true).is_empty());
    assert!(not_effectively_final(&cfg).is_empty());
    assert_eq!(graphs_with_lambdas(&cfg).len(), 1);

    let declared = declared_in_all(&cfg);
    assert_eq!(declared.len(), 1);
    assert_eq!(declared.get(&ptr), Some(&FxHashSet::from_iter([b0])));

    let live = liveness(&cfg, |_| true);
    assert!(live.unread_locals.is_empty());
    assert!(live.dead_stores.is_empty());
}

fn build_branching_partial_callback() -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let then_blk = block_with(&mut blocks, &[wr(0, 1), wr(1, 2)], Terminator::Goto(exit));
    let else_norm = block_with(&mut blocks, &[wr(0, 3), wr(3, 4)], Terminator::Goto(exit));
    let else_jump = block_with(
        &mut blocks,
        &[wr(0, 5), wr(2, 6)],
        Terminator::Return { exit },
    );
    let else_split = alloc_block(&mut blocks, branch(7, else_norm, else_jump), None);
    let entry = alloc_block(&mut blocks, branch(8, then_blk, else_split), None);
    lambda_cfg(blocks, entry, exit, 4, vec![], vec![(expr(90), else_jump)])
}

fn build_vacuous_unassign_loop_callback() -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let vac = block_with(&mut blocks, &[CfgOp::Vacuous], Terminator::Goto(exit));
    let norm = block_with(&mut blocks, &[wr(0, 10), decl(3)], Terminator::Goto(exit));
    let after = alloc_block(&mut blocks, branch(11, vac, norm), None);
    let jump_blk = block_with(&mut blocks, &[wr(1, 12)], Terminator::Return { exit });
    let header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let body = block_with(
        &mut blocks,
        &[CfgOp::Unassign(binding(2)), wr(0, 14)],
        branch(13, header, jump_blk),
    );
    blocks[header].terminator = branch(15, body, after);
    let entry = alloc_block(&mut blocks, Terminator::Goto(header), None);
    lambda_cfg(blocks, entry, exit, 4, vec![], vec![(expr(90), jump_blk)])
}

fn build_nested_grandchild_callback() -> Cfg<'static> {
    let mut g_blocks = Arena::new();
    let g_exit = alloc_block(&mut g_blocks, Terminator::Unreachable, None);
    let g_norm = block_with(&mut g_blocks, &[wr(0, 20)], Terminator::Goto(g_exit));
    let g_jump = block_with(
        &mut g_blocks,
        &[wr(1, 21)],
        Terminator::Return { exit: g_exit },
    );
    let g_entry = alloc_block(&mut g_blocks, branch(22, g_norm, g_jump), None);
    let grandchild = lambda_cfg(
        g_blocks,
        g_entry,
        g_exit,
        4,
        vec![],
        vec![(expr(90), g_jump)],
    );

    let mut c_blocks = Arena::new();
    let c_exit = alloc_block(&mut c_blocks, Terminator::Unreachable, None);
    let c_norm = block_with(
        &mut c_blocks,
        &[CfgOp::Nested(0), wr(2, 23)],
        Terminator::Goto(c_exit),
    );
    let c_jump = block_with(
        &mut c_blocks,
        &[CfgOp::NestedExit(0, expr(90)), wr(3, 24)],
        Terminator::Return { exit: c_exit },
    );
    let c_entry = alloc_block(&mut c_blocks, branch(25, c_norm, c_jump), None);
    lambda_cfg(
        c_blocks,
        c_entry,
        c_exit,
        4,
        vec![inplace_nested(501, grandchild)],
        vec![(expr(90), c_jump)],
    )
}

fn build_abrupt_only_callback() -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let throws = block_with(
        &mut blocks,
        &[wr(0, 30)],
        Terminator::Throw { target: exit },
    );
    let jumps = block_with(&mut blocks, &[wr(1, 31)], Terminator::Return { exit });
    let entry = alloc_block(&mut blocks, branch(32, throws, jumps), None);
    lambda_cfg(blocks, entry, exit, 4, vec![], vec![(expr(90), jumps)])
}

fn intersect_union_seed(states: impl Iterator<Item = BitSet>, seed: &BitSet) -> BitSet {
    let mut common: Option<BitSet> = None;
    for state in states {
        if let Some(acc) = &mut common {
            acc.intersect_with(&state);
        } else {
            common = Some(state);
        }
    }
    match common {
        Some(mut s) => {
            s.union_with(seed);
            s
        }
        None => seed.clone(),
    }
}

#[test]
fn callback_summary_matches_direct_seeded_solve_for_all_seeds() {
    type CallbackFactory = (&'static str, fn() -> Cfg<'static>);
    let cases: [CallbackFactory; 4] = [
        ("branching-partial", build_branching_partial_callback),
        (
            "vacuous-unassign-loop",
            build_vacuous_unassign_loop_callback,
        ),
        ("nested-grandchild", build_nested_grandchild_callback),
        ("abrupt-only", build_abrupt_only_callback),
    ];
    let jump = expr(90);

    for (name, build_cb) in cases {
        for seed_mask in 0u8..16 {
            let seed_bits = bitset_from_mask(4, seed_mask);

            let mut direct = build_cb();
            direct.params = params_from_mask(4, seed_mask);
            let direct_res = solve(&DefiniteAssignment::new(&direct), &direct);

            let expected_normal = intersect_union_seed(
                direct
                    .normal_exits(&direct_res.traversal.reachable)
                    .into_iter()
                    .map(|blk| direct_res.block_exit[blk].clone()),
                &seed_bits,
            );
            let expected_jump = intersect_union_seed(
                direct
                    .nonlocal_exits
                    .iter()
                    .filter(|&&(src, blk)| src == jump && direct_res.traversal.is_reachable(blk))
                    .map(|&(_, blk)| direct_res.block_exit[blk].clone()),
                &seed_bits,
            );

            let mut blocks = Arena::new();
            let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
            let call_normal = block_with(&mut blocks, &[CfgOp::Nested(0)], Terminator::Goto(exit));
            let call_jump = block_with(
                &mut blocks,
                &[CfgOp::NestedExit(0, jump)],
                Terminator::Goto(exit),
            );
            let entry = alloc_block(&mut blocks, branch(99, call_normal, call_jump), None);
            let mut caller = root_cfg(
                blocks,
                entry,
                exit,
                4,
                vec![inplace_nested(500, build_cb())],
            );
            caller.params = params_from_mask(4, seed_mask);
            let caller_res = solve(&DefiniteAssignment::new(&caller), &caller);

            assert_eq!(
                caller_res.block_exit[call_normal], expected_normal,
                "case `{name}`, seed {seed_mask:#06b}: normal completion mismatch",
            );
            assert_eq!(
                caller_res.block_exit[call_jump], expected_jump,
                "case `{name}`, seed {seed_mask:#06b}: nonlocal exit mismatch",
            );
        }
    }
}

#[test]
fn multilevel_inplace_callbacks_propagate_normal_and_nonlocal_writes() {
    let jump = expr(90);
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let norm_arm = block_with(
        &mut blocks,
        &[
            CfgOp::Nested(0),
            rd(0, 100),
            rd(1, 101),
            rd(2, 102),
            rd(3, 103),
            wr(0, 110),
            wr(2, 111),
        ],
        Terminator::Goto(exit),
    );
    let jump_arm = block_with(
        &mut blocks,
        &[
            CfgOp::NestedExit(0, jump),
            rd(0, 104),
            rd(1, 105),
            rd(2, 106),
            rd(3, 107),
            wr(1, 112),
            wr(3, 113),
        ],
        Terminator::Goto(exit),
    );
    let entry = block_with(
        &mut blocks,
        &[decl(0), decl(1), decl(2), decl(3)],
        branch(99, norm_arm, jump_arm),
    );
    let root = root_cfg(
        blocks,
        entry,
        exit,
        4,
        vec![inplace_nested(500, build_nested_grandchild_callback())],
    );

    let da_errors: FxHashSet<_> = definite_assignment(&root)
        .errors
        .into_iter()
        .map(|e| (e.binding, e.use_expr))
        .collect();
    assert_eq!(
        da_errors,
        FxHashSet::from_iter([
            (binding(1), expr(101)),
            (binding(3), expr(103)),
            (binding(0), expr(104)),
            (binding(2), expr(106)),
        ]),
    );

    let expected_writes = FxHashSet::from_iter([
        (binding(0), expr(110)),
        (binding(2), expr(111)),
        (binding(1), expr(112)),
        (binding(3), expr(113)),
    ]);
    let final_writes: FxHashSet<_> = final_write_violations(&root, |_| true)
        .into_iter()
        .map(|w| {
            assert_eq!(w.violation, FinalViolation::MightAlreadyBeAssigned);
            (w.binding, w.write_expr)
        })
        .collect();
    assert_eq!(final_writes, expected_writes);
    assert_eq!(
        kotlin_reassignments(&root, |_| true)
            .into_iter()
            .collect::<FxHashSet<_>>(),
        expected_writes,
    );
}

#[test]
fn callback_without_normal_completion_propagates_only_nonlocal_exit() {
    let jump = expr(77);

    // Always-throwing callback: `CfgOp::Nested` does not claim normal-completion writes.
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[decl(0), CfgOp::Nested(0), rd(0, 10)],
        Terminator::Goto(exit),
    );
    let throw_caller = root_cfg(
        blocks,
        entry,
        exit,
        1,
        vec![inplace_nested(200, single_throw_callback(1, 0, 1))],
    );
    assert_eq!(definite_assignment(&throw_caller).errors, vec![uba(0, 10)]);

    // Always-jumping callback: `Nested` leaves `b0` unassigned; `NestedExit` assigns it.
    let mut jcb_blocks = Arena::new();
    let jcb_exit = alloc_block(&mut jcb_blocks, Terminator::Unreachable, None);
    let jcb_entry = block_with(
        &mut jcb_blocks,
        &[wr(0, 2)],
        Terminator::Return { exit: jcb_exit },
    );
    let jump_cb = lambda_cfg(
        jcb_blocks,
        jcb_entry,
        jcb_exit,
        1,
        vec![],
        vec![(jump, jcb_entry)],
    );

    let mut j_blocks = Arena::new();
    let j_exit = alloc_block(&mut j_blocks, Terminator::Unreachable, None);
    let after_nested = block_with(
        &mut j_blocks,
        &[CfgOp::Nested(0), rd(0, 11)],
        Terminator::Goto(j_exit),
    );
    let after_exit = block_with(
        &mut j_blocks,
        &[CfgOp::NestedExit(0, jump), rd(0, 12)],
        Terminator::Goto(j_exit),
    );
    let j_entry = block_with(
        &mut j_blocks,
        &[decl(0)],
        branch(13, after_nested, after_exit),
    );
    let jump_caller = root_cfg(
        j_blocks,
        j_entry,
        j_exit,
        1,
        vec![inplace_nested(201, jump_cb)],
    );
    assert_eq!(definite_assignment(&jump_caller).errors, vec![uba(0, 11)]);
}

#[test]
fn shared_nonlocal_exit_intersects_definite_and_unions_possible_ignoring_unreachable() {
    let jump = expr(88);
    let mut cb_blocks = Arena::new();
    let cb_exit = alloc_block(&mut cb_blocks, Terminator::Unreachable, None);
    let jump_a = block_with(
        &mut cb_blocks,
        &[wr(0, 1), wr(1, 2)],
        Terminator::Return { exit: cb_exit },
    );
    let jump_b = block_with(
        &mut cb_blocks,
        &[wr(0, 3), wr(2, 4)],
        Terminator::Return { exit: cb_exit },
    );
    // Unreachable jump omits `b0` and writes `b3`; it must affect neither analysis.
    let jump_dead = block_with(
        &mut cb_blocks,
        &[wr(3, 5)],
        Terminator::Return { exit: cb_exit },
    );
    let cb_entry = alloc_block(&mut cb_blocks, branch(6, jump_a, jump_b), None);
    let cb = lambda_cfg(
        cb_blocks,
        cb_entry,
        cb_exit,
        4,
        vec![],
        vec![(jump, jump_a), (jump, jump_b), (jump, jump_dead)],
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = block_with(
        &mut blocks,
        &[
            decl(0),
            decl(1),
            decl(2),
            decl(3),
            CfgOp::NestedExit(0, jump),
            rd(0, 10),
            rd(1, 11),
            rd(2, 12),
            rd(3, 13),
            wr(0, 20),
            wr(1, 21),
            wr(2, 22),
            wr(3, 23),
        ],
        Terminator::Goto(exit),
    );
    let caller = root_cfg(blocks, entry, exit, 4, vec![inplace_nested(300, cb)]);

    assert_eq!(
        definite_assignment(&caller).errors,
        vec![uba(1, 11), uba(2, 12), uba(3, 13)]
    );
    assert_eq!(
        final_write_violations(&caller, |_| true),
        vec![
            fw(0, 20, FinalViolation::MightAlreadyBeAssigned),
            fw(1, 21, FinalViolation::MightAlreadyBeAssigned),
            fw(2, 22, FinalViolation::MightAlreadyBeAssigned),
        ],
    );
    assert_eq!(
        kotlin_reassignments(&caller, |_| true),
        vec![
            (binding(0), expr(20)),
            (binding(1), expr(21)),
            (binding(2), expr(22))
        ],
    );
}

#[test]
fn stored_lambda_does_not_propagate_writes_while_inplace_callback_does() {
    let build_caller = |make_nested: fn(u32, Cfg<'static>) -> NestedGraph<'static>| {
        let mut cb_blocks = Arena::new();
        let cb_exit = alloc_block(&mut cb_blocks, Terminator::Unreachable, None);
        let cb_entry = block_with(&mut cb_blocks, &[wr(0, 1)], Terminator::Goto(cb_exit));
        let cb = lambda_cfg(cb_blocks, cb_entry, cb_exit, 1, vec![], vec![]);

        let mut blocks = Arena::new();
        let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let entry = block_with(
            &mut blocks,
            &[decl(0), CfgOp::Nested(0), rd(0, 2), wr(0, 3)],
            Terminator::Goto(exit),
        );
        root_cfg(blocks, entry, exit, 1, vec![make_nested(400, cb)])
    };

    let stored = build_caller(stored_nested);
    assert_eq!(definite_assignment(&stored).errors, vec![uba(0, 2)]);
    assert!(final_write_violations(&stored, |_| true).is_empty());
    assert!(kotlin_reassignments(&stored, |_| true).is_empty());

    let in_place = build_caller(inplace_nested);
    assert!(definite_assignment(&in_place).errors.is_empty());
    assert_eq!(
        final_write_violations(&in_place, |_| true),
        vec![fw(0, 3, FinalViolation::MightAlreadyBeAssigned)],
    );
    assert_eq!(
        kotlin_reassignments(&in_place, |_| true),
        vec![(binding(0), expr(3))]
    );
}

#[test]
fn throwing_callback_propagates_during_invocation_writes_to_catch_handler() {
    let assert_catch_violation = |cfg: &Cfg<'static>, write_id: u32, label: &str| {
        assert_eq!(
            final_write_violations(cfg, |_| true),
            vec![fw(0, write_id, FinalViolation::MightAlreadyBeAssigned)],
            "{label}: final_write_violations mismatch",
        );
        assert_eq!(
            kotlin_reassignments(cfg, |_| true),
            vec![(binding(0), expr(write_id))],
            "{label}: kotlin_reassignments mismatch",
        );
    };

    // Case 1: callback writes `b0` and always throws (`normal == None`).
    let cfg1 = try_catch_caller(
        inplace_nested(600, single_throw_callback(2, 0, 1)),
        None,
        &[wr(0, 10), wr(1, 11)],
        2,
    );
    assert_catch_violation(&cfg1, 10, "always-throwing callback");

    // Case 2: callback writes `b0` only on a throwing branch; normal path leaves `b0` untouched.
    let cfg2 = try_catch_caller(
        inplace_nested(601, partial_throw_callback(2, 0, 2)),
        Some(20),
        &[wr(0, 21)],
        2,
    );
    assert_catch_violation(&cfg2, 21, "partial-throwing callback");

    // Case 3: grandchild writes `b0` and throws without a catch in child; root's catch sees it.
    let mut ch_blocks = Arena::new();
    let ch_exit = alloc_block(&mut ch_blocks, Terminator::Unreachable, None);
    let ch_invoke = block_with(&mut ch_blocks, &[CfgOp::Nested(0)], Terminator::Unreachable);
    let ch_norm = alloc_block(&mut ch_blocks, Terminator::Goto(ch_exit), None);
    let ch_entry = alloc_block(&mut ch_blocks, branch(5, ch_invoke, ch_norm), None);
    let child = lambda_cfg(
        ch_blocks,
        ch_entry,
        ch_exit,
        2,
        vec![inplace_nested(602, single_throw_callback(2, 0, 4))],
        vec![],
    );
    let cfg3 = try_catch_caller(inplace_nested(603, child), Some(30), &[wr(0, 31)], 2);
    assert_catch_violation(&cfg3, 31, "grandchild-throwing callback");

    // Case 4: explicit `Terminator::Throw` edge from a block invoking a partial-throwing callback.
    let mut blocks4 = Arena::new();
    let exit4 = alloc_block(&mut blocks4, Terminator::Unreachable, None);
    let catch4 = block_with(&mut blocks4, &[wr(0, 40)], Terminator::Goto(exit4));
    let throw4 = block_with(
        &mut blocks4,
        &[decl(0), CfgOp::Nested(0)],
        Terminator::Throw { target: catch4 },
    );
    let cfg4 = root_cfg(
        blocks4,
        throw4,
        exit4,
        1,
        vec![inplace_nested(700, partial_throw_callback(1, 0, 1))],
    );
    assert_catch_violation(&cfg4, 40, "explicit throw terminator");
}
