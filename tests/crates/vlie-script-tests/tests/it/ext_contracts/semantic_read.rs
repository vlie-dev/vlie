// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;

    use vlie_salsa::{CallCancellation, VlieDatabase};

    use vlie_script_execution::semantic::read;
    use vlie_script_execution::ScriptError;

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
}
