// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resident workspace mappings during open-document sessions.

use std::time::Instant;

use crate::server::ServerState;

use super::{Idle, TICK};

/// A release that left resident memory no lower.
#[derive(Copy, Clone)]
pub(super) struct FailedRelease {
    /// When to try again if memory does not grow.
    retry_at: Instant,
    /// Resident bytes after the attempt.
    rss: u64,
}

impl Idle {
    /// Whether open documents call for a release at `rss` resident bytes.
    ///
    /// Relief starts early so the next request has room for its working set.
    /// A failed attempt delays the next one, unless memory has since grown by
    /// a sixteenth of the limit: the pages the attempt found absent may have
    /// faulted back in.
    fn page_release_due(&self, now: Instant, rss: u64) -> bool {
        self.limit_bytes().is_some_and(|limit| {
            rss >= limit - limit / 4
                && self.failed_page_release.is_none_or(|failed| {
                    now >= failed.retry_at || rss >= failed.rss.saturating_add(limit / 16)
                })
        })
    }

    /// Record the resident memory around a release.
    fn pages_released(&mut self, now: Instant, before: u64, after: Option<u64>) {
        self.failed_page_release =
            after
                .filter(|&after| after >= before)
                .map(|rss| FailedRelease {
                    retry_at: now + TICK,
                    rss,
                });
    }
}

/// Release clean store pages at a message boundary or tick. The store
/// skips reclamation while a transaction holds its mapping gate.
pub(super) fn release_open_store_pages(state: &mut ServerState, now: Instant) {
    if state.open.is_empty()
        || !state.workspace.usages.has_stores()
        || state.workspace.indexing.is_some()
        || state.workspace.usages.is_running()
    {
        return;
    }
    let Some(before) = vlie_runtime::memory::current_rss()
        .filter(|&rss| state.workspace.idle.page_release_due(now, rss))
    else {
        return;
    };
    state.workspace.usages.release_pages();
    state
        .workspace
        .idle
        .pages_released(now, before, vlie_runtime::memory::current_rss());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle(memory_limit: usize) -> Idle {
        Idle {
            memory_limit,
            ..Idle::default()
        }
    }

    #[test]
    fn open_store_page_release_leaves_headroom_and_retries() {
        let now = Instant::now();
        let mut idle = idle(400);
        assert!(!idle.page_release_due(now, (300 << 20) - 1));
        assert!(idle.page_release_due(now, 300 << 20));
        idle.pages_released(now, 310 << 20, Some(310 << 20));
        assert!(!idle.page_release_due(now, 310 << 20));
        assert!(idle.page_release_due(now + TICK, 310 << 20));
        idle.pages_released(now, 400 << 20, Some(310 << 20));
        assert!(idle.page_release_due(now, 310 << 20));
        idle.memory_limit = 0;
        assert!(!idle.page_release_due(now, u64::MAX));
    }

    #[test]
    fn pages_faulted_back_after_a_failed_release_end_its_delay() {
        let now = Instant::now();
        let mut idle = idle(400);
        idle.pages_released(now, 310 << 20, Some(310 << 20));
        assert!(!idle.page_release_due(now, (335 << 20) - 1));
        assert!(idle.page_release_due(now, 335 << 20));
    }
}
