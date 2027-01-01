// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use vlie_bench_harness::sampler::{
    Sample, cpu_between, peak, resident_after, resident_at, settled_after, stable_after,
};

const INTERVAL: Duration = Duration::from_millis(100);

fn series(start: Instant, values: &[(u64, u64)]) -> Vec<Sample> {
    values
        .iter()
        .enumerate()
        .map(|(i, &(resident, cpu_ms))| Sample {
            at: start + INTERVAL * i as u32,
            resident,
            cpu_ms,
        })
        .collect()
}

#[test]
fn cpu_between_two_instants_is_the_difference_of_their_samples() {
    let start = Instant::now();
    let samples = series(start, &[(1, 100), (1, 250), (1, 900)]);
    let used = cpu_between(&samples, start, start + INTERVAL * 2).unwrap();
    assert!((used - 0.8).abs() < 1e-9);
}

#[test]
fn memory_settles_at_the_first_value_stable_for_five_seconds() {
    let start = Instant::now();
    let mut values: Vec<(u64, u64)> = vec![(500, 0); 10];
    values.extend(std::iter::repeat_n((200, 0), 60));
    let samples = series(start, &values);
    assert_eq!(settled_after(&samples, start), Some(200));
    assert_eq!(peak(&samples), Some(500));
    assert_eq!(resident_at(&samples, start + INTERVAL * 3), Some(500));
}

/// A reading takes time of its own, so no sample is exactly five seconds
/// after another, and memory that doesn't change has settled all the
/// same.
#[test]
fn memory_settles_whatever_the_time_between_two_samples() {
    let start = Instant::now();
    let every = Duration::from_millis(103);
    let samples = |count: u32| -> Vec<Sample> {
        let at = |i| start + every * i;
        let sample = |i| Sample {
            at: at(i),
            resident: 200,
            cpu_ms: 0,
        };
        (0..count).map(sample).collect()
    };
    // The 49th sample after the first is the first one past 5 s.
    assert_eq!(stable_after(&samples(49), start), None);
    assert_eq!(stable_after(&samples(50), start), Some(200));
}

#[test]
fn resident_memory_after_an_instant_is_the_first_sample_from_it() {
    let start = Instant::now();
    let samples = series(start, &[(10, 0), (700, 0), (900, 0)]);
    assert_eq!(resident_after(&samples, start), Some(10));
    assert_eq!(resident_after(&samples, start + INTERVAL / 2), Some(700));
    assert_eq!(resident_after(&samples, start + INTERVAL * 3), None);
}

#[test]
fn memory_that_never_settles_reports_its_last_value() {
    let start = Instant::now();
    let values: Vec<(u64, u64)> = (0..70).map(|i| (100 + i * 10, 0)).collect();
    assert_eq!(settled_after(&series(start, &values), start), Some(790));
}
