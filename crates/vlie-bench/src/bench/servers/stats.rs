// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The statistics a server comparison reports (SPC-0831, "Report and
//! record").
//!
//! A request's latency is a distribution, so its samples are pooled across
//! runs and its tail reported with the sample count (REQ-3948). A tail
//! estimate from too few samples is the slowest sample, and says so
//! (REQ-3949). A once-per-run figure takes the minimum of the runs with
//! their spread, as `record::Stats` does (REQ-3950).

use serde::{Deserialize, Serialize};

/// A percentile, or the maximum standing in for one the samples are too few
/// to estimate.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Tail {
    Estimate(f64),
    /// Too few samples for the percentile, so the maximum is reported.
    Max(f64),
}

/// The pooled distribution of one request's samples.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Distribution {
    pub count: usize,
    pub p50: f64,
    pub p95: Tail,
    pub p99: Tail,
    pub max: f64,
}

/// The fewest samples a p95 is estimated from (REQ-3949).
const P95_MIN_SAMPLES: usize = 20;
/// The fewest samples a p99 is estimated from (REQ-3949).
const P99_MIN_SAMPLES: usize = 100;

impl Distribution {
    /// The distribution of `runs`' samples pooled, or `None` with none.
    pub(crate) fn pooled(runs: &[Vec<f64>]) -> Option<Self> {
        let mut sorted: Vec<f64> = runs
            .iter()
            .flatten()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        if sorted.is_empty() {
            return None;
        }
        sorted.sort_by(f64::total_cmp);
        let max = sorted[sorted.len() - 1];
        let tail = |quantile: f64, needs: usize| {
            if sorted.len() < needs {
                Tail::Max(max)
            } else {
                Tail::Estimate(rank(&sorted, quantile))
            }
        };
        Some(Self {
            count: sorted.len(),
            p50: rank(&sorted, 0.50),
            p95: tail(0.95, P95_MIN_SAMPLES),
            p99: tail(0.99, P99_MIN_SAMPLES),
            max,
        })
    }
}

/// The sample at rank ceil(n * quantile) of `sorted`, which isn't empty.
fn rank(sorted: &[f64], quantile: f64) -> f64 {
    let index = ((sorted.len() as f64 * quantile).ceil() as usize).clamp(1, sorted.len()) - 1;
    sorted[index]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_pool_across_runs() {
        let runs = vec![vec![3.0, 1.0], vec![2.0]];
        let d = Distribution::pooled(&runs).unwrap();
        assert_eq!(d.count, 3);
        assert_eq!(d.p50, 2.0);
        assert_eq!(d.max, 3.0);
    }

    #[test]
    fn a_tail_from_too_few_samples_is_the_maximum() {
        let runs = vec![(1..=19).map(f64::from).collect::<Vec<_>>()];
        let d = Distribution::pooled(&runs).unwrap();
        assert_eq!(d.p95, Tail::Max(19.0));
        assert_eq!(d.p99, Tail::Max(19.0));
    }

    #[test]
    fn a_tail_from_enough_samples_is_estimated() {
        let runs = vec![(1..=100).map(f64::from).collect::<Vec<_>>()];
        let d = Distribution::pooled(&runs).unwrap();
        assert_eq!(d.p95, Tail::Estimate(95.0));
        assert_eq!(d.p99, Tail::Estimate(99.0));
        assert_eq!(d.p50, 50.0);
    }

    #[test]
    fn no_samples_have_no_distribution() {
        assert_eq!(Distribution::pooled(&[vec![], vec![f64::NAN]]), None);
    }
}
