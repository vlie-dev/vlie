// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::UNIX_EPOCH;

use vlie_project_model::BuildSystem;
use vlie_sync_core::raw_files::{raw_output_path, state_path_for};
use vlie_sync_core::run::{RunRecord, RunState, SyncRequest};
use vlie_sync_core::storage::{DiskSyncAttemptStore, SyncAttemptStore};
use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};
use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

fn assert_storage_contract(store: &dyn SyncAttemptStore, root: &Path) {
    assert!(store.load_model(root).unwrap().is_none());
    assert!(store.read_record(root).is_none());
    let options = SyncOptions::new(root.to_path_buf());
    let cancelled = options.clone().cancellable(Arc::new(AtomicBool::new(true)));
    let lease = store.lock(root, &options).unwrap();
    assert!(matches!(
        store.lock(root, &cancelled),
        Err(SyncError::Cancelled)
    ));
    let request = SyncRequest::of(BuildSystem::Maven, &options);
    let started = RunRecord::starting(request, Default::default());
    store.write_record(root, &started).unwrap();
    assert_eq!(store.read_record(root), Some(started.clone()));
    let mut model: ProjectConfig =
        serde_json::from_str(r#"{"version":4,"modules":[],"working_set":["app"]}"#).unwrap();
    assert_eq!(
        store
            .publish_model(root, model.clone())
            .unwrap()
            .working_set,
        ["app"]
    );
    model.working_set.clear();
    assert_eq!(
        store
            .publish_model(root, model.clone())
            .unwrap()
            .working_set,
        ["app"]
    );
    model.version += 1;
    assert_eq!(
        store.publish_model(root, model.clone()).unwrap().version,
        model.version
    );
    assert_eq!(
        store.load_model(root).unwrap().unwrap().version,
        model.version
    );
    model.version = 0;
    assert!(matches!(
        store.publish_model(root, model),
        Err(SyncError::InvalidModel(_))
    ));
    assert_eq!(
        store.load_model(root).unwrap().unwrap().working_set,
        ["app"]
    );
    let published = started.in_state(RunState::Published);
    store.write_record(root, &published).unwrap();
    assert_eq!(store.read_record(root), Some(published));
    assert_eq!(store.discard_model(root).unwrap(), ["app"]);
    assert!(store.discard_model(root).unwrap().is_empty());
    store.remove_record(root);
    assert!(store.read_record(root).is_none());
    drop(lease);
    assert!(store.lock(root, &options).is_ok());
}

/// The same port contract guards the memory and operating-system adapters:
/// run records, validated model publication, working sets and lease release.
#[test]
fn disk_and_memory_attempt_stores_implement_the_same_publication_contract() {
    let memory = MemorySyncAttemptStore::new(UNIX_EPOCH);
    assert_storage_contract(&memory, Path::new("/virtual/build"));
    let dir = tempfile::tempdir().unwrap();
    assert_storage_contract(&DiskSyncAttemptStore, dir.path());
}

fn assert_raw_cleanup(store: &dyn SyncAttemptStore, path: &Path) {
    assert!(store.raw_model_present(path));
    let sidecar = state_path_for(path);
    assert!(store.raw_model_present(&sidecar));
    store.clear_raw_model(path).unwrap();
    assert!(!store.raw_model_present(path));
    assert!(!store.raw_model_present(&sidecar));
    store.clear_raw_model(path).unwrap();
    store.remove_raw_model(path);
}

#[test]
fn disk_and_memory_attempt_stores_remove_the_raw_model_and_sidecar() {
    let memory = MemorySyncAttemptStore::new(UNIX_EPOCH);
    let virtual_raw = raw_output_path(Path::new("/virtual/build"));
    memory.raw_file(&virtual_raw);
    memory.raw_file(state_path_for(&virtual_raw));
    assert_raw_cleanup(&memory, &virtual_raw);

    let dir = tempfile::tempdir().unwrap();
    let disk_raw = raw_output_path(dir.path());
    std::fs::create_dir_all(disk_raw.parent().unwrap()).unwrap();
    std::fs::write(&disk_raw, "raw").unwrap();
    std::fs::write(state_path_for(&disk_raw), "state").unwrap();
    assert_raw_cleanup(&DiskSyncAttemptStore, &disk_raw);
}
