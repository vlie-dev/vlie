// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cancellation belongs to one finite call, across every Salsa handle it uses.

use parking_lot::Mutex;
use salsa::Database as _;
use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::VlieDatabase;

thread_local! {
    static CALL: RefCell<Option<Arc<CallCancellation>>> = const { RefCell::new(None) };
}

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
        struct Restore(Option<Arc<CallCancellation>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CALL.with(|call| call.replace(self.0.take()));
            }
        }
        let _restore = Restore(CALL.with(|call| call.replace(Some(self.clone()))));
        vlie_common::cancellation::scoped(self.stopped.clone(), work)
    }

    pub(crate) fn current() -> Option<Arc<Self>> {
        CALL.with(|call| call.borrow().clone())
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
            assert!(vlie_common::cancellation::is_cancelled());
        });
        assert!(!vlie_common::cancellation::is_cancelled());
        assert!(!unrelated.cancellation_token().is_cancelled());
        assert!(call.finish());
        assert!(!VlieDatabase::new().call_cancelled());
    }
}
