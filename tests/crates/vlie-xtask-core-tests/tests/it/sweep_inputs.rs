// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::{Duration, SystemTime};

use vlie_xtask_core::sweep::{BuildUnit, stale};

fn age(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn sweep_keeps_equal_newest_variants_and_the_cutoff_boundary() {
    let units = [
        BuildUnit::variant("old".into(), "a/lib".into(), age(1)),
        BuildUnit::variant("new-1".into(), "a/lib".into(), age(2)),
        BuildUnit::variant("new-2".into(), "a/lib".into(), age(2)),
        BuildUnit::variant("test-old".into(), "a/test".into(), age(1)),
        BuildUnit::incremental("cache-old".into(), age(1)),
        BuildUnit::incremental("cache-at-cutoff".into(), age(3)),
    ];
    let removed: Vec<_> = stale(&units, age(3))
        .iter()
        .map(|unit| unit.path())
        .collect();
    assert_eq!(removed, [Path::new("old"), Path::new("cache-old")]);
}

#[test]
fn sweep_keeps_every_recent_variant_even_if_a_newer_one_exists() {
    let units = [
        BuildUnit::variant("one".into(), "a/lib".into(), age(2)),
        BuildUnit::variant("two".into(), "a/lib".into(), age(3)),
        BuildUnit::incremental("cache".into(), age(1)),
    ];
    assert!(stale(&units, age(1)).is_empty());
    assert!(stale(&[], age(u64::from(u32::MAX))).is_empty());
}
