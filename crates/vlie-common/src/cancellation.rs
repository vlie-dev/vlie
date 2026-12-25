// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cooperative interruption of a finite call's non-query work.

use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

thread_local! {
    static STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Run a finite call with a stop flag. The enclosing call boundary handles
/// an unwind from a checkpoint and abandons its partially prepared state.
pub fn scoped<T>(flag: Arc<AtomicBool>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<AtomicBool>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            STOP.with(|stop| stop.replace(self.0.take()));
        }
    }
    let _restore = Restore(STOP.with(|stop| stop.replace(Some(flag))));
    work()
}

/// Abandon a stopped call between units of non-query work. No flag is installed
/// for regular background scans or standalone invocations.
pub fn checkpoint() {
    if is_cancelled() {
        // The enclosing finite call distinguishes an interruption from a panic.
        std::panic::resume_unwind(Box::new(Stopped));
    }
}

#[derive(Debug)]
struct Stopped;

/// Whether an unwind with `payload` came from a [`checkpoint`].
pub fn is_checkpoint(payload: &(dyn std::any::Any + Send)) -> bool {
    payload.is::<Stopped>()
}

/// Whether the current finite call has been stopped.
pub fn is_cancelled() -> bool {
    STOP.with(|stop| {
        stop.borrow()
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    })
}

/// Whether the current thread is running a finite call with a stop flag.
pub fn is_scoped() -> bool {
    STOP.with(|stop| stop.borrow().is_some())
}
