// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::sync::Arc;

use la_arena::ArenaMap;
use vlie_cfg_model::cfg::Terminator;
use vlie_cfg_model::cfg::{BasicBlock, Cfg};
use vlie_cfg_model::dataflow::{Analysis, Direction, MAX_ITERATIONS, solve};

/// A deliberately non-monotone analysis: every visit of a block bumps the
/// counter, so the state never reaches a fixed point.
struct Counter;

impl<'db> Analysis<'db> for Counter {
    type State = usize;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> usize {
        0
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> usize {
        0
    }

    fn merge(&self, a: &usize, b: &usize) -> usize {
        *a.max(b)
    }

    fn transfer(
        &self,
        _block: &BasicBlock<'db>,
        state: &mut usize,
        _handler: Option<&usize>,
        _cfg: &Cfg<'db>,
    ) {
        *state += 1;
    }
}

/// An entry block that flows into a block looping on itself. The loop
/// feeds each round's state back into the next, so a counter keeps
/// growing; the entry block alone would restart from the boundary.
fn self_loop_cfg<'db>() -> Cfg<'db> {
    let mut blocks = Arena::default();
    let mut block = |terminator| {
        blocks.alloc(BasicBlock {
            ops: SmallVec::new(),
            terminator,
            exception: None,
            dead_successor: None,
        })
    };
    let looping = block(Terminator::Unreachable);
    let entry = block(Terminator::Goto(looping));
    blocks[looping].terminator = Terminator::Goto(looping);
    let mut predecessors = ArenaMap::default();
    predecessors.insert(entry, SmallVec::new());
    predecessors.insert(looping, SmallVec::from_slice(&[entry, looping]));
    Cfg {
        blocks,
        entry,
        exit: looping,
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

/// Counts the visits a solve makes, leaving every state as it is.
struct Visits(std::cell::Cell<usize>);

impl<'db> Analysis<'db> for Visits {
    type State = usize;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> usize {
        1
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> usize {
        0
    }

    fn merge(&self, a: &usize, b: &usize) -> usize {
        *a.max(b)
    }

    fn transfer(
        &self,
        _block: &BasicBlock<'db>,
        _state: &mut usize,
        _handler: Option<&usize>,
        _cfg: &Cfg<'db>,
    ) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn a_block_is_visited_again_only_when_an_input_changed() {
    let cfg = self_loop_cfg();
    let analysis = Visits(std::cell::Cell::new(0));
    let results = solve(&analysis, &cfg);
    assert_eq!(results.block_exit[cfg.exit], 1);
    // The entry block once, and the loop block again for the state its
    // own first visit changed.
    assert_eq!(analysis.0.get(), 3);
}

#[test]
fn non_monotone_analysis_stops_at_the_round_cap() {
    let cfg = self_loop_cfg();
    let looping = cfg.exit;
    let results = solve(&Counter, &cfg);
    // The entry block leaves 1 behind; the loop block adds 1 per round
    // to the larger of that and its own previous exit state.
    assert_eq!(
        results.block_exit[looping],
        MAX_ITERATIONS + 1,
        "the exit state is the one from the last permitted round"
    );
    assert_eq!(results.block_exit[cfg.entry], 1);
}
