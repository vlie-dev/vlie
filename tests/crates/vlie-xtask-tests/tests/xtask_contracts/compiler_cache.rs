// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::Path;

use jiff::Timestamp;
use serde_json::json;
use vlie_xtask::ci::caches::Cache;
use vlie_xtask::ci::compiler_cache::{
    Family, collect_delta, deltas, family_capacity, inventory, merge_archive, peer_deltas,
    replacement_keys, restore_key, trusted_group,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn key(hex: char) -> String {
    hex.to_string().repeat(64)
}

fn entry(key: &str) -> String {
    format!("{}/{}/{key}", &key[..1], &key[1..2])
}

fn put(cache: &Path, key: &str, bytes: &[u8]) {
    let path = cache.join(entry(key));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn archive(path: &Path, objects: &[(&str, &[u8])]) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for &(name, bytes) in objects {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn a_compiling_job_publishes_only_keys_added_after_peer_restoration() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let out = dir.path().join("delta");
    let (main, peer, new) = (key('1'), key('2'), key('3'));
    put(&cache, &main, b"main");
    put(&cache, &peer, b"peer");
    fs::write(cache.join("CACHEDIR.TAG"), "not an object").unwrap();
    let before = inventory(&cache).unwrap();
    put(&cache, &new, b"new data");
    let added = collect_delta(&cache, &before, &out, 100).unwrap();
    assert_eq!(added, BTreeMap::from([(new.clone(), 8)]));
    assert_eq!(inventory(&out).unwrap(), added);
    assert_eq!(fs::read(out.join(entry(&new))).unwrap(), b"new data");
    assert!(!out.join(entry(&peer)).exists());
    assert!(!out.join("CACHEDIR.TAG").exists());
    assert_eq!(inventory(&cache).unwrap().len(), 3);
}

#[test]
fn consolidation_counts_the_distinct_union_before_retaining_a_bounded_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let zip = dir.path().join("delta.zip");
    let (old, duplicate, fresh, later) = (key('1'), key('2'), key('3'), key('4'));
    put(&cache, &old, b"old!");
    put(&cache, &duplicate, b"same");
    let mut observed = inventory(&cache).unwrap();
    archive(
        &zip,
        &[(&entry(&duplicate), b"same"), (&entry(&fresh), b"new!")],
    );
    merge_archive(&cache, &zip, 8, 100, &mut observed).unwrap();
    assert_eq!(observed.values().sum::<u64>(), 12);
    assert_eq!(
        inventory(&cache).unwrap(),
        BTreeMap::from([(duplicate.clone(), 4), (fresh.clone(), 4)])
    );
    archive(
        &zip,
        &[(&entry(&duplicate), b"same"), (&entry(&later), b"last")],
    );
    merge_archive(&cache, &zip, 8, 100, &mut observed).unwrap();
    assert_eq!(observed.values().sum::<u64>(), 16);
    assert_eq!(
        inventory(&cache).unwrap(),
        BTreeMap::from([(duplicate, 4), (later, 4)])
    );
    assert!(!cache.join(entry(&old)).exists());
    assert!(!cache.join(entry(&fresh)).exists());
}

#[test]
fn malformed_or_oversized_delta_is_refused_before_eviction() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let zip = dir.path().join("delta.zip");
    let (saved, proposed) = (key('1'), key('2'));
    put(&cache, &saved, b"saved");
    let before = inventory(&cache).unwrap();
    let mut observed = before.clone();
    archive(&zip, &[(&entry(&proposed), b"new"), ("other/file", b"bad")]);
    assert!(merge_archive(&cache, &zip, 5, 100, &mut observed).is_err());
    assert_eq!(inventory(&cache).unwrap(), before);
    assert_eq!(observed, before);
    archive(&zip, &[(&entry(&proposed), b"too large")]);
    assert!(merge_archive(&cache, &zip, 5, 4, &mut observed).is_err());
    assert_eq!(inventory(&cache).unwrap(), before);
    assert_eq!(observed, before);
}

#[test]
fn peer_import_is_a_single_bounded_selection_of_finished_matching_artifacts() {
    let prefix = Family::Coverage.artifact_prefix("tree");
    let artifact = |id, bytes, timestamp, expired, name: String| {
        json!({
            "id": id, "size_in_bytes": bytes, "created_at": timestamp,
            "expired": expired, "name": name,
        })
    };
    let matching = |id| format!("{prefix}{id}");
    let values = [
        artifact(1, 1, "2027-01-01T10:00:00Z", false, matching(1)),
        artifact(2, 1, "2027-01-01T11:00:00Z", false, matching(2)),
        artifact(3, 1, "2027-01-01T12:00:00Z", false, matching(3)),
        artifact(4, 100, "2027-01-01T13:00:00Z", false, matching(4)),
        artifact(5, 1, "2027-01-01T14:00:00Z", true, matching(5)),
        artifact(6, 1, "2026-12-30T12:00:00Z", false, matching(6)),
        artifact(7, 1, "2027-01-01T15:00:00Z", false, "other".into()),
        artifact(8, 1, "2027-01-01T16:00:00Z", false, matching(8)),
    ];
    let time: Timestamp = "2027-01-01T17:00:00Z".parse().unwrap();
    let found = peer_deltas(deltas(&values, &prefix, time), 3);
    assert_eq!(
        found.iter().map(|artifact| artifact.id).collect::<Vec<_>>(),
        [8, 3, 2]
    );
}

#[test]
fn adoption_trusts_only_the_exact_merge_queue_commit_from_the_repository() {
    let group =
        json!({"event": "merge_group", "head_repository": {"id": 42}, "head_sha": "landed"});
    assert!(trusted_group(&group, 42, "landed"));
    assert!(!trusted_group(&group, 42, "different"));
    assert!(!trusted_group(&group, 43, "landed"));
    for event in ["pull_request", "push", "workflow_dispatch", "schedule"] {
        let run = json!({"event": event, "head_repository": {"id": 42}, "head_sha": "landed"});
        assert!(!trusted_group(&run, 42, "landed"));
    }
}

fn cache(id: u64, key: &str, reference: &str, bytes: u64) -> Cache {
    Cache {
        id,
        key: key.to_owned(),
        reference: reference.to_owned(),
        created_at: format!("2027-01-01T{id:02}:00:00Z"),
        size_in_bytes: bytes,
    }
}

#[test]
fn restore_uses_a_compatible_main_cache_that_fits_and_accepts_legacy_coverage() {
    let main = "refs/heads/main";
    let caches = [
        cache(1, "coverage-sccache-v1-unit-rust-old", main, 2),
        cache(2, "coverage-sccache-v2-shared-rust-new", main, 10),
        cache(
            3,
            "coverage-sccache-v2-shared-rust-pr",
            "refs/pull/1/merge",
            1,
        ),
        cache(4, "coverage-sccache-v2-shared-other-rust", main, 1),
        cache(5, "debug-sccache-v1-rust-debug", main, 3),
    ];
    assert_eq!(
        restore_key(&caches, Family::Coverage, "rust", 10),
        Some(caches[1].key.as_str())
    );
    assert_eq!(
        restore_key(&caches, Family::Coverage, "rust", 2),
        Some(caches[0].key.as_str())
    );
    assert_eq!(restore_key(&caches, Family::Coverage, "rust", 1), None);
    assert_eq!(
        restore_key(&caches, Family::Debug, "rust", 10),
        Some(caches[4].key.as_str())
    );
}

#[test]
fn compiler_capacity_uses_the_actual_remaining_repository_quota() {
    assert_eq!(
        family_capacity(45_000_000_000, 9_900_000_000, 4_270_000_000, None),
        19_685_000_000
    );
    assert_eq!(family_capacity(45, 10, 4, Some(8)), 8);
    assert_eq!(family_capacity(5, 20, 1, None), 0);
}

#[test]
fn replacing_a_compiler_cache_never_evicts_an_unrelated_family_or_ref() {
    let main = "refs/heads/main";
    let caches = [
        cache(1, "coverage-sccache-v1-unit-rust-old", main, 2),
        cache(2, "coverage-sccache-v2-shared-rust-new", main, 4),
        cache(
            3,
            "coverage-sccache-v2-shared-rust-pr",
            "refs/pull/1/merge",
            9,
        ),
        cache(4, "debug-sccache-v1-rust-debug", main, 9),
        cache(5, "test-env-v1-other", main, 9),
    ];
    let used = 33;
    assert_eq!(
        replacement_keys(&caches, used, Family::Coverage, 40, 4),
        Some(vec![])
    );
    assert_eq!(
        replacement_keys(&caches, used, Family::Coverage, 35, 4),
        Some(vec![1])
    );
    assert_eq!(
        replacement_keys(&caches, used, Family::Coverage, 33, 5),
        Some(vec![1, 2])
    );
    assert_eq!(
        replacement_keys(&caches, used, Family::Coverage, 33, 7),
        None
    );
}
