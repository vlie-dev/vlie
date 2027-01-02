// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;
    use vlie_sync_core::run::{
        RunRecord, RunState, SyncRequest, await_sync_lock, ended_while_waiting_from,
        try_acquire_sync_lock, write_run,
    };
    use vlie_sync_core::{
        CaptureMode, MODEL_FEATURES, PROJECT_CONFIG_VERSION, ProjectConfig, SyncOptions,
    };

    /// REQ-6951: a sync that captures and one that doesn't make different
    /// requests, so neither takes the other's result, and a record written
    /// before the choice existed reads as one that captures.
    #[test]
    fn the_capture_mode_is_part_of_the_request() {
        let on = SyncOptions::new(PathBuf::from("/p"));
        let off = on.clone().capture_mode(CaptureMode::Disabled);
        let build = vlie_project_model::wrapper::BuildSystem::Maven;
        assert_ne!(SyncRequest::of(build, &on), SyncRequest::of(build, &off));
        let old: SyncRequest =
            serde_json::from_str(r#"{"build_system":"maven","build":false,"offline":false}"#)
                .unwrap();
        assert_eq!(old, {
            let mut expected = serde_json::to_value(SyncRequest::of(build, &on)).unwrap();
            expected["environment_digest"] = serde_json::Value::Null;
            expected["model_features"] = 0.into();
            serde_json::from_value::<SyncRequest>(expected).unwrap()
        });
    }

    #[test]
    fn older_feature_levels_do_not_reuse_failed_syncs() {
        let options = SyncOptions::new(PathBuf::from("/p"));
        let current = SyncRequest::of(vlie_project_model::wrapper::BuildSystem::Maven, &options);
        let request = current.clone();
        assert!(request.same_build(&current));
        let mut recorded = serde_json::to_value(&request).unwrap();
        recorded["model_features"] = (MODEL_FEATURES - 1).into();
        let earlier: SyncRequest = serde_json::from_value(recorded).unwrap();
        assert!(!earlier.same_build(&current));
    }

    #[test]
    fn an_old_model_cannot_stand_for_a_concurrent_sync() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let options = SyncOptions::new(root.to_path_buf());
        let request = SyncRequest::of(vlie_project_model::wrapper::BuildSystem::Maven, &options);
        let hashes = vlie_sync_inputs::collect_build_file_hashes(root, None);
        let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": PROJECT_CONFIG_VERSION,
            "modules": [],
            "build_files": hashes,
            "model_features": MODEL_FEATURES,
        }))
        .unwrap();
        let record = RunRecord::starting(request.clone(), hashes).in_state(RunState::Published);
        write_run(root, &record).unwrap();
        assert!(
            ended_while_waiting_from(
                root,
                None,
                &request,
                Some(&model),
                &vlie_sync_core::storage::DiskSyncAttemptStore
            )
            .is_some()
        );
        model.model_features -= 1;
        assert!(
            ended_while_waiting_from(
                root,
                None,
                &request,
                Some(&model),
                &vlie_sync_core::storage::DiskSyncAttemptStore
            )
            .is_none()
        );
    }

    /// REQ-0678: a recorded failure doesn't answer for a sync that waited
    /// once an input can't be read, or couldn't be when the run began.
    #[cfg(unix)]
    #[test]
    fn a_failure_does_not_answer_beside_an_unreadable_input() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".vlie")).unwrap();
        fs::write(root.join("pom.xml"), "<project/>").unwrap();
        let options = SyncOptions::new(root.to_path_buf());
        let request = SyncRequest::of(vlie_project_model::wrapper::BuildSystem::Maven, &options);
        let hashes = vlie_sync_inputs::collect_build_file_hashes(root, None);
        let mut record = RunRecord::starting(request.clone(), hashes).in_state(RunState::Failed {
            error: "broken".to_owned(),
        });
        write_run(root, &record).unwrap();
        assert!(
            ended_while_waiting_from(
                root,
                None,
                &request,
                None,
                &vlie_sync_core::storage::DiskSyncAttemptStore
            )
            .is_some()
        );

        let unreadable = root.join("other.gradle");
        std::os::unix::fs::symlink(&unreadable, &unreadable).unwrap();
        assert!(
            ended_while_waiting_from(
                root,
                None,
                &request,
                None,
                &vlie_sync_core::storage::DiskSyncAttemptStore
            )
            .is_none()
        );

        fs::remove_file(unreadable).unwrap();
        record.unreadable_inputs = true;
        write_run(root, &record).unwrap();
        assert!(
            ended_while_waiting_from(
                root,
                None,
                &request,
                None,
                &vlie_sync_core::storage::DiskSyncAttemptStore
            )
            .is_none()
        );
    }

    /// REQ-1145: syncs in different environments make different requests,
    /// so neither takes the other's result or cached failure.
    #[test]
    fn the_environment_is_part_of_the_request() {
        let options = |token: &str| {
            SyncOptions::new(PathBuf::from("/p")).with_environment(
                [(
                    std::ffi::OsString::from("HTTPS_PROXY"),
                    std::ffi::OsString::from(token),
                )]
                .into_iter()
                .collect(),
            )
        };
        let build = vlie_project_model::wrapper::BuildSystem::Maven;
        assert_ne!(
            SyncRequest::of(build, &options("http://one:1")),
            SyncRequest::of(build, &options("http://two:2"))
        );
    }

    /// REQ-0678: a recorded failure answers for a sync that runs the same
    /// build, whatever it does with the model and the diagnostics.
    #[test]
    fn a_failure_answers_for_the_same_tool_goals_and_settings() {
        use vlie_project_model::wrapper::BuildSystem;

        let options = SyncOptions::new(PathBuf::from("/p"));
        let failed = SyncRequest::of(BuildSystem::Gradle, &options);
        let uncaptured = options.clone().capture_mode(CaptureMode::Disabled);
        assert!(failed.same_build(&SyncRequest::of(BuildSystem::Gradle, &uncaptured)));
        assert!(!failed.same_build(&SyncRequest::of(BuildSystem::Maven, &options)));
        assert!(!failed.same_build(&SyncRequest::of(
            BuildSystem::Gradle,
            &options.clone().offline()
        )));
        let mut whole = options;
        whole.build = true;
        assert!(!failed.same_build(&SyncRequest::of(BuildSystem::Gradle, &whole)));
    }

    #[test]
    fn a_lock_that_cannot_be_opened_names_its_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".vlie"), "").unwrap();
        let options = SyncOptions::new(dir.path().to_path_buf());
        let lock = dir.path().join(".vlie/sync.lock");
        for error in [
            await_sync_lock(dir.path(), &options).unwrap_err(),
            try_acquire_sync_lock(dir.path()).unwrap_err(),
        ] {
            let text = error.to_string();
            assert!(text.contains(&lock.display().to_string()), "{text}");
        }
    }

    #[test]
    fn a_held_lock_is_waited_for_or_reported_as_held() {
        let dir = tempfile::tempdir().unwrap();
        let options = SyncOptions::new(dir.path().to_path_buf());
        let held = await_sync_lock(dir.path(), &options).unwrap();
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_none());
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| await_sync_lock(dir.path(), &options));
            std::thread::sleep(Duration::from_millis(40));
            assert!(!waiting.is_finished());
            drop(held);
            waiting.join().unwrap().unwrap();
        });
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_some());
    }
}

#[test]
fn a_waiter_reuses_only_an_equal_completed_request_with_current_publication() {
    use std::{collections::BTreeMap, path::PathBuf, time::UNIX_EPOCH};
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::run::{RunRecord, RunState, SyncRequest, ended_while_waiting_from};
    use vlie_sync_core::storage::SyncAttemptStore;
    use vlie_sync_core::{MODEL_FEATURES, ProjectConfig, SyncOptions};
    use vlie_sync_inputs::BuildInput;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let root = std::path::Path::new("/virtual/build");
    let store = MemorySyncAttemptStore::new(UNIX_EPOCH);
    let request = SyncRequest::of(BuildSystem::Maven, &SyncOptions::new(root.to_path_buf()));
    let hashes: BTreeMap<String, String> =
        [("pom.xml".into(), "digest".into())].into_iter().collect();
    let mut model: ProjectConfig = serde_json::from_str(r#"{"version":4,"modules":[]}"#).unwrap();
    model.model_features = MODEL_FEATURES;
    model.build_files = Some(hashes.clone());
    let running = RunRecord::starting(request.clone(), hashes);
    let published = running.in_state(RunState::Published);
    store.set_observation(
        root.to_path_buf(),
        [("pom.xml".into(), BuildInput::Regular("digest".into()))]
            .into_iter()
            .collect(),
        [PathBuf::from("/virtual/build/pom.xml")],
    );
    let read = |seen: Option<&RunRecord>, request: &SyncRequest, model: Option<&ProjectConfig>| {
        ended_while_waiting_from(root, seen, request, model, &store)
    };
    assert!(read(None, &request, Some(&model)).is_none());
    store.write_record(root, &running).unwrap();
    assert!(read(None, &request, Some(&model)).is_none());
    store.write_record(root, &published).unwrap();
    assert!(read(Some(&published), &request, Some(&model)).is_none());
    assert!(matches!(
        read(Some(&running), &request, Some(&model)),
        Some(Ok(_))
    ));
    assert!(matches!(read(None, &request, Some(&model)), Some(Ok(_))));
    assert!(read(None, &request, None).is_none());
    let unrelated = SyncRequest::of(BuildSystem::Gradle, &SyncOptions::new(root.to_path_buf()));
    assert!(read(Some(&running), &unrelated, Some(&model)).is_none());
    let mut old_model = model.clone();
    old_model.model_features -= 1;
    assert!(read(None, &request, Some(&old_model)).is_none());

    store.set_observation(root.to_path_buf(), Default::default(), []);
    assert!(read(None, &request, Some(&model)).is_none());
    store.set_observation(
        root.to_path_buf(),
        [("pom.xml".into(), BuildInput::Unreadable)]
            .into_iter()
            .collect(),
        [],
    );
    assert!(read(None, &request, Some(&model)).is_none());
}

#[test]
fn a_waiter_reuses_failure_only_for_readable_unchanged_inputs() {
    use std::{collections::BTreeMap, time::UNIX_EPOCH};
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::run::{RunRecord, RunState, SyncRequest, ended_while_waiting_from};
    use vlie_sync_core::storage::SyncAttemptStore;
    use vlie_sync_core::{SyncError, SyncOptions};
    use vlie_sync_inputs::BuildInput;
    use vlie_test_mocks::sync_storage::MemorySyncAttemptStore;

    let root = std::path::Path::new("/virtual/build");
    let store = MemorySyncAttemptStore::new(UNIX_EPOCH);
    let request = SyncRequest::of(BuildSystem::Maven, &SyncOptions::new(root.to_path_buf()));
    let hashes: BTreeMap<String, String> =
        [("pom.xml".into(), "digest".into())].into_iter().collect();
    let running = RunRecord::starting(request.clone(), hashes);
    let mut failure = running.in_state(RunState::Failed {
        error: "broken dependency".into(),
    });
    let read = || ended_while_waiting_from(root, Some(&running), &request, None, &store);
    store.write_record(root, &failure).unwrap();
    for input in [
        BuildInput::Missing,
        BuildInput::NotRegular,
        BuildInput::Unreadable,
        BuildInput::Regular("changed".into()),
    ] {
        store.set_observation(
            root.to_path_buf(),
            [("pom.xml".into(), input)].into_iter().collect(),
            [],
        );
        assert!(read().is_none());
    }
    store.set_observation(
        root.to_path_buf(),
        [("pom.xml".into(), BuildInput::Regular("digest".into()))]
            .into_iter()
            .collect(),
        [root.join("pom.xml")],
    );
    assert!(
        matches!(read(), Some(Err(SyncError::Repeated(message))) if message == "broken dependency")
    );
    failure.unreadable_inputs = true;
    store.write_record(root, &failure).unwrap();
    assert!(read().is_none());
}

#[cfg(unix)]
#[test]
fn a_substituted_run_record_link_is_not_read() {
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::SyncOptions;
    use vlie_sync_core::run::{RUN_RECORD_FILE, RunRecord, SyncRequest, load_run, write_run};

    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let request = SyncRequest::of(
        BuildSystem::Maven,
        &SyncOptions::new(first.path().to_path_buf()),
    );
    let record = RunRecord::starting(request, Default::default());
    write_run(first.path(), &record).unwrap();
    let target = second.path().join(RUN_RECORD_FILE);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(first.path().join(RUN_RECORD_FILE), &target).unwrap();
    assert_eq!(load_run(first.path()), Some(record));
    assert!(load_run(second.path()).is_none());
}
