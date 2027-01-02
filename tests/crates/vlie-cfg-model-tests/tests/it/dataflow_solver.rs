// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_cfg_model::dataflow`'s generic forward/backward worklist
//! solver (`solve`, `Analysis`, `Direction`, and `MAX_ITERATIONS`).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use vlie_cfg_model::dataflow::{Analysis, Direction, MAX_ITERATIONS, solve};

use crate::support::{alloc_block, expr, make_cfg};

fn empty_cfg(
    blocks: Arena<BasicBlock<'static>>,
    entry: BasicBlockId<'static>,
    exit: BasicBlockId<'static>,
) -> Cfg<'static> {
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

fn alloc_n<const N: usize>(blocks: &mut Arena<BasicBlock<'static>>) -> [BasicBlockId<'static>; N] {
    std::array::from_fn(|_| alloc_block(blocks, Terminator::Unreachable, None))
}

fn branch(
    then_block: BasicBlockId<'static>,
    else_block: BasicBlockId<'static>,
) -> Terminator<'static> {
    Terminator::Branch {
        condition: expr(0),
        then_block,
        else_block,
    }
}

fn switch_term(
    arms: &[BasicBlockId<'static>],
    default: Option<BasicBlockId<'static>>,
) -> Terminator<'static> {
    Terminator::Switch {
        scrutinee: expr(0),
        arms: arms.iter().map(|&b| (None, b)).collect(),
        default,
    }
}

fn bit_ops(bits: &[u32]) -> SmallVec<[CfgOp<'static>; 4]> {
    bits.iter().map(|&b| CfgOp::Expr(expr(b))).collect()
}

/// Generic bitmask analysis supporting forward/backward direction, union or
/// intersection merge, dead-edge opt-in, edge transfer, handler observation,
/// and per-block visit counting.
struct BitFlow<const FORWARD: bool> {
    initial: u64,
    bottom_val: u64,
    intersect: bool,
    follow_dead: bool,
    claim_edge_transfer: bool,
    edge_bits: FxHashMap<(u32, u32), u64>,
    edge_calls: Cell<usize>,
    visits: RefCell<FxHashMap<u32, usize>>,
    observed_handlers: RefCell<FxHashMap<u32, Option<u64>>>,
}

impl<const FORWARD: bool> BitFlow<FORWARD> {
    fn union(initial: u64, bottom_val: u64, follow_dead: bool) -> Self {
        Self {
            initial,
            bottom_val,
            intersect: false,
            follow_dead,
            claim_edge_transfer: false,
            edge_bits: FxHashMap::default(),
            edge_calls: Cell::new(0),
            visits: RefCell::new(FxHashMap::default()),
            observed_handlers: RefCell::new(FxHashMap::default()),
        }
    }

    fn intersect(initial: u64, universe: u64) -> Self {
        Self {
            intersect: true,
            ..Self::union(initial, universe, false)
        }
    }

    fn with_edge_bit(mut self, from: BasicBlockId<'_>, to: BasicBlockId<'_>, bit: u32) -> Self {
        self.claim_edge_transfer = true;
        self.edge_bits.insert(
            (from.into_raw().into_u32(), to.into_raw().into_u32()),
            1u64 << bit,
        );
        self
    }

    fn with_edge_transfer_enabled(mut self) -> Self {
        self.claim_edge_transfer = true;
        self
    }

    fn visit_count(&self, block: BasicBlockId<'_>) -> usize {
        self.visits
            .borrow()
            .get(&block.into_raw().into_u32())
            .copied()
            .unwrap_or(0)
    }
}

impl<'db, const FORWARD: bool> Analysis<'db> for BitFlow<FORWARD> {
    type State = u64;
    const DIRECTION: Direction = if FORWARD {
        Direction::Forward
    } else {
        Direction::Backward
    };

    fn initial_state(&self, _cfg: &Cfg<'db>) -> u64 {
        self.initial
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> u64 {
        self.bottom_val
    }

    fn merge(&self, a: &u64, b: &u64) -> u64 {
        if self.intersect { *a & *b } else { *a | *b }
    }

    fn follows_dead_edges(&self) -> bool {
        self.follow_dead
    }

    fn has_edge_transfer(&self) -> bool {
        self.claim_edge_transfer
    }

    fn edge_transfer(
        &self,
        from: BasicBlockId<'db>,
        to: BasicBlockId<'db>,
        state: &mut u64,
        _cfg: &Cfg<'db>,
    ) {
        self.edge_calls.set(self.edge_calls.get() + 1);
        let key = (from.into_raw().into_u32(), to.into_raw().into_u32());
        if let Some(&mask) = self.edge_bits.get(&key) {
            *state |= mask;
        }
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut u64,
        handler: Option<&u64>,
        cfg: &Cfg<'db>,
    ) {
        if FORWARD {
            assert!(
                handler.is_none(),
                "forward analysis must always receive handler == None"
            );
        }
        if let Some((id, _)) = cfg.blocks.iter().find(|(_, bb)| std::ptr::eq(*bb, block)) {
            let raw = id.into_raw().into_u32();
            *self.visits.borrow_mut().entry(raw).or_insert(0) += 1;
            self.observed_handlers
                .borrow_mut()
                .insert(raw, handler.copied());
        }
        if FORWARD {
            for op in &block.ops {
                if let CfgOp::Expr(id) = *op {
                    *state |= 1u64 << id.into_raw().into_u32();
                }
            }
        } else {
            for op in block.ops.iter().rev() {
                match *op {
                    CfgOp::Store(id) => *state &= !(1u64 << id.into_raw().into_u32()),
                    CfgOp::Expr(id) => *state |= 1u64 << id.into_raw().into_u32(),
                    _ => {}
                }
                if let Some(&h) = handler {
                    *state |= h;
                }
            }
        }
    }
}

/// Counter analysis parameterized by direction: when `cap` is `None`,
/// increments non-monotonically on marked blocks (exercising `MAX_ITERATIONS`);
/// when `cap` is `Some(limit)`, saturates at `limit` and counts visits to `probe`.
struct CounterStep<const FORWARD: bool> {
    cap: Option<u32>,
    probe: Option<BasicBlockId<'static>>,
    visits: Cell<usize>,
}

impl<const FORWARD: bool> CounterStep<FORWARD> {
    fn non_monotone() -> Self {
        Self {
            cap: None,
            probe: None,
            visits: Cell::new(0),
        }
    }

    fn bounded(limit: u32, probe: BasicBlockId<'static>) -> Self {
        Self {
            cap: Some(limit),
            probe: Some(probe),
            visits: Cell::new(0),
        }
    }
}

impl<'db, const FORWARD: bool> Analysis<'db> for CounterStep<FORWARD> {
    type State = u32;
    const DIRECTION: Direction = if FORWARD {
        Direction::Forward
    } else {
        Direction::Backward
    };

    fn initial_state(&self, _cfg: &Cfg<'db>) -> u32 {
        0
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> u32 {
        0
    }

    fn merge(&self, a: &u32, b: &u32) -> u32 {
        (*a).max(*b)
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut u32,
        _handler: Option<&u32>,
        cfg: &Cfg<'db>,
    ) {
        if let Some(limit) = self.cap {
            if !block.ops.is_empty() {
                *state = (*state + 1).min(limit);
            }
            if let Some(probe) = self.probe
                && cfg
                    .blocks
                    .iter()
                    .any(|(id, bb)| id.into_raw() == probe.into_raw() && std::ptr::eq(bb, block))
            {
                self.visits.set(self.visits.get() + 1);
            }
        } else if !block.ops.is_empty() {
            self.visits.set(self.visits.get() + 1);
            *state = state.wrapping_add(1);
        }
    }
}

fn self_loop_cfg() -> (
    Cfg<'static>,
    BasicBlockId<'static>,
    BasicBlockId<'static>,
    BasicBlockId<'static>,
) {
    let mut blocks = Arena::default();
    let [entry, loop_bb, exit] = alloc_n(&mut blocks);
    blocks[entry].terminator = Terminator::Goto(loop_bb);
    blocks[loop_bb].ops = bit_ops(&[0]);
    blocks[loop_bb].terminator = branch(loop_bb, exit);
    (empty_cfg(blocks, entry, exit), entry, loop_bb, exit)
}

#[test]
fn a_block_is_visited_again_only_when_an_input_changed() {
    let mut blocks = Arena::default();
    let [entry, loop_hdr, loop_body, side, tail, exit] = alloc_n(&mut blocks);

    blocks[entry].ops = bit_ops(&[0]);
    blocks[entry].terminator = branch(loop_hdr, side);
    blocks[loop_hdr].terminator = branch(loop_body, exit);
    blocks[loop_body].ops = bit_ops(&[1]);
    blocks[loop_body].terminator = Terminator::Goto(loop_hdr);
    blocks[side].ops = bit_ops(&[2]);
    blocks[side].terminator = Terminator::Goto(tail);
    blocks[tail].ops = bit_ops(&[3]);
    blocks[tail].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let analysis = BitFlow::<true>::union(0, 0, false);
    let results = solve(&analysis, &cfg);

    assert_eq!(analysis.visit_count(entry), 1);
    assert_eq!(
        analysis.visit_count(side),
        1,
        "side branch input never changed after round 1"
    );
    assert_eq!(
        analysis.visit_count(tail),
        1,
        "tail input never changed after round 1"
    );
    assert!(
        analysis.visit_count(loop_hdr) >= 2,
        "loop header must be revisited when back-edge state changes"
    );
    assert_eq!(results.block_exit[loop_hdr], 0b11);
    assert_eq!(results.block_exit[tail], 0b1101);
    assert_eq!(results.block_exit[exit], 0b1111);
}

#[test]
fn non_monotone_analysis_stops_at_the_round_cap() {
    let (cfg, _entry, loop_bb, exit) = self_loop_cfg();
    let analysis = CounterStep::<true>::non_monotone();
    let results = solve(&analysis, &cfg);

    assert_eq!(analysis.visits.get(), MAX_ITERATIONS);
    assert_eq!(results.block_exit[loop_bb], MAX_ITERATIONS as u32);
    assert_eq!(results.block_entry[exit], MAX_ITERATIONS as u32);
}

#[test]
fn backward_non_monotone_analysis_stops_at_the_round_cap() {
    let (cfg, entry, loop_bb, _exit) = self_loop_cfg();
    let analysis = CounterStep::<false>::non_monotone();
    let results = solve(&analysis, &cfg);

    assert_eq!(analysis.visits.get(), MAX_ITERATIONS);
    assert_eq!(results.block_entry[loop_bb], MAX_ITERATIONS as u32);
    assert_eq!(results.block_entry[entry], MAX_ITERATIONS as u32);
}

#[test]
fn forward_diamond_converges_for_union_and_intersection_lattices() {
    let mut blocks = Arena::default();
    let [entry, left, right, join, exit] = alloc_n(&mut blocks);

    blocks[entry].ops = bit_ops(&[0]);
    blocks[entry].terminator = branch(left, right);
    blocks[left].ops = bit_ops(&[1, 2]);
    blocks[left].terminator = Terminator::Goto(join);
    blocks[right].ops = bit_ops(&[2, 3]);
    blocks[right].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let union_res = solve(&BitFlow::<true>::union(0, 0, false), &cfg);
    assert_eq!(union_res.block_entry[join], 0b1111);
    assert_eq!(union_res.block_exit[exit], 0b1111);

    let inter_res = solve(&BitFlow::<true>::intersect(0, 0b1111), &cfg);
    assert_eq!(inter_res.block_entry[join], 0b0101);
    assert_eq!(inter_res.block_exit[exit], 0b0101);
}

#[test]
fn forward_nested_loops_converge_across_inner_and_outer_back_edges() {
    let mut blocks = Arena::default();
    let [entry, outer_hdr, inner_hdr, inner_body, outer_latch, exit] = alloc_n(&mut blocks);

    blocks[entry].ops = bit_ops(&[0]);
    blocks[entry].terminator = Terminator::Goto(outer_hdr);
    blocks[outer_hdr].ops = bit_ops(&[1]);
    blocks[outer_hdr].terminator = branch(inner_hdr, exit);
    blocks[inner_hdr].ops = bit_ops(&[2]);
    blocks[inner_hdr].terminator = branch(inner_body, outer_latch);
    blocks[inner_body].ops = bit_ops(&[3]);
    blocks[inner_body].terminator = Terminator::Goto(inner_hdr);
    blocks[outer_latch].ops = bit_ops(&[4]);
    blocks[outer_latch].terminator = Terminator::Goto(outer_hdr);

    let cfg = empty_cfg(blocks, entry, exit);
    let res = solve(&BitFlow::<true>::union(0, 0, false), &cfg);

    assert_eq!(res.block_entry[outer_hdr], 0b1_1111);
    assert_eq!(res.block_entry[inner_hdr], 0b1_1111);
    assert_eq!(res.block_exit[exit], 0b1_1111);
}

#[test]
fn forward_irreducible_two_entry_loop_propagates_facts_between_entries() {
    let mut blocks = Arena::default();
    let [entry, a, b, exit] = alloc_n(&mut blocks);

    blocks[entry].ops = bit_ops(&[0]);
    blocks[entry].terminator = branch(a, b);
    blocks[a].ops = bit_ops(&[1]);
    blocks[a].terminator = branch(b, exit);
    blocks[b].ops = bit_ops(&[2]);
    blocks[b].terminator = branch(a, exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let res = solve(&BitFlow::<true>::union(0, 0, false), &cfg);

    assert_eq!(res.block_entry[a], 0b111);
    assert_eq!(res.block_entry[b], 0b111);
    assert_eq!(res.block_entry[exit], 0b111);
}

#[test]
fn backward_diamond_and_loop_propagate_to_entry() {
    let mut blocks = Arena::default();
    let [entry, hdr, left, right, exit] = alloc_n(&mut blocks);

    blocks[entry].terminator = Terminator::Goto(hdr);
    blocks[hdr].ops = SmallVec::from_slice(&[CfgOp::Store(expr(1))]);
    blocks[hdr].terminator = branch(left, right);
    blocks[left].ops = bit_ops(&[0, 1]);
    blocks[left].terminator = Terminator::Goto(hdr);
    blocks[right].ops = bit_ops(&[2]);
    blocks[right].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let res = solve(&BitFlow::<false>::union(0b1000, 0, false), &cfg);

    assert_eq!(res.block_entry[right], 0b1100);
    assert_eq!(res.block_exit[hdr], 0b1111);
    assert_eq!(res.block_entry[hdr], 0b1101);
    assert_eq!(res.block_entry[entry], 0b1101);
}

#[test]
fn backward_transfer_receives_handler_entry_state_only_for_protected_blocks() {
    let mut blocks = Arena::default();
    let [entry, try_body, after_try, catch_bb, exit] = alloc_n(&mut blocks);

    blocks[entry].terminator = Terminator::Goto(try_body);
    blocks[try_body].ops = SmallVec::from_slice(&[CfgOp::Expr(expr(1)), CfgOp::Store(expr(0))]);
    blocks[try_body].terminator = Terminator::Goto(after_try);
    blocks[try_body].exception = Some(catch_bb);
    blocks[after_try].ops = bit_ops(&[2]);
    blocks[after_try].terminator = Terminator::Goto(exit);
    blocks[catch_bb].ops = bit_ops(&[0]);
    blocks[catch_bb].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let analysis = BitFlow::<false>::union(0, 0, false);
    let res = solve(&analysis, &cfg);

    let observed = analysis.observed_handlers.borrow();
    assert_eq!(observed[&try_body.into_raw().into_u32()], Some(0b001));
    for unprotected in [entry, after_try, catch_bb, exit] {
        assert_eq!(
            observed[&unprotected.into_raw().into_u32()],
            None,
            "unprotected block {unprotected:?} must receive handler == None"
        );
    }
    assert_eq!(res.block_entry[catch_bb], 0b001);
    assert_eq!(
        res.block_entry[try_body], 0b111,
        "handler entry state must keep bit 0 live across Store(0) in try_body"
    );
}

#[test]
fn backward_stale_successor_recomputes_every_terminator_variant() {
    #[derive(Copy, Clone, Debug)]
    enum EdgeKind {
        Goto,
        BranchThen,
        BranchElse,
        SwitchArm,
        SwitchDefault,
        Return,
        Throw,
        ExceptionWithGoto,
        ExceptionWithUnreachable,
    }

    let cases = [
        EdgeKind::Goto,
        EdgeKind::BranchThen,
        EdgeKind::BranchElse,
        EdgeKind::SwitchArm,
        EdgeKind::SwitchDefault,
        EdgeKind::Return,
        EdgeKind::Throw,
        EdgeKind::ExceptionWithGoto,
        EdgeKind::ExceptionWithUnreachable,
    ];

    for kind in cases {
        let mut blocks = Arena::default();
        let [entry, probe, hot, cold, exit] = alloc_n(&mut blocks);
        blocks[entry].terminator = Terminator::Goto(probe);
        let (term, exc) = match kind {
            EdgeKind::Goto => (Terminator::Goto(hot), None),
            EdgeKind::BranchThen => (branch(hot, cold), None),
            EdgeKind::BranchElse => (branch(cold, hot), None),
            EdgeKind::SwitchArm => (switch_term(&[cold, hot], Some(cold)), None),
            EdgeKind::SwitchDefault => (switch_term(&[cold], Some(hot)), None),
            EdgeKind::Return => (Terminator::Return { exit: hot }, None),
            EdgeKind::Throw => (Terminator::Throw { target: hot }, None),
            EdgeKind::ExceptionWithGoto => (Terminator::Goto(cold), Some(hot)),
            EdgeKind::ExceptionWithUnreachable => (Terminator::Unreachable, Some(hot)),
        };
        blocks[probe].terminator = term;
        blocks[probe].exception = exc;
        blocks[hot].ops = bit_ops(&[0]);
        blocks[hot].terminator = branch(hot, exit);
        blocks[cold].terminator = Terminator::Goto(exit);

        let cfg = empty_cfg(blocks, entry, exit);
        let analysis = CounterStep::<false>::bounded(2, probe);
        let res = solve(&analysis, &cfg);

        assert_eq!(
            res.block_entry[probe], 2,
            "kind {kind:?}: probe must observe converged state 2 from hot successor"
        );
        assert!(
            analysis.visits.get() >= 2,
            "kind {kind:?}: probe must be revisited when hot successor changes"
        );
    }

    // `Terminator::Unreachable` with no exception handler must never trigger revisits.
    let mut blocks = Arena::default();
    let [entry, hot, probe, exit] = alloc_n(&mut blocks);
    blocks[entry].terminator = branch(hot, probe);
    blocks[hot].ops = bit_ops(&[0]);
    blocks[hot].terminator = branch(hot, exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let analysis = CounterStep::<false>::bounded(2, probe);
    let _ = solve(&analysis, &cfg);
    assert_eq!(
        analysis.visits.get(),
        1,
        "Unreachable block with no exception handler must be visited exactly once"
    );
}

#[test]
fn dead_predecessors_never_pollute_live_joins() {
    let mut blocks = Arena::default();
    let [entry, join, dead_normal, dead_jump, exit] = alloc_n(&mut blocks);

    blocks[entry].ops = bit_ops(&[0]);
    blocks[entry].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);
    blocks[dead_normal].ops = bit_ops(&[1]);
    blocks[dead_normal].terminator = Terminator::Goto(join);
    blocks[dead_jump].ops = bit_ops(&[2]);
    blocks[dead_jump].dead_successor = Some(join);

    let cfg = empty_cfg(blocks, entry, exit);

    for follow_dead in [false, true] {
        let res = solve(&BitFlow::<true>::union(0, 0, follow_dead), &cfg);
        assert_eq!(
            res.block_entry[join], 0b001,
            "follow_dead={follow_dead}: live join must ignore unreachable normal and dead preds"
        );
        assert_eq!(
            res.block_exit[exit], 0b001,
            "follow_dead={follow_dead}: dead facts must not leak into exit"
        );
    }
}

#[test]
fn forward_dead_blocks_start_from_bottom_or_meet_dead_predecessors() {
    let mut blocks = Arena::default();
    let [entry, jump1, jump2, dead_join, dead_after, exit] = alloc_n(&mut blocks);

    blocks[entry].terminator = branch(jump1, jump2);
    blocks[jump1].ops = bit_ops(&[0]);
    blocks[jump1].terminator = Terminator::Return { exit };
    blocks[jump1].dead_successor = Some(dead_join);
    blocks[jump2].ops = bit_ops(&[1]);
    blocks[jump2].terminator = Terminator::Return { exit };
    blocks[jump2].dead_successor = Some(dead_join);
    blocks[dead_join].ops = bit_ops(&[2]);
    blocks[dead_join].terminator = Terminator::Goto(dead_after);

    let cfg = empty_cfg(blocks, entry, exit);

    let no_dead = solve(&BitFlow::<true>::union(0, 0b1000_0000, false), &cfg);
    assert_eq!(no_dead.block_entry[dead_join], 0b1000_0000);
    assert_eq!(no_dead.block_entry[dead_after], 0b1000_0100);

    let with_dead = solve(&BitFlow::<true>::union(0, 0b1000_0000, true), &cfg);
    assert_eq!(with_dead.block_entry[dead_join], 0b0011);
    assert_eq!(with_dead.block_entry[dead_after], 0b0111);
}

#[test]
fn backward_analysis_ignores_dead_edges_even_when_follows_dead_edges_is_true() {
    let mut blocks = Arena::default();
    let [entry, jump, dead, exit] = alloc_n(&mut blocks);

    blocks[entry].terminator = Terminator::Goto(jump);
    blocks[jump].terminator = Terminator::Return { exit };
    blocks[jump].dead_successor = Some(dead);
    blocks[dead].ops = bit_ops(&[0]);

    let cfg = empty_cfg(blocks, entry, exit);
    let res = solve(&BitFlow::<false>::union(0, 0, true), &cfg);

    assert_eq!(res.block_entry[dead], 0b1);
    assert_eq!(res.block_exit[jump], 0);
    assert_eq!(res.block_entry[entry], 0);
}

#[test]
fn edge_transfer_refines_branch_and_exception_edges_independently() {
    let mut blocks = Arena::default();
    let [entry, then_b, else_b, join, throw_b, catch_b, dead_b, exit] = alloc_n(&mut blocks);

    blocks[entry].terminator = branch(then_b, else_b);
    blocks[then_b].terminator = Terminator::Goto(join);
    blocks[else_b].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(throw_b);
    blocks[throw_b].terminator = Terminator::Throw { target: catch_b };
    blocks[throw_b].exception = Some(catch_b);
    blocks[throw_b].dead_successor = Some(dead_b);
    blocks[catch_b].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let analysis = BitFlow::<true>::union(0b0001, 0, true)
        .with_edge_bit(entry, then_b, 1)
        .with_edge_bit(entry, else_b, 2)
        .with_edge_bit(throw_b, catch_b, 3)
        .with_edge_bit(throw_b, dead_b, 4);
    let res = solve(&analysis, &cfg);

    assert_eq!(res.block_entry[then_b], 0b0_0011);
    assert_eq!(res.block_entry[else_b], 0b0_0101);
    assert_eq!(res.block_entry[join], 0b0_0111);
    assert_eq!(res.block_entry[catch_b], 0b0_1111);
    assert_eq!(res.block_entry[dead_b], 0b1_0111);

    let backward = BitFlow::<false>::union(1, 0, false).with_edge_transfer_enabled();
    let _ = solve(&backward, &cfg);
    assert_eq!(
        backward.edge_calls.get(),
        0,
        "backward solve must never invoke edge_transfer"
    );
}

#[test]
fn shares_optimization_skips_redundant_merges_for_shared_predecessors() {
    struct SharedArcAnalysis {
        enable_shares: bool,
        merge_calls: Cell<usize>,
        override_val: Arc<u64>,
    }

    impl<'db> Analysis<'db> for SharedArcAnalysis {
        type State = Arc<u64>;
        const DIRECTION: Direction = Direction::Forward;

        fn initial_state(&self, _cfg: &Cfg<'db>) -> Arc<u64> {
            Arc::new(0b1111)
        }

        fn bottom(&self, _cfg: &Cfg<'db>) -> Arc<u64> {
            Arc::new(0)
        }

        fn shares(&self, a: &Arc<u64>, b: &Arc<u64>) -> bool {
            self.enable_shares && Arc::ptr_eq(a, b)
        }

        fn merge(&self, a: &Arc<u64>, b: &Arc<u64>) -> Arc<u64> {
            self.merge_calls.set(self.merge_calls.get() + 1);
            let combined = **a | **b;
            if combined == **a {
                Arc::clone(a)
            } else if combined == **b {
                Arc::clone(b)
            } else {
                Arc::new(combined)
            }
        }

        fn transfer(
            &self,
            block: &BasicBlock<'db>,
            state: &mut Arc<u64>,
            _handler: Option<&Arc<u64>>,
            _cfg: &Cfg<'db>,
        ) {
            if !block.ops.is_empty() {
                *state = Arc::clone(&self.override_val);
            }
        }
    }

    // Incoming states at `join` are `[A, A, B, A]` where `merge(A, B)` returns `A`.
    // `shares=true` skips arm1 (`shares(last, state)`) and arm3 (`shares(&merged, state)`),
    // performing 1 merge instead of 3.
    let mut blocks = Arena::default();
    let [entry, arm0, arm1, arm2, arm3, join, exit] = alloc_n(&mut blocks);

    blocks[entry].terminator = switch_term(&[arm0, arm1, arm2], Some(arm3));
    blocks[arm0].terminator = Terminator::Goto(join);
    blocks[arm1].terminator = Terminator::Goto(join);
    blocks[arm2].ops = bit_ops(&[1]);
    blocks[arm2].terminator = Terminator::Goto(join);
    blocks[arm3].terminator = Terminator::Goto(join);
    blocks[join].terminator = Terminator::Goto(exit);

    let cfg = empty_cfg(blocks, entry, exit);
    let with_shares = SharedArcAnalysis {
        enable_shares: true,
        merge_calls: Cell::new(0),
        override_val: Arc::new(0b0001),
    };
    let res_shared = solve(&with_shares, &cfg);

    let without_shares = SharedArcAnalysis {
        enable_shares: false,
        merge_calls: Cell::new(0),
        override_val: Arc::new(0b0001),
    };
    let res_unshared = solve(&without_shares, &cfg);

    assert_eq!(*res_shared.block_entry[join], 0b1111);
    assert_eq!(*res_unshared.block_entry[join], 0b1111);
    assert_eq!(with_shares.merge_calls.get(), 1);
    assert_eq!(without_shares.merge_calls.get(), 3);
}
