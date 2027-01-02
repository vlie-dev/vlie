// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::TextRange;
use vlie_core::FileId;
use vlie_runtime::evaluation::Verify;
use vlie_salsa::{Cancelled, Db};
use vlie_script_execution::run::Stop;

use super::{OverlayPort, Turn, primitive, replace, run};
use crate::support::{MemoryScriptAnalysis, workspace};

#[test]
fn stale_load_marker_stops_the_run_before_the_next_host_read() {
    let db = workspace(&[("A.java", "class A {}")]);
    let run = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
    assert!(!run.is_outdated());
    assert!(!run.must_stop());
    db.db().mark_stale_load();
    assert!(run.is_outdated());
    assert!(run.must_stop());
    assert_eq!(run.stop_reason(), Some(Stop::Changed));
    assert!(
        run.read::<()>(|_| panic!("a stale revision must not be read"))
            .is_err()
    );
}

#[test]
fn base_read_distinguishes_salsa_cancellation_pending_writes_and_propagated_panics() {
    // These are the payloads Salsa gives an interrupted query's caller.
    // Simulate each at the public read boundary without scheduling a race.
    for (payload, stale, expected) in [
        (Cancelled::Local, false, Stop::Cancelled),
        (Cancelled::Local, true, Stop::Changed),
        (Cancelled::PendingWrite, false, Stop::Changed),
        (Cancelled::PropagatedPanic, false, Stop::Panicked),
        (Cancelled::PropagatedPanic, true, Stop::Changed),
    ] {
        let db = workspace(&[("A.java", "class A {}")]);
        let run = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
        assert!(
            run.read_base::<()>(|db| {
                if stale {
                    db.mark_stale_load();
                }
                std::panic::resume_unwind(Box::new(payload));
            })
            .is_err()
        );
        assert_eq!(run.stop_reason(), Some(expected));
    }
}

#[test]
fn private_draft_stale_load_overrides_cancellation_reason_without_staling_the_base() {
    for (payload, stale, expected) in [
        (Cancelled::Local, false, Stop::Cancelled),
        (Cancelled::Local, true, Stop::Changed),
        (Cancelled::PropagatedPanic, false, Stop::Panicked),
        (Cancelled::PropagatedPanic, true, Stop::Changed),
        (Cancelled::PendingWrite, false, Stop::Changed),
    ] {
        let db = workspace(&[("A.java", "class A {}")]);
        let run = run(&db, Arc::new(OverlayPort { staged: false }), Verify::None);
        let tx = replace(&db, 0, TextRange::new(6.into(), 7.into()), "B");
        run.record_primitive(primitive("rename", tx));
        run.advance_staged_version();
        assert!(
            run.read::<()>(|draft| {
                if stale {
                    draft.mark_stale_load();
                }
                std::panic::resume_unwind(Box::new(payload));
            })
            .is_err()
        );
        assert_eq!(run.stop_reason(), Some(expected));
        assert!(!db.db().has_stale_load());
        assert_eq!(
            db.lookup_file(FileId::new(0))
                .unwrap()
                .content(&*db)
                .as_ref(),
            "class A {}"
        );
    }
}

#[test]
fn staged_turn_classifies_propagated_panics_by_the_returned_revision() {
    for (stale, expected) in [(false, Stop::Panicked), (true, Stop::Changed)] {
        let db = workspace(&[("A.java", "class A {}")]);
        let run = run(&db, Arc::new(Turn { refusal: None }), Verify::None);
        run.advance_staged_version();
        assert!(
            run.read::<()>(|db| {
                if stale {
                    db.mark_stale_load();
                }
                std::panic::resume_unwind(Box::new(Cancelled::PropagatedPanic));
            })
            .is_err()
        );
        assert_eq!(run.stop_reason(), Some(expected));
    }
}
