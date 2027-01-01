// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Arena, Idx, RawIdx};
use smallvec::SmallVec;

use rustc_hash::FxHashMap;
use std::sync::Arc;
use vlie_cfg_model::bitset::BitSet;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use vlie_cfg_model::cfg::{NestedGraph, compute_predecessors};
use vlie_cfg_model::dataflow::{Analysis, Direction, solve};
use vlie_cfg_model::definite_assignment::{
    DefiniteAssignment, declared_in, definite_assignment, definite_assignment_with_lambdas,
    final_write_violations, kotlin_reassignments, not_effectively_final,
};
use vlie_hir_queries::{BindingId, ExprId};

fn binding(n: u32) -> BindingId<'static> {
    Idx::from_raw(RawIdx::from_u32(n))
}

fn expr(n: u32) -> ExprId<'static> {
    Idx::from_raw(RawIdx::from_u32(n))
}

fn make_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
    locals: Arc<[BindingId<'static>]>,
    params: Box<[usize]>,
    nested: Box<[NestedGraph<'static>]>,
    nonlocal_exits: Box<[(ExprId<'static>, BasicBlockId<'static>)]>,
) -> Cfg<'static> {
    let predecessors = compute_predecessors(&blocks);
    Cfg {
        blocks,
        entry,
        exit,
        predecessors,
        dead_predecessors: FxHashMap::default(),
        expr_block_map: FxHashMap::default(),
        expr_copy_blocks: FxHashMap::default(),
        locals,
        params,
        declared_with_value: Arc::default(),
        switch_arm_blocks: Box::new([]),
        switch_no_result: Box::new([]),
        nested,
        lambda_body: false,
        nonlocal_exits,
    }
}

#[test]
fn out_of_range_nested_op_does_not_panic() {
    let locals: Arc<[BindingId<'static>]> = Arc::from([binding(0)]);
    let mut blocks = Arena::default();
    let exit = blocks.alloc(BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Unreachable,
        exception: None,
        dead_successor: None,
    });
    let entry = blocks.alloc(BasicBlock {
        ops: SmallVec::from_slice(&[
            CfgOp::Nested(99),
            CfgOp::NestedExit(99, expr(1)),
            CfgOp::Read(binding(0), expr(2)),
        ]),
        terminator: Terminator::Goto(exit),
        exception: None,
        dead_successor: None,
    });
    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        locals,
        Box::new([99]),
        Box::new([]),
        Box::new([]),
    );

    assert_eq!(definite_assignment(&cfg).errors.len(), 1);
    assert_eq!(definite_assignment_with_lambdas(&cfg).errors.len(), 1);
    assert!(final_write_violations(&cfg, |_| true).is_empty());
    assert!(not_effectively_final(&cfg).is_empty());
    assert!(kotlin_reassignments(&cfg, |_| true).is_empty());
    assert!(declared_in(&cfg).is_empty());
}

/// Reference direct-seeded definite-assignment transfer for a leaf callback
/// with no nested graphs, used to verify the precomputed bit-vector summary
/// across all incoming seed states.
struct DirectLeafDefiniteAssignment {
    num_locals: usize,
    params: Box<[usize]>,
    seed: BitSet,
}

impl<'db> Analysis<'db> for DirectLeafDefiniteAssignment {
    type State = BitSet;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> BitSet {
        let mut s = self.seed.clone();
        for &p in self.params.iter() {
            s.insert(p);
        }
        s
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> BitSet {
        BitSet::new_full(self.num_locals)
    }

    fn merge(&self, a: &BitSet, b: &BitSet) -> BitSet {
        let mut out = a.clone();
        out.intersect_with(b);
        out
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut BitSet,
        _handler: Option<&BitSet>,
        cfg: &Cfg<'db>,
    ) {
        for op in &block.ops {
            match op {
                CfgOp::Write(b, _) => {
                    if let Some(i) = cfg.local_idx(*b) {
                        state.insert(i);
                    }
                }
                CfgOp::Vacuous => *state = BitSet::new_full(cfg.num_locals()),
                CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                    if let Some(i) = cfg.local_idx(*b) {
                        state.remove(i);
                    }
                }
                _ => {}
            }
        }
    }
}

#[test]
fn callback_summary_matches_direct_seeded_solve_for_all_seeds() {
    let locals: Arc<[BindingId<'static>]> =
        Arc::from([binding(0), binding(1), binding(2), binding(3)]);
    let jump_expr = expr(10);

    // Callback graph exercising:
    // - normal path A: Write(0), Declare(1)
    // - normal path B: Vacuous (assigns everything)
    // - non-local exit `jump_expr`: Write(2), Declare(3)
    let mut cb_blocks = Arena::default();
    let cb_exit = cb_blocks.alloc(BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Unreachable,
        exception: None,
        dead_successor: None,
    });
    let cb_then = cb_blocks.alloc(BasicBlock {
        ops: SmallVec::from_slice(&[
            CfgOp::Write(binding(0), expr(1)),
            CfgOp::Declare(binding(1)),
        ]),
        terminator: Terminator::Goto(cb_exit),
        exception: None,
        dead_successor: None,
    });
    let cb_vacuous = cb_blocks.alloc(BasicBlock {
        ops: SmallVec::from_slice(&[CfgOp::Vacuous]),
        terminator: Terminator::Goto(cb_exit),
        exception: None,
        dead_successor: None,
    });
    let cb_jump = cb_blocks.alloc(BasicBlock {
        ops: SmallVec::from_slice(&[
            CfgOp::Write(binding(2), expr(2)),
            CfgOp::Declare(binding(3)),
        ]),
        terminator: Terminator::Goto(cb_exit),
        exception: None,
        dead_successor: None,
    });
    let cb_entry = cb_blocks.alloc(BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Switch {
            scrutinee: expr(0),
            arms: Box::new([(None, cb_then), (None, cb_vacuous), (None, cb_jump)]),
            default: None,
        },
        exception: None,
        dead_successor: None,
    });
    let cb_cfg = make_cfg(
        cb_blocks,
        cb_entry,
        cb_exit,
        Arc::clone(&locals),
        Box::new([]),
        Box::new([]),
        Box::new([(jump_expr, cb_jump)]),
    );

    // Outer graph invoking callback normally on one branch and via
    // NestedExit on another, so we verify both summary paths against every
    // possible 4-bit incoming seed.
    for mask in 0u8..16 {
        let mut seed = BitSet::new_empty(4);
        let mut setup_ops: SmallVec<[CfgOp<'static>; 4]> = SmallVec::new();
        for bit in 0..4usize {
            if (mask & (1 << bit)) != 0 {
                seed.insert(bit);
                setup_ops.push(CfgOp::Write(binding(bit as u32), expr(100 + bit as u32)));
            }
        }

        // Reference direct seeded solve of the callback.
        let direct = DirectLeafDefiniteAssignment {
            num_locals: 4,
            params: Box::new([]),
            seed: seed.clone(),
        };
        let direct_res = solve(&direct, &cb_cfg);
        let mut expected_normal = seed.clone();
        let mut normal_common: Option<BitSet> = None;
        for exit in cb_cfg.normal_exits(&direct_res.traversal.reachable) {
            let s = &direct_res.block_exit[exit];
            if let Some(acc) = &mut normal_common {
                acc.intersect_with(s);
            } else {
                normal_common = Some(s.clone());
            }
        }
        if let Some(common) = normal_common {
            expected_normal.union_with(&common);
        }
        let mut expected_jump = seed;
        expected_jump.union_with(&direct_res.block_exit[cb_jump]);

        // Build outer CFG and run summarized DefiniteAssignment.
        let mut outer_blocks = Arena::default();
        let outer_exit = outer_blocks.alloc(BasicBlock {
            ops: SmallVec::new(),
            terminator: Terminator::Unreachable,
            exception: None,
            dead_successor: None,
        });
        let after_normal = outer_blocks.alloc(BasicBlock {
            ops: SmallVec::from_slice(&[CfgOp::Nested(0)]),
            terminator: Terminator::Goto(outer_exit),
            exception: None,
            dead_successor: None,
        });
        let after_jump = outer_blocks.alloc(BasicBlock {
            ops: SmallVec::from_slice(&[CfgOp::NestedExit(0, jump_expr)]),
            terminator: Terminator::Goto(outer_exit),
            exception: None,
            dead_successor: None,
        });
        let outer_entry = outer_blocks.alloc(BasicBlock {
            ops: setup_ops,
            terminator: Terminator::Branch {
                condition: expr(99),
                then_block: after_normal,
                else_block: after_jump,
            },
            exception: None,
            dead_successor: None,
        });
        let outer_cfg = make_cfg(
            outer_blocks,
            outer_entry,
            outer_exit,
            Arc::clone(&locals),
            Box::new([]),
            Box::new([NestedGraph {
                lambda: expr(50),
                graph: cb_cfg.clone(),
                invoked_in_place: true,
                called_in_place: true,
            }]),
            Box::new([]),
        );
        let analysis = DefiniteAssignment::new(&outer_cfg);
        let solved = solve(&analysis, &outer_cfg);
        assert_eq!(
            solved.block_exit[after_normal], expected_normal,
            "normal callback mismatch for seed mask {mask:#06b}"
        );
        assert_eq!(
            solved.block_exit[after_jump], expected_jump,
            "non-local exit mismatch for seed mask {mask:#06b}"
        );
    }
}
