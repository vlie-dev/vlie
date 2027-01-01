// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cooperative interruption of a finite call's non-query work.

use std::any::Any;
use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
struct Call {
    flag: Arc<AtomicBool>,
    state: Option<Arc<dyn Any + Send + Sync>>,
}

thread_local! {
    static CALL: RefCell<Option<Call>> = const { RefCell::new(None) };
}

/// Restores the previous finite call when a scope ends.
pub(crate) struct Restore(Option<Call>);

impl Drop for Restore {
    fn drop(&mut self) {
        CALL.replace(self.0.take());
    }
}

pub(crate) fn clear() -> Restore {
    Restore(CALL.replace(None))
}

/// Run work with a stop flag, retaining the enclosing call's owning state.
pub fn scoped<T>(flag: Arc<AtomicBool>, work: impl FnOnce() -> T) -> T {
    let state = CALL.with_borrow(|call| call.as_ref().and_then(|call| call.state.clone()));
    let _restore = Restore(CALL.replace(Some(Call { flag, state })));
    work()
}

/// Run a finite call with its stop flag and owning cancellation state.
pub fn scoped_call<T, S: Any + Send + Sync>(
    flag: Arc<AtomicBool>,
    state: Arc<S>,
    work: impl FnOnce() -> T,
) -> T {
    let _restore = Restore(CALL.replace(Some(Call {
        flag,
        state: Some(state),
    })));
    work()
}

/// The owning cancellation state for the current finite call.
pub fn current<S: Any + Send + Sync>() -> Option<Arc<S>> {
    CALL.with_borrow(|call| call.as_ref()?.state.as_ref()?.clone().downcast().ok())
}

/// Carry the current call to a worker explicitly belonging to that call.
pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let call = CALL.with_borrow(Clone::clone);
    move || {
        let _restore = Restore(CALL.replace(call));
        work()
    }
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
    CALL.with(|call| {
        call.borrow()
            .as_ref()
            .is_some_and(|call| call.flag.load(Ordering::Acquire))
    })
}

/// Whether the current thread is running a finite call with a stop flag.
pub fn is_scoped() -> bool {
    CALL.with_borrow(Option::is_some)
}
