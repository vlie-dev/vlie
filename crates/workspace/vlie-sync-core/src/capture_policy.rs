// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a sync captures the diagnostics the build's javac reports, and
//! what it leaves in `.vlie/captured.json` when it doesn't (REQ-6951).

use std::path::Path;

use super::capture::{self, CaptureKit, CapturedModel, KitError};
use super::config::ProjectConfig;
use super::{BuildTool, CaptureMode, SyncError, SyncOptions, jdk};
use vlie_project_model::wrapper::BuildSystem;

/// The line a sync with capture off reports.
pub const DISABLED_NOTE: &str = "Build compiler diagnostics are not captured (capture is off); sync with capture on to collect them.";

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
pub fn forget(root: &Path) -> std::io::Result<()> {
    match last_capture_mode(root) {
        CaptureMode::Enabled => capture::discard_captured(root),
        CaptureMode::Disabled => Ok(()),
    }
}

/// Replaces the capture record of a sync whose compiles ran uncaptured with
/// one that says why, so an earlier sync's diagnostics aren't read as
/// current, and warns when the record can't be written.
pub fn record(root: &Path, options: &SyncOptions, config: &ProjectConfig, why: Uncaptured) {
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
    if let Err(error) = capture::write_captured(root, &model) {
        warn_unwritten(options, &error);
    }
}

/// Writes what the compiles of a published sync reported to `kit` as the
/// capture record, and warns when that fails.
pub fn collect(root: &Path, options: &SyncOptions, config: &ProjectConfig, kit: &CaptureKit) {
    if let Err(error) = capture::collect(root, config, kit) {
        warn_unwritten(options, &error);
    }
}

fn warn_unwritten(options: &SyncOptions, error: &std::io::Error) {
    options.report_warn(&format!(
        "Warning: this sync's capture couldn't be kept in .vlie/captured.json ({error}), so an \
         earlier capture may still be shown; make .vlie writable and sync again"
    ));
}

/// Why a sync's compiles run with no capture.
#[derive(Debug, PartialEq, Eq)]
pub enum Uncaptured {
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
pub fn with_capture(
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
    if let Some(kit) = &options.capture {
        // An attempt that published nothing removed what it captured.
        return Ok(match kit.open() {
            Ok(()) => (options, None),
            Err(error) => {
                options.capture = None;
                (options, Some(Uncaptured::Failed(error.to_string())))
            }
        });
    }
    let build_tool = match build_system {
        BuildSystem::Maven => BuildTool::Maven,
        _ => BuildTool::Gradle,
    };
    let home = match jdk::find(&options.project_dir, build_tool, &options)? {
        Ok(home) => home,
        Err(miss) => {
            let reason = format!("no JDK was found to build the capture plugin: {miss}");
            return Ok((options, Some(Uncaptured::Failed(reason))));
        }
    };
    match CaptureKit::prepare(&home, &options) {
        Ok(kit) => {
            options.capture = Some(kit);
            Ok((options, None))
        }
        Err(KitError::Cancelled) => Err(SyncError::Cancelled),
        Err(error) => Ok((options, Some(Uncaptured::Failed(error.to_string())))),
    }
}
