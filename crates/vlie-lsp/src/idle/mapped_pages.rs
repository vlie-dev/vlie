// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resident workspace mappings during open-document sessions.

use std::time::Instant;

use crate::server::ServerState;

use super::{Idle, TICK};

impl Idle {
    /// Start relieving mapped-page pressure early so the next request has
    /// room for its working set.
    fn page_release_threshold(&self, now: Instant) -> Option<u64> {
        self.limit_bytes()
            .filter(|_| self.retry_page_release.is_none_or(|retry| now >= retry))
            .map(|limit| limit - limit / 4)
    }
}

/// Release clean store pages at a message boundary or tick. The store
/// skips reclamation while a transaction holds its mapping gate.
pub(super) fn release_open_store_pages(state: &mut ServerState, now: Instant) {
    if state.open.is_empty()
        || !state.usages.has_stores()
        || state.indexing.is_some()
        || state.usages.is_running()
    {
        return;
    }
    let Some(threshold) = state.idle.page_release_threshold(now) else {
        return;
    };
    let Some(before) = vlie_common::memory::current_rss().filter(|&rss| rss >= threshold) else {
        return;
    };
    state.usages.release_pages();
    state.idle.retry_page_release = vlie_common::memory::current_rss()
        .filter(|&after| after >= before)
        .map(|_| now + TICK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_store_page_release_leaves_headroom_and_retries() {
        let now = Instant::now();
        let mut idle = Idle {
            memory_limit: 400,
            ..Idle::default()
        };
        assert_eq!(idle.page_release_threshold(now), Some(300 << 20));
        idle.retry_page_release = Some(now + TICK);
        assert_eq!(idle.page_release_threshold(now), None);
        assert_eq!(idle.page_release_threshold(now + TICK), Some(300 << 20));
        idle.memory_limit = 0;
        assert_eq!(idle.page_release_threshold(now + TICK), None);
    }
}
