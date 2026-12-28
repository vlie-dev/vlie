// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a sync captures the diagnostics the build's javac reports, and
//! what it leaves in `.vlie/captured.json` when it doesn't (REQ-6951).

use std::path::Path;

use super::capture::{self, CapturedModel};
use super::config::ProjectConfig;
use super::{BuildTool, CaptureMode, SyncError, SyncOptions, jdk};
use crate::wrapper::BuildSystem;

/// The line a sync with capture off reports.
pub(super) const DISABLED_NOTE: &str = "Build compiler diagnostics are not captured (capture is off); sync with capture on to collect them.";

/// The capture mode of the last sync at `root`, so a sync that runs on its
/// own, such as the one `vlie check` starts when a build file changed,
/// keeps the choice the user made: off when the capture record says so, on
/// otherwise.
pub fn last_capture_mode(root: &Path) -> CaptureMode {
    CaptureMode::from_enabled(!capture::load_captured(root).is_some_and(|c| c.disabled))
}

/// Removes the diagnostics an earlier sync captured, which don't describe a
/// model taken from a template. A record that says capture is off stays, as
/// it holds the user's choice.
///
/// # Errors
///
/// When the record can't be removed, so the caller must not take a model the
/// old diagnostics would be read with.
pub(super) fn forget(root: &Path) -> std::io::Result<()> {
    match last_capture_mode(root) {
        CaptureMode::Enabled => capture::discard_captured(root),
        CaptureMode::Disabled => Ok(()),
    }
}

/// Replaces the capture record of a sync whose compiles ran uncaptured with
/// one that says why, so an earlier sync's diagnostics aren't read as
/// current, and warns when the record can't be written.
pub(super) fn record(root: &Path, options: &SyncOptions, config: &ProjectConfig, why: Uncaptured) {
    let synced_at = config.synced_at.clone();
    let model = match why {
        Uncaptured::Disabled => CapturedModel::disabled(synced_at),
        Uncaptured::Failed(reason) => CapturedModel::without_plugin(synced_at, reason),
        Uncaptured::NotSupported => {
            if forget(root).is_err() {
                options.report_warn(
                    "Warning: .vlie/captured.json couldn't be removed, so an earlier capture may still be shown",
                );
            }
            return;
        }
    };
    if capture::write_captured(root, &model).is_none() {
        options.report_warn(
            "Warning: .vlie/captured.json couldn't be written, so an earlier capture may still be shown",
        );
    }
}

/// Why a sync's compiles run with no capture.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Uncaptured {
    /// The sync was asked to capture nothing ([`CaptureMode::Disabled`]).
    Disabled,
    /// The capture plugin couldn't be built, for this reason.
    Failed(String),
    /// The build system (Bazel) does not run the javac capture plugin, so any
    /// capture left by an earlier Maven or Gradle sync must be removed.
    NotSupported,
}

/// `options` with the capture kit the sync's compiles run with, so what the
/// build's javac reports reaches the model (ADR-0592), and why the compiles
/// run uncaptured when they do: capture is off, which builds no plugin and
/// leaves a kit the caller made out too, or no kit could be built.
pub(super) fn with_capture(
    options: &SyncOptions,
    build_system: BuildSystem,
) -> Result<(SyncOptions, Option<Uncaptured>), SyncError> {
    let mut options = options.clone();
    if options.capture_mode == CaptureMode::Disabled {
        options.capture = None;
        return Ok((options, Some(Uncaptured::Disabled)));
    }
    if build_system == BuildSystem::Bazel {
        options.capture = None;
        return Ok((options, Some(Uncaptured::NotSupported)));
    }
    let mut uncaptured = None;
    if options.capture.is_none() {
        let build_tool = match build_system {
            BuildSystem::Maven => BuildTool::Maven,
            _ => BuildTool::Gradle,
        };
        options.capture = match jdk::find(&options.project_dir, build_tool, &options)? {
            Err(miss) => {
                uncaptured = Some(Uncaptured::Failed(format!(
                    "no JDK was found to build the capture plugin: {miss}"
                )));
                None
            }
            Ok(home) => capture::CaptureKit::prepare(&home).or_else(|| {
                uncaptured = Some(Uncaptured::Failed(format!(
                    "the capture plugin didn't build with the JDK at {}",
                    home.display()
                )));
                None
            }),
        };
    }
    Ok((options, uncaptured))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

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

    /// REQ-6951: capture on keeps the kit the caller made.
    #[test]
    fn capture_on_keeps_a_kit_it_was_given() {
        let kit = capture::CaptureKit {
            home: PathBuf::from("/home"),
            wrapper: PathBuf::from("/wrapper"),
            dir: PathBuf::from("/dir"),
            jdk: PathBuf::from("/jdk"),
        };
        let mut options = SyncOptions::new(PathBuf::from("/p"));
        options.capture = Some(kit.clone());
        let (options, uncaptured) = with_capture(&options, BuildSystem::Gradle).unwrap();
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
        assert_eq!(capture::collect(root.path(), &config, &kit), None);
        assert_eq!(capture::load_captured(root.path()), Some(earlier));

        // `collect` removes the directory it read.
        std::fs::create_dir_all(&kit.dir).unwrap();
        capture::write_captured(root.path(), &CapturedModel::disabled(None)).unwrap();
        let model = capture::collect(root.path(), &config, &kit).unwrap();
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
