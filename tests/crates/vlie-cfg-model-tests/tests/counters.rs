// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dedicated integration-test binary for `vlie_cfg_model::counters`.
//!
//! This file is a binary of its own because `vlie_cfg_model::counters` exposes
//! process-wide `WorkCounter` globals (`CFGS_BUILT`, `BASIC_BLOCKS`,
//! `FLOW_BLOCK_VISITS`, `FLOW_STATE_WORDS`, `FLOW_BODIES`), and running
//! alongside other tests in the same process would race on those counters.

use vlie_test_support as _;

use vlie_cfg_model::BitSet;
use vlie_cfg_model::builder::cfg;
use vlie_cfg_model::counters::{
    BASIC_BLOCKS, CFGS_BUILT, FLOW_BLOCK_VISITS, FLOW_BODIES, FLOW_STATE_WORDS, flush_state_work,
    snapshot,
};
use vlie_cfg_model::definite_assignment::definite_assignment;
use vlie_hir_queries::{file_functions, function_body};
use vlie_salsa::TestDb;

#[test]
fn counters_record_cfg_builds_dataflow_visits_and_flushed_bitset_work() {
    // Drain any prior thread-local bitset work before measuring.
    flush_state_work();
    let before_cfgs = CFGS_BUILT.get();
    let before_blocks = BASIC_BLOCKS.get();
    let before_visits = FLOW_BLOCK_VISITS.get();
    let before_words = FLOW_STATE_WORDS.get();
    let before_bodies = FLOW_BODIES.get();

    // Verify `FLOW_BODIES` increments and appears in `snapshot()`.
    FLOW_BODIES.incr();
    assert_eq!(FLOW_BODIES.get(), before_bodies + 1);

    // Build a real CFG and verify `CFGS_BUILT` and `BASIC_BLOCKS`.
    let (mut db, sf) = TestDb::single_java(
        "class C { int f(boolean c) { int x; if (c) x = 1; else x = 2; return x; } }",
    );
    db.seal_workspace();
    let func = file_functions(db.db(), sf)[0];
    let body = function_body(db.db(), func);
    let graph = cfg(
        &body.body,
        &body.scopes,
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(CFGS_BUILT.get(), before_cfgs + 1);
    assert_eq!(
        BASIC_BLOCKS.get(),
        before_blocks + graph.blocks.len() as u64
    );

    // Solve definite assignment and verify `FLOW_BLOCK_VISITS` and `FLOW_STATE_WORDS`.
    let result = definite_assignment(&graph);
    assert!(result.errors.is_empty());
    assert!(
        FLOW_BLOCK_VISITS.get() > before_visits,
        "solve must account for visited blocks"
    );
    let after_solve_words = FLOW_STATE_WORDS.get();
    assert!(
        after_solve_words > before_words,
        "solve must flush bitset state work"
    );

    // Standalone bitset operations stay buffered until `flush_state_work()` is called.
    let mut s = BitSet::new_empty(128);
    s.insert(0);
    s.insert(100);
    assert_eq!(
        FLOW_STATE_WORDS.get(),
        after_solve_words,
        "bitset work stays thread-local until flushed"
    );
    flush_state_work();
    let after_flush = FLOW_STATE_WORDS.get();
    assert!(
        after_flush > after_solve_words,
        "flush_state_work must add buffered thread-local work"
    );
    // Flushing again with no new work adds zero.
    flush_state_work();
    assert_eq!(FLOW_STATE_WORDS.get(), after_flush);

    // Snapshot exposes all five counters with their recorded names and totals.
    let snap = snapshot();
    let by_name = |name: &str| {
        snap.iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("counter `{name}` missing from snapshot"))
    };
    assert_eq!(by_name("flow_bodies").value, FLOW_BODIES.get());
    assert_eq!(by_name("cfgs_built").value, CFGS_BUILT.get());
    assert_eq!(by_name("basic_blocks").value, BASIC_BLOCKS.get());
    assert_eq!(by_name("flow_block_visits").value, FLOW_BLOCK_VISITS.get());
    assert_eq!(by_name("flow_state_words").value, FLOW_STATE_WORDS.get());
    assert_eq!(snap.len(), 5);
}
