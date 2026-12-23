// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background pool a request's synchronous dispatch exposes, so the
//! executor takes the permit before it clones a snapshot (REQ-1300).

use std::cell::RefCell;
use std::sync::Arc;

use tokio::sync::Semaphore;

/// Active background semaphore exposed during the synchronous phase of
/// [`super::Priority`]'s `call` so [`crate::executor`] acquires the permit before
/// cloning a database snapshot or spawning work onto `vlie-analysis`.
struct ActiveBackground {
    pool: Arc<Semaphore>,
    claimed: bool,
}

thread_local! {
    static BACKGROUND_POOL: RefCell<Option<ActiveBackground>> = const { RefCell::new(None) };
}

/// Restores [`BACKGROUND_POOL`] when leaving [`with_background_pool`], even
/// if the inner service unwinds.
struct BackgroundScope {
    previous: Option<ActiveBackground>,
}

impl Drop for BackgroundScope {
    fn drop(&mut self) {
        BACKGROUND_POOL.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

/// Expose `pool` to [`claim_background_pool`] for the duration of `dispatch`,
/// returning both its output and whether the executor claimed permit ownership.
pub(super) fn with_background_pool<R>(
    pool: Arc<Semaphore>,
    dispatch: impl FnOnce() -> R,
) -> (R, bool) {
    let previous = BACKGROUND_POOL.with(|slot| {
        slot.borrow_mut().replace(ActiveBackground {
            pool,
            claimed: false,
        })
    });
    let _scope = BackgroundScope { previous };
    let output = dispatch();
    let claimed =
        BACKGROUND_POOL.with(|slot| slot.borrow().as_ref().is_some_and(|active| active.claimed));
    (output, claimed)
}

/// Claim the active [`super::PriorityLayer`] background pool during synchronous
/// request dispatch so [`crate::executor`] acquires a permit before cloning a
/// snapshot or spawning onto `vlie-analysis` (`REQ-1300`).
pub(crate) fn claim_background_pool() -> Option<Arc<Semaphore>> {
    BACKGROUND_POOL.with(|slot| {
        let mut slot = slot.borrow_mut();
        let active = slot.as_mut()?;
        active.claimed = true;
        Some(active.pool.clone())
    })
}
