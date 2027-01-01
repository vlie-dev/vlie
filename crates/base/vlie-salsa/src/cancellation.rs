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

    /// The cancellation state installed for the current call, if any.
    pub fn current() -> Option<Arc<Self>> {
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
