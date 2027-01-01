// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resident workspace mappings during open-document sessions.

use std::time::Instant;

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
    pub fn page_release_due(&self, now: Instant, rss: u64) -> bool {
        self.limit_bytes().is_some_and(|limit| {
            rss >= limit - limit / 4
                && self.failed_page_release.is_none_or(|failed| {
                    now >= failed.retry_at || rss >= failed.rss.saturating_add(limit / 16)
                })
        })
    }

    /// Record the resident memory around a release.
    pub fn pages_released(&mut self, now: Instant, before: u64, after: Option<u64>) {
        self.failed_page_release =
            after
                .filter(|&after| after >= before)
                .map(|rss| FailedRelease {
                    retry_at: now + TICK,
                    rss,
                });
    }
}

