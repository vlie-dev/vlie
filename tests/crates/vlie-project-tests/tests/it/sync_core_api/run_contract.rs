// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;
    use vlie_sync_core::{CaptureMode, MODEL_FEATURES, PROJECT_CONFIG_VERSION, ProjectConfig, SyncOptions};
    use vlie_sync_core::run::{RunRecord, RunState, SyncRequest, await_sync_lock, ended_while_waiting, try_acquire_sync_lock, write_run};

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
        assert_eq!(
            old,
            {
                let mut expected = serde_json::to_value(SyncRequest::of(build, &on)).unwrap();
                expected["environment_digest"] = serde_json::Value::Null;
                expected["model_features"] = 0.into();
                serde_json::from_value::<SyncRequest>(expected).unwrap()
            }
        );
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
        assert!(ended_while_waiting(root, None, &request, Some(&model)).is_some());
        model.model_features -= 1;
        assert!(ended_while_waiting(root, None, &request, Some(&model)).is_none());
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
        assert!(ended_while_waiting(root, None, &request, None).is_some());

        let unreadable = root.join("other.gradle");
        std::os::unix::fs::symlink(&unreadable, &unreadable).unwrap();
        assert!(ended_while_waiting(root, None, &request, None).is_none());

        fs::remove_file(unreadable).unwrap();
        record.unreadable_inputs = true;
        write_run(root, &record).unwrap();
        assert!(ended_while_waiting(root, None, &request, None).is_none());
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
