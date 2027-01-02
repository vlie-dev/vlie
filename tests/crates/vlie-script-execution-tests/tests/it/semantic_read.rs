// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_salsa::{CallCancellation, VlieDatabase};

use vlie_script_execution::ScriptError;
use vlie_script_execution::semantic::read;

#[test]
fn semantic_gate_read_catches_checkpoint_cancellation() {
    let db = VlieDatabase::default();
    let call = Arc::new(CallCancellation::default());
    let cancel_clone = Arc::clone(&call);
    let result: Result<(), ScriptError> = read(&db, &call, |_| {
        cancel_clone.cancel();
        vlie_runtime::cancellation::checkpoint();
        Ok(())
    });
    assert_eq!(result, Err(ScriptError::Cancelled));
}

#[test]
fn semantic_gate_read_checks_precancel_and_keeps_regular_errors() {
    let db = VlieDatabase::default();
    let call = Arc::new(CallCancellation::default());
    let error = ScriptError::Raised("analysis refused".into());
    assert_eq!(read::<()>(&db, &call, |_| Err(error.clone())), Err(error));
    assert_eq!(read(&db, &call, |_| Ok(12)), Ok(12));
    call.cancel();
    assert_eq!(
        read::<()>(&db, &call, |_| panic!("precancelled read")),
        Err(ScriptError::Cancelled)
    );
}

#[test]
fn semantic_gate_read_does_not_translate_unrelated_panics() {
    let db = VlieDatabase::default();
    let call = Arc::new(CallCancellation::default());
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        read::<()>(&db, &call, |_| panic!("unrelated panic"))
    }));
    assert_eq!(
        *caught.unwrap_err().downcast::<&str>().unwrap(),
        "unrelated panic"
    );
    assert_eq!(read(&db, &call, |_| Ok(17)), Ok(17));
}
