// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis::{Jobs, Schedule, diagnostics_for};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_test_mocks::TestDb;

/// The shared driver's workers keep the Java and Kotlin gold
/// fixtures' diagnostics and caller order, including longest-first work.
#[test]
fn shared_workers_preserve_gold_diagnostics() {
    let analyze = |schedule: Schedule, jobs: Jobs| {
        let mut db = TestDb::new();
        let units = [
                db.add_java(include_str!(
                    "../../../../diagnostics/java/06-resolution/UnresolvedName.java"
                ))
                .0,
                db.add_kotlin(include_str!(
                    "../../../../diagnostics/kotlin/06-resolution/UnresolvedLabel_unresolved_return_label.kt"
                ))
                .0,
                db.add_java("class SchedulingClean { int value() { return 1; } }")
                    .0,
                db.add_kotlin(include_str!(
                    "../../../../diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_ref.kt"
                ))
                .0,
            ];
        db.seal_workspace();
        diagnostics_for(db.db(), &units, &schedule, jobs)
            .unwrap()
            .into_iter()
            .map(|report| report.diagnostics.to_vec())
            .collect::<Vec<_>>()
    };
    let expected = analyze(Schedule::Given, Jobs::Serial);
    assert!(!expected[0].is_empty());
    assert!(!expected[1].is_empty());
    let scheduler = Scheduler::new(4, 3).unwrap();
    for schedule in [Schedule::Given, Schedule::LongestFirst] {
        let permit = scheduler.batch().try_acquire_owned().unwrap();
        let found = scheduler
            .submit(Lane::Batch, move || {
                let _permit = permit;
                analyze(schedule, Jobs::pool(4))
            })
            .blocking_recv()
            .unwrap()
            .unwrap();
        assert_eq!(found, expected);
    }
    assert_eq!(scheduler.batch().available_permits(), 4);
}
