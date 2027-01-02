// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Observational counters and optional per-request phase timings.

use std::time::{Duration, Instant};

/// Counters for one complete workspace search, with timing enabled by the
/// reference-search debug log target.
#[derive(Default)]
pub(crate) struct SearchWork {
    enabled: bool,
    /// Member/file combinations tested against the word filter.
    pub(crate) candidates: usize,
    /// Lookups answered by current persisted usage lists.
    pub(crate) archived: usize,
    /// Lookups answered by in-process confirmed keys.
    pub(crate) cached: usize,
    /// File lookups that built or read the semantic index directly.
    pub(crate) resolved: usize,
    /// Distinct references delivered to the caller.
    pub(crate) results: usize,
    /// Family expansion, candidate selection, and word-filter probes.
    pub(crate) candidate: Duration,
    /// Usage archive reads and stamp validation.
    pub(crate) store: Duration,
    /// Semantic confirmation and confirmed-key lookups.
    pub(crate) resolution: Duration,
    /// Sorting, deduplication, and delivering batches to the caller.
    pub(crate) delivery: Duration,
}

impl SearchWork {
    pub(super) fn new() -> Self {
        Self {
            enabled: tracing::enabled!(target: "vlie_service::references", tracing::Level::DEBUG),
            ..Self::default()
        }
    }

    /// Read the clock only when timings are enabled.
    pub(crate) fn start(&self) -> Option<Instant> {
        self.enabled.then(Instant::now)
    }

    /// Time since `started`, or zero when instrumentation is disabled.
    pub(crate) fn elapsed(started: Option<Instant>) -> Duration {
        started.map_or(Duration::ZERO, |started| started.elapsed())
    }

    pub(super) fn report(&self) {
        tracing::debug!(target: "vlie_service::references",
            candidates = self.candidates,
            archived = self.archived,
            cached = self.cached,
            resolved = self.resolved,
            results = self.results,
            candidate_ms = self.candidate.as_secs_f64() * 1000.0,
            store_ms = self.store.as_secs_f64() * 1000.0,
            resolution_ms = self.resolution.as_secs_f64() * 1000.0,
            delivery_ms = self.delivery.as_secs_f64() * 1000.0,
            "reference search completed");
    }
}
