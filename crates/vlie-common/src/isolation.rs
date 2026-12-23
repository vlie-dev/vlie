// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which panics a run recovers from.
//!
//! A panic hook runs before the stack unwinds, so it can't tell by itself
//! whether a `catch_unwind` further up will stop the panic. Code that stops
//! panics on purpose, such as the per-unit boundary of the analysis driver
//! and the per-provider boundary of fix offers, runs its work through
//! [`catch`]; the process-wide panic hook asks [`is_isolated`] and ends the
//! process only for a panic no such boundary will catch.

use std::cell::Cell;
use std::panic::UnwindSafe;

thread_local! {
    static BOUNDARIES: Cell<u32> = const { Cell::new(0) };
}

/// Leaves a boundary when dropped, so a panic unwinding out of the work still
/// restores the count.
struct Boundary;

impl Boundary {
    fn enter() -> Self {
        BOUNDARIES.with(|boundaries| boundaries.set(boundaries.get() + 1));
        Self
    }
}

impl Drop for Boundary {
    fn drop(&mut self) {
        BOUNDARIES.with(|boundaries| boundaries.set(boundaries.get().saturating_sub(1)));
    }
}

/// Run `work`, returning the panic payload when it panics: `catch_unwind`
/// that also tells [`is_isolated`] the panic is recovered.
pub fn catch<R>(work: impl FnOnce() -> R + UnwindSafe) -> std::thread::Result<R> {
    let _boundary = Boundary::enter();
    std::panic::catch_unwind(work)
}

/// Whether the current thread is inside [`catch`], so a panic here is caught.
#[must_use]
pub fn is_isolated() -> bool {
    BOUNDARIES.with(|boundaries| boundaries.get() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_inside_catch_is_isolated_and_the_mark_ends_with_it() {
        assert!(!is_isolated());
        let seen = catch(|| is_isolated());
        assert_eq!(seen.ok(), Some(true));
        assert!(catch(|| -> () { panic!("caught") }).is_err());
        assert!(!is_isolated());
    }

    #[test]
    fn boundaries_nest() {
        let seen = catch(|| {
            let _ = catch(|| ());
            is_isolated()
        });
        assert_eq!(seen.ok(), Some(true));
    }
}
