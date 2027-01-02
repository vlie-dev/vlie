// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write as _};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use jiff::Timestamp;
use serde_json::json;
use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_xtask::ci::caches::Cache;
use vlie_xtask::ci::compiler_cache::{
    CacheIo, Family, collect_delta_with, deltas, family_capacity, inventory_with,
    merge_archive_with, peer_deltas, replacement_keys, restore_key, trim_with, trusted_group,
};
use vlie_xtask_core::filesystem::effects::FileSystem;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn key(hex: char) -> String {
    hex.to_string().repeat(64)
}

fn entry(key: &str) -> String {
    format!("{}/{}/{key}", &key[..1], &key[1..2])
}

#[derive(Default)]
struct MemoryCache(MemoryFileSystem);

impl CacheIo for MemoryCache {
    fn files(&mut self) -> &mut dyn FileSystem {
        &mut self.0
    }

    fn copy_new(&mut self, source: &Path, destination: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.0.entry_kind(destination).is_err(),
            "entry already exists"
        );
        Ok(self.0.copy_file(source, destination)?)
    }

    fn stage(&mut self, destination: &Path, input: &mut dyn Read) -> anyhow::Result<u64> {
        let mut bytes = Vec::new();
        let size = input.read_to_end(&mut bytes)?;
        self.0.write(destination, &bytes)?;
        Ok(u64::try_from(size)?)
    }

    fn publish(&mut self, staged: &Path, destination: &Path) -> anyhow::Result<()> {
        self.copy_new(staged, destination)
    }
}

impl MemoryCache {
    fn put(&mut self, cache: &Path, key: &str, bytes: &[u8]) {
        self.0.put_file(cache.join(entry(key)), bytes);
    }

    fn inventory(&self, cache: &Path) -> BTreeMap<String, u64> {
        inventory_with(&self.0, cache).unwrap()
    }

    fn merge(
        &mut self,
        archive: Vec<u8>,
        limit: u64,
        delta_limit: u64,
        observed: &mut BTreeMap<String, u64>,
    ) -> anyhow::Result<()> {
        let scratch = Path::new("stage");
        self.0.put_directory(scratch);
        let result = merge_archive_with(
            self,
            Path::new("cache"),
            scratch,
            Cursor::new(archive),
            limit,
            delta_limit,
            observed,
        );
        self.0.remove_tree(scratch).unwrap();
        result
    }
}

fn archive(objects: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, bytes) in objects {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn a_compiling_job_publishes_only_keys_added_after_peer_restoration() {
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    let out = Path::new("delta");
    let (main, peer, new) = (key('1'), key('2'), key('3'));
    fs.put(cache, &main, b"main");
    fs.put(cache, &peer, b"peer");
    fs.0.put_file(cache.join("CACHEDIR.TAG"), "not an object");
    let before = fs.inventory(cache);
    fs.put(cache, &new, b"new data");
    let added = collect_delta_with(&mut fs, cache, &before, out, 100).unwrap();
    assert_eq!(added, BTreeMap::from([(new.clone(), 8)]));
    assert_eq!(fs.inventory(out), added);
    assert_eq!(
        fs.0.read_bytes(&out.join(entry(&new))).unwrap(),
        b"new data"
    );
    assert!(fs.0.entry_kind(&out.join(entry(&peer))).is_err());
    assert!(fs.0.entry_kind(&out.join("CACHEDIR.TAG")).is_err());
    assert_eq!(fs.inventory(cache).len(), 3);
}

#[test]
fn cache_adapters_agree_on_new_entry_copy_staging_and_publication() {
    use vlie_xtask_core::filesystem::OsFiles;
    fn contract(io: &mut impl CacheIo, root: &Path) {
        io.files().create_dir_all(root).unwrap();
        let source = root.join("source");
        let staged = root.join("staged");
        let target = root.join("target");
        io.files().write(&source, b"immutable").unwrap();
        io.copy_new(&source, &target).unwrap();
        assert!(io.copy_new(&source, &target).is_err());
        assert_eq!(io.files().read_bytes(&target).unwrap(), b"immutable");
        assert_eq!(io.stage(&staged, &mut Cursor::new(b"archive")).unwrap(), 7);
        assert!(io.publish(&staged, &target).is_err());
        io.files().remove_file(&target).unwrap();
        io.publish(&staged, &target).unwrap();
        assert_eq!(io.files().read_bytes(&target).unwrap(), b"archive");
    }
    let temp = tempfile::tempdir().unwrap();
    contract(&mut OsFiles, temp.path());
    contract(&mut MemoryCache::default(), Path::new("memory"));
}

#[test]
fn consolidation_counts_the_distinct_union_before_retaining_a_bounded_cache() {
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    let (old, duplicate, fresh, later) = (key('1'), key('2'), key('3'), key('4'));
    fs.put(cache, &old, b"old!");
    fs.put(cache, &duplicate, b"same");
    let mut observed = fs.inventory(cache);
    let zip = archive(&[(&entry(&duplicate), b"same"), (&entry(&fresh), b"new!")]);
    fs.merge(zip, 8, 100, &mut observed).unwrap();
    assert_eq!(observed.values().sum::<u64>(), 12);
    assert_eq!(
        fs.inventory(cache),
        BTreeMap::from([(duplicate.clone(), 4), (fresh.clone(), 4)])
    );
    let zip = archive(&[(&entry(&duplicate), b"same"), (&entry(&later), b"last")]);
    fs.merge(zip, 8, 100, &mut observed).unwrap();
    assert_eq!(observed.values().sum::<u64>(), 16);
    assert_eq!(
        fs.inventory(cache),
        BTreeMap::from([(duplicate, 4), (later, 4)])
    );
    assert!(fs.0.entry_kind(&cache.join(entry(&old))).is_err());
    assert!(fs.0.entry_kind(&cache.join(entry(&fresh))).is_err());
}

#[test]
fn malformed_or_oversized_delta_is_refused_before_eviction() {
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    let (saved, proposed) = (key('1'), key('2'));
    fs.put(cache, &saved, b"saved");
    let before = fs.inventory(cache);
    let mut observed = before.clone();
    let zip = archive(&[(&entry(&proposed), b"new"), ("other/file", b"bad")]);
    assert!(fs.merge(zip, 5, 100, &mut observed).is_err());
    assert_eq!(fs.inventory(cache), before);
    assert_eq!(observed, before);
    let zip = archive(&[(&entry(&proposed), b"too large")]);
    assert!(fs.merge(zip, 5, 4, &mut observed).is_err());
    assert_eq!(fs.inventory(cache), before);
    assert_eq!(observed, before);
}

#[test]
fn a_corrupt_delta_body_leaves_retained_objects_and_observations_intact() {
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    fs.put(cache, &key('1'), b"saved");
    let before = fs.inventory(cache);
    let mut observed = before.clone();
    for limit in [0, 100] {
        let body = b"corrupt this body";
        let mut zip = archive(&[(&entry(&key('2')), body)]);
        let at = zip
            .windows(body.len())
            .position(|window| window == body)
            .unwrap();
        zip[at] ^= 0xff;
        assert!(fs.merge(zip, limit, 100, &mut observed).is_err());
        assert_eq!(fs.inventory(cache), before);
        assert_eq!(observed, before);
    }
}

#[test]
fn an_archive_publication_failure_restores_the_original_object_set() {
    use std::io::ErrorKind;
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    let (old, first, second) = (key('1'), key('2'), key('3'));
    fs.put(cache, &old, b"old");
    let before = fs.inventory(cache);
    let mut observed = before.clone();
    fs.0.set_failure(
        FileOperation::Copy,
        cache.join(entry(&second)),
        ErrorKind::PermissionDenied,
    );
    let zip = archive(&[(&entry(&first), b"one"), (&entry(&second), b"two")]);
    assert!(fs.merge(zip, 6, 100, &mut observed).is_err());
    assert_eq!(fs.inventory(cache), before);
    assert_eq!(observed, before);
}

#[test]
fn inventory_and_trim_respect_regular_keys_age_and_size() {
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    let (old, new, oversized) = (key('1'), key('2'), key('3'));
    fs.put(cache, &old, b"old");
    fs.put(cache, &new, b"new");
    fs.put(cache, &oversized, b"large");
    fs.0.set_modified(
        &cache.join(entry(&new)),
        UNIX_EPOCH + Duration::from_secs(2),
    )
    .unwrap();
    fs.0.set_modified(
        &cache.join(entry(&oversized)),
        UNIX_EPOCH + Duration::from_secs(3),
    )
    .unwrap();
    fs.0.put_file(cache.join(entry(&key('4'))), []);
    fs.0.put_file(cache.join("1/1/not-a-key"), b"unrelated");
    fs.0.put_file(Path::new("outside").join(entry(&key('5'))), b"outside");
    fs.0.put_symlink("cache/5", "../outside/5");
    assert_eq!(fs.inventory(cache).len(), 3);
    assert_eq!(trim_with(&mut fs.0, cache, 3).unwrap(), 2);
    assert_eq!(fs.inventory(cache), BTreeMap::from([(new, 3)]));
    assert_eq!(
        fs.0.read_bytes(&cache.join("1/1/not-a-key")).unwrap(),
        b"unrelated"
    );
    assert_eq!(
        fs.0.read_bytes(&Path::new("outside").join(entry(&key('5'))))
            .unwrap(),
        b"outside"
    );
    fs.0.put_symlink("alias", "cache");
    assert!(inventory_with(&fs.0, Path::new("alias")).is_err());
    assert!(fs.inventory(Path::new("absent")).is_empty());
}

#[test]
fn delta_respects_size_budget_and_refuses_a_nonempty_or_linked_output() {
    let mut fs = MemoryCache::default();
    let cache = Path::new("cache");
    let (large, small) = (key('1'), key('2'));
    fs.put(cache, &large, b"large");
    fs.put(cache, &small, b"yes");
    let out = Path::new("delta");
    fs.0.put_directory(out);
    let saved = collect_delta_with(&mut fs, cache, &BTreeMap::new(), out, 3).unwrap();
    assert_eq!(saved, BTreeMap::from([(small, 3)]));
    assert!(collect_delta_with(&mut fs, cache, &BTreeMap::new(), out, 100).is_err());
    fs.0.put_symlink("linked", "delta");
    assert!(
        collect_delta_with(&mut fs, cache, &BTreeMap::new(), Path::new("linked"), 100).is_err()
    );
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

#[test]
fn compiler_cache_source_requires_the_completed_main_ci_push() {
    use vlie_xtask::ci::compiler_cache::trusted_source;

    let source = json!({
        "event":"push",
        "head_branch":"main",
        "head_repository":{"id":42},
        "head_sha":"commit",
        "path":".github/workflows/ci.yml",
        "status":"completed",
        "conclusion":"success",
    });
    assert!(trusted_source(&source, 42, "commit"));
    for (field, invalid) in [
        ("event", json!("merge_group")),
        ("head_branch", json!("other")),
        ("head_repository", json!({"id":7})),
        ("head_sha", json!("different")),
        ("path", json!(".github/workflows/nightly.yml")),
        ("status", json!("in_progress")),
        ("conclusion", json!("cancelled")),
        ("conclusion", serde_json::Value::Null),
    ] {
        let mut wrong = source.clone();
        wrong[field] = invalid;
        assert!(!trusted_source(&wrong, 42, "commit"), "{field}");
    }
    let mut failed = source;
    failed["conclusion"] = json!("failure");
    assert!(
        trusted_source(&failed, 42, "commit"),
        "completed failed builds can supply cache objects"
    );
}

#[test]
fn replacement_budget_arithmetic_cannot_wrap_or_saturate_into_a_false_fit() {
    let caches = [cache(1, "debug-sccache-v1-rust-old", "refs/heads/main", 10)];
    assert_eq!(
        replacement_keys(&caches, u64::MAX, Family::Debug, u64::MAX, 1),
        Some(vec![1])
    );
    assert_eq!(
        replacement_keys(&caches, u64::MAX, Family::Debug, u64::MAX, 11),
        None
    );
    assert_eq!(replacement_keys(&[], 11, Family::Debug, 10, 0), None);
}

#[test]
fn compiler_cache_lookup_uses_the_main_listing_and_propagates_api_errors() {
    use vlie_test_mocks::xtask_github::ScriptedGitHub;
    use vlie_xtask::ci::compiler_cache::lookup_key;
    use vlie_xtask_core::github::{GitHub, Response};

    let listing = json!([{"actions_caches":[
        {"id":1,"key":"debug-sccache-v1-rust-first","ref":"refs/heads/main","created_at":"2027-01-01T10:00:00Z","size_in_bytes":3},
        {"id":2,"key":"debug-sccache-v1-rust-second","ref":"refs/heads/main","created_at":"2027-01-01T11:00:00Z","size_in_bytes":10},
        {"id":3,"key":"debug-sccache-v1-rust-third","ref":"refs/pull/1/merge","created_at":"2027-01-01T12:00:00Z","size_in_bytes":2}
    ]}]);
    let response = || {
        Ok(Response {
            success: true,
            stdout: listing.to_string().into_bytes(),
            stderr: Vec::new(),
        })
    };
    let transport = ScriptedGitHub::new([
        response(),
        response(),
        Err(anyhow::anyhow!("could not list caches")),
    ]);
    let github = GitHub::with_transport("owner/repo", &transport);
    assert_eq!(
        lookup_key(&github, Family::Debug, "rust", 3)
            .unwrap()
            .as_deref(),
        Some("debug-sccache-v1-rust-first")
    );
    assert_eq!(
        lookup_key(&github, Family::Coverage, "rust", 50).unwrap(),
        None
    );
    assert_eq!(
        lookup_key(&github, Family::Debug, "rust", 3)
            .unwrap_err()
            .to_string(),
        "could not list caches"
    );
    assert!(transport.calls().iter().all(|request| {
        request
            .path
            .ends_with("/actions/caches?ref=refs%2Fheads%2Fmain&per_page=100")
    }));
}

#[test]
fn compiler_peer_deltas_handle_equal_dates_missing_fields_and_a_zero_budget() {
    use vlie_xtask::ci::compiler_cache::{Artifact, peer_deltas};
    let artifact = |id, size| Artifact {
        id,
        name: format!("artifact-{id}"),
        created: "2027-01-01T00:00:00Z".to_owned(),
        bytes: size,
    };
    assert!(peer_deltas(vec![artifact(1, 1)], 0).is_empty());
    assert_eq!(
        peer_deltas(
            vec![
                artifact(1, 1),
                artifact(2, 1),
                artifact(3, 3),
                artifact(4, 1)
            ],
            3
        )
        .iter()
        .map(|value| value.id)
        .collect::<Vec<_>>(),
        [4, 2, 1]
    );
    let now: Timestamp = "2027-01-01T00:00:00Z".parse().unwrap();
    let prefix = Family::Debug.artifact_prefix("tree");
    let values = [
        json!({"name":prefix,"expired":false,"id":1,"created_at":"2027-01-01T00:00:01Z","size_in_bytes":1}),
        json!({"name":prefix,"expired":false,"id":2,"created_at":"2027-01-01T00:00:00Z"}),
        json!({"name":prefix,"expired":false,"created_at":"2027-01-01T00:00:00Z","size_in_bytes":1}),
    ];
    assert!(deltas(&values, &prefix, now).is_empty());
}
