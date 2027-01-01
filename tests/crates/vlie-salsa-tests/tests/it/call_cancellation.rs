// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Database as _;
use std::sync::Arc;
use vlie_salsa::{CallCancellation, Db as _, VlieDatabase};

#[test]
fn clones_and_rebuilt_databases_receive_only_their_calls_interrupt() {
    let unrelated = VlieDatabase::new();
    let call = Arc::new(CallCancellation::default());
    call.scoped(|| {
        let db = VlieDatabase::new();
        let cloned = db.clone();
        let rebuilt = db.rebuild_into(VlieDatabase::new());
        call.cancel();
        for db in [&db, &cloned, &rebuilt, &db.clone()] {
            assert!(db.call_cancelled());
            assert!(db.cancellation_token().is_cancelled());
        }
        assert!(vlie_runtime::cancellation::is_cancelled());
    });
    assert!(!vlie_runtime::cancellation::is_cancelled());
    assert!(!unrelated.cancellation_token().is_cancelled());
    assert!(call.finish());
    assert!(!VlieDatabase::new().call_cancelled());
}

#[test]
fn attach_after_cancel_cancels_immediately_and_finish_clears_tokens() {
    let call = Arc::new(CallCancellation::default());
    assert!(!call.is_cancelled());
    let db = VlieDatabase::new();
    call.attach(&db);
    assert!(!call.finish());

    // After finish, cancelling the old call does not cancel detached handles.
    call.cancel();
    assert!(call.is_cancelled());
    assert!(!db.cancellation_token().is_cancelled());

    // Attaching a handle after cancel cancels its token immediately.
    let late = VlieDatabase::new();
    call.attach(&late);
    assert!(late.cancellation_token().is_cancelled());
}

#[test]
fn cancellation_is_local_and_late_interrupts_do_not_cancel_the_next_call() {
    let first = VlieDatabase::new();
    let second = VlieDatabase::new();
    let call = CallCancellation::default();
    call.attach(&first);
    call.cancel();
    assert!(first.cancellation_token().is_cancelled());
    assert!(!second.cancellation_token().is_cancelled());
    assert!(call.finish());
    let completed = CallCancellation::default();
    completed.attach(&second);
    assert!(!completed.finish());
    completed.cancel();
    assert!(!second.cancellation_token().is_cancelled());
}
