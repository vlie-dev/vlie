// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A parse clock a test sets, so a full parse is slow where the test says so.

use std::cell::Cell;
use std::time::Duration;

use vlie_salsa::FullParseObservations;

thread_local! {
    static PARSE_TIME: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Observations whose clock reads what [`with_parse_time`] sets on the thread
/// that parses, and no time at all outside of it.
pub fn timed_parse_observations() -> FullParseObservations {
    FullParseObservations::with_elapsed(|_| PARSE_TIME.get())
}

/// Runs `work`, in which each full parse that this thread executes under
/// [`timed_parse_observations`] takes `time`.
pub fn with_parse_time<R>(time: Duration, work: impl FnOnce() -> R) -> R {
    struct Restore(Duration);
    impl Drop for Restore {
        fn drop(&mut self) {
            PARSE_TIME.set(self.0);
        }
    }
    let _restore = Restore(PARSE_TIME.replace(time));
    work()
}
