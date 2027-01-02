// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use vlie_project_model::{BuildSystem, ExtractionScope, TrustPolicy};
use vlie_sync_core::run::{RunState, load_run, try_acquire_sync_lock};
use vlie_sync_core::{
    CaptureMode, Extracted, ModelSyncOutcome, ProjectConfig, SyncCheckMode, SyncError, SyncOptions,
    ensure_model_current_with, load_project_config, sync_locked, try_reuse_template,
};
use vlie_sync_inputs::Freshness;
use vlie_test_mocks::sync_backend::MockSyncBackend;

fn options(root: &Path) -> SyncOptions {
    SyncOptions::new(root.to_path_buf())
        .with_environment([("PATH", "")].into_iter().collect())
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .with_cache_root(root.join("cache"))
        .with_trust_config_dir(root.join("unused-trust"))
        .capture_mode(CaptureMode::Disabled)
}

fn extracted(system: &str) -> Extracted {
    let config: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4,
        "build_system": system,
        "modules": [],
    }))
    .unwrap();
    Extracted {
        config,
        raw_output: None,
    }
}

/// First-sync modes and the trust gate decide whether the extraction port
/// is called. A refused sync creates neither a lock nor a run record.
#[test]
fn driver_skips_extraction_for_disabled_or_untrusted_first_sync() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    fs::write(root.join("pom.xml"), "<project/>").unwrap();
    let options = options(root).with_trust_policy(TrustPolicy::ClientUntrusted);
    let backend = MockSyncBackend::new(|_, _| panic!("the build is not authorized"));
    assert_eq!(
        ensure_model_current_with(root, &options, SyncCheckMode::NoSync, &backend).unwrap(),
        ModelSyncOutcome::Skipped(Freshness::Unknown)
    );
    assert_eq!(
        ensure_model_current_with(root, &options, SyncCheckMode::AutoSync, &backend).unwrap(),
        ModelSyncOutcome::NotSynced
    );
    assert_eq!(
        ensure_model_current_with(
            root,
            &options,
            SyncCheckMode::AutoSyncIncludingFirst,
            &backend
        )
        .unwrap(),
        ModelSyncOutcome::UntrustedUnsynced {
            build_tool: "Maven"
        }
    );
    assert!(matches!(
        sync_locked(root, &options, None, &backend),
        Err(SyncError::Untrusted {
            build_tool: "Maven"
        })
    ));
    assert!(backend.recorded_requests().is_empty());
    assert!(!root.join(".vlie/sync.lock").exists());
    assert!(load_run(root).is_none());
}

/// A model extracted against changed inputs never publishes. A second
/// attempt receives a new snapshot, and that snapshot becomes the model's
/// recorded input digests.
#[test]
fn driver_retries_a_changed_snapshot_and_publishes_only_the_second_attempt() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let descriptor = root.join("pom.xml");
    fs::write(&descriptor, "<project/>").unwrap();
    let count = AtomicUsize::new(0);
    let backend = MockSyncBackend::new(|request, _| {
        assert_eq!(request.tool, BuildSystem::Maven);
        assert_eq!(request.scope, ExtractionScope::Root);
        assert!(request.input_hashes.contains_key("pom.xml"));
        assert!(load_project_config(root).unwrap().is_none());
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            fs::write(&descriptor, "<project><!-- changed --></project>").unwrap();
        }
        Ok(extracted("maven"))
    });
    let model = sync_locked(root, &options(root), None, &backend).unwrap();
    let requests = backend.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].input_hashes, requests[1].input_hashes);
    assert_eq!(model.build_files.as_ref(), Some(&requests[1].input_hashes));
    assert_eq!(load_run(root).unwrap().state, RunState::Published);
    assert_eq!(
        load_project_config(root).unwrap().unwrap().build_files,
        model.build_files
    );
}

/// The two-attempt bound is imposed by the sync driver even when its
/// backend produces a valid model every time.
#[test]
fn driver_discards_both_attempts_when_inputs_keep_changing() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let descriptor = root.join("pom.xml");
    fs::write(&descriptor, "<project/>").unwrap();
    let count = AtomicUsize::new(0);
    let backend = MockSyncBackend::new(|_, _| {
        let stamp = count.fetch_add(1, Ordering::SeqCst);
        fs::write(&descriptor, format!("<project><!-- {stamp} --></project>")).unwrap();
        Ok(extracted("maven"))
    });
    assert!(matches!(
        sync_locked(root, &options(root), None, &backend),
        Err(SyncError::BuildFilesChanged)
    ));
    assert_eq!(backend.recorded_requests().len(), 2);
    assert!(load_project_config(root).unwrap().is_none());
    assert_eq!(load_run(root).unwrap().state, RunState::Running);
}

/// A build failure is cached for the same inputs, whereas cancellation or
/// installation of a missing tool does not prevent the next attempt.
#[test]
fn driver_caches_build_failures_and_retries_after_an_input_changes() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let descriptor = root.join("pom.xml");
    fs::write(&descriptor, "<project/>").unwrap();
    let backend = MockSyncBackend::new(|_, _| Err(SyncError::MavenFailed("broken pom".into())));
    let options = options(root);
    let check = || {
        ensure_model_current_with(
            root,
            &options,
            SyncCheckMode::AutoSyncIncludingFirst,
            &backend,
        )
        .unwrap()
    };
    assert!(
        matches!(check(), ModelSyncOutcome::SyncFailed { error, stale } if error.contains("broken pom") && stale.is_empty())
    );
    assert!(
        matches!(check(), ModelSyncOutcome::FailedSyncCached { error, stale } if error.contains("broken pom") && stale.is_empty())
    );
    assert_eq!(backend.recorded_requests().len(), 1);
    fs::write(&descriptor, "<project><!-- changed --></project>").unwrap();
    assert!(matches!(check(), ModelSyncOutcome::SyncFailed { .. }));
    assert_eq!(backend.recorded_requests().len(), 2);
}

/// Cancellation in a nested build aborts the whole operation, instead of
/// publishing a best-effort outer model that hides the cancellation.
#[test]
fn driver_nested_cancellation_aborts_publication_and_releases_both_locks() {
    let temporary = tempfile::tempdir().unwrap();
    let root = vlie_project_model::resolved_path(temporary.path());
    let nested = root.join("tools");
    fs::create_dir(&nested).unwrap();
    fs::write(root.join("build.gradle"), "").unwrap();
    fs::write(nested.join("pom.xml"), "<project/>").unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let options = options(&root).cancellable(Arc::clone(&cancelled));
    let backend = MockSyncBackend::new(|request, _| match request.scope {
        ExtractionScope::Root => Ok(extracted("gradle")),
        ExtractionScope::Nested => {
            cancelled.store(true, Ordering::SeqCst);
            Err(SyncError::Cancelled)
        }
        ExtractionScope::Published => panic!("a published model isn't extracted"),
    });
    assert!(matches!(
        sync_locked(&root, &options, None, &backend),
        Err(SyncError::Cancelled)
    ));
    let requests = backend.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].tool, BuildSystem::Gradle);
    assert_eq!(requests[1].tool, BuildSystem::Maven);
    assert_eq!(requests[1].root, nested);
    for path in [&root, &nested] {
        assert!(load_project_config(path).unwrap().is_none());
        assert_eq!(load_run(path).unwrap().state, RunState::Running);
        assert!(try_acquire_sync_lock(path).unwrap().is_some());
    }
}

/// A template cannot materialize while another sync holds the project's
/// publication lock, even before a model exists.
#[test]
fn driver_template_reuse_does_not_wait_for_a_held_lock() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    fs::write(root.join("pom.xml"), "<project/>").unwrap();
    let held = try_acquire_sync_lock(root).unwrap().unwrap();
    assert!(!try_reuse_template(root, &options(root)).unwrap());
    assert!(load_project_config(root).unwrap().is_none());
    assert!(try_acquire_sync_lock(root).unwrap().is_none());
    drop(held);
    assert!(try_acquire_sync_lock(root).unwrap().is_some());
}

/// The unreadable marker cannot vouch for a file's contents, even when
/// repeated observations agree on all successfully read digests.
#[test]
fn driver_never_publishes_an_unreadable_build_snapshot() {
    use std::time::UNIX_EPOCH;
    use vlie_sync_core::driver::sync_locked_from;
    use vlie_sync_core::storage::SyncAttemptStore;
    use vlie_sync_inputs::BuildInput;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let store = MemorySyncAttemptStore::new(UNIX_EPOCH);
    store.set_observation(
        root.to_path_buf(),
        [("pom.xml".into(), BuildInput::Unreadable)]
            .into_iter()
            .collect(),
        [],
    );
    let backend = MockSyncBackend::new(|_, _| {
        assert!(store.is_locked(root));
        Ok(extracted("maven"))
    });
    let error = sync_locked_from(
        root,
        &options(root),
        Some(BuildSystem::Maven),
        &backend,
        &store,
    )
    .unwrap_err();
    assert!(matches!(error, SyncError::BuildFilesChanged));
    assert!(error.to_string().contains("could not be read"));
    assert_eq!(backend.recorded_requests().len(), 2);
    assert!(store.model_publications().is_empty());
    assert!(store.load_model(root).unwrap().is_none());
    assert_eq!(store.read_record(root).unwrap().state, RunState::Running);
    assert!(!store.is_locked(root));
}

/// A new file that the extracted model names, but its snapshot did not
/// yet hold, must predate the attempt. The retry includes it by digest.
#[test]
fn driver_newly_named_input_at_attempt_boundary_causes_one_retry() {
    use std::time::{Duration, UNIX_EPOCH};
    use vlie_sync_core::driver::sync_locked_from;
    use vlie_sync_core::storage::SyncAttemptStore;
    use vlie_sync_inputs::BuildInput;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let start = UNIX_EPOCH + Duration::from_secs(10);
    let store = MemorySyncAttemptStore::new(start);
    let initial = [("pom.xml".into(), BuildInput::Regular("before".into()))];
    store.set_observation(
        root.to_path_buf(),
        initial.into_iter().collect(),
        [root.join("pom.xml")],
    );
    let expanded = [
        ("pom.xml".into(), BuildInput::Regular("before".into())),
        ("named.xml".into(), BuildInput::Regular("named".into())),
    ];
    store.set_model_observation(
        root.to_path_buf(),
        expanded.into_iter().collect(),
        [root.join("pom.xml"), root.join("named.xml")],
    );
    store.set_modified(root.join("named.xml"), Ok(start));
    let backend = MockSyncBackend::new(|_, _| Ok(extracted("maven")));
    let model = sync_locked_from(
        root,
        &options(root),
        Some(BuildSystem::Maven),
        &backend,
        &store,
    )
    .unwrap();
    let requests = backend.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert!(!requests[0].input_hashes.contains_key("named.xml"));
    assert_eq!(
        requests[1]
            .input_hashes
            .get("named.xml")
            .map(String::as_str),
        Some("named")
    );
    assert_eq!(model.build_files, Some(requests[1].input_hashes.clone()));
    assert_eq!(store.modified_paths(), [root.join("named.xml")]);
    assert_eq!(store.model_publications(), [root.to_path_buf()]);
    assert_eq!(store.read_record(root).unwrap().state, RunState::Published);
}

/// When a build failure record could not be established before extraction,
/// the build must not run. A later successful record write allows extraction.
#[test]
fn driver_record_write_failure_prevents_extraction_until_fixed() {
    use std::{io::ErrorKind, time::UNIX_EPOCH};
    use vlie_sync_core::driver::sync_locked_from;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let store = MemorySyncAttemptStore::new(UNIX_EPOCH);
    store.fail_record_write(root.to_path_buf(), ErrorKind::PermissionDenied);
    let backend = MockSyncBackend::new(|_, _| Ok(extracted("bazel")));
    assert!(
        matches!(sync_locked_from(root, &options(root), Some(BuildSystem::Bazel), &backend, &store), Err(SyncError::RunUnrecorded(error)) if error.kind() == ErrorKind::PermissionDenied)
    );
    assert!(backend.recorded_requests().is_empty());
    assert!(!store.is_locked(root));
    assert!(
        sync_locked_from(
            root,
            &options(root),
            Some(BuildSystem::Bazel),
            &backend,
            &store
        )
        .is_ok()
    );
    assert_eq!(backend.recorded_requests().len(), 1);
    assert_eq!(store.model_publications(), [root.to_path_buf()]);
}

/// A failed publication operation is not evidence that the build inputs
/// failed. Keeping a running record permits a later check to retry, while
/// the previously published model remains available.
#[test]
fn driver_publication_io_failure_preserves_old_model_and_is_not_cached() {
    use std::{io::ErrorKind, time::UNIX_EPOCH};
    use vlie_sync_core::driver::sync_locked_from;
    use vlie_sync_core::storage::SyncAttemptStore;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let store = MemorySyncAttemptStore::new(UNIX_EPOCH);
    let mut previous = extracted("bazel").config;
    previous.working_set = vec!["app".into()];
    store.publish_model(root, previous).unwrap();
    store.fail_model_write(root.to_path_buf(), ErrorKind::PermissionDenied);
    let backend = MockSyncBackend::new(|_, _| Ok(extracted("bazel")));
    assert!(
        matches!(sync_locked_from(root, &options(root), Some(BuildSystem::Bazel), &backend, &store), Err(SyncError::IoError(error)) if error.kind() == ErrorKind::PermissionDenied)
    );
    assert_eq!(
        store.load_model(root).unwrap().unwrap().working_set,
        ["app"]
    );
    assert_eq!(store.read_record(root).unwrap().state, RunState::Running);
    assert_eq!(store.model_publications(), [root.to_path_buf()]);
    assert!(!store.is_locked(root));
    let model = sync_locked_from(
        root,
        &options(root),
        Some(BuildSystem::Bazel),
        &backend,
        &store,
    )
    .unwrap();
    assert_eq!(model.working_set, ["app"]);
    assert_eq!(store.read_record(root).unwrap().state, RunState::Published);
}

/// If the publication record itself cannot be updated after a successful
/// write, no completed record can be mistaken for another waiting caller's
/// result. The model remains available, its raw output is removed.
#[test]
fn driver_removes_unwritable_terminal_record_after_publication() {
    use std::{io::ErrorKind, time::UNIX_EPOCH};
    use vlie_sync_core::driver::sync_locked_from;
    use vlie_sync_core::raw_files::{raw_output_path, state_path_for};
    use vlie_sync_core::storage::SyncAttemptStore;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let store = MemorySyncAttemptStore::new(UNIX_EPOCH);
    let raw = raw_output_path(root);
    let sidecar = state_path_for(&raw);
    store.raw_file(&raw);
    store.raw_file(&sidecar);
    let backend = MockSyncBackend::new(|_, _| {
        assert!(!store.raw_model_present(&raw));
        assert!(!store.raw_model_present(&sidecar));
        store.raw_file(&raw);
        store.raw_file(&sidecar);
        store.fail_record_write(root.to_path_buf(), ErrorKind::PermissionDenied);
        Ok(Extracted {
            raw_output: Some(raw.clone()),
            ..extracted("gradle")
        })
    });
    assert!(
        sync_locked_from(
            root,
            &options(root),
            Some(BuildSystem::Gradle),
            &backend,
            &store
        )
        .is_ok()
    );
    assert_eq!(store.model_publications(), [root.to_path_buf()]);
    assert!(store.read_record(root).is_none());
    assert!(!store.raw_model_present(&raw));
    assert!(!store.raw_model_present(&sidecar));
    assert!(!store.is_locked(root));
}
