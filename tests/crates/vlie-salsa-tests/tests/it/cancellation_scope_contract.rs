// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_salsa::{CallCancellation, Db as _, VlieDatabase};

#[test]
fn entering_an_independent_scheduler_lane_clears_the_call() {
    let scheduler = vlie_runtime::scheduler::Scheduler::new(1, 1).unwrap();
    let call = Arc::new(CallCancellation::default());
    call.scoped(|| {
        call.cancel();
        {
            let _entered = scheduler.enter(vlie_runtime::scheduler::Lane::Background);
            assert!(CallCancellation::current().is_none());
            assert!(!vlie_runtime::cancellation::is_scoped());
            assert!(!VlieDatabase::new().call_cancelled());
        }
        assert!(Arc::ptr_eq(&CallCancellation::current().unwrap(), &call));
        assert!(vlie_runtime::cancellation::is_cancelled());
    });
}
