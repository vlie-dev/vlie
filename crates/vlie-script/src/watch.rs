// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work another thread keeps an eye on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use vlie_salsa::CallCancellation;

use crate::error::ScriptError;

/// How often the watching thread looks. A shorter interval ends cancelled
/// work sooner and wakes a thread more often.
const WATCH_INTERVAL: Duration = Duration::from_millis(10);

/// Calls `work` while another thread calls `look` over and over, until
/// `work` returns or unwinds.
///
/// # Errors
///
/// Returns [`ScriptError::Watch`] when the thread doesn't start, and then
/// `work` isn't called.
pub(crate) fn watched<R>(
    look: impl Fn() + Send + Sync,
    work: impl FnOnce() -> R,
) -> Result<R, ScriptError> {
    /// Ends the watch, on an unwind too, so the scope can join its thread.
    struct End<'a>(&'a (Mutex<bool>, Condvar));
    impl Drop for End<'_> {
        fn drop(&mut self) {
            *self.0.0.lock() = true;
            self.0.1.notify_all();
        }
    }

    let ended = (Mutex::new(false), Condvar::new());
    std::thread::scope(|scope| {
        let watch = std::thread::Builder::new()
            .name("vlie-script-watch".to_owned())
            .spawn_scoped(scope, || {
                let mut done = ended.0.lock();
                while !*done {
                    look();
                    ended.1.wait_for(&mut done, WATCH_INTERVAL);
                }
            });
        let _end = End(&ended);
        watch.map_err(|e| ScriptError::Watch(e.to_string()))?;
        Ok(work())
    })
}

/// Calls `work` with a [`CallCancellation`] that is cancelled once `cancelled` is
/// set, for work before a run such as loading its workspace.
///
/// The request is repeated until `work` ends, because one that arrives
/// between two queries is lost.
///
/// # Errors
///
/// Returns [`ScriptError::Watch`] when the watching thread doesn't start.
pub fn cancellable<R>(
    cancelled: &AtomicBool,
    work: impl FnOnce(&Arc<CallCancellation>) -> R,
) -> Result<R, ScriptError> {
    let cancellation = Arc::new(CallCancellation::default());
    watched(
        || {
            if cancelled.load(Ordering::Acquire) {
                cancellation.cancel();
            }
        },
        || work(&cancellation),
    )
}
