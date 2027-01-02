// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for body-inference hook dispatch and inference work
//! counters.
//!
//! Work counters are process-wide atomics, so these tests live in their own
//! binary and serialize counter assertions with a mutex so concurrent test
//! threads in the same binary cannot observe each other's deltas.

use vlie_test_support as _;

use parking_lot::Mutex;
use vlie_inference_interface::counters::{
    BODIES_INFERRED, CALL_SITES, CYCLE_SEEDS, ESCAPED_SOLVER_STATE, GENERIC_CALL_SITES,
    LOWERING_FACTS_BODIES, PARAMETERIZED_SUPERTYPES, SUBTYPE_CHECKS, cycle_seeds,
    record_body_inferred, record_call_site, record_cycle_seed, record_escaped_solver_state,
    record_generic_call_site, record_lowering_facts_body, record_parameterized_supertypes,
    record_subtype_check, snapshot,
};
use vlie_runtime::counters::{AnalysisPhase, WorkCount, delta};

static SERIAL: Mutex<()> = Mutex::new(());

const EXPECTED_NAMES: [&str; 8] = [
    "bodies_inferred",
    "lowering_facts_bodies",
    "cycle_seeds",
    "call_sites",
    "generic_call_sites",
    "parameterized_supertypes",
    "subtype_checks",
    "escaped_solver_state",
];

fn count_of(counts: &[WorkCount], name: &str) -> u64 {
    counts
        .iter()
        .find(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("missing counter {name} in {counts:?}"))
        .value
}

#[test]
fn snapshot_lists_every_inference_counter_in_declaration_order() {
    let _guard = SERIAL.lock();
    let snap = snapshot();
    let names: Vec<&str> = snap.iter().map(|entry| entry.name).collect();
    assert_eq!(names, EXPECTED_NAMES);
    for entry in &snap {
        assert_eq!(
            entry.phase,
            AnalysisPhase::Inference,
            "counter {} phase",
            entry.name
        );
    }
}

#[test]
fn each_recorder_increments_only_its_own_counter() {
    let _guard = SERIAL.lock();
    let cases: [(&str, fn(), &vlie_runtime::counters::Counter); 8] = [
        ("bodies_inferred", record_body_inferred, &BODIES_INFERRED),
        (
            "lowering_facts_bodies",
            record_lowering_facts_body,
            &LOWERING_FACTS_BODIES,
        ),
        ("cycle_seeds", record_cycle_seed, &CYCLE_SEEDS),
        ("call_sites", record_call_site, &CALL_SITES),
        (
            "generic_call_sites",
            record_generic_call_site,
            &GENERIC_CALL_SITES,
        ),
        (
            "parameterized_supertypes",
            record_parameterized_supertypes,
            &PARAMETERIZED_SUPERTYPES,
        ),
        ("subtype_checks", record_subtype_check, &SUBTYPE_CHECKS),
        (
            "escaped_solver_state",
            record_escaped_solver_state,
            &ESCAPED_SOLVER_STATE,
        ),
    ];

    for (target_name, record, static_counter) in cases {
        let before_static = static_counter.get();
        let before_cycle_seeds = cycle_seeds();
        let before = snapshot();
        record();
        let after = snapshot();
        let diff = delta(&before, &after);

        assert_eq!(
            static_counter.get(),
            before_static + 1,
            "static counter {target_name}"
        );
        if target_name == "cycle_seeds" {
            assert_eq!(cycle_seeds(), before_cycle_seeds + 1);
            assert_eq!(cycle_seeds(), CYCLE_SEEDS.get());
        } else {
            assert_eq!(cycle_seeds(), before_cycle_seeds);
        }

        for expected_name in EXPECTED_NAMES {
            let expected_delta = u64::from(expected_name == target_name);
            assert_eq!(
                count_of(&diff, expected_name),
                expected_delta,
                "recording {target_name} changed {expected_name}"
            );
        }
    }
}

#[test]
fn concurrent_increments_across_threads_lose_no_counts() {
    let _guard = SERIAL.lock();
    const THREADS: u64 = 4;
    const ITERS: u64 = 250;
    let before = snapshot();

    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            std::thread::spawn(move || {
                for _ in 0..ITERS {
                    record_body_inferred();
                    record_lowering_facts_body();
                    record_cycle_seed();
                    record_call_site();
                    record_generic_call_site();
                    record_parameterized_supertypes();
                    record_subtype_check();
                    record_escaped_solver_state();
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("counter thread finished");
    }

    let after = snapshot();
    let diff = delta(&before, &after);
    let expected = THREADS * ITERS;
    for name in EXPECTED_NAMES {
        assert_eq!(count_of(&diff, name), expected, "concurrent counter {name}");
    }
}

#[test]
fn direct_static_add_reflects_in_snapshot_and_delta_saturates() {
    let _guard = SERIAL.lock();
    let before = snapshot();
    CALL_SITES.add(7);
    GENERIC_CALL_SITES.add(3);
    PARAMETERIZED_SUPERTYPES.add(11);
    let after = snapshot();
    let diff = delta(&before, &after);

    assert_eq!(count_of(&diff, "call_sites"), 7);
    assert_eq!(count_of(&diff, "generic_call_sites"), 3);
    assert_eq!(count_of(&diff, "parameterized_supertypes"), 11);
    assert_eq!(count_of(&diff, "bodies_inferred"), 0);

    // Reversed snapshots saturate at zero rather than underflowing.
    let reversed = delta(&after, &before);
    for name in EXPECTED_NAMES {
        assert_eq!(count_of(&reversed, name), 0, "saturated {name}");
    }
}
