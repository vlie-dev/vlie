// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::stats::{Distribution, Tail};
use vlie_test_support as _;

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
