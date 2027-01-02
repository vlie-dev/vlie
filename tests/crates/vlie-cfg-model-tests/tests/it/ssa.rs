// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_cfg_model::ssa` (`SsaForm`, `SsaVar`, `Phi`, `SsaOp`,
//! and `reaching_definition`).

use std::sync::Arc;

use expect_test::expect;
use la_arena::Arena;
use smallvec::SmallVec;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use vlie_cfg_model::ssa::{SsaForm, SsaOp, SsaVar, reaching_definition};
use vlie_runtime::depth::MAX_DEPTH;

use crate::support::{alloc_block, binding, expr, make_cfg};

fn ssa_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
    local_count: u32,
    params: &[usize],
) -> Cfg<'static> {
    let locals: Vec<_> = (0..local_count).map(binding).collect();
    make_cfg(
        blocks,
        entry,
        exit,
        Arc::from(locals),
        params.to_vec().into_boxed_slice(),
        Box::new([]),
        Box::new([]),
    )
}

fn var(local: usize, version: u32) -> SsaVar {
    SsaVar { local, version }
}

#[test]
fn straight_line_writes_increment_versions_and_track_defining_blocks() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let mid = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(0)),
        CfgOp::Write(binding(0), expr(1)),
        CfgOp::Read(binding(0), expr(2)),
        CfgOp::Write(binding(0), expr(3)),
        CfgOp::Read(binding(0), expr(4)),
    ]);
    blocks[entry].terminator = Terminator::Goto(mid);

    blocks[mid].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(5)),
        CfgOp::Write(binding(0), expr(6)),
        CfgOp::Read(binding(0), expr(7)),
    ]);
    blocks[mid].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert!(ssa.blocks[entry].phis.is_empty());
    assert!(ssa.blocks[mid].phis.is_empty());
    assert!(ssa.blocks[exit].phis.is_empty());

    assert_eq!(
        ssa.blocks[entry].ops,
        vec![
            SsaOp::Read(var(0, 0), expr(0)),
            SsaOp::Write(var(0, 1), expr(1)),
            SsaOp::Read(var(0, 1), expr(2)),
            SsaOp::Write(var(0, 2), expr(3)),
            SsaOp::Read(var(0, 2), expr(4)),
        ]
    );
    assert_eq!(
        ssa.blocks[mid].ops,
        vec![
            SsaOp::Read(var(0, 2), expr(5)),
            SsaOp::Write(var(0, 3), expr(6)),
            SsaOp::Read(var(0, 3), expr(7)),
        ]
    );

    // Non-parameter version 0 has no defining block; each write maps to its block.
    assert_eq!(ssa.definition_block(var(0, 0)), None);
    assert_eq!(reaching_definition(&ssa, var(0, 0)), None);
    assert_eq!(ssa.definition_block(var(0, 1)), Some(entry));
    assert_eq!(reaching_definition(&ssa, var(0, 1)), Some(entry));
    assert_eq!(ssa.definition_block(var(0, 2)), Some(entry));
    assert_eq!(reaching_definition(&ssa, var(0, 2)), Some(entry));
    assert_eq!(ssa.definition_block(var(0, 3)), Some(mid));
    assert_eq!(reaching_definition(&ssa, var(0, 3)), Some(mid));
    assert_eq!(ssa.definition_block(var(0, 99)), None);
}

#[test]
fn parameters_define_version_zero_at_entry_and_ignore_out_of_range_indices() {
    // Local 0 is a parameter; local 1 is an uninitialized local; param index 99 is out of range.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(0))]);
    blocks[entry].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: left,
        else_block: right,
    };
    blocks[left].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(2))]);
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[join].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(3)),
        CfgOp::Read(binding(1), expr(4)),
    ]);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 2, &[0, 99]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.definition_block(var(0, 0)), Some(entry));
    assert_eq!(reaching_definition(&ssa, var(0, 0)), Some(entry));
    assert_eq!(ssa.definition_block(var(1, 0)), None);
    assert_eq!(ssa.definition_block(var(99, 0)), None);

    // Param 0 is overwritten only in `left`, so `join` merges `left: v0.1` and `right: v0.0`.
    assert_eq!(ssa.blocks[join].phis.len(), 1);
    let phi = &ssa.blocks[join].phis[0];
    assert_eq!(phi.dest, var(0, 2));
    assert_eq!(phi.args, vec![(left, var(0, 1)), (right, var(0, 0))]);
    assert_eq!(reaching_definition(&ssa, phi.dest), Some(join));
    assert_eq!(
        ssa.blocks[join].ops,
        vec![
            SsaOp::Read(var(0, 2), expr(3)),
            SsaOp::Read(var(1, 0), expr(4)),
        ]
    );
}

#[test]
fn diamond_join_places_phi_in_predecessor_order_with_unique_reaching_def() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(1))]);
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(2))]);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[join].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(3))]);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[join].phis.len(), 1);
    let phi = &ssa.blocks[join].phis[0];
    assert_eq!(phi.dest, var(0, 3));
    assert_eq!(phi.args, vec![(left, var(0, 1)), (right, var(0, 2))]);
    assert_eq!(ssa.blocks[join].ops, vec![SsaOp::Read(var(0, 3), expr(3))]);

    assert_eq!(reaching_definition(&ssa, var(0, 1)), Some(left));
    assert_eq!(reaching_definition(&ssa, var(0, 2)), Some(right));
    assert_eq!(reaching_definition(&ssa, var(0, 3)), Some(join));
}

#[test]
fn loop_header_places_phi_merging_entry_and_back_edge_versions() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let header = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let body = alloc_block(&mut blocks, Terminator::Goto(header), None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(0))]);
    blocks[entry].terminator = Terminator::Goto(header);
    blocks[header].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(1))]);
    blocks[header].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: body,
        else_block: exit,
    };
    blocks[body].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(3)),
        CfgOp::Write(binding(0), expr(4)),
    ]);
    blocks[exit].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(5))]);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[header].phis.len(), 1);
    let phi = &ssa.blocks[header].phis[0];
    assert_eq!(phi.dest, var(0, 2));
    assert_eq!(phi.args, vec![(entry, var(0, 1)), (body, var(0, 3))]);
    assert_eq!(
        ssa.blocks[header].ops,
        vec![SsaOp::Read(var(0, 2), expr(1))]
    );
    assert_eq!(
        ssa.blocks[body].ops,
        vec![
            SsaOp::Read(var(0, 2), expr(3)),
            SsaOp::Write(var(0, 3), expr(4)),
        ]
    );
    assert_eq!(ssa.blocks[exit].ops, vec![SsaOp::Read(var(0, 2), expr(5))]);
    assert_eq!(reaching_definition(&ssa, var(0, 1)), Some(entry));
    assert_eq!(reaching_definition(&ssa, var(0, 2)), Some(header));
    assert_eq!(reaching_definition(&ssa, var(0, 3)), Some(body));
}

#[test]
fn nested_loops_place_phis_at_iterated_dominance_frontier() {
    // v0 is written in `entry` and mutated ONLY inside `inner_body`.
    // Iterated dominance frontier must place phis at both `inner_hdr` and `outer_hdr`.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let outer_hdr = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let inner_hdr = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let inner_body = alloc_block(&mut blocks, Terminator::Goto(inner_hdr), None);
    let outer_latch = alloc_block(&mut blocks, Terminator::Goto(outer_hdr), None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(0))]);
    blocks[entry].terminator = Terminator::Goto(outer_hdr);
    blocks[outer_hdr].terminator = Terminator::Branch {
        condition: expr(1),
        then_block: inner_hdr,
        else_block: exit,
    };
    blocks[inner_hdr].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: inner_body,
        else_block: outer_latch,
    };
    blocks[inner_body].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(3)),
        CfgOp::Write(binding(0), expr(4)),
    ]);
    blocks[exit].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(5))]);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[outer_hdr].phis.len(), 1);
    let outer_phi = &ssa.blocks[outer_hdr].phis[0];
    assert_eq!(outer_phi.dest, var(0, 2));
    assert_eq!(
        outer_phi.args,
        vec![(entry, var(0, 1)), (outer_latch, var(0, 3))]
    );

    assert_eq!(ssa.blocks[inner_hdr].phis.len(), 1);
    let inner_phi = &ssa.blocks[inner_hdr].phis[0];
    assert_eq!(inner_phi.dest, var(0, 3));
    assert_eq!(
        inner_phi.args,
        vec![(outer_hdr, var(0, 2)), (inner_body, var(0, 4))]
    );

    assert_eq!(
        ssa.blocks[inner_body].ops,
        vec![
            SsaOp::Read(var(0, 3), expr(3)),
            SsaOp::Write(var(0, 4), expr(4)),
        ]
    );
    assert_eq!(ssa.blocks[exit].ops, vec![SsaOp::Read(var(0, 2), expr(5))]);
    assert_eq!(reaching_definition(&ssa, var(0, 2)), Some(outer_hdr));
    assert_eq!(reaching_definition(&ssa, var(0, 3)), Some(inner_hdr));
    assert_eq!(reaching_definition(&ssa, var(0, 4)), Some(inner_body));
}

#[test]
fn unreachable_predecessors_and_unreachable_writes_are_excluded_from_phis() {
    // Reachable diamond writes v0 in left/right, joins at `join`.
    // Unreachable `dead` writes BOTH v0 and v1 and jumps to `join`.
    // `join` must place a phi ONLY for v0 with ONLY [left, right] args (no `dead`
    // operand, and no phi at all for v1 which is only written in `dead`).
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead = alloc_block(&mut blocks, Terminator::Goto(join), None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(1))]);
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(2))]);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[dead].ops = SmallVec::from_slice(&[
        CfgOp::Write(binding(0), expr(3)),
        CfgOp::Write(binding(1), expr(4)),
    ]);
    blocks[join].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(5)),
        CfgOp::Read(binding(1), expr(6)),
    ]);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 2, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[join].phis.len(), 1);
    let phi = &ssa.blocks[join].phis[0];
    assert_eq!(phi.dest, var(0, 3));
    assert_eq!(
        phi.args,
        vec![(left, var(0, 1)), (right, var(0, 2))],
        "unreachable predecessor must not appear in phi arguments"
    );
    assert!(
        ssa.blocks[dead].phis.is_empty() && ssa.blocks[dead].ops.is_empty(),
        "unreachable block is not visited by renaming"
    );
    assert_eq!(ssa.definition_block(var(1, 1)), None);
}

#[test]
fn multiple_locals_at_same_join_sort_phis_by_ascending_local_index() {
    // Write locals intentionally out of order across branches:
    // left writes [3, 1, 0], right writes [2, 3, 0].
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: left,
        else_block: right,
    };
    blocks[left].ops = SmallVec::from_slice(&[
        CfgOp::Write(binding(3), expr(1)),
        CfgOp::Write(binding(1), expr(2)),
        CfgOp::Write(binding(0), expr(3)),
    ]);
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].ops = SmallVec::from_slice(&[
        CfgOp::Write(binding(2), expr(4)),
        CfgOp::Write(binding(3), expr(5)),
        CfgOp::Write(binding(0), expr(6)),
    ]);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 4, &[]);
    let ssa = SsaForm::compute(&cfg);

    let phi_locals: Vec<usize> = ssa.blocks[join].phis.iter().map(|p| p.dest.local).collect();
    assert_eq!(phi_locals, vec![0, 1, 2, 3]);

    // Check individual branch-only phis carry version 0 from the untouched arm.
    assert_eq!(
        ssa.blocks[join].phis[1].args,
        vec![(left, var(1, 1)), (right, var(1, 0))]
    );
    assert_eq!(
        ssa.blocks[join].phis[2].args,
        vec![(left, var(2, 0)), (right, var(2, 1))]
    );
}

#[test]
fn non_local_and_control_ops_lower_or_omit_according_to_ssa_contract() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    let tracked = binding(0);
    let untracked = binding(5);
    blocks[entry].ops = SmallVec::from_slice(&[
        CfgOp::Declare(tracked),
        CfgOp::Write(tracked, expr(1)),
        CfgOp::Read(tracked, expr(2)),
        CfgOp::Write(untracked, expr(3)),
        CfgOp::Read(untracked, expr(4)),
        CfgOp::Store(expr(5)),
        CfgOp::Expr(expr(6)),
        CfgOp::Vacuous,
        CfgOp::Unassign(tracked),
        CfgOp::Nested(0),
        CfgOp::NestedExit(0, expr(7)),
    ]);
    blocks[entry].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(
        ssa.blocks[entry].ops,
        vec![
            SsaOp::Write(var(0, 1), expr(1)),
            SsaOp::Read(var(0, 1), expr(2)),
            SsaOp::Other(expr(3)),
            SsaOp::Other(expr(4)),
            SsaOp::Other(expr(5)),
            SsaOp::Other(expr(6)),
        ]
    );
}

#[test]
fn duplicate_edges_to_same_successor_fill_single_phi_operand() {
    // Case A: Branch with `then_block == else_block == join`, competing with `other -> join`.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dup_branch = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let other = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: dup_branch,
        else_block: other,
    };
    blocks[dup_branch].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(1))]);
    blocks[dup_branch].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: join,
        else_block: join,
    };
    blocks[other].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(3))]);
    blocks[other].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[join].phis.len(), 1);
    assert_eq!(
        ssa.blocks[join].phis[0].args,
        vec![(dup_branch, var(0, 1)), (other, var(0, 2))],
        "duplicate Branch edges from one predecessor must map to one phi operand"
    );

    // Case B: Switch with duplicate arms, duplicate default, and matching exception edge
    // all targeting `join`, competing with `other -> join`.
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dup_switch = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let other = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: dup_switch,
        else_block: other,
    };
    blocks[dup_switch].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(1))]);
    blocks[dup_switch].terminator = Terminator::Switch {
        scrutinee: expr(2),
        arms: Box::new([(None, join), (None, join)]),
        default: Some(join),
    };
    blocks[dup_switch].exception = Some(join);
    blocks[other].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(3))]);
    blocks[other].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[join].phis.len(), 1);
    assert_eq!(
        ssa.blocks[join].phis[0].args,
        vec![(dup_switch, var(0, 1)), (other, var(0, 2))],
        "duplicate Switch and exception edges from one predecessor must map to one phi operand"
    );
}

#[test]
fn display_formats_phis_reads_writes_and_other_ops_deterministically() {
    let mut blocks = Arena::default();
    let bb0 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let bb1 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let bb2 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let bb3 = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let bb4 = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[bb0].ops =
        SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(0)), CfgOp::Expr(expr(1))]);
    blocks[bb0].terminator = Terminator::Branch {
        condition: expr(2),
        then_block: bb2,
        else_block: bb3,
    };
    blocks[bb2].ops =
        SmallVec::from_slice(&[CfgOp::Store(expr(3)), CfgOp::Write(binding(1), expr(4))]);
    blocks[bb2].terminator = Terminator::Goto(bb4);
    blocks[bb3].ops = SmallVec::from_slice(&[CfgOp::Write(binding(1), expr(5))]);
    blocks[bb3].terminator = Terminator::Goto(bb4);
    blocks[bb4].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(1), expr(6)),
        CfgOp::Read(binding(0), expr(7)),
    ]);
    blocks[bb4].terminator = Terminator::Goto(bb1);

    let cfg = ssa_cfg(blocks, bb0, bb1, 2, &[0]);
    let ssa = SsaForm::compute(&cfg);

    expect![[r#"
        bb0:
            read v0.0
            expr e1
        bb1:
        bb2:
            expr e3
            write v1.1
        bb3:
            write v1.2
        bb4:
            v1.3 = phi(bb2: v1.1, bb3: v1.2)
            read v1.3
            read v0.0
    "#]]
    .assert_eq(&ssa.display());
}

#[test]
fn irreducible_two_entry_loop_places_phis_at_both_headers() {
    let mut blocks = Arena::default();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(0))]);
    blocks[entry].terminator = Terminator::Branch {
        condition: expr(10),
        then_block: a,
        else_block: b,
    };
    blocks[a].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(1)),
        CfgOp::Write(binding(0), expr(2)),
    ]);
    blocks[a].terminator = Terminator::Branch {
        condition: expr(11),
        then_block: b,
        else_block: exit,
    };
    blocks[b].ops = SmallVec::from_slice(&[
        CfgOp::Read(binding(0), expr(3)),
        CfgOp::Write(binding(0), expr(4)),
    ]);
    blocks[b].terminator = Terminator::Branch {
        condition: expr(12),
        then_block: a,
        else_block: exit,
    };
    blocks[exit].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(5))]);

    let cfg = ssa_cfg(blocks, entry, exit, 1, &[]);
    let ssa = SsaForm::compute(&cfg);

    assert_eq!(ssa.blocks[a].phis.len(), 1);
    assert_eq!(ssa.blocks[a].phis[0].dest, var(0, 2));
    assert_eq!(
        ssa.blocks[a].phis[0].args,
        vec![(entry, var(0, 1)), (b, var(0, 5))]
    );

    assert_eq!(ssa.blocks[b].phis.len(), 1);
    assert_eq!(ssa.blocks[b].phis[0].dest, var(0, 4));
    assert_eq!(
        ssa.blocks[b].phis[0].args,
        vec![(entry, var(0, 1)), (a, var(0, 3))]
    );

    assert_eq!(ssa.blocks[exit].phis.len(), 1);
    assert_eq!(ssa.blocks[exit].phis[0].dest, var(0, 6));
    assert_eq!(
        ssa.blocks[exit].phis[0].args,
        vec![(a, var(0, 3)), (b, var(0, 5))]
    );
    assert_eq!(ssa.blocks[exit].ops, vec![SsaOp::Read(var(0, 6), expr(5))]);
}

#[test]
fn deep_dominator_chain_renames_on_default_thread_stack_without_overflow() {
    // REQ-2725: iterative dominator-tree renaming must survive chains deeper
    // than `MAX_DEPTH` on a default-size thread stack.
    std::thread::spawn(|| {
        let depth = MAX_DEPTH as usize + 64;
        let mut blocks = Arena::default();
        let chain: Vec<_> = (0..depth)
            .map(|i| {
                let id = alloc_block(&mut blocks, Terminator::Unreachable, None);
                blocks[id].ops = SmallVec::from_slice(&[
                    CfgOp::Read(binding(0), expr((i * 2) as u32)),
                    CfgOp::Write(binding(0), expr((i * 2 + 1) as u32)),
                ]);
                id
            })
            .collect();
        for pair in chain.windows(2) {
            blocks[pair[0]].terminator = Terminator::Goto(pair[1]);
        }

        // Attach a final diamond at the bottom of the deep dominator chain so
        // phi renaming also runs past `MAX_DEPTH`.
        let left = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let right = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let join = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
        let tail = chain[depth - 1];
        blocks[tail].terminator = Terminator::Branch {
            condition: expr(100_000),
            then_block: left,
            else_block: right,
        };
        blocks[left].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(100_001))]);
        blocks[left].terminator = Terminator::Goto(join);
        blocks[right].ops = SmallVec::from_slice(&[CfgOp::Write(binding(0), expr(100_002))]);
        blocks[right].terminator = Terminator::Goto(join);
        blocks[join].ops = SmallVec::from_slice(&[CfgOp::Read(binding(0), expr(100_003))]);
        blocks[join].terminator = Terminator::Goto(exit);

        let cfg = ssa_cfg(blocks, chain[0], exit, 1, &[0]);
        let ssa = SsaForm::compute(&cfg);

        assert_eq!(ssa.blocks.iter().count(), depth + 4);
        let last_chain_version = depth as u32;
        assert_eq!(
            ssa.blocks[tail].ops,
            vec![
                SsaOp::Read(
                    var(0, last_chain_version - 1),
                    expr(((depth - 1) * 2) as u32)
                ),
                SsaOp::Write(
                    var(0, last_chain_version),
                    expr(((depth - 1) * 2 + 1) as u32)
                ),
            ]
        );
        assert_eq!(
            reaching_definition(&ssa, var(0, last_chain_version)),
            Some(tail)
        );
        assert_eq!(ssa.blocks[join].phis.len(), 1);
        let phi = &ssa.blocks[join].phis[0];
        assert_eq!(phi.dest, var(0, last_chain_version + 3));
        assert_eq!(
            phi.args,
            vec![
                (left, var(0, last_chain_version + 1)),
                (right, var(0, last_chain_version + 2)),
            ]
        );
        assert_eq!(reaching_definition(&ssa, phi.dest), Some(join));
    })
    .join()
    .expect("deep SSA renaming completed on default thread stack");
}
