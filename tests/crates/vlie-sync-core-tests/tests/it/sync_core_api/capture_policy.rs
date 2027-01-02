// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::PathBuf;
    use vlie_project_model::wrapper::BuildSystem;
    use vlie_sync_core::capture::{self, CapturedModel};
    use vlie_sync_core::capture_policy::{Uncaptured, last_capture_mode, record, with_capture};
    use vlie_sync_core::{CaptureMode, ProjectConfig, SyncOptions};

    /// REQ-6951: a sync with capture off makes no capture kit, whether or
    /// not the caller handed it one, so no plugin is built and no compile is
    /// wrapped for it.
    #[test]
    fn capture_off_makes_and_keeps_no_kit() {
        let kit = capture::CaptureKit {
            home: PathBuf::from("/home"),
            wrapper: PathBuf::from("/wrapper"),
            dir: PathBuf::from("/dir"),
            jdk: PathBuf::from("/jdk"),
        };
        let mut options = SyncOptions::new(PathBuf::from("/p")).capture_mode(CaptureMode::Disabled);
        options.capture = Some(kit);
        let (options, uncaptured) = with_capture(&options, BuildSystem::Gradle).unwrap();
        assert!(options.capture.is_none());
        assert_eq!(uncaptured, Some(Uncaptured::Disabled));
    }

    /// REQ-6951: capture on keeps the kit the caller made, with a directory
    /// to capture into also after an earlier attempt removed it.
    #[test]
    fn capture_on_keeps_a_kit_it_was_given() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = capture::CaptureKit {
            home: PathBuf::from("/home"),
            wrapper: PathBuf::from("/wrapper"),
            dir: tmp.path().join("capture"),
            jdk: PathBuf::from("/jdk"),
        };
        let mut options = SyncOptions::new(PathBuf::from("/p"));
        options.capture = Some(kit.clone());
        let (options, uncaptured) = with_capture(&options, BuildSystem::Gradle).unwrap();
        assert!(kit.dir.is_dir());
        assert_eq!(options.capture, Some(kit));
        assert_eq!(uncaptured, None);
    }

    /// REQ-6951: a sync with capture on whose build compiled nothing replaces
    /// the record of an earlier sync with capture off by one that says so,
    /// as a failure, and leaves any other earlier record alone.
    #[test]
    fn a_capturing_sync_that_compiled_nothing_replaces_a_disabled_record() {
        let root = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let kit = capture::CaptureKit {
            home: PathBuf::from("/home"),
            wrapper: PathBuf::from("/wrapper"),
            dir: dir.path().to_path_buf(),
            jdk: PathBuf::from("/jdk"),
        };
        let config: ProjectConfig =
            serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
        let earlier = CapturedModel::without_plugin(None, "no JDK".into());
        capture::write_captured(root.path(), &earlier).unwrap();
        assert_eq!(capture::collect(root.path(), &config, &kit).unwrap(), None);
        assert_eq!(capture::load_captured(root.path()), Some(earlier));

        // `collect` removes the directory it read.
        std::fs::create_dir_all(&kit.dir).unwrap();
        capture::write_captured(root.path(), &CapturedModel::disabled(None)).unwrap();
        let model = capture::collect(root.path(), &config, &kit)
            .unwrap()
            .unwrap();
        assert!(!model.disabled);
        assert!(
            model
                .report()
                .is_some_and(|r| r.contains("compiled nothing")),
            "{model:?}"
        );
        assert_eq!(capture::load_captured(root.path()), Some(model));
    }

    /// REQ-6951: the capture mode of the last sync is the one its record
    /// names, and on where there is no record.
    #[test]
    fn the_last_capture_mode_follows_the_record() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(last_capture_mode(root.path()), CaptureMode::Enabled);
        capture::write_captured(root.path(), &CapturedModel::disabled(None)).unwrap();
        assert_eq!(last_capture_mode(root.path()), CaptureMode::Disabled);
        capture::write_captured(
            root.path(),
            &CapturedModel::without_plugin(None, "x".into()),
        )
        .unwrap();
        assert_eq!(last_capture_mode(root.path()), CaptureMode::Enabled);
    }

    /// REQ-6951: a record of a sync with capture off says so and reports no
    /// failure; one whose plugin didn't build reports why, and neither
    /// records a diagnostic.
    #[test]
    fn a_disabled_capture_is_not_a_failed_one() {
        let disabled = CapturedModel::disabled(Some("t".into()));
        assert!(disabled.disabled && disabled.off.is_empty());
        assert_eq!(disabled.report(), None);
        let text = serde_json::to_string(&disabled).unwrap();
        assert_eq!(
            serde_json::from_str::<CapturedModel>(&text).unwrap(),
            disabled
        );
        let failed = CapturedModel::without_plugin(None, "no JDK".into());
        assert!(!failed.disabled);
        assert!(failed.report().is_some_and(|r| r.contains("no JDK")));
        assert!(!serde_json::to_string(&failed).unwrap().contains("disabled"));
    }

    /// REQ-9519: a Bazel sync disables javac capture and removes any stale
    /// `.vlie/captured.json` diagnostics left by an earlier Maven or Gradle
    /// sync, while preserving an explicit disabled-capture preference.
    #[test]
    fn bazel_sync_removes_stale_captured_record() {
        let root = tempfile::tempdir().unwrap();
        let earlier = CapturedModel::without_plugin(Some("earlier".into()), "earlier maven".into());
        capture::write_captured(root.path(), &earlier).unwrap();
        assert!(capture::load_captured(root.path()).is_some());

        let options = SyncOptions::new(root.path().to_path_buf());
        let (prepared, uncaptured) = with_capture(&options, BuildSystem::Bazel).unwrap();
        assert!(prepared.capture.is_none());
        assert_eq!(uncaptured, Some(Uncaptured::NotSupported));

        let config: ProjectConfig =
            serde_json::from_str(r#"{"version": 4, "build_system": "bazel", "modules": []}"#)
                .unwrap();
        record(root.path(), &prepared, &config, uncaptured.unwrap());
        assert_eq!(capture::load_captured(root.path()), None);

        // An explicit disabled-capture preference carries no diagnostics and
        // stays recorded so `last_capture_mode` keeps the user's choice.
        let disabled = CapturedModel::disabled(Some("earlier".into()));
        capture::write_captured(root.path(), &disabled).unwrap();
        record(root.path(), &prepared, &config, Uncaptured::NotSupported);
        assert_eq!(capture::load_captured(root.path()), Some(disabled));
    }
}
