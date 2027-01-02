// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for backward `Liveness` dataflow, unread-local detection, and
//! dead-store analysis in `vlie_cfg_model::liveness`.

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::FxHashSet;
use smallvec::SmallVec;

use vlie_cfg_model::liveness::{DeadStore, Liveness, UnreadLocal, liveness};
use vlie_cfg_model::{
    BasicBlock, BasicBlockId, BitSet, Cfg, CfgOp, NestedGraph, Terminator, solve,
};
use vlie_hir_queries::BindingId;

use crate::support::{alloc_block, binding, expr, make_cfg};

fn locals(count: u32) -> Arc<[BindingId<'static>]> {
    (0..count).map(binding).collect()
}

fn bitset_of(len: usize, indices: &[usize]) -> BitSet {
    let mut set = BitSet::new_empty(len);
    for &i in indices {
        set.insert(i);
    }
    set
}

fn stored_nested(lambda_id: u32, graph: Cfg<'static>) -> NestedGraph<'static> {
    NestedGraph {
        lambda: expr(lambda_id),
        graph,
        invoked_in_place: false,
        called_in_place: false,
    }
}

fn plain_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
    num_locals: u32,
) -> Cfg<'static> {
    make_cfg(
        blocks,
        entry,
        exit,
        locals(num_locals),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    )
}

fn single_block_cfg(ops: &[CfgOp<'static>], num_locals: u32) -> Cfg<'static> {
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[entry].ops.extend(ops.iter().copied());
    plain_cfg(blocks, entry, exit, num_locals)
}

#[test]
fn liveness_backward_ops_gen_on_read_kill_on_write_declare_unassign_and_union_branches() {
    let (b0, b1, b2, b3) = (binding(0), binding(1), binding(2), binding(3));
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    // Tail blocks keep `b0`, `b2`, and `b3` live so every kill op removes an active bit.
    let tail_then = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[tail_then].ops.push(CfgOp::Read(b0, expr(20)));
    let tail_else = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[tail_else]
        .ops
        .extend([CfgOp::Read(b2, expr(21)), CfgOp::Read(b3, expr(22))]);

    let then_blk = alloc_block(&mut blocks, Terminator::Goto(tail_then), None);
    blocks[then_blk]
        .ops
        .extend([CfgOp::Write(b0, expr(1)), CfgOp::Read(b1, expr(2))]);
    let else_blk = alloc_block(&mut blocks, Terminator::Goto(tail_else), None);
    blocks[else_blk].ops.extend([
        CfgOp::Declare(b2),
        CfgOp::Unassign(b3),
        CfgOp::Read(b0, expr(3)),
    ]);
    let mid = alloc_block(
        &mut blocks,
        Terminator::Branch {
            condition: expr(4),
            then_block: then_blk,
            else_block: else_blk,
        },
        None,
    );
    let entry = alloc_block(&mut blocks, Terminator::Goto(mid), None);
    blocks[entry].ops.extend([
        CfgOp::Write(b0, expr(5)),
        CfgOp::Read(b2, expr(6)),
        CfgOp::Read(b3, expr(7)),
    ]);
    let cfg = plain_cfg(blocks, entry, exit, 4);

    let results = solve(&Liveness::new(&cfg), &cfg);
    // `then_blk` kills live `b0` and gens `b1`; `else_blk` kills `b2`/`b3` and gens `b0`.
    assert_eq!(results.block_exit[then_blk], bitset_of(4, &[0]));
    assert_eq!(results.block_entry[then_blk], bitset_of(4, &[1]));
    assert_eq!(results.block_exit[else_blk], bitset_of(4, &[2, 3]));
    assert_eq!(results.block_entry[else_blk], bitset_of(4, &[0]));
    // `mid` merges successors by union -> `{0, 1}`.
    assert_eq!(results.block_exit[mid], bitset_of(4, &[0, 1]));
    assert_eq!(results.block_entry[mid], bitset_of(4, &[0, 1]));
    // `entry` kills `b0` on `Write(b0)` and gens `b2`, `b3` on `Read`.
    assert_eq!(results.block_entry[entry], bitset_of(4, &[1, 2, 3]));
    assert_eq!(results.block_entry[exit], bitset_of(4, &[]));
}

#[test]
fn liveness_handler_preserves_write_but_declare_and_unassign_still_kill_inside_try() {
    let (b0, b1, b2, b3) = (binding(0), binding(1), binding(2), binding(3));
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    let after_try = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[after_try].ops.push(CfgOp::Read(b3, expr(1)));
    let catch_blk = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[catch_blk].ops.extend([
        CfgOp::Read(b0, expr(2)),
        CfgOp::Read(b1, expr(3)),
        CfgOp::Read(b2, expr(4)),
    ]);

    let try_blk = alloc_block(&mut blocks, Terminator::Goto(after_try), Some(catch_blk));
    blocks[try_blk].ops.extend([
        CfgOp::Write(b0, expr(10)),
        CfgOp::Declare(b1),
        CfgOp::Unassign(b2),
        CfgOp::Write(b3, expr(11)),
    ]);
    let entry = alloc_block(&mut blocks, Terminator::Goto(try_blk), None);
    let cfg = plain_cfg(blocks, entry, exit, 4);

    let results = solve(&Liveness::new(&cfg), &cfg);
    // Handler keeps `b0` live across `Write(b0)`, does not save `b3`, and never overrides
    // `Declare(b1)` or `Unassign(b2)`.
    assert_eq!(results.block_exit[try_blk], bitset_of(4, &[0, 1, 2, 3]));
    assert_eq!(results.block_entry[try_blk], bitset_of(4, &[0]));
    assert_eq!(results.block_entry[entry], bitset_of(4, &[0]));
}

#[test]
fn liveness_nested_and_nested_exit_gen_captured_outer_reads_transitively() {
    let (b0, b1, b2, b3, b4, b5) = (
        binding(0),
        binding(1),
        binding(2),
        binding(3),
        binding(4),
        binding(5),
    );
    let jump = expr(90);

    // Grandchild `G0` under `L0` reads outer `b1`.
    let g0 = single_block_cfg(&[CfgOp::Read(b1, expr(1))], 6);

    // Child `L0`: param `b2`, declares `b3`, reads `b0`, `b2`, `b3`, invokes `G0`;
    // unreachable block reads `b4` (excluded from `captured_reads`).
    let mut l0_blocks = Arena::new();
    let l0_exit = alloc_block(&mut l0_blocks, Terminator::Unreachable, None);
    let l0_dead = alloc_block(&mut l0_blocks, Terminator::Unreachable, None);
    l0_blocks[l0_dead].ops.push(CfgOp::Read(b4, expr(2)));
    let l0_entry = alloc_block(&mut l0_blocks, Terminator::Goto(l0_exit), None);
    l0_blocks[l0_entry].ops.extend([
        CfgOp::Declare(b3),
        CfgOp::Read(b0, expr(3)),
        CfgOp::Read(b2, expr(4)),
        CfgOp::Read(b3, expr(5)),
        CfgOp::Nested(0),
    ]);
    let l0 = make_cfg(
        l0_blocks,
        l0_entry,
        l0_exit,
        locals(6),
        Box::new([2]),
        Box::new([stored_nested(100, g0)]),
        Box::new([]),
    );

    // Grandchild `G1` under `L1` reads outer `b5`, reached via `NestedExit`.
    let g1 = single_block_cfg(&[CfgOp::Read(b5, expr(6))], 6);
    let mut l1_blocks = Arena::new();
    let l1_exit = alloc_block(&mut l1_blocks, Terminator::Unreachable, None);
    let l1_entry = alloc_block(&mut l1_blocks, Terminator::Goto(l1_exit), None);
    l1_blocks[l1_entry].ops.push(CfgOp::NestedExit(0, jump));
    let l1 = make_cfg(
        l1_blocks,
        l1_entry,
        l1_exit,
        locals(6),
        Box::new([]),
        Box::new([stored_nested(101, g1)]),
        Box::new([]),
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm_a = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[arm_a].ops.push(CfgOp::Nested(0));
    let arm_b = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[arm_b].ops.push(CfgOp::NestedExit(1, jump));
    let entry = alloc_block(
        &mut blocks,
        Terminator::Branch {
            condition: expr(7),
            then_block: arm_a,
            else_block: arm_b,
        },
        None,
    );
    let root = make_cfg(
        blocks,
        entry,
        exit,
        locals(6),
        Box::new([]),
        Box::new([stored_nested(200, l0), stored_nested(201, l1)]),
        Box::new([]),
    );

    let results = solve(&Liveness::new(&root), &root);
    assert_eq!(results.block_entry[arm_a], bitset_of(6, &[0, 1]));
    assert_eq!(results.block_entry[arm_b], bitset_of(6, &[5]));
    assert_eq!(results.block_entry[entry], bitset_of(6, &[0, 1, 5]));
}

#[test]
fn unread_locals_collects_no_writes_initializer_only_and_sorted_post_decl_writes() {
    let (b0, b1, b2, b3) = (binding(0), binding(1), binding(2), binding(3));
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dup_write_blk = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[dup_write_blk].ops.push(CfgOp::Write(b2, expr(25)));
    let entry = alloc_block(&mut blocks, Terminator::Goto(dup_write_blk), None);
    blocks[entry].ops.extend([
        CfgOp::Declare(b0),
        CfgOp::Declare(b1),
        CfgOp::Write(b1, expr(10)),
        CfgOp::Declare(b2),
        CfgOp::Write(b2, expr(20)),
        CfgOp::Write(b2, expr(35)),
        CfgOp::Write(b2, expr(25)),
        CfgOp::Declare(b3),
        CfgOp::Write(b3, expr(40)),
    ]);
    let mut cfg = plain_cfg(blocks, entry, exit, 4);
    cfg.declared_with_value = Arc::new(FxHashSet::from_iter([b1, b2]));

    let res = liveness(&cfg, |b| b != b3);
    assert_eq!(
        res.unread_locals,
        vec![
            UnreadLocal {
                binding: b0,
                assignments: vec![],
            },
            UnreadLocal {
                binding: b1,
                assignments: vec![],
            },
            UnreadLocal {
                binding: b2,
                assignments: vec![expr(25), expr(35)],
            },
        ],
    );
    assert!(res.dead_stores.is_empty());
}

#[test]
fn dead_stores_distinguish_initializer_overwritten_trailing_and_compound_writes() {
    let (b0, b1, b2) = (binding(0), binding(1), binding(2));
    let mut cfg = single_block_cfg(
        &[
            // `b0`: overwritten initializer (`e1`), live `e2`, trailing dead `e4`.
            CfgOp::Declare(b0),
            CfgOp::Write(b0, expr(1)),
            CfgOp::Write(b0, expr(2)),
            CfgOp::Read(b0, expr(3)),
            CfgOp::Write(b0, expr(4)),
            // `b1`: non-initializer write (`e5`) overwritten by live `e6`.
            CfgOp::Declare(b1),
            CfgOp::Write(b1, expr(5)),
            CfgOp::Write(b1, expr(6)),
            CfgOp::Read(b1, expr(7)),
            // `b2`: `e8` observed by compound assignment `e9`; `e9`'s write is unused.
            CfgOp::Declare(b2),
            CfgOp::Write(b2, expr(8)),
            CfgOp::Read(b2, expr(9)),
            CfgOp::Write(b2, expr(9)),
        ],
        3,
    );
    cfg.declared_with_value = Arc::new(FxHashSet::from_iter([b0]));

    let res = liveness(&cfg, |_| true);
    assert!(res.unread_locals.is_empty());
    assert_eq!(
        res.dead_stores,
        vec![
            DeadStore {
                binding: b0,
                write_expr: expr(1),
                initializer: true,
            },
            DeadStore {
                binding: b0,
                write_expr: expr(4),
                initializer: false,
            },
            DeadStore {
                binding: b1,
                write_expr: expr(5),
                initializer: false,
            },
            DeadStore {
                binding: b2,
                write_expr: expr(9),
                initializer: false,
            },
        ],
    );
}

#[test]
fn shared_write_expression_tracks_each_binding_independently() {
    let (x, y) = (binding(0), binding(1));
    let shared = expr(10);

    // `int y = x = 1; use(y);` (with an earlier read of `x` so `x` is not unread).
    let mut cfg = single_block_cfg(
        &[
            CfgOp::Declare(x),
            CfgOp::Write(x, expr(1)),
            CfgOp::Read(x, expr(2)),
            CfgOp::Declare(y),
            CfgOp::Write(x, shared),
            CfgOp::Write(y, shared),
            CfgOp::Read(y, expr(3)),
        ],
        2,
    );
    cfg.declared_with_value = Arc::new(FxHashSet::from_iter([x, y]));

    let res = liveness(&cfg, |_| true);
    assert!(res.unread_locals.is_empty());
    assert_eq!(
        res.dead_stores,
        vec![DeadStore {
            binding: x,
            write_expr: shared,
            initializer: false,
        }],
    );

    // When both `x` and `y` have dead writes sharing `shared`, both pairs appear sorted.
    let cfg_both = single_block_cfg(
        &[
            CfgOp::Declare(x),
            CfgOp::Write(x, expr(1)),
            CfgOp::Read(x, expr(2)),
            CfgOp::Declare(y),
            CfgOp::Write(y, expr(3)),
            CfgOp::Read(y, expr(4)),
            CfgOp::Write(y, shared),
            CfgOp::Write(x, shared),
        ],
        2,
    );
    assert_eq!(
        liveness(&cfg_both, |_| true).dead_stores,
        vec![
            DeadStore {
                binding: x,
                write_expr: shared,
                initializer: false,
            },
            DeadStore {
                binding: y,
                write_expr: shared,
                initializer: false,
            },
        ],
    );
}

#[test]
fn try_handler_preserves_prior_write_only_when_handler_reads_local() {
    let (b0, b1) = (binding(0), binding(1));
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let after = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[after]
        .ops
        .extend([CfgOp::Read(b0, expr(10)), CfgOp::Read(b1, expr(11))]);
    let catch_blk = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[catch_blk].ops.push(CfgOp::Read(b0, expr(12)));
    let try_blk = alloc_block(&mut blocks, Terminator::Goto(after), Some(catch_blk));
    blocks[try_blk].ops.extend([
        CfgOp::Write(b0, expr(1)),
        CfgOp::Write(b0, expr(2)),
        CfgOp::Write(b1, expr(3)),
        CfgOp::Write(b1, expr(4)),
    ]);
    let entry = alloc_block(&mut blocks, Terminator::Goto(try_blk), None);
    blocks[entry]
        .ops
        .extend([CfgOp::Declare(b0), CfgOp::Declare(b1)]);
    let cfg = plain_cfg(blocks, entry, exit, 2);

    let res = liveness(&cfg, |_| true);
    assert!(res.unread_locals.is_empty());
    // `b0`'s first write `expr(1)` can reach `catch_blk`; `b1`'s first write cannot.
    assert_eq!(
        res.dead_stores,
        vec![DeadStore {
            binding: b1,
            write_expr: expr(3),
            initializer: false,
        }],
    );
}

#[test]
fn duplicated_finally_copies_report_dead_store_only_when_every_reachable_copy_is_unread() {
    let (b0, b1) = (binding(0), binding(1));
    let (fin_live_once, fin_dead_all) = (expr(20), expr(21));

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let after_normal = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[after_normal].ops.push(CfgOp::Read(b0, expr(30)));

    // Normal-exit `finally` copy: `b0` is read afterward; `b1` is unread.
    let fin_normal = alloc_block(&mut blocks, Terminator::Goto(after_normal), None);
    blocks[fin_normal].ops.extend([
        CfgOp::Write(b0, fin_live_once),
        CfgOp::Write(b1, fin_dead_all),
    ]);
    // Abrupt-exit `finally` copy: neither `b0` nor `b1` is read afterward.
    let fin_throw = alloc_block(&mut blocks, Terminator::Throw { target: exit }, None);
    blocks[fin_throw].ops.extend([
        CfgOp::Write(b0, fin_live_once),
        CfgOp::Write(b1, fin_dead_all),
    ]);
    // Unreachable third copy does not affect reachability-gated dead-store merging.
    let fin_dead = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[fin_dead].ops.push(CfgOp::Write(b1, fin_dead_all));

    let entry = alloc_block(
        &mut blocks,
        Terminator::Branch {
            condition: expr(10),
            then_block: fin_normal,
            else_block: fin_throw,
        },
        None,
    );
    blocks[entry].ops.extend([
        CfgOp::Declare(b0),
        CfgOp::Declare(b1),
        CfgOp::Write(b1, expr(1)),
        CfgOp::Read(b1, expr(2)),
    ]);
    let mut cfg = plain_cfg(blocks, entry, exit, 2);
    cfg.expr_block_map.insert(fin_live_once, fin_normal);
    cfg.expr_copy_blocks
        .insert(fin_live_once, SmallVec::from_slice(&[fin_throw]));
    cfg.expr_block_map.insert(fin_dead_all, fin_normal);
    cfg.expr_copy_blocks
        .insert(fin_dead_all, SmallVec::from_slice(&[fin_throw, fin_dead]));

    let res = liveness(&cfg, |_| true);
    assert!(res.unread_locals.is_empty());
    assert_eq!(
        res.dead_stores,
        vec![DeadStore {
            binding: b1,
            write_expr: fin_dead_all,
            initializer: false,
        }],
    );
}

#[test]
fn dead_code_declaration_ignored_and_dead_read_suppresses_unread_and_dead_store() {
    let (b0, b1, b2) = (binding(0), binding(1), binding(2));
    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[dead].ops.extend([
        // `b0` declared only in unreachable code -> never reported.
        CfgOp::Declare(b0),
        CfgOp::Write(b0, expr(1)),
        // `b1` read only in unreachable code -> neither unread nor dead-stored.
        CfgOp::Read(b1, expr(2)),
        // Unreachable write to unread `b2` -> excluded from `assignments`.
        CfgOp::Write(b2, expr(3)),
    ]);

    let entry = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[entry].ops.extend([
        CfgOp::Declare(b1),
        CfgOp::Write(b1, expr(10)),
        CfgOp::Write(b1, expr(11)),
        CfgOp::Declare(b2),
        CfgOp::Write(b2, expr(12)),
    ]);
    let cfg = plain_cfg(blocks, entry, exit, 3);

    let res = liveness(&cfg, |_| true);
    assert_eq!(
        res.unread_locals,
        vec![UnreadLocal {
            binding: b2,
            assignments: vec![expr(12)],
        }],
    );
    assert!(res.dead_stores.is_empty());
}

#[test]
fn lambda_captures_suppress_dead_stores_and_report_lambda_locals_and_writes() {
    let (b0, b1, b2, b3) = (binding(0), binding(1), binding(2), binding(3));
    let lambda = single_block_cfg(
        &[
            // Reads outer `b0` -> marks `b0` read and escaping (no dead stores).
            CfgOp::Read(b0, expr(20)),
            // Writes outer unread `b1` -> included in `b1`'s unread assignments.
            CfgOp::Write(b1, expr(21)),
            // Declares unread lambda-local `b2`.
            CfgOp::Declare(b2),
            // Declares lambda-local `b3` with a dead store `expr(22)`.
            CfgOp::Declare(b3),
            CfgOp::Write(b3, expr(22)),
            CfgOp::Write(b3, expr(23)),
            CfgOp::Read(b3, expr(24)),
        ],
        4,
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let entry = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[entry].ops.extend([
        CfgOp::Declare(b0),
        CfgOp::Write(b0, expr(1)),
        CfgOp::Write(b0, expr(2)),
        CfgOp::Declare(b1),
        CfgOp::Write(b1, expr(3)),
        CfgOp::Nested(0),
    ]);
    let root = make_cfg(
        blocks,
        entry,
        exit,
        locals(4),
        Box::new([]),
        Box::new([stored_nested(100, lambda)]),
        Box::new([]),
    );

    let res = liveness(&root, |_| true);
    assert_eq!(
        res.unread_locals,
        vec![
            UnreadLocal {
                binding: b1,
                assignments: vec![expr(3), expr(21)],
            },
            UnreadLocal {
                binding: b2,
                assignments: vec![],
            },
        ],
    );
    assert_eq!(
        res.dead_stores,
        vec![DeadStore {
            binding: b3,
            write_expr: expr(22),
            initializer: false,
        }],
    );
}

#[test]
fn unreachable_lambda_declares_nothing_while_nested_exit_makes_lambda_reachable() {
    let (b0, b1, b2) = (binding(0), binding(1), binding(2));
    let jump = expr(90);

    // Unreachable lambda `L0`: declares `b0`, must not be reported.
    let l0 = single_block_cfg(&[CfgOp::Declare(b0), CfgOp::Write(b0, expr(1))], 3);
    // Lambda `L1` reached solely via `NestedExit(1, jump)`.
    let l1 = single_block_cfg(
        &[
            CfgOp::Declare(b1),
            CfgOp::Write(b1, expr(10)),
            CfgOp::Declare(b2),
            CfgOp::Write(b2, expr(11)),
            CfgOp::Write(b2, expr(12)),
            CfgOp::Read(b2, expr(13)),
        ],
        3,
    );

    let mut blocks = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[dead].ops.push(CfgOp::Nested(0));
    let entry = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    blocks[entry].ops.push(CfgOp::NestedExit(1, jump));
    let root = make_cfg(
        blocks,
        entry,
        exit,
        locals(3),
        Box::new([]),
        Box::new([stored_nested(200, l0), stored_nested(201, l1)]),
        Box::new([]),
    );

    let res = liveness(&root, |_| true);
    assert_eq!(
        res.unread_locals,
        vec![UnreadLocal {
            binding: b1,
            assignments: vec![expr(10)],
        }],
    );
    assert_eq!(
        res.dead_stores,
        vec![DeadStore {
            binding: b2,
            write_expr: expr(11),
            initializer: false,
        }],
    );
}
