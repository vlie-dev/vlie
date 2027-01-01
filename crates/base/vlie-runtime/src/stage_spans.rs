// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subscriber-visible timings of actual analysis query execution.

use std::time::Instant;

/// The target shared by stage spans and completion events.
pub const TARGET: &str = "vlie_analysis::stage";

/// Enter a debug span for an executing query. Identity extraction is lazy:
/// the off path performs neither field formatting nor a clock read.
#[inline]
pub fn stage_span<'a>(
    stage: &'static str,
    query: &'static str,
    identity: impl FnOnce() -> (&'a str, Option<String>),
) -> Option<StageSpan<'a>> {
    if !tracing::enabled!(target: TARGET, tracing::Level::DEBUG) {
        return None;
    }
    let (file, function) = identity();
    let span = tracing::debug_span!(target: TARGET, "analysis_stage", stage, query, file,
        function = function.as_deref());
    if span.is_disabled() {
        return None;
    }
    Some(StageSpan {
        _entered: span.entered(),
        started: Instant::now(),
        stage,
        query,
        file,
        function,
    })
}

/// The entered span and inclusive timer on the executing thread.
/// Unwinding closes the span without reporting a successful completion.
#[must_use]
pub struct StageSpan<'a> {
    _entered: tracing::span::EnteredSpan,
    started: Instant,
    stage: &'static str,
    query: &'static str,
    file: &'a str,
    function: Option<String>,
}

impl Drop for StageSpan<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            tracing::debug!(target: TARGET, stage = self.stage, query = self.query,
                file = self.file, function = self.function.as_deref(),
                elapsed_ns = u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX),
                "analysis stage completed");
        }
    }
}
