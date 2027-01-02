// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared editing-session schedule and memory budget (REQ-3964, REQ-4014).

use std::time::Duration;

use crate::facts::check::completion_has;
use crate::lsp_client::Response;
use crate::record::{Figure, Unit};
use anyhow::Result;

use crate::facts::schema::Pos;

/// The required edit count in a full soak.
pub const EDITS: usize = 5000;
/// The interval between typing slots.
pub const PACE: Duration = Duration::from_millis(150);
/// The number of edits per completion request.
pub const COMPLETION_EVERY: usize = 10;
/// The number of edits per measurement window.
pub const WINDOW: usize = 500;
/// The maximum permitted increase between the first and last RSS samples.
const MAX_GROWTH_PERCENT: u64 = crate::budgets::Budget::MemoryGrowth.limit();

/// Whether the last window's resident memory meets the growth budget.
pub fn within_memory_budget(first: u64, last: u64) -> bool {
    first > 0
        && last > 0
        && u128::from(last) * 100 <= u128::from(first) * u128::from(100 + MAX_GROWTH_PERCENT)
}

/// Edit `n` of the session: a space inserted at the start of `line` when
/// `n` is even and removed when it is odd, so after an even number of edits
/// the text is the original.
pub fn space_edit(n: usize, line: u32) -> (Pos, Pos, &'static str) {
    if n.is_multiple_of(2) {
        (Pos(line, 0), Pos(line, 0), " ")
    } else {
        (Pos(line, 0), Pos(line, 1), "")
    }
}

/// Records valid completion latencies by window, reporting the first failure.
/// A `checks_only` run keeps a zero for each valid answer.
///
/// # Errors
/// Returns the first invalid response or window, after collecting other valid answers.
pub fn collect_completions(
    samples: &mut [Vec<f64>],
    answers: Vec<(usize, Result<Response>)>,
    label: &str,
    checks_only: bool,
) -> Result<()> {
    let mut failure = None;
    for (window, answer) in answers {
        let Some(window_samples) = samples.get_mut(window) else {
            failure
                .get_or_insert_with(|| anyhow::anyhow!("soak answer has invalid window {window}"));
            continue;
        };
        let response = match answer {
            Ok(response) => response,
            Err(error) => {
                failure.get_or_insert(error);
                continue;
            }
        };
        if !(response
            .result
            .as_ref()
            .is_ok_and(|answer| completion_has(answer, label)))
        {
            failure.get_or_insert_with(|| {
                anyhow::anyhow!(
                    "soak completion failed in window {} for {label}: {}",
                    window.saturating_add(1),
                    match &response.result {
                        Ok(_) => "expected label missing".to_string(),
                        Err(error) => error.to_string(),
                    }
                )
            });
            continue;
        }
        window_samples.push(if checks_only {
            0.0
        } else {
            response.latency().as_secs_f64()
        });
    }
    failure.map_or(Ok(()), Err)
}

/// Name of the soak memory-growth figure.
pub const GROWTH: &str = "soak RSS growth";

/// Builds the budgeted soak growth figure from recorded session samples.
pub fn growth_figure(samples: Vec<f64>) -> Figure {
    Figure::new(GROWTH, Unit::Percent, samples)
        .with_budget(crate::budgets::Budget::MemoryGrowth.bound())
}
