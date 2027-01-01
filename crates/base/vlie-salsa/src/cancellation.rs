// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cancellation belongs to one finite call, across every Salsa handle it uses.

use parking_lot::Mutex;
use salsa::Database as _;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::VlieDatabase;

/// The stop state for one call, including tokens of its cloned database handles.
#[derive(Default)]
pub struct CallCancellation {
    stopped: Arc<AtomicBool>,
    tokens: Mutex<Vec<salsa::CancellationToken>>,
}

impl CallCancellation {
    /// Interrupt all query handles and non-query checkpoints.
    pub fn cancel(&self) {
        self.stopped.store(true, Ordering::Release);
        for token in self.tokens.lock().iter() {
            token.cancel();
        }
    }

    /// Whether this call received an interrupt.
    pub fn is_cancelled(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Release every token before another call can use the database.
    pub fn finish(&self) -> bool {
        self.tokens.lock().clear();
        self.is_cancelled()
    }

    /// Install this call for databases created during bootstrap or rebuild.
    pub fn scoped<T>(self: &Arc<Self>, work: impl FnOnce() -> T) -> T {
        vlie_runtime::cancellation::scoped_call(self.stopped.clone(), self.clone(), work)
    }

    pub(crate) fn current() -> Option<Arc<Self>> {
        vlie_runtime::cancellation::current()
    }

    /// Register a per-handle token, racing safely with an interrupt.
    pub fn attach(&self, db: &VlieDatabase) {
        let token = db.cancellation_token();
        let mut tokens = self.tokens.lock();
        if self.is_cancelled() {
            token.cancel();
        }
        tokens.push(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db as _;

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
}
