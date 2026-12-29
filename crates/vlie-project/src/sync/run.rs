// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A sync's hold on one build root: the exclusive lock on `.vlie/sync.lock`
//! and the record of the run in `.vlie/sync-run.json`.
//!
//! The record is what one sync leaves for the next at the same root: the
//! build files the run began with, which decide whether an interrupted run's
//! raw model can stand in for a build run; its failure, which answers later
//! checks while those files stay as they were; and its request, which lets a
//! sync that waited for it take its result (REQ-0678).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::config::ProjectConfig;
use super::options::{SyncError, SyncOptions};

const SYNC_LOCK_FILE: &str = ".vlie/sync.lock";

/// The record of the last sync run at a build root, relative to the root.
pub(super) const RUN_RECORD_FILE: &str = ".vlie/sync-run.json";

static RUN_ID_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The exclusive lock a sync holds on a build root, released on drop.
#[derive(Debug)]
pub(super) struct SyncLockGuard(File);

impl Drop for SyncLockGuard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Take the exclusive lock on the build root `root`, waiting for a sync that
/// holds it.
pub(super) fn acquire_sync_lock(root: &Path) -> Result<SyncLockGuard, SyncError> {
    let lock_path = root.join(SYNC_LOCK_FILE);
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    file.lock()?;
    Ok(SyncLockGuard(file))
}

/// Try to take the exclusive lock on the build root `root` without blocking.
/// Returns `Ok(None)` when another sync currently holds `.vlie/sync.lock`.
pub(super) fn try_acquire_sync_lock(root: &Path) -> Result<Option<SyncLockGuard>, SyncError> {
    let lock_path = root.join(SYNC_LOCK_FILE);
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(SyncLockGuard(file))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

/// What a sync was asked for, as far as it decides the model: two syncs of
/// one root with equal requests over the same build files produce the same
/// model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SyncRequest {
    /// The tool the sync runs, `gradle` or `maven`.
    build_system: String,
    /// Whether the sync compiles the whole project (`--build`).
    build: bool,
    /// Whether the sync runs offline (`--offline`).
    offline: bool,
    #[serde(default)]
    settings_digest: Option<String>,
    /// The feature level this run was expected to record.
    #[serde(default)]
    model_features: u32,
    /// What tells the environment the sync ran in from another one.
    #[serde(default)]
    environment_digest: Option<String>,
    /// Whether the sync discards the previous model before rebuilding it.
    #[serde(default)]
    resync: bool,
    /// Whether the sync captures the build's javac diagnostics: a capture
    /// is part of what an equal request produces.
    #[serde(default)]
    capture: super::CaptureMode,
}

impl SyncRequest {
    /// Whether a cached failure applies to the effective build settings.
    pub(super) fn same_settings(&self, options: &SyncOptions) -> bool {
        self.model_features == super::MODEL_FEATURES
            && self.offline == options.offline
            && self.settings_digest == options.settings_digest()
            && self.environment_digest.as_deref()
                == Some(options.sync_environment().digest().as_str())
    }

    /// The request a sync with `build_system`'s tool under `options` makes.
    pub(super) fn of(build_system: crate::wrapper::BuildSystem, options: &SyncOptions) -> Self {
        let build_system = match build_system {
            crate::wrapper::BuildSystem::Maven => "maven",
            crate::wrapper::BuildSystem::Bazel => "bazel",
            crate::wrapper::BuildSystem::Gradle | crate::wrapper::BuildSystem::Unknown => "gradle",
        };
        Self {
            build_system: build_system.to_owned(),
            model_features: super::MODEL_FEATURES,
            build: options.build,
            offline: options.offline,
            environment_digest: Some(options.sync_environment().digest()),
            settings_digest: options.settings_digest(),
            resync: options.resync,
            capture: options.capture_mode,
        }
    }
}

/// Where a run stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum RunState {
    /// The run started and has not ended: it runs now, under the lock, or it
    /// was interrupted.
    Running,
    /// The run wrote its model to `.vlie/project.json`.
    Published,
    /// The run failed with `error` and wrote no model.
    Failed {
        /// What the run failed with.
        error: String,
    },
}

/// The record of one sync run at a build root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RunRecord {
    /// A name no other run shares.
    pub(super) run: String,
    /// What the run was asked for.
    pub(super) request: SyncRequest,
    /// The digest of each build file as the run found it before its build
    /// tool started.
    pub(super) build_files: BTreeMap<String, String>,
    /// Where the run stands.
    #[serde(flatten)]
    pub(super) state: RunState,
}

impl RunRecord {
    /// The record of a run that starts now over `build_files`.
    pub(super) fn starting(request: SyncRequest, build_files: BTreeMap<String, String>) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let seq = RUN_ID_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self {
            run: format!("{}-{nanos}-{seq}", std::process::id()),
            request,
            build_files,
            state: RunState::Running,
        }
    }

    /// Whether the run has ended, with a model or a failure.
    pub(super) fn ended(&self) -> bool {
        self.state != RunState::Running
    }

    /// This record with the run in `state`.
    pub(super) fn in_state(&self, state: RunState) -> Self {
        Self {
            state,
            ..self.clone()
        }
    }
}

/// The record of the last run at `root`, `None` where no run left one or the
/// file doesn't parse.
pub(super) fn load_run(root: &Path) -> Option<RunRecord> {
    let contents = fs::read_to_string(root.join(RUN_RECORD_FILE)).ok()?;
    serde_json::from_str(&contents).ok()
}

/// Write `record` as the record of the last run at `root`, atomically.
pub(super) fn write_run(root: &Path, record: &RunRecord) -> std::io::Result<()> {
    let path = root.join(RUN_RECORD_FILE);
    vlie_common::fs::write_atomic(&path, |file| {
        serde_json::to_writer_pretty(file, record).map_err(std::io::Error::other)
    })
}

/// Remove the record of the last run at `root`.
pub(super) fn remove_run(root: &Path) {
    let _ = fs::remove_file(root.join(RUN_RECORD_FILE));
}

/// The result of a sync that ended at `root` while this one waited for the
/// lock, when it stands for this one: it made the request `request`, and the
/// build files are still the ones its result is for. `seen` is the last run
/// this sync found on arrival and `published` the model on disk now.
///
/// A sync that arrives after the last run ended waited for none, so it runs
/// its own build: asking again is how a user refreshes a model whose build
/// files didn't change.
pub(super) fn ended_while_waiting(
    root: &Path,
    seen: Option<&RunRecord>,
    request: &SyncRequest,
    published: Option<&ProjectConfig>,
) -> Option<Result<ProjectConfig, SyncError>> {
    let last = load_run(root)?;
    let ended_since_arrival =
        last.ended() && seen.is_none_or(|seen| seen.run != last.run || !seen.ended());
    if !ended_since_arrival || last.request != *request {
        return None;
    }
    let current = super::hashes::collect_build_file_hashes(root, published);
    match last.state {
        RunState::Running => None,
        RunState::Published => published
            .filter(|model| {
                super::freshness::compare(root, model, &current) == super::Freshness::Current
            })
            .cloned()
            .map(Ok),
        RunState::Failed { error } => {
            (last.build_files == current).then_some(Err(SyncError::Repeated(error)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::CaptureMode;
    use std::path::PathBuf;

    /// REQ-6951: a sync that captures and one that doesn't make different
    /// requests, so neither takes the other's result, and a record written
    /// before the choice existed reads as one that captures.
    #[test]
    fn the_capture_mode_is_part_of_the_request() {
        let on = SyncOptions::new(PathBuf::from("/p"));
        let off = on.clone().capture_mode(CaptureMode::Disabled);
        let build = crate::wrapper::BuildSystem::Maven;
        assert_ne!(SyncRequest::of(build, &on), SyncRequest::of(build, &off));
        let old: SyncRequest =
            serde_json::from_str(r#"{"build_system":"maven","build":false,"offline":false}"#)
                .unwrap();
        assert_eq!(
            old,
            SyncRequest {
                environment_digest: None,
                model_features: 0,
                ..SyncRequest::of(build, &on)
            }
        );
    }

    #[test]
    fn older_feature_levels_do_not_reuse_failed_syncs() {
        let options = SyncOptions::new(PathBuf::from("/p"));
        let mut request = SyncRequest::of(crate::wrapper::BuildSystem::Maven, &options);
        assert!(request.same_settings(&options));
        request.model_features = super::super::MODEL_FEATURES - 1;
        assert!(!request.same_settings(&options));
    }

    #[test]
    fn an_old_model_cannot_stand_for_a_concurrent_sync() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let options = SyncOptions::new(root.to_path_buf());
        let request = SyncRequest::of(crate::wrapper::BuildSystem::Maven, &options);
        let hashes = super::super::collect_build_file_hashes(root, None);
        let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": super::super::PROJECT_CONFIG_VERSION,
            "modules": [],
            "build_files": hashes,
            "model_features": super::super::MODEL_FEATURES,
        }))
        .unwrap();
        let record = RunRecord::starting(request.clone(), hashes).in_state(RunState::Published);
        write_run(root, &record).unwrap();
        assert!(ended_while_waiting(root, None, &request, Some(&model)).is_some());
        model.model_features -= 1;
        assert!(ended_while_waiting(root, None, &request, Some(&model)).is_none());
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
        let build = crate::wrapper::BuildSystem::Maven;
        assert_ne!(
            SyncRequest::of(build, &options("http://one:1")),
            SyncRequest::of(build, &options("http://two:2"))
        );
    }
}
